//! The daemon's loop: the now-playing publisher over a real board, presence as
//! a state machine, a bounded log, a status file — and, with `--clock`, the
//! clock loop.
//!
//! # One open per interaction
//!
//! Every board interaction — a media push, a clock transaction, a status
//! read, a health read — is its own short open, closed before the next. The
//! handle is not held across a sleep: holding it gains nothing (the interface
//! is shareable and replies broadcast to every handle) and while VIA is open
//! a held handle's queue fills with VIA's replies. Both text rows go through
//! one open, back to back, so the firmware's ~10 Hz repaint sees them in one
//! tick.
//!
//! # Presence, as one state machine for everything
//!
//! The plan is explicit that an unsuccessful open is **not** absence. So
//! [`Watch`] distinguishes absent, busy, refused, unresponsive and abandoned,
//! and only a *transition* makes a log line. Every interaction reports its
//! outcome to the same `Watch` — media, clock, health alike — and every one
//! consults its backoff, so an abandoned handle (a cancellation that never
//! landed, leaked on purpose) pauses **all** opens for [`ABANDON_BACKOFF`]
//! rather than leaking one per cycle (the phase-1 audit's finding 4, and the
//! phase-3a/4a audit's finding 6, which found the clock bypassing it).
//!
//! # Two schedules, independent
//!
//! The media poll runs every `interval` and the clock loop every
//! [`scheduler::LOOP`], each measured from the **end** of its own work as
//! the Python's `sleep` after the work is. Neither waits on the other's
//! period: with `--interval 120` the clock still ticks every 15 s (finding
//! 14: tied to the media sleep, every sync became a `wake`).
//!
//! # A lost reply and a fresh handle
//!
//! The driver queues per file object, so a reply already queued on a handle
//! disappears with it — but a reply that arrives **after** the next handle
//! opens lands on that one, and a lost clock GET's straggler would then
//! satisfy the next GET (finding 4). So the clock loop remembers that a
//! command went unanswered and, before its next open, resynchronises on the
//! new handle exactly as `exchange::resynchronise` does on an old one: drain,
//! settle, drain, and proceed only if both were empty.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::clock::cache::{Cache, FileCache};
use crate::clock::host::Host;
use crate::clock::scheduler::{self, Learn, Reason, Scheduler, StatusRead, SyncResult};
use crate::clock::transaction;
use crate::health;
use crate::history;
use crate::hid::exchange::{Queue, REQUEST_TIMEOUT, RESYNC_SETTLE};
use crate::hid::{self, Drained, HidTransport};
use crate::logfile::{self, Log};
use crate::media::{self, MediaSource, Publisher};
use crate::platform::Platform;
use crate::radio::{self, Radio};
use crate::raw81::link::SystemClock;
use crate::proto::Channel;
use crate::smtc::Snapshot;
use crate::status::{self, ClockStatus, HealthStatus, Status};

/// How long opens pause after a cancellation that never landed.
pub const ABANDON_BACKOFF: Duration = Duration::from_secs(60);

/// How long the first cycle waits for the media worker's first poll. It
/// reduces the blink of a `CLEAR` before the first real push to the case of
/// a media broker slower than this; it cannot remove it.
pub const FIRST_POLL_GRACE: Duration = Duration::from_secs(2);

/// How often the health pages are read into the status file.
pub const HEALTH_INTERVAL: Duration = Duration::from_secs(300);

/// The longest the loop sleeps between looking at its schedules.
const SLICE: Duration = Duration::from_millis(500);

/// Whether a change the media source has already seen should go out now
/// rather than at the next scheduled poll. True when the snapshot's text
/// (the icon included, so a pause) differs from what was pushed, once per
/// distinct snapshot: a push that fails is retried on the schedule, not every
/// slice. Nothing pushed yet, or a failed read, waits for the schedule.
///
/// Without it a pause reached the board up to a poll late, and the stale
/// "playing" before it restarted the timer the media key had just frozen
/// (seen on Windows 10-20; the Mac's source is event-driven).
fn expedite(latest: &Snapshot, read_ok: bool, shown: Option<&Snapshot>, expedited: Option<&Snapshot>) -> bool {
    read_ok
        && shown.is_some_and(|s| latest.text_differs(s))
        && expedited.is_none_or(|e| latest.text_differs(e))
}

/// Where the board is, as far as the last interaction could tell.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Presence {
    /// No interaction has happened yet.
    Unknown,
    /// Opened and answered.
    Present,
    /// Nothing of ours in the Configuration Manager's list: unplugged, or
    /// the slider is not on `cable`.
    Absent,
    /// Listed, but the open failed — another process, or a device mid-reset.
    Busy,
    /// Opened, and not the interface we came for, or more than one board.
    Refused,
    /// Opened, and a transfer then failed or timed out.
    Unresponsive,
    /// A cancellation never completed; that handle is leaked and opens pause.
    Abandoned,
}

impl Presence {
    pub fn word(self) -> &'static str {
        match self {
            Presence::Unknown => "unknown",
            Presence::Present => "present",
            Presence::Absent => "absent",
            Presence::Busy => "busy",
            Presence::Refused => "refused",
            Presence::Unresponsive => "unresponsive",
            Presence::Abandoned => "abandoned",
        }
    }
}

/// The presence state machine. Pure: it is told what happened and says
/// whether that is news.
#[derive(Debug)]
pub struct Watch {
    state: Presence,
    failures: u32,
    hold_until: Option<Instant>,
}

impl Default for Watch {
    fn default() -> Self {
        Watch::new()
    }
}

impl Watch {
    pub fn new() -> Watch {
        Watch {
            state: Presence::Unknown,
            failures: 0,
            hold_until: None,
        }
    }

    pub fn state(&self) -> Presence {
        self.state
    }

    /// Consecutive failed interactions.
    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// Should every open be skipped right now?
    pub fn holding(&self, now: Instant) -> bool {
        self.hold_until.is_some_and(|until| now < until)
    }

    /// What an interaction's outcome means, and a log line if it is a change.
    pub fn observe(&mut self, outcome: Result<(), &hid::Error>, now: Instant) -> Option<String> {
        let next = match outcome {
            Ok(()) => Presence::Present,
            Err(hid::Error::Absent) => Presence::Absent,
            Err(hid::Error::Open { .. }) | Err(hid::Error::Discovery(_)) => Presence::Busy,
            Err(hid::Error::Ambiguous(_)) | Err(hid::Error::Incompatible { .. }) => {
                Presence::Refused
            }
            Err(hid::Error::Stuck) => Presence::Abandoned,
            Err(_) => Presence::Unresponsive,
        };
        if next == Presence::Present {
            self.failures = 0;
        } else {
            self.failures += 1;
        }
        if next == Presence::Abandoned {
            self.hold_until = Some(now + ABANDON_BACKOFF);
        }
        if next == self.state {
            return None;
        }
        let was = self.state;
        self.state = next;
        Some(match outcome {
            Ok(()) => format!("board: {} -> present", was.word()),
            Err(e) => format!("board: {} -> {} ({e})", was.word(), next.word()),
        })
    }
}

/// What the daemon was started with.
pub struct Options {
    pub interval: Duration,
    pub log: PathBuf,
    pub status: PathBuf,
    /// One pass, then return — for a check from a terminal.
    pub once: bool,
    /// Run the clock loop too. ⚠️ Phase 4b: only when nothing else owns the
    /// clock, which `ak820 install --clock` arranges by removing the Python
    /// timekeeper's task. Two clock writers corrupt each other's learners.
    pub clock: bool,
    /// Carry now-playing over the 2.4G dongle while the cable is out
    /// (`crate::radio`; off by default, the raw81 daemon plan's D7).
    pub radio: bool,
    /// Development: the media goes over the radio even with the board on
    /// USB (the clock and health stay on USB), so the radio path can be
    /// proven with the cable in. Implies `radio`.
    pub radio_only: bool,
    /// Carry now-playing over Bluetooth through the keyboard's lock lights
    /// while neither the cable nor the radio can (`crate::lockchan`;
    /// `plans/LOCK-LED-CHANNEL-PLAN.md`). Needs `interval` at most 5 s: the
    /// board's lease on raw HID is 10 s (R3-2).
    pub lockchan: bool,
}

/// The longest media interval `--lockchan` accepts (R3-2).
pub const LOCKCHAN_MAX_INTERVAL: Duration = Duration::from_secs(5);

/// The foreign reports among what a request threw away — arrived while we
/// waited and answered somebody else. Stale reports (queued before we asked)
/// are not counted: they are ours from an earlier request as often as not.
fn foreign(discarded: &[Drained]) -> u64 {
    discarded
        .iter()
        .filter(|d| matches!(d, Drained::Foreign(_)))
        .count() as u64
}

/// What a failed request threw away before failing. A timeout's discards are
/// the only evidence of who else was on the wire while we waited.
fn discards_of(e: &hid::Error) -> &[Drained] {
    match e {
        hid::Error::Timeout { drained } | hid::Error::Dirty { drained, .. } => drained,
        _ => &[],
    }
}

/// Run until the process is ended (or once, with `once`), on platform `P`.
pub fn run<P: Platform>(opts: Options) -> Result<(), String> {
    let log = Log::at(&opts.log);
    let version = crate::version_line("ak820-agent");
    log.line(&version);
    log.line(&format!(
        "polling {} every {}s (keepalive {}s)",
        P::MEDIA_API,
        opts.interval.as_secs_f64(),
        media::KEEPALIVE.as_secs()
    ));

    let worker = P::spawn_media(opts.interval, &log)?;
    let mut publisher = Publisher::new();
    // A skip's momentary pause, held back from every transport (`PauseHold`).
    let mut pause_hold = crate::media::PauseHold::new();
    let mut watch = Watch::new();
    let mut via = Via::Nothing;
    let mut radio = (opts.radio || opts.radio_only).then(|| {
        if opts.radio_only {
            log.line("radio: --radio-only (development): the media goes over the radio even with the cable in");
        }
        log.line("radio: now-playing over the 2.4G dongle while the board is not on USB (--radio)");
        let mut r = Radio::new(std::process::id() as u64);
        r.interval = opts.interval;
        // The clock over the dongle (plans/RADIO-CLOCK-PLAN.md): only from the
        // clock's owner, never under the media override --radio-only, and only
        // where the dongle's latency is measured.
        if opts.clock && !opts.radio_only {
            match P::radio_clock_latency_ms() {
                Some((latency, always_stepped)) => {
                    log.line(&format!(
                        "radio: the clock over the dongle too (latency {latency:+} ms{})",
                        if always_stepped { ", every frame STEPPED" } else { "" }
                    ));
                    r.clock = Some(crate::radio::RadioClock::new(
                        latency,
                        always_stepped,
                        Box::new(P::wall_ms_at as fn(Instant) -> Option<i64>),
                        Box::new(P::local_time as fn(i64) -> Option<crate::clock::host::LocalTime>),
                    ));
                }
                None => {
                    let why = "this platform's dongle latency is not measured";
                    log.line(&format!("radio: no clock over the dongle: {why}"));
                    r.clock_absent = Some(why);
                }
            }
        }
        r
    });
    // The app's weekly update check (macOS, inside the bundle): looked at
    // hourly, the first time a minute after the start.
    let mut next_nudge = Instant::now() + Duration::from_secs(60);
    let mut st = Status {
        version,
        pid: std::process::id(),
        pid_created: P::process_created(),
        managed: P::managed(),
        started: logfile::stamp(&P::host()),
        ..Status::default()
    };
    // The lock-LED channel (plans/LOCK-LED-CHANNEL-PLAN.md): its own thread;
    // this loop only feeds it content and grants or revokes it.
    let lockchan = if opts.lockchan && !opts.once {
        match P::spawn_lockchan() {
            Some(Ok(h)) => {
                log.line("lockchan: now-playing over Bluetooth's lock lights while neither the cable nor the radio can (--lockchan)");
                Some(h)
            }
            Some(Err(e)) => {
                log.line(&format!("[warn] lockchan: {e}"));
                None
            }
            None => {
                log.line("[warn] lockchan: not available on this platform");
                None
            }
        }
    } else {
        None
    };
    // When this process last completed a raw-HID media request, by USB or the
    // radio, delivered or not: the handover waits 12 s after it (R4-2).
    let mut raw_media_last: Option<Instant> = None;
    // Any return from this loop stops the sender with its one bounded restore
    // (R3-3, R4-4; implementation review, 8). A Task Scheduler "End" kills
    // the process instead, and the lights stay as they were until Windows'
    // next LED report: a stated limit.
    struct StopOnDrop(Option<crate::lockchan::sender::Handle>);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            if let Some(h) = &self.0 {
                h.stop_and_wait(Duration::from_secs(3));
            }
        }
    }
    let _stop_lockchan = StopOnDrop(lockchan.clone());
    // The radio revokes the lock lights before its first media request, and
    // USB evidence from any open does too, at once (implementation review, 4).
    if let Some(lc) = &lockchan {
        if let Some(r) = radio.as_mut() {
            let lc = lc.clone();
            r.before_media = Some(Box::new(move || lc.revoke()));
        }
        let _ = LOCKCHAN.set(lc.clone());
    }
    if let (Some(lc), true) = (&lockchan, opts.clock) {
        // The clock over the lock lights too, while granted: only the clock's
        // one owner sends it (the plan's "The wireless clock", C3).
        lc.set_clock(true);
        log.line("lockchan: the clock over the lock lights too while granted (--clock)");
    }
    let mut clock = if opts.clock {
        log.line(&format!(
            "clock loop: syncing every {}s ({}s while the residual exceeds {} ms); cache {}",
            scheduler::SYNC_INTERVAL,
            scheduler::SYNC_INTERVAL_FAST,
            scheduler::FAST_ABOVE_MS,
            FileCache::default_path().display()
        ));
        Some(ClockLoop::new(P::host().now()))
    } else {
        None
    };

    // The Python agent read SMTC synchronously, so its first push was the
    // true state; the worker publishes asynchronously. Give the first poll a
    // moment so the first push is not a CLEAR followed by the track.
    let deadline = Instant::now() + FIRST_POLL_GRACE;
    while worker.latest().1.polls == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut next_media = Instant::now();
    let mut next_clock = Instant::now();
    let mut next_health = Instant::now();
    let mut poll_was_ok = true;
    let history_path = history::beside(&opts.log);
    let mut history_ok = true;
    let mut expedited: Option<Snapshot> = None;
    let mut firmware_busy = false;
    // The settings window's socket, beside the status file
    // (plans/SETTINGS-WINDOW-PLAN.md): its requests are served here, between
    // the loop's own transactions, never from the socket's thread.
    let settings = match opts.status.parent().filter(|_| !opts.once) {
        Some(dir) => match crate::settings::Server::start(&dir.join("settings.sock")) {
            Ok(s) => s,
            Err(e) => {
                log.line(&format!("[warn] settings: no socket ({e}); the settings window can't reach the keyboard"));
                crate::settings::Server::none()
            }
        },
        None => crate::settings::Server::none(),
    };

    loop {
        if P::stop_requested() {
            log.line("stop requested: exiting (the lock lights restored first, if owed)");
            return Ok(());
        }
        let now = Instant::now();
        let mut worked = false;

        // A firmware update (macOS, the app's request): while it runs, the
        // board is its alone; only the heartbeat goes on.
        // Quiet: not granted, nothing being sent (a title or a clock frame:
        // "sending", "sending clock"), no restore pending.
        let lockchan_quiet = lockchan.as_ref().is_none_or(|lc| {
            let s = lc.status();
            // A poisoned sender may still own a submitted write: never
            // quiet; the update waits its five seconds (F2's third verify).
            !lc.granted() && !s.restore_pending && !s.state.starts_with("sending") && s.state != "poisoned"
        });
        match P::firmware_tick(&mut st, &log, lockchan_quiet) {
            crate::platform::FirmwareTick::Busy => {
                // The lock lights pause too: the board is the update's alone
                // (F2's review, 11).
                if !firmware_busy {
                    firmware_busy = true;
                    if let Some(lc) = &lockchan {
                        lc.revoke();
                    }
                }
                st.updated = logfile::stamp(&P::host());
                if let Err(e) = status::write(&opts.status, &st) {
                    log.line(&format!("[warn] status file: {e}"));
                }
                settings.serve(|_| crate::settings::refusal("the keyboard's firmware is being updated", true));
                settings.wait(Duration::from_millis(500));
                continue;
            }
            crate::platform::FirmwareTick::Ended => {
                firmware_busy = false;
                if let Some(line) = watch.observe(Err(&hid::Error::Absent), now) {
                    log.line(&format!("{line} (the firmware update)"));
                }
                if let Some(c) = clock.as_mut() {
                    c.sched.forget_presence();
                }
                next_media = now;
                next_clock = now;
                next_health = now;
            }
            crate::platform::FirmwareTick::Idle => {}
        }

        // The settings window's requests: the board opened as the clock and
        // the text open it, read, and closed, between their transactions.
        settings.serve(|r| match r {
            Err(e) => crate::settings::refusal(e, false),
            Ok(crate::settings::Request::Describe) => match open_noting::<P>() {
                Ok(dev) => match crate::firmware::profiles::read_live(&dev) {
                    Ok(rec) => crate::settings::describe(&rec, Err("this keyboard's firmware can't take changes from the app yet".into())),
                    Err(e) => crate::settings::refusal(&format!("the keyboard's settings couldn't be read: {e}"), false),
                },
                Err(hid::Error::Absent) => crate::settings::refusal("connect the keyboard by USB to see its settings", false),
                Err(e) => crate::settings::refusal(&format!("the keyboard is busy: {e}"), true),
            },
        });

        if now < next_media {
            let (latest, health) = worker.latest();
            if expedite(&latest, health.last_poll_ok, publisher.shown(), expedited.as_ref()) {
                next_media = now;
                expedited = Some(latest);
            }
        }

        if now >= next_media {
            worked = true;
            let (snapshot, health) = worker.latest();
            // A failed read publishes idle, as the Python's `run()` does when
            // `read_state()` raises. Keeping the previous track would refresh
            // it every 30 s and never let the firmware's expiry take it down
            // (the phase-3a/4a audit's finding 5).
            if health.last_poll_ok != poll_was_ok {
                match &health.last_error {
                    Some(e) if !health.last_poll_ok => log.line(&format!("[warn] read_state: {e}")),
                    _ => log.line("read_state: recovered"),
                }
                poll_was_ok = health.last_poll_ok;
            }
            let snapshot = if health.last_poll_ok { snapshot } else { Snapshot::default() };
            // The content and when the source observed it (R3-7); a failed
            // read is idle, observed now.
            let observed = if health.last_poll_ok {
                health.stale_for.and_then(|d| now.checked_sub(d)).unwrap_or(now)
            } else {
                now
            };
            // When the position was true is the platform's to say.
            let pos_at = if P::POSITION_AS_OF_OBSERVATION { observed } else { now };
            // A pause of the playing track is held for `PAUSE_HOLD`: a skip's
            // momentary pause never reaches the panel, a real one shows late.
            // A held snapshot's position is advanced to now, so it is true now.
            let (snapshot, pause_until) = pause_hold.filter(snapshot, pos_at, now);
            let pos_at = if pause_until.is_some() { now } else { pos_at };
            // The radio's clock observes the host's clock every media tick,
            // on USB too, so its first observation precedes the USB sets it
            // is judged against (RADIO-CLOCK-PLAN A2).
            if let Some(rc) = radio.as_mut().and_then(|r| r.clock.as_mut()) {
                rc.observe(Instant::now());
            }
            if !watch.holding(now) {
                let mut discarded = Vec::new();
                let radio_pushes = radio.as_ref().map(|r| r.status.pushes);
                let (outcome, transport) = media_tick(
                    opts.radio_only,
                    P::open_board,
                    |dev: &P::Device, publisher: &mut Publisher| {
                        // USB has the board: the lock lights stop before
                        // USB's first push (R2-5).
                        if let Some(lc) = &lockchan {
                            lc.revoke();
                        }
                        let plan = publisher.plan(&snapshot, now);
                        cycle::<P>(dev, &plan, &snapshot, now, publisher, &log, &mut st, &mut discarded)
                    },
                    radio.as_mut(),
                    |r: &mut Radio, publisher: &mut Publisher| {
                        r.tick(
                            &SystemClock,
                            P::radio_lock,
                            P::open_radio,
                            publisher,
                            &snapshot,
                            P::host_input(),
                            || logfile::stamp(&P::host()),
                            &mut &log,
                        )
                    },
                    &mut publisher,
                    &mut via,
                    &mut &log,
                );
                st.transport = transport.into();
                if transport == "usb" {
                    raw_media_last = Some(Instant::now());
                }
                // The radio's own record: a request that failed or went
                // unanswered may still have reached the board (review, 5).
                if let Some(t) = radio.as_ref().and_then(|r| r.last_media_attempt) {
                    raw_media_last = Some(raw_media_last.map_or(t, |m| m.max(t)));
                }
                if let Some(lc) = &lockchan {
                    lc.set(crate::lockchan::sender::Media::of(&snapshot), observed, pos_at);
                    if lock_lights_may_carry(&outcome, transport) {
                        if !lc.granted() {
                            // Leaving raw HID: when it comes back it publishes
                            // in full, not from its memory of what it last
                            // showed (implementation review, 11).
                            via = Via::Nothing;
                        }
                        lc.grant(raw_media_last, Instant::now());
                    } else {
                        lc.revoke();
                    }
                }
                // A radio push is a push: the media keys say what the panel
                // shows whichever transport carried it (seen stale 10-20).
                if let Some(r) = radio.as_ref().filter(|r| Some(r.status.pushes) != radio_pushes) {
                    st.media_last_push = r.status.last_push.clone();
                    st.media_last_text = publisher.shown().map(Publisher::describe);
                    st.media_last_error = None;
                }
                st.foreign_reports += foreign(&discarded);
                if let Some(outcome) = outcome {
                    if let Some(line) = watch.observe(outcome.as_ref().map(|_| ()), now) {
                        log.line(&line);
                    }
                }
            }
            st.smtc_polls = health.polls;
            st.smtc_failures = health.failures;
            st.smtc_last_error = health.last_error;
            st.smtc_stale_s = health.stale_for.map(|d| d.as_secs());
            // The interval, or sooner while the radio keeps a readout's lease
            // (`Radio::next_tick`); without the radio, or on USB, as it is.
            let now = Instant::now();
            next_media = now + radio.as_ref().map_or(opts.interval, |r| r.next_tick(now));
            // A held pause is looked at again when its hold ends.
            if let Some(until) = pause_until {
                next_media = next_media.min(until);
            }
        }

        if let Some(clock) = clock.as_mut() {
            if now >= next_clock {
                worked = true;
                if !watch.holding(now) {
                    let tries = clock.status.syncs + clock.status.failures;
                    let syncs = clock.status.syncs;
                    // Before the tick: its SET comes after this, so a host
                    // step seen during the tick's tail still quarantines
                    // (codex, the trim's second verify, 1).
                    let before = Instant::now();
                    clock.tick::<P>(&log, &mut st, &mut watch);
                    // A USB sync, or an attempt at one that may have set the
                    // board anyway: the board refuses a lock-light clock frame
                    // for ten minutes after a set, so the first one waits.
                    if clock.status.syncs + clock.status.failures != tries {
                        if let Some(lc) = &lockchan {
                            lc.usb_clock_synced(Instant::now());
                            // Acknowledged: ends a STEPPED quarantine.
                            if clock.status.syncs != syncs {
                                lc.usb_clock_set(before);
                            }
                        }
                        // The radio's clock the same (RADIO-CLOCK-PLAN A2),
                        // with --lockchan off too.
                        if let Some(rc) = radio.as_mut().and_then(|r| r.clock.as_mut()) {
                            rc.usb_synced(Instant::now());
                            if clock.status.syncs != syncs {
                                rc.usb_set(before);
                            }
                        }
                    }
                }
                st.clock = Some(clock.status.clone());
                next_clock = Instant::now() + Duration::from_secs_f64(scheduler::LOOP);
            }
        }

        // Capture soon after recovery as well as at the normal five-minute
        // cadence. The previous health sample is still available below.
        if st.board != "present" && watch.state().word() == "present" {
            next_health = now;
        }
        if now >= next_health && !watch.holding(now) {
            worked = true;
            let mut discarded = Vec::new();
            match read_health::<P>(&mut discarded) {
                Ok(h) => {
                    if let Some(line) = watchdog_recovery_line(st.health.as_ref(), &h) {
                        log.line(&line);
                    }
                    // Logged on a change of state, not every five minutes.
                    let appended = history::append(&history_path, &h);
                    if appended.is_ok() != history_ok {
                        history_ok = appended.is_ok();
                        log.line(&match appended {
                            Ok(()) => "health history: writing again".into(),
                            Err(e) => format!("[warn] health history {}: {e}", history_path.display()),
                        });
                    }
                    st.health = Some(h);
                },
                Err(HealthRead::Hid(e)) => {
                    if let Some(line) = watch.observe(Err(&e), now) {
                        log.line(&line);
                    }
                }
                Err(HealthRead::Decode(e)) => log.line(&format!("[warn] health: {e}")),
            }
            st.foreign_reports += foreign(&discarded);
            next_health = Instant::now() + HEALTH_INTERVAL;
        }

        // Any interaction that found the board on USB (the clock, health)
        // stands the radio down, not only the media's own open (codex,
        // daemon review, 5).
        let seen = USB_SEEN.swap(false, std::sync::atomic::Ordering::Relaxed);
        if seen {
            if let Some(lc) = &lockchan {
                lc.revoke();
            }
        }
        if seen && !opts.radio_only {
            if let Some(r) = radio.as_mut() {
                r.usb_present(&mut &log);
                // The radio no longer carries the media; USB has not yet
                // either, until the next media tick (codex's second verify).
                if st.transport == "radio" {
                    st.transport = "none".into();
                }
            }
        }

        if worked {
            // After every stand-down, so the file says what is so now.
            st.radio = radio.as_ref().map(|r| r.status_now());
            st.lockchan = lockchan.as_ref().map(|lc| {
                for line in lc.take_log() {
                    log.line(&line);
                }
                let s = lc.status();
                crate::status::LockchanStatus {
                    state: if s.state.is_empty() { "off".into() } else { s.state.into() },
                    granted: lc.granted(),
                    frames: s.frames,
                    retries: s.retries,
                    failures: s.failures,
                    writes: s.writes,
                    restore_pending: s.restore_pending,
                    last_sent: s.last_sent.map(|t| format!("{} s ago", t.elapsed().as_secs())),
                    last_error: s.last_error,
                    clock_frames: s.clock_frames,
                    clock_last: s.clock_last.map(|t| format!("{} s ago", t.elapsed().as_secs())),
                    clock_off: s.clock_off.map(String::from),
                }
            });
            let board = watch.state().word();
            if st.board != board {
                st.board = board.to_string();
                st.board_changed_at = Some(logfile::stamp(&P::host()));
            }
            st.input_monitoring = if opts.lockchan { P::input_monitoring().map(String::from) } else { None };
            if Instant::now() >= next_nudge {
                next_nudge = Instant::now() + Duration::from_secs(3600);
                if let Some(dir) = opts.status.parent() {
                    if let Some(line) = P::nudge_updater(dir) {
                        log.line(&line);
                    }
                }
            }
            st.updated = logfile::stamp(&P::host());
            if let Err(e) = status::write(&opts.status, &st) {
                log.line(&format!("[warn] status file: {e}"));
            }
            if opts.once {
                return Ok(());
            }
        }

        let next = [Some(next_media), clock.as_ref().map(|_| next_clock), Some(next_health)]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(next_media);
        // A settings request cuts the sleep short; the pass it starts serves it.
        settings.wait(next.saturating_duration_since(Instant::now()).min(SLICE));
    }
}

/// Set by every clock and health open that finds the board on USB (a good
/// open, or a busy, refused or ambiguous one), whatever the transaction then
/// does; taken by the loop to stand the radio down (codex's daemon verify,
/// 2). The media tick handles its own opener in [`media_tick`].
static USB_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The lock lights' handle, for [`open_noting`] to revoke at the moment USB
/// evidence is found, before the clock's or health's request (review, 4).
static LOCKCHAN: std::sync::OnceLock<crate::lockchan::sender::Handle> = std::sync::OnceLock::new();

/// `P::open_board()`, noting USB evidence in [`USB_SEEN`].
fn open_noting<P: Platform>() -> Result<P::Device, hid::Error> {
    let r = P::open_board();
    if match &r {
        Ok(_) => true,
        Err(e) => usb_evidence(e),
    } {
        USB_SEEN.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(lc) = LOCKCHAN.get() {
            lc.revoke();
        }
    }
    r
}

/// May the lock lights carry the media after this media tick (R2-5)? Only
/// when USB's opener said `Absent` (not busy, refused or a failed discovery;
/// `None` is `--radio-only`, which never asks) and the radio is not carrying
/// it: not set up, or in a quiet, silent or held.
pub fn lock_lights_may_carry(outcome: &Option<Result<(), hid::Error>>, transport: &str) -> bool {
    matches!(outcome, Some(Err(hid::Error::Absent))) && transport == "none"
}

/// Which transport last delivered the text. Entering any other refreshes the
/// text whole on the next push, not at the keepalive (R2-7; codex's daemon
/// review, 4: a radio failure followed by USB must not leave the publisher
/// believing the panel is current).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Via {
    Nothing,
    Usb,
    Radio,
}

/// Is this USB opener failure evidence that the board is on USB? A listed
/// board that would not open (busy), opened as something else, or was listed
/// twice is there; so is one opened and identified whose event object could
/// not be made (`Io { op: "event" }`, codex's second verify). `Absent` is
/// not, and nor is a failed discovery, which says nothing about the board
/// (codex's daemon review, 5).
pub fn usb_evidence(e: &hid::Error) -> bool {
    matches!(
        e,
        hid::Error::Open { .. } | hid::Error::Incompatible { .. } | hid::Error::Ambiguous(_) | hid::Error::Io { op: "event", .. }
    )
}

/// One media tick's transport choice, over seams (the raw81 daemon plan,
/// R2-5, R2-6): USB if the opener gives a board, the radio only on the
/// opener's own `Absent` (a failure after a successful open is a USB
/// failure, retried on USB next tick). Returns the USB outcome for the
/// presence `Watch` (`None` with `radio_only`, which never asks USB) and the
/// transport word for the status file.
#[allow(clippy::too_many_arguments)]
pub fn media_tick<D>(
    radio_only: bool,
    open_usb: impl FnOnce() -> Result<D, hid::Error>,
    usb: impl FnOnce(&D, &mut Publisher) -> (bool, Result<(), hid::Error>),
    radio: Option<&mut Radio>,
    radio_tick: impl FnOnce(&mut Radio, &mut Publisher) -> bool,
    publisher: &mut Publisher,
    via: &mut Via,
    log: &mut impl radio::Sink,
) -> (Option<Result<(), hid::Error>>, &'static str) {
    let opened = if radio_only { Err(hid::Error::Absent) } else { open_usb() };
    match opened {
        Ok(dev) => {
            if let Some(r) = radio {
                r.usb_present(log);
            }
            if *via != Via::Usb {
                publisher.refresh();
            }
            let (pushed, outcome) = usb(&dev, publisher);
            if pushed {
                *via = Via::Usb;
            }
            (Some(outcome), "usb")
        }
        Err(e) => {
            let mut transport = "none";
            match radio {
                Some(r) if usb_evidence(&e) => r.usb_present(log),
                Some(r) if matches!(e, hid::Error::Absent) => {
                    if *via != Via::Radio {
                        publisher.refresh();
                    }
                    if radio_tick(r, publisher) {
                        *via = Via::Radio;
                    }
                    if r.active() {
                        transport = "radio";
                    }
                }
                _ => {}
            }
            ((!radio_only).then_some(Err(e)), transport)
        }
    }
}

/// One media open: the text if due, then the playback readout — the second
/// attempted whether or not the first succeeded, as the Python's two `try`
/// blocks are independent (finding 9). A `Stuck` handle ends the cycle at
/// once; nothing else does.
#[allow(clippy::too_many_arguments)]
fn cycle<P: Platform>(
    dev: &P::Device,
    plan: &media::Plan,
    snapshot: &Snapshot,
    now: Instant,
    publisher: &mut Publisher,
    log: &Log,
    st: &mut Status,
    discarded: &mut Vec<Drained>,
) -> (bool, Result<(), hid::Error>) {
    let mut failure: Option<hid::Error> = None;
    let mut pushed = false;
    if let Some(text) = &plan.text {
        match send(dev, text, discarded) {
            Ok(()) => {
                publisher.text_pushed(snapshot, now);
                pushed = true;
                st.media_last_push = Some(logfile::stamp(&P::host()));
                st.media_last_text = Some(Publisher::describe(snapshot));
                st.media_last_error = None;
                if plan.changed {
                    log.line(&Publisher::describe(snapshot));
                }
            }
            Err(e) => {
                log.line(&format!("[warn] push: {e}"));
                st.media_last_error = Some(e.to_string());
                if matches!(e, hid::Error::Stuck) {
                    return (pushed, Err(e));
                }
                failure = Some(e);
            }
        }
    }
    match dev.request_echoed(Channel::Text, plan.playback.0, &plan.playback.1, REQUEST_TIMEOUT) {
        Ok(reply) => discarded.extend(reply.drained),
        Err(e) => {
            discarded.extend(discards_of(&e).iter().copied());
            log.line(&format!("[warn] playback: {e}"));
            st.media_last_error = Some(e.to_string());
            if failure.is_none() || matches!(e, hid::Error::Stuck) {
                failure = Some(e);
            }
        }
    }
    (
        pushed,
        match failure {
            None => Ok(()),
            Some(e) => Err(e),
        },
    )
}

/// Write the reports in order through one handle, each correlated on its own
/// echo, keeping every discard whether the batch succeeds or not.
fn send(dev: &impl HidTransport, reports: &[(u8, Vec<u8>)], discarded: &mut Vec<Drained>) -> Result<(), hid::Error> {
    for (command, body) in reports {
        match dev.request_echoed(Channel::Text, *command, body, REQUEST_TIMEOUT) {
            Ok(reply) => discarded.extend(reply.drained),
            Err(e) => {
                discarded.extend(discards_of(&e).iter().copied());
                return Err(e);
            }
        }
    }
    Ok(())
}

/// Log once per observed recovery, retaining the preceding sample before
/// the periodically overwritten status file loses it. A new agent also logs
/// evidence still on the board. Counters are historical, not causal proof.
fn watchdog_recovery_line(previous: Option<&HealthStatus>, current: &HealthStatus) -> Option<String> {
    if current.wdt_consecutive_resets == 0 { return None; }
    // Uptime going backwards is a new boot, whatever the record says. Since
    // the count ages out, two faults hours apart at the same PC both read
    // count 1 and identical records, and the second would otherwise be taken
    // for the first (crash-hunt implementation review, finding 7).
    let rebooted = matches!((previous.and_then(|p| p.vitals.as_ref()), current.vitals.as_ref()),
        (Some(p), Some(c)) if c.uptime_ms < p.uptime_ms);
    if !rebooted && previous.is_some_and(|p| p.wdt_consecutive_resets == current.wdt_consecutive_resets
        && p.crash == current.crash && p.crash_format_unsupported == current.crash_format_unsupported) {
        return None;
    }
    let evidence = current.record_summary().unwrap_or_else(|| "breadcrumbs unsupported by this firmware".into());
    // A PC means nothing without its ELF: the token is read after the reset,
    // from the same firmware that faulted (scripts/symbolize.sh).
    let token = match (&current.crash, &current.vitals) {
        (Some(c), Some(v)) if c.terminal() => format!("; build token 0x{:08x}", v.build_token),
        _ => String::new(),
    };
    let before = previous.map_or_else(String::new, |p| format!(
        "; preceding health sample at {}: blit_timeouts={}, nonflash_stalls_25ms={}, worst_gap={} ms ({})",
        p.read_at, p.blit_timeouts, p.count_ge_25ms_nonflash, p.loop_gap_max_ms, p.loop_gap_max_mark));
    Some(format!("[warn] firmware watchdog reset x{}: {evidence}{token}{before}", current.wdt_consecutive_resets))
}

enum HealthRead {
    Hid(hid::Error),
    Decode(health::Error),
}

/// Pages 1 and 2 on one open: the counters that say whether the firmware is
/// stalling, read before the clock takeover can add stalls of its own.
fn read_health<P: Platform>(discarded: &mut Vec<Drained>) -> Result<HealthStatus, HealthRead> {
    let dev = open_noting::<P>().map_err(HealthRead::Hid)?;
    let mut page = |command: u8| -> Result<[u8; 32], HealthRead> {
        match dev.request(Channel::Health, command, &[], REQUEST_TIMEOUT) {
            Ok(reply) => {
                discarded.extend(reply.drained);
                Ok(reply.report)
            }
            Err(e) => {
                discarded.extend(discards_of(&e).iter().copied());
                Err(HealthRead::Hid(e))
            }
        }
    };
    let p1 = health::Page1::decode(&page(health::GET)?).map_err(HealthRead::Decode)?;
    let p2 = health::Page2::decode(&page(health::GET2)?).map_err(HealthRead::Decode)?;
    let (crash, crash_format_unsupported) = if p1.version >= health::CrashRecord::NEEDS {
        match health::CrashRecord::decode(&page(health::GET5)?) {
            Ok(c) => (Some(c), None),
            // A record format newer than this agent. Keep pages 1 and 2: the
            // record is frozen for the boot, so failing here would lose every
            // sample until the next reset (crash-hunt review, finding 6).
            Err(health::Error::RecordFormat(f)) => (None, Some(f)),
            Err(e) => return Err(HealthRead::Decode(e)),
        }
    } else { (None, None) };
    // Page 6 is the one request this adds, and only on v7 boards.
    let vitals = if p1.version >= health::Page6::NEEDS {
        Some(health::Page6::decode(&page(health::GET6)?).map_err(HealthRead::Decode)?)
    } else { None };
    Ok(HealthStatus {
        read_at: logfile::stamp(&P::host()),
        version: p1.version,
        loop_gap_max_ms: p1.loop_gap_max_ms,
        blit_timeouts: p1.blit_timeouts,
        tx_timeouts: p1.tx_timeouts,
        wdt_consecutive_resets: p1.wdt_consecutive_resets,
        crash,
        crash_format_unsupported,
        vitals,
        count_ge_25ms: p2.count_ge_25ms,
        count_ge_25ms_nonflash: p2.count_ge_25ms_nonflash,
        count_ge_10ms: p2.count_ge_10ms,
        loop_gap_max_mark: p2.loop_gap_max_mark.text(),
        tx_sent: p1.tx_sent,
        tx_drops: p1.tx_drops,
        rx_malformed: p1.rx_malformed,
        scan_rate: p1.scan_rate,
        wdt_flags: p1.flags,
        passes: p2.passes,
        flash_writes: p2.flash_writes,
        flash_gap_max_ms: p2.flash_gap_max_ms,
        blit_gap_max_ms: p2.blit_gap_max_ms,
        i2c_gap_max_ms: p2.i2c_gap_max_ms,
        key_presses: p2.key_presses,
    })
}

// ---------------------------------------------------------------------------
// The clock loop
// ---------------------------------------------------------------------------

/// `ak820-timekeeper.py`'s `main()` body, one iteration per
/// [`scheduler::LOOP`], over the in-process transaction instead of a spawned
/// `ak820ctl`. Every board interaction is one short open.
struct ClockLoop {
    sched: Scheduler,
    cache: FileCache,
    /// Monotonic seconds for the learner's `elapsed`, as `time.monotonic()`.
    epoch: Instant,
    /// A command went out on a handle that is now closed without being
    /// answered. Its reply, if it ever comes, lands on whatever handle is open
    /// then — so the next open resynchronises before trusting the queue.
    unresolved: bool,
    status: ClockStatus,
    /// The last transaction's verify residual, carried from `sync` to the
    /// tick, which keeps it only when the sync succeeded.
    last_after_ms: Option<f64>,
}

impl ClockLoop {
    fn new(now_wall: f64) -> ClockLoop {
        let cache = FileCache::at(FileCache::default_path());
        let cap = cache.load();
        ClockLoop {
            sched: Scheduler::new(now_wall),
            cache,
            epoch: Instant::now(),
            // True from the start: whoever owned the clock before this
            // process (a previous daemon, `ak820 clock`) may have left a reply
            // in flight, so the first clock open drains, settles and drains
            // before trusting the queue (Warren's plan, codex: one 250 ms
            // wait at the first open).
            unresolved: true,
            last_after_ms: None,
            status: ClockStatus {
                interval_s: scheduler::SYNC_INTERVAL as u64,
                lead_ms: format!("{:.3}", cap.lead_ms),
                bias_ppm: cap.bias_ppm,
                ..ClockStatus::default()
            },
        }
    }

    fn mono(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    /// Open the board for a clock interaction, resynchronising first when a
    /// command is unaccounted for.
    fn open<P: Platform>(&mut self, log: &Log) -> Result<P::Device, hid::Error> {
        let dev = open_noting::<P>()?;
        if self.unresolved {
            let (_, first) = dev.drain();
            std::thread::sleep(RESYNC_SETTLE);
            let (late, second) = dev.drain();
            if first == Queue::Stuck || second == Queue::Stuck {
                return Err(hid::Error::Stuck);
            }
            if first != Queue::Empty || second != Queue::Empty {
                return Err(hid::Error::Dirty {
                    queue: second,
                    drained: late,
                });
            }
            self.unresolved = false;
            if !late.is_empty() {
                log.line(&format!(
                    "clock: resynchronised on a fresh handle; {} late report(s) discarded",
                    late.len()
                ));
            }
        }
        Ok(dev)
    }

    /// Could this failure have left a command the board will still answer?
    fn note(&mut self, e: &hid::Error) {
        if matches!(
            e,
            hid::Error::Timeout { .. } | hid::Error::Unresolved { .. } | hid::Error::Io { .. } | hid::Error::Stuck
        ) {
            self.unresolved = true;
        }
    }

    /// One iteration of the Python loop body.
    fn tick<P: Platform>(&mut self, log: &Log, st: &mut Status, watch: &mut Watch) {
        let host = P::host();
        let wall = host.now();
        // `hid_present()`: the platform's own device list, opening nothing.
        let listed = P::listed();
        let present = !listed.is_empty();

        if let Some(reason) = self.sched.due(wall, present) {
            if reason == Reason::Enumerated {
                std::thread::sleep(Duration::from_secs_f64(scheduler::ENUMERATED_SETTLE));
            }
            let (result, line) = self.sync::<P>(reason, log, st, watch);
            log.line(&line);
            self.status.last_line = Some(line);
            self.sched.synced(&result, host.now());
            if result.ok {
                self.status.syncs += 1;
                self.status.last_sync = Some(logfile::stamp(&host));
                self.status.last_offset_ms = self.last_after_ms.map(|v| format!("{v:+.1}"));
                self.status.last_error = None;
                // learn_bias: the timestamp is taken BEFORE the status read
                let now_mono = self.mono();
                let status = self.read_status::<P>(log, st, watch);
                let cache_bias = self.cache.load().bias_ppm;
                let decision = self.sched.learn(reason, &result, status.as_ref(), cache_bias, now_mono);
                match &decision {
                    Learn::Learned { b_new_rounded, .. } => {
                        let mut cap = self.cache.load();
                        cap.bias_ppm = Some(*b_new_rounded);
                        match self.cache.save(&cap) {
                            Ok(()) => {
                                if let Some(l) = decision.log_line() {
                                    log.line(&l);
                                }
                            }
                            Err(e) => {
                                // the Python raised out of learn_bias() here
                                self.sched.cache_write_failed();
                                log.line(&format!("bias learn error: {e}"));
                            }
                        }
                    }
                    Learn::Hold { .. } => {
                        if let Some(l) = decision.log_line() {
                            log.line(&l);
                        }
                    }
                    Learn::Baseline | Learn::Declined => {}
                }
            } else {
                self.status.failures += 1;
            }
            self.status.interval_s = self.sched.interval() as u64;
        }

        if present {
            // bias_step: the seed, only while the cache has no bias
            let cap = self.cache.load();
            if cap.bias_ppm.is_some() {
                self.sched.seed_step(true, None, "", host.now());
            } else {
                let status = self.read_status::<P>(log, st, watch);
                let cid = listed.join("|");
                let step = self.sched.seed_step(false, status.as_ref(), &cid, host.now());
                if let Some(b) = step.bias_to_cache() {
                    let mut cap = self.cache.load();
                    cap.bias_ppm = Some(b);
                    match self.cache.save(&cap) {
                        Ok(()) => {
                            if let Some(l) = step.log_line(&cid) {
                                log.line(&l);
                            }
                        }
                        Err(e) => log.line(&format!("bias step error: {e}")),
                    }
                }
            }
        }

        let cap = self.cache.load();
        self.status.lead_ms = format!("{:.3}", cap.lead_ms);
        self.status.bias_ppm = cap.bias_ppm;
        self.sched.end_loop(present, host.now());
    }

    /// `sync()`: one transaction on a fresh handle. Returns what the Python's
    /// `sync()` returns and the log line it writes.
    fn sync<P: Platform>(&mut self, reason: Reason, log: &Log, st: &mut Status, watch: &mut Watch) -> (SyncResult, String) {
        let now = Instant::now();
        let mut discarded = Vec::new();
        let outcome = match self.open::<P>(log) {
            Ok(dev) => transaction::run(
                &dev,
                dev.outstanding(),
                &P::host(),
                &self.cache,
                REQUEST_TIMEOUT,
                &mut discarded,
            ),
            Err(e) => Err(transaction::Error::Hid(e)),
        };
        st.foreign_reports += foreign(&discarded);
        match outcome {
            Ok(out) => {
                if let Err(e) = &out.cache_saved {
                    log.line(&format!("[warn] cache: {e}"));
                }
                let seen = match &out.verify_error {
                    Some(e) => {
                        self.note(e);
                        Err(e)
                    }
                    None => Ok(()),
                };
                if let Some(line) = watch.observe(seen, now) {
                    log.line(&line);
                }
                let report = out.report();
                let last = report.lines().last().unwrap_or("").to_string();
                // The verify read's residual, kept only from a success (the
                // tick sets it when `result.ok`).
                self.last_after_ms = out.after_ms;
                let reported = out.as_reported();
                (
                    SyncResult {
                        ok: true,
                        before_ms: reported.before_ms,
                        slewing: reported.slewing,
                    },
                    scheduler::sync_log_line(reason, &last, 0),
                )
            }
            Err(e) => {
                if let transaction::Error::Hid(h) = &e {
                    self.note(h);
                    discarded.extend(discards_of(h).iter().copied());
                    if let Some(line) = watch.observe(Err(h), now) {
                        log.line(&line);
                    }
                } else if let Some(line) = watch.observe(Ok(()), now) {
                    // the board answered; the firmware declined
                    log.line(&line);
                }
                let text = e.to_string();
                self.status.last_error = Some(text.clone());
                (
                    SyncResult {
                        ok: false,
                        before_ms: None,
                        slewing: false,
                    },
                    scheduler::sync_log_line(reason, &text, 1),
                )
            }
        }
    }

    /// `read_status()`: one GET on a fresh handle; `None` on any failure or
    /// an unset clock, as the Python's `rc != 0` is.
    fn read_status<P: Platform>(&mut self, log: &Log, st: &mut Status, watch: &mut Watch) -> Option<StatusRead> {
        let now = Instant::now();
        let got = self
            .open::<P>(log)
            .and_then(|dev| transaction::read_once(&dev, dev.outstanding(), &P::host(), REQUEST_TIMEOUT));
        match got {
            Ok(got) => {
                st.foreign_reports += foreign(&got.drained);
                if let Some(line) = watch.observe(Ok(()), now) {
                    log.line(&line);
                }
                if !got.board.understood() {
                    return None;
                }
                StatusRead::from_board(&got.board, got.sample.map(|s| s.offset_ms))
            }
            Err(e) => {
                self.note(&e);
                st.foreign_reports += foreign(discards_of(&e));
                if let Some(line) = watch.observe(Err(&e), now) {
                    log.line(&line);
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_evidence_is_logged_once_with_the_preceding_sample() {
        let before = HealthStatus { read_at: "2026-09-22 13:12:15".into(), blit_timeouts: 455,
            count_ge_25ms_nonflash: 28, ..HealthStatus::default() };
        assert!(watchdog_recovery_line(None, &before).is_none());
        let mut after = HealthStatus { wdt_consecutive_resets: 1, crash: Some(health::CrashRecord {
            valid: true, site: 12, parent: 9, last_pass_uptime_ms: 1000,
            boot_rstst: 2, consecutive_resets: 1, format: 1, ..health::CrashRecord::default()
        }), ..HealthStatus::default() };
        let line = watchdog_recovery_line(Some(&before), &after).unwrap();
        assert!(line.contains("lcd_wait within display_pump"));
        assert!(line.contains("preceding health sample at 2026-09-22 13:12:15: blit_timeouts=455, nonflash_stalls_25ms=28"));
        assert!(watchdog_recovery_line(Some(&after), &after).is_none());
        assert!(watchdog_recovery_line(None, &after).is_some());
        let previous = after.clone();
        after.wdt_consecutive_resets = 2;
        assert!(watchdog_recovery_line(Some(&previous), &after).is_some());
        after.crash = None; // Older firmware still reports a reset honestly.
        assert!(watchdog_recovery_line(None, &after).unwrap().contains("unsupported"));
    }

    /// Finding 6 of the crash-hunt review: a record format newer than this
    /// agent is named in the log, and a later sample carrying the same
    /// unreadable record is not logged again.
    #[test]
    fn a_fault_names_its_pc_and_build() {
        let after = HealthStatus { wdt_consecutive_resets: 1, crash: Some(health::CrashRecord {
            valid: true, site: health::SITE_HARD_FAULT, parent: 12, boot_rstst: 2, consecutive_resets: 1,
            format: 2, pc: 0x0001_A2B4, exception: 20, ..health::CrashRecord::default()
        }), vitals: Some(health::Page6 { build_token: 0xAEEF_2602, ..health::Page6::default() }),
            ..HealthStatus::default() };
        let line = watchdog_recovery_line(None, &after).unwrap();
        assert!(line.contains("hard_fault at pc 0x0001a2b4 in irq 4 within lcd_wait"), "{line}");
        assert!(line.contains("; build token 0xaeef2602"), "{line}");
    }

    #[test]
    fn the_same_fault_twice_is_two_resets_when_uptime_went_back() {
        let fault = health::CrashRecord { valid: true, site: health::SITE_HARD_FAULT, parent: 12,
            boot_rstst: 2, consecutive_resets: 1, format: 2, pc: 0x0001_A2B4, exception: 0,
            ..health::CrashRecord::default() };
        let at = |uptime_ms| HealthStatus { wdt_consecutive_resets: 1, crash: Some(fault.clone()),
            vitals: Some(health::Page6 { uptime_ms, ..health::Page6::default() }), ..HealthStatus::default() };
        // Same boot, read again later: not news.
        assert!(watchdog_recovery_line(Some(&at(60_000)), &at(360_000)).is_none());
        // Hours later the same fault resets it again; the count aged out, so
        // only the uptime says so.
        assert!(watchdog_recovery_line(Some(&at(7_200_000)), &at(15_000)).is_some());
    }

    #[test]
    fn an_unreadable_record_format_is_named_once() {
        let after = HealthStatus { wdt_consecutive_resets: 1, crash_format_unsupported: Some(2),
            ..HealthStatus::default() };
        let line = watchdog_recovery_line(None, &after).unwrap();
        assert!(line.contains("record format 2 not understood by this agent"), "{line}");
        assert!(watchdog_recovery_line(Some(&after), &after).is_none());
    }

    fn now() -> Instant {
        Instant::now()
    }

    #[test]
    fn the_first_observation_is_always_news() {
        let mut w = Watch::new();
        assert_eq!(w.observe(Ok(()), now()), Some("board: unknown -> present".into()));
        assert_eq!(w.state(), Presence::Present);
    }

    /// The point of the machine: a steady state makes no lines, a change makes
    /// one, and coming back makes one more.
    #[test]
    fn only_transitions_make_log_lines() {
        let mut w = Watch::new();
        w.observe(Ok(()), now());
        assert_eq!(w.observe(Ok(()), now()), None);
        let line = w.observe(Err(&hid::Error::Absent), now()).unwrap();
        assert!(line.starts_with("board: present -> absent ("), "{line}");
        assert_eq!(w.observe(Err(&hid::Error::Absent), now()), None);
        assert_eq!(w.observe(Err(&hid::Error::Absent), now()), None);
        assert_eq!(w.failures(), 3);
        assert_eq!(w.observe(Ok(()), now()), Some("board: absent -> present".into()));
        assert_eq!(w.failures(), 0);
    }

    /// An open that failed is busy, not absent — the plan's presence rule.
    #[test]
    fn a_failed_open_is_busy_not_absent() {
        let mut w = Watch::new();
        let open = hid::Error::Open {
            path: "x".into(),
            source: hid::OsError::new(0x80070020_u32 as i32 as i64, "sharing violation"),
        };
        w.observe(Err(&open), now());
        assert_eq!(w.state(), Presence::Busy);
        let timeout = hid::Error::Timeout { drained: vec![] };
        w.observe(Err(&timeout), now());
        assert_eq!(w.state(), Presence::Unresponsive);
        w.observe(Err(&hid::Error::Ambiguous(vec![])), now());
        assert_eq!(w.state(), Presence::Refused);
    }

    /// An abandoned handle pauses opens, so a wedged driver costs one leaked
    /// handle per minute rather than one per cycle.
    #[test]
    fn an_abandoned_handle_holds_opens_for_a_minute() {
        let mut w = Watch::new();
        let t = now();
        assert!(!w.holding(t));
        w.observe(Err(&hid::Error::Stuck), t);
        assert_eq!(w.state(), Presence::Abandoned);
        assert!(w.holding(t + Duration::from_secs(59)));
        assert!(!w.holding(t + ABANDON_BACKOFF));
    }

    /// Foreign reports are counted; stale ones — queued before we asked, as
    /// often ours as anyone's — are not.
    #[test]
    fn only_foreign_reports_count_as_foreign() {
        use crate::proto::Mismatch;
        let d = [
            Drained::Foreign(Mismatch::OtherEcho),
            Drained::Stale { header: [7, 0x12, 4] },
            Drained::Foreign(Mismatch::TooShort),
            Drained::StaleUnreadable(Mismatch::TooShort),
        ];
        assert_eq!(foreign(&d), 2);
        let timeout = hid::Error::Timeout { drained: d.to_vec() };
        assert_eq!(foreign(discards_of(&timeout)), 2);
        assert!(discards_of(&hid::Error::Absent).is_empty());
    }
}

#[cfg(test)]
mod expedite_tests {
    use super::*;
    use crate::text::Icon;

    fn snap(title: &str, icon: Icon) -> Snapshot {
        Snapshot { title: title.into(), icon, ..Snapshot::default() }
    }

    #[test]
    fn a_pause_goes_out_at_once_and_only_once() {
        let shown = snap("T", Icon::Play);
        let paused = snap("T", Icon::Pause);
        assert!(expedite(&paused, true, Some(&shown), None));
        // The push failed: shown is unchanged, but the same change waits.
        assert!(!expedite(&paused, true, Some(&shown), Some(&paused)));
        // A further change goes out again.
        assert!(expedite(&snap("U", Icon::Play), true, Some(&shown), Some(&paused)));
    }

    #[test]
    fn nothing_new_nothing_pushed_or_a_failed_read_waits() {
        let shown = snap("T", Icon::Play);
        assert!(!expedite(&shown.clone(), true, Some(&shown), None));
        assert!(!expedite(&snap("U", Icon::Play), true, None, None));
        assert!(!expedite(&snap("U", Icon::Play), false, Some(&shown), None));
    }
}

/// The media tick's transport choice and the radio's ownership, at their
/// real boundaries (codex's daemon review, must-fix 3; the raw81 daemon plan,
/// R2-6, R3-3, R4-3): the USB opener's every result, the radio on a fake
/// dongle and a fake clock, and a lock guard whose release is observable.
#[cfg(test)]
mod media_tick_tests {
    use super::*;
    use crate::platform::RadioGuard;
    use crate::raw81::fake::{Board, Fake, FakeClock};
    use crate::lockchan::sender::HOLD_IDLE;
    use crate::raw81::link::{Clock, QUIET};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    /// A lock guard that says when it is dropped.
    struct Held(Rc<Cell<bool>>);
    impl Drop for Held {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    fn track() -> Snapshot {
        Snapshot { title: "Radio title".into(), artist: "The Dongle".into(), playing: true, ..Snapshot::default() }
    }

    struct Rig<'c> {
        c: &'c FakeClock,
        f: Fake<'c>,
        radio: Radio,
        p: Publisher,
        via: Via,
        log: Vec<String>,
        /// The lock: free, and is it held now?
        free: Cell<bool>,
        held: Rc<Cell<bool>>,
        /// Time the lock's acquisition takes (a slow open, a slow file).
        lock_takes: Duration,
        /// The USB side's pushes: (text pushed?) per USB tick.
        usb_ticks: Vec<bool>,
        /// What every tick publishes.
        snap: Snapshot,
        /// The host's input as the radio reads it (`None`: unreadable).
        reading: Option<crate::input::Reading>,
    }

    impl<'c> Rig<'c> {
        fn new(c: &'c FakeClock, script: &[Board]) -> Rig<'c> {
            Rig {
                c,
                f: Fake::new(c, script),
                radio: Radio::new(3),
                p: Publisher::new(),
                via: Via::Nothing,
                log: Vec::new(),
                free: Cell::new(true),
                held: Rc::new(Cell::new(false)),
                lock_takes: Duration::ZERO,
                usb_ticks: Vec::new(),
                snap: track(),
                reading: None,
            }
        }

        /// One media tick with the USB opener answering `usb` (and, opened,
        /// the cycle answering `cycle`).
        fn tick(&mut self, usb: Result<(), hid::Error>, cycle: Result<(), hid::Error>) -> (Option<Result<(), hid::Error>>, &'static str) {
            let snap = self.snap.clone();
            let reading = self.reading;
            let c = self.c;
            let f = &self.f;
            let free = &self.free;
            let held = self.held.clone();
            let lock_takes = self.lock_takes;
            let usb_ticks = &mut self.usb_ticks;
            media_tick(
                false,
                || usb,
                |_: &(), p: &mut Publisher| {
                    let plan = p.plan(&snap, c.now());
                    let pushed = plan.text.is_some() && cycle.is_ok();
                    if pushed {
                        p.text_pushed(&snap, c.now());
                    }
                    usb_ticks.push(plan.text.is_some());
                    (pushed, cycle)
                },
                Some(&mut self.radio),
                |r: &mut Radio, p: &mut Publisher| {
                    let lock = || {
                        c.advance(lock_takes);
                        if free.get() && !held.get() {
                            held.set(true);
                            Ok(Some(Box::new(Held(held.clone())) as RadioGuard))
                        } else {
                            Ok(None)
                        }
                    };
                    r.tick(c, lock, || Ok(f), p, &snap, reading, || "now".into(), &mut Vec::<String>::new())
                },
                &mut self.p,
                &mut self.via,
                &mut self.log,
            )
        }

        fn absent(&mut self) -> &'static str {
            self.tick(Err(hid::Error::Absent), Ok(())).1
        }

        fn sent(&self) -> usize {
            self.f.written.borrow().len()
        }
    }


    fn open_err() -> hid::Error {
        hid::Error::Open { path: "p".into(), source: hid::OsError::new(32, "busy") }
    }

    #[test]
    fn usb_present_means_no_radio_traffic() {
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        let (outcome, t) = g.tick(Ok(()), Ok(()));
        assert!(matches!(outcome, Some(Ok(()))));
        assert_eq!(t, "usb");
        assert_eq!(g.sent(), 0);
        assert!(!g.held.get());
        assert_eq!(g.via, Via::Usb);
    }

    #[test]
    fn only_the_openers_absent_selects_the_radio() {
        for e in [
            open_err(),
            hid::Error::Incompatible { path: "p".into(), why: "w".into() },
            hid::Error::Ambiguous(vec!["a".into(), "b".into()]),
            hid::Error::Discovery("cm".into()),
        ] {
            let c = FakeClock::new();
            let mut g = Rig::new(&c, &[]);
            let (outcome, t) = g.tick(Err(e.clone()), Ok(()));
            assert!(matches!(outcome, Some(Err(_))), "{e}: the Watch still sees it");
            assert_eq!(t, "none");
            assert!(!g.held.get(), "{e}: no lock taken");
        }
        // A failure after a successful open is a USB failure: no radio.
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        let (_, t) = g.tick(Ok(()), Err(hid::Error::Absent));
        assert_eq!(t, "usb");
        assert!(!g.held.get());
        // The opener's Absent: the radio takes the lock.
        assert_eq!(g.absent(), "none");
        assert!(g.held.get());
    }

    #[test]
    fn the_quiet_starts_when_the_lock_is_held_not_before() {
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        g.lock_takes = Duration::from_secs(5); // a slow open and lock
        g.absent();
        assert!(g.held.get());
        assert_eq!(g.sent(), 0);
        c.advance(QUIET - Duration::from_millis(10));
        g.absent();
        assert_eq!(g.sent(), 0, "the quiet runs from the acquisition");
        c.advance(Duration::from_millis(10));
        assert_eq!(g.absent(), "radio");
        assert!(g.sent() > 0);
    }

    #[test]
    fn usb_returning_in_the_quiet_releases_the_lock() {
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        g.absent();
        assert!(g.held.get());
        g.tick(Ok(()), Ok(()));
        assert!(!g.held.get(), "released the moment USB is back");
        assert_eq!(g.sent(), 0);
    }

    #[test]
    fn usb_evidence_without_a_good_open_also_stands_the_radio_down() {
        for e in [
            open_err(),
            hid::Error::Incompatible { path: "p".into(), why: "w".into() },
            hid::Error::Ambiguous(vec![]),
            hid::Error::Io { op: "event", source: hid::OsError::new(8, "no memory") },
        ] {
            let c = FakeClock::new();
            let mut g = Rig::new(&c, &[]);
            g.absent();
            c.advance(QUIET);
            assert_eq!(g.absent(), "radio");
            g.tick(Err(e.clone()), Ok(()));
            assert!(!g.held.get(), "{e}");
            assert!(!g.radio.acquired());
        }
        // A failed discovery is not evidence: the acquisition is kept.
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        g.absent();
        g.tick(Err(hid::Error::Discovery("cm".into())), Ok(()));
        assert!(g.held.get());
    }

    #[test]
    fn a_stuck_radio_keeps_the_lock_for_good() {
        let c = FakeClock::new();
        // The probe answers; the first text write's cancellation never lands.
        let mut g = Rig::new(&c, &[Board::Answer { ms: 20 }, Board::StuckWrite]);
        g.absent();
        c.advance(QUIET);
        g.absent();
        assert_eq!(g.radio.state(), radio::State::Abandoned);
        assert!(g.held.get(), "the abandoned write may still go out: no other owner");
        let n = g.sent();
        g.tick(Ok(()), Ok(()));
        assert!(g.held.get(), "USB presence does not release a poisoned lock");
        for _ in 0..5 {
            c.advance(Duration::from_secs(120));
            g.absent();
        }
        assert_eq!(g.sent(), n, "nothing more over the radio this process");
        assert_eq!(g.radio.state(), radio::State::Abandoned);
        // Not even dropping the Radio releases it: only the process's exit
        // (codex's daemon verify, 1; the --once return drops it).
        drop(std::mem::replace(&mut g.radio, Radio::new(9)));
        assert!(g.held.get(), "a poisoned lock outlives the Radio");
    }

    /// The timed-out write is the keepalive's first line: a steady tick
    /// sends nothing over the radio now (the readout goes when it matters,
    /// `radio::Readout`), so the next request after the first push is the
    /// keepalive's, not a 3 s tick's readout as it was.
    #[test]
    fn a_write_timeout_recovers_with_a_probe_and_the_whole_text() {
        let c = FakeClock::new();
        // Probe, two lines, playback answered; then the keepalive's first
        // line's write times out (cancelled, never left).
        let mut script = vec![Board::Answer { ms: 20 }; 4];
        script.push(Board::WriteTimeout);
        let mut g = Rig::new(&c, &script);
        g.absent();
        c.advance(QUIET);
        g.absent();
        c.advance(media::KEEPALIVE);
        g.absent();
        assert_eq!(g.radio.state(), radio::State::Unresponsive);
        assert!(!g.radio.status.qualified);
        let n = g.f.got.borrow().len();
        c.advance(Duration::from_secs(3));
        assert_eq!(g.absent(), "radio");
        let got = g.f.got.borrow();
        let cmds: Vec<(u8, u8)> = got[n..].iter().map(|(_, _, i)| (i[1], i[2])).collect();
        assert_eq!(cmds, [(0x13, 0x01), (0x12, 0x03), (0x12, 0x03), (0x12, 0x04)]);
    }

    #[test]
    fn usb_back_during_a_backoff_clears_it() {
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &vec![Board::Silent; 8]);
        g.absent();
        c.advance(QUIET);
        g.absent();
        assert_eq!(g.radio.state(), radio::State::Silent);
        g.tick(Ok(()), Ok(()));
        assert!(!g.held.get());
        // The cable out again at once: no leftover backoff, the lock retaken.
        g.absent();
        assert!(g.held.get());
        assert_eq!(g.radio.state(), radio::State::Quiet);
    }

    #[test]
    fn text_delivered_and_playback_failed_still_records_the_radio() {
        let c = FakeClock::new();
        let script = [Board::Answer { ms: 20 }, Board::Answer { ms: 20 }, Board::Answer { ms: 20 }, Board::Silent, Board::Silent];
        let mut g = Rig::new(&c, &script);
        g.absent();
        c.advance(QUIET);
        g.absent();
        assert_eq!(g.via, Via::Radio);
        assert_eq!(g.radio.status.pushes, 1);
    }

    #[test]
    fn qualification_is_cleared_whenever_the_acquisition_ends() {
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        g.absent();
        c.advance(QUIET);
        g.absent();
        assert!(g.radio.status.qualified);
        g.tick(Ok(()), Ok(()));
        assert!(!g.radio.status.qualified);
        assert_eq!(g.radio.status.session, None);
    }

    /// The radio's failure is a seek's readout going unanswered: a steady
    /// tick sends nothing over the radio now (`radio::Readout`), so the
    /// failure needs a reason to send, inside the keepalive.
    #[test]
    fn a_radio_failure_then_usb_refreshes_the_text_whole() {
        let c = FakeClock::new();
        // Probe, the two lines, playback: all answered. Then silence.
        let mut script = vec![Board::Answer { ms: 20 }; 4];
        script.extend(vec![Board::Silent; 4]);
        let mut g = Rig::new(&c, &script);
        g.snap = Snapshot { pos_s: 10, dur_s: 300, ..track() };
        g.absent();
        c.advance(QUIET);
        assert_eq!(g.absent(), "radio");
        assert_eq!(g.via, Via::Radio);
        c.advance(Duration::from_secs(3));
        g.snap.pos_s = 100; // a seek
        g.absent(); // its readout goes unanswered: the radio is silent
        assert_eq!(g.radio.state(), radio::State::Silent);
        // USB back well inside the keepalive: the text goes whole anyway.
        c.advance(Duration::from_secs(3));
        g.tick(Ok(()), Ok(()));
        assert_eq!(g.usb_ticks, [true], "a full refresh on entering USB");
        assert_eq!(g.via, Via::Usb);
        // And a steady USB tick after it sends only the readout.
        c.advance(Duration::from_secs(3));
        g.tick(Ok(()), Ok(()));
        assert_eq!(g.usb_ticks, [true, false]);
    }

    #[test]
    fn usb_then_the_radio_refreshes_the_text_on_the_radio() {
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        g.tick(Ok(()), Ok(())); // the text over USB
        g.absent(); // the cable out: the quiet
        c.advance(QUIET);
        g.absent();
        let got = g.f.got.borrow();
        let cmds: Vec<(u8, u8)> = got.iter().map(|(_, _, i)| (i[1], i[2])).collect();
        assert_eq!(cmds, [(0x13, 0x01), (0x12, 0x03), (0x12, 0x03), (0x12, 0x04)]);
    }

    #[test]
    fn a_stage1_board_echo_is_never_taken_for_an_answer() {
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &vec![Board::Echo; 8]);
        g.absent();
        c.advance(QUIET);
        assert_eq!(g.absent(), "none");
        assert_eq!(g.radio.state(), radio::State::Silent);
        // Only probes went: never text to a board that did not answer one.
        assert!(g.f.got.borrow().iter().all(|(_, _, i)| i[1] == 0x13));
    }

    #[test]
    fn radio_only_never_asks_usb_and_never_feeds_the_watch() {
        let c = FakeClock::new();
        let f = Fake::new(&c, &[]);
        let mut radio = Radio::new(1);
        let (mut p, mut via, mut log) = (Publisher::new(), Via::Nothing, Vec::<String>::new());
        let (outcome, _) = media_tick::<()>(
            true,
            || panic!("radio_only must not open USB"),
            |_, _| unreachable!(),
            Some(&mut radio),
            |r: &mut Radio, p: &mut Publisher| {
                r.tick(&c, || Ok(Some(Box::new(()) as RadioGuard)), || Ok(&f), p, &track(), None, || "now".into(), &mut Vec::<String>::new())
            },
            &mut p,
            &mut via,
            &mut log,
        );
        assert!(outcome.is_none());
        assert!(radio.acquired());
    }

    /// A stuck write that ends its tick past the hold keeps the poisoned
    /// lock and the abandoned state: the hold's release is not for it.
    #[test]
    fn a_stuck_write_crossing_the_hold_keeps_the_poisoned_lock() {
        use crate::input::Reading;
        let c = FakeClock::new();
        let mut script = vec![Board::Answer { ms: 20 }; 4];
        script.push(Board::StuckWrite);
        let mut g = Rig::new(&c, &script);
        g.reading = Some(Reading::Idle(Duration::from_secs(1)));
        g.absent();
        c.advance(QUIET);
        assert_eq!(g.absent(), "radio");
        // The keepalive's tick a millisecond short of the hold: its first
        // line's drain takes that millisecond, then the write sticks.
        c.advance(media::KEEPALIVE);
        g.reading = Some(Reading::Idle(HOLD_IDLE - Duration::from_millis(1)));
        g.absent();
        assert_eq!(g.radio.state(), radio::State::Abandoned);
        assert!(g.held.get(), "the abandoned write may still go out: the lock is kept");
        let n = g.sent();
        g.reading = Some(Reading::Idle(Duration::ZERO));
        c.advance(Duration::from_secs(60));
        g.absent();
        assert_eq!((g.sent(), g.radio.state()), (n, radio::State::Abandoned));
    }

    /// A held radio (no input on the host for `HOLD_IDLE`) carries nothing.
    /// Its tick reads `none` with USB's opener `Absent`, which is when the
    /// loop lets the lock lights carry the media; it holds no lock, makes no
    /// request and stamps no media attempt, so the lock lights' handover
    /// waits from the radio's last real request. Input brings it back, and
    /// it revokes the lock lights before its first media request.
    #[test]
    fn a_held_radio_hands_the_media_to_the_lock_lights() {
        use crate::input::Reading;
        let c = FakeClock::new();
        let mut g = Rig::new(&c, &[]);
        let revokes = Rc::new(Cell::new(0u32));
        let r = revokes.clone();
        g.radio.before_media = Some(Box::new(move || r.set(r.get() + 1)));
        g.reading = Some(Reading::Idle(Duration::from_secs(1)));
        g.absent();
        c.advance(QUIET);
        let (outcome, t) = g.tick(Err(hid::Error::Absent), Ok(()));
        assert_eq!(t, "radio");
        assert!(!lock_lights_may_carry(&outcome, t), "the radio carries: the lights are revoked");
        assert_eq!(revokes.get(), 1);
        let (last, n) = (g.radio.last_media_attempt, g.sent());

        g.reading = Some(Reading::Idle(HOLD_IDLE));
        for _ in 0..5 {
            c.advance(Duration::from_secs(3));
            let (outcome, t) = g.tick(Err(hid::Error::Absent), Ok(()));
            assert_eq!(t, "none");
            assert!(lock_lights_may_carry(&outcome, t), "held: the lights may carry");
        }
        assert_eq!(g.radio.state(), radio::State::Held);
        assert!(!g.held.get(), "no radio lock while held");
        assert_eq!(g.sent(), n, "no request while held");
        assert_eq!(g.radio.last_media_attempt, last, "the handover waits from the last real request");
        assert_eq!(revokes.get(), 1);

        // Input: the lock again, its quiet (the lights may still carry, as
        // in any quiet), then the radio revokes them before its media.
        c.advance(Duration::from_secs(3));
        g.reading = Some(Reading::Idle(Duration::ZERO));
        let (outcome, t) = g.tick(Err(hid::Error::Absent), Ok(()));
        assert!(g.held.get());
        assert!(lock_lights_may_carry(&outcome, t));
        c.advance(QUIET);
        g.reading = Some(Reading::Idle(QUIET));
        let (outcome, t) = g.tick(Err(hid::Error::Absent), Ok(()));
        assert_eq!(t, "radio");
        assert!(!lock_lights_may_carry(&outcome, t));
        assert_eq!(revokes.get(), 2);
        // radio_only's tick gives USB no outcome: never the lights' turn.
        assert!(!lock_lights_may_carry(&None, "none"));
        assert!(!lock_lights_may_carry(&Some(Err(open_err())), "none"), "USB evidence: not absent");
    }
}
