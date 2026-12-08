//! When the lock-LED channel sends a clock frame, type 4 (the plan's "The
//! wireless clock", C3, and codex's review of it): pure, on instants the
//! caller gives, so the sender's thread only asks it.
//!
//! Precedence (review, 11):
//! - After an acquisition: past the media handover, and past the board's
//!   own refusal window after this process's last USB clock sync
//!   ([`OWNER_FLOOR`], the board's window and its slow sleep), whichever is later: a frame inside that
//!   window is refused by the board and wastes ten minutes (review, 9).
//! - Then every [`EVERY`] after the last frame sent whole.
//! - At the wake guess, a frame after [`WAKE_DELAY`](super::sender::WAKE_DELAY),
//!   but never sooner than [`MIN_GAP`] after the last sent.
//! - None while the host's input has been idle
//!   [`HOLD_IDLE`](super::sender::HOLD_IDLE) or more (the sender's hold, as
//!   for text and transport): a board on battery may be asleep, losing it
//!   (Power saver sleeps at 3 min, Lights out at 1), and one that is awake
//!   would hold its deep sleep off through the slew a correction starts
//!   (20 ms a second; the Mac session, 10-20). A frame held so goes at the
//!   wake guess.
//! - A change of the host's UTC offset (DST, a zone change) or a step of its
//!   wall clock against the monotonic one: a frame at once, exempt from the
//!   gap (review, 7).
//! - A frame lost to chance (a deadline, the user's locks) goes again at
//!   once; a failed write after [`RETRY`]. A frame abandoned mid-way may
//!   still have reached the board: harmless, each carries its own time.
//! - A clock frame comes after the text and the transport, and a change of
//!   either cuts it (the sender's control): a track change is never held
//!   behind one.
use std::time::{Duration, Instant};

use crate::clock::host::LocalTime;

/// The period while the channel is granted.
pub const EVERY: Duration = Duration::from_secs(600);
/// No two frames closer than this but for an offset change or a step.
pub const MIN_GAP: Duration = Duration::from_secs(300);

/// How often a sender's frames go: [`EVERY`] and [`MIN_GAP`] for Bluetooth's
/// lock-LED channel, whose frames are slow and whose latency is wide; the
/// dongle's own (`radio::CADENCE`, RADIO-CLOCK-PLAN revision 3) is a minute,
/// so the board's fine trim tracks an ILRC whose rate moves in minutes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Cadence {
    pub every: Duration,
    pub min_gap: Duration,
    /// A discontinuity's STEPPED ends at the first STEPPED frame the board
    /// confirms, not at [`QUARANTINE`]: the dongle's windows are a minute,
    /// so the one the STEPPED frame opens is the only one that spans the
    /// discontinuity, and the board writes its PCF at each STEPPED frame
    /// (RADIO-CLOCK-PLAN R3-4/R3-5; codex, revision 3's second verify).
    /// The confirmation counts only for the target that gave it
    /// ([`ClockSched::set_target`]), and a USB set doesn't end it: either
    /// could be another keyboard's (its third and fourth verifies).
    /// Bluetooth's windows reach an hour: it keeps the quarantine.
    pub one_step: bool,
    /// The first frame after an acquisition waits out the board's refusal
    /// window after this process's last USB set ([`OWNER_FLOOR`]).
    /// Bluetooth's does: a refused frame there costs [`EVERY`], ten minutes.
    /// The dongle's doesn't: a refusal costs it a minute, and a board that
    /// reset as the cable came out (a slider's brown-out, say) has no window
    /// to wait out. Black's clock sat on its clock chip's whole seconds,
    /// -1211 ms, for the 11 minutes the floor held the first frame (Warren,
    /// 12-08).
    pub owner_floor: bool,
}

impl Default for Cadence {
    fn default() -> Self {
        Cadence { every: EVERY, min_gap: MIN_GAP, one_step: false, owner_floor: true }
    }
}
/// After a failed write.
pub const RETRY: Duration = Duration::from_secs(30);
/// The board refuses a clock frame this long after raw HID set its clock
/// (`LOCKCHAN_CLOCK_OWNER_S`), counted from the set in its own seconds,
/// which run slow asleep (~13-16%) and take no credit for it
/// (`rtc_stamp_age_s`): up to ~700 s of real time after a sleep. The first
/// frame waits [`OWNER_FLOOR`] (codex, the clock's verify).
pub const BOARD_OWNER: Duration = Duration::from_secs(600);
pub const OWNER_FLOOR: Duration = Duration::from_secs(735);
/// A wall clock this far from where the monotonic one says it should be has
/// stepped: between steps, and within a frame once its time is taken. Half a
/// second: a clock frame is worth tens of milliseconds, and the two clocks
/// drift ~0.1 ms a second against each other at most.
pub const STEP_SLACK_MS: i64 = 500;
/// The longest a frame can take from its anchor to the board's set: the
/// receiver's 12 s lifetime and its 2 s of retries. An offset change inside
/// this from the anchor would land the board on the old offset's civil time:
/// no frame is built across one (review, 7).
pub const SPAN: Duration = Duration::from_secs(16);

/// Seconds east of UTC that `local` is for `unix_s`: its civil fields read as
/// UTC, less the instant.
pub fn utc_offset_s(local: &LocalTime, unix_s: i64) -> i64 {
    days_from_civil(local.year as i64, local.month as i64, local.day as i64) * 86400
        + local.hour as i64 * 3600
        + local.minute as i64 * 60
        + local.second as i64
        - unix_s
}

/// Days since 1970-01-01 (H. Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// After a discontinuity of the host's clock, every frame carries
/// `CLOCK_F_STEPPED` for this long. The channel is one way: a marked frame
/// can be lost, and the board would then close its trim window on the next
/// plain one, learning the step as drift. Past the board's longest window
/// (`RTC_FT_MAX_S`, 3600 of its seconds) with margin for its rate, any plain
/// frame's window spanning the step is too long to trim from (codex, the
/// trim's verify, 2).
pub const QUARANTINE: Duration = Duration::from_secs(3900);

/// A clock frame's body (type 4's 12 bytes), as both wireless senders build
/// it: the lock lights' and the radio's (`plans/RADIO-CLOCK-PLAN.md`, A3).
#[derive(Debug, Clone)]
pub struct Body {
    pub bytes: Vec<u8>,
    /// The host's wall clock at the anchor (Unix ms), before the latency.
    pub wall_ms: i64,
    /// The UTC offset the body's civil time was converted with.
    pub offset_s: i64,
    /// The host's clock had moved off the scheduler's reference: the body
    /// carries STEPPED.
    pub jumped: bool,
    /// The civil time carried, and its milliseconds.
    pub local: LocalTime,
    pub ms: u32,
}

/// Whether the host's clock still runs on from what a frame took at its
/// anchor (`taken`: the anchor, the wall clock then, its offset): the
/// completion-time check (implementation review, 2). Not continuous, the
/// board has a time the host no longer keeps.
pub fn continuous(
    wall_ms_at: impl Fn(Instant) -> Option<i64>,
    local: impl Fn(i64) -> Option<LocalTime>,
    taken: (Instant, i64, i64),
    now: Instant,
) -> bool {
    let (at, w, off) = taken;
    let Some(wn) = wall_ms_at(now) else { return false };
    let expect = w + now.saturating_duration_since(at).as_millis() as i64;
    (wn - expect).abs() <= STEP_SLACK_MS && local(wn.div_euclid(1000)).is_some_and(|l| utc_offset_s(&l, wn.div_euclid(1000)) == off)
}

/// Why no body: when to try again, and whether a step was seen first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoBody {
    pub wait: Duration,
    pub jumped: bool,
}

/// The body for a frame anchored at `anchor`: the wall clock then plus
/// `latency_ms` (how long after the anchor the board takes it), in local
/// time. STEPPED when `stepped` (the scheduler's quarantine) or when the
/// clock moved off `wall_ref`/`offset_ref`. None across an offset change
/// within [`SPAN`] (the board's civil arithmetic would land on the old
/// offset; review, 7): try again after [`SPAN`]. Unreadable or
/// unrepresentable: after [`RETRY`] (implementation review, 6).
pub fn body(
    wall_ms_at: impl Fn(Instant) -> Option<i64>,
    local: impl Fn(i64) -> Option<LocalTime>,
    anchor: Instant,
    latency_ms: i32,
    stepped: bool,
    wall_ref: Option<(Instant, i64)>,
    offset_ref: Option<i64>,
) -> Result<Body, NoBody> {
    let retry = NoBody { wait: RETRY, jumped: false };
    let w0 = wall_ms_at(anchor).ok_or(retry)?;
    let w = w0 + latency_ms as i64;
    let ws = w.div_euclid(1000);
    let l = local(ws).ok_or(retry)?;
    let offset_s = utc_offset_s(&l, ws);
    let span = SPAN.as_secs() as i64;
    let later = local(ws + span).ok_or(retry)?;
    if offset_s != utc_offset_s(&later, ws + span) {
        return Err(NoBody { wait: SPAN, jumped: false });
    }
    let ms = w.rem_euclid(1000) as u32;
    let jumped = wall_ref.is_none_or(|(at, wr)| {
        let expect = wr + anchor.saturating_duration_since(at).as_millis() as i64;
        (w0 - expect).abs() > STEP_SLACK_MS
    }) || offset_ref.is_none_or(|o| o != offset_s);
    let bytes = super::clock_payload(&l, ms, stepped || jumped).ok_or(NoBody { wait: RETRY, jumped })?;
    Ok(Body { bytes, wall_ms: w0, offset_s, jumped, local: l, ms })
}

#[derive(Debug, Default)]
pub struct ClockSched {
    due: Option<Instant>,
    /// Not before this, whatever the reason: the handover and the board's
    /// window after a USB sync, held apart from `due` so a wake or an offset
    /// change cannot bring a frame inside it (implementation review, 3).
    floor: Option<Instant>,
    last_sent: Option<Instant>,
    offset: Option<i64>,
    wall_ref: Option<(Instant, i64)>,
    /// The last discontinuity: a step, an offset change, or the first
    /// observation (this process cannot know what came before it; the
    /// verify, 3). Frames carry `CLOCK_F_STEPPED` for [`QUARANTINE`] after.
    stepped_at: Option<Instant>,
    /// This process's last USB clock set the board acknowledged: a
    /// phase-correct set from this host's clock, so a discontinuity before
    /// it is behind the board's window.
    usb_set: Option<Instant>,
    /// Frames carry STEPPED whatever the quarantine says from this instant:
    /// one may have set the board off (a late write, an unknown outcome), so
    /// no trim window may close on it (the radio; RADIO-CLOCK-PLAN A5). Kept
    /// until a STEPPED frame is confirmed applied (which restarts the
    /// board's window) or [`QUARANTINE`] passes (no window that long trims),
    /// not cleared by a refused or pending one (codex, the implementation's
    /// review, 5).
    /// And the target it was for: only that target's confirmation clears it
    /// (codex, revision 3's fifth verify); BT's target is always 0.
    taint: Option<(Instant, u64)>,
    cadence: Cadence,
    /// When a STEPPED frame was last confirmed applied, and to which target
    /// ([`Cadence::one_step`]).
    stepped_applied: Option<(Instant, u64)>,
    /// The keyboard frames go to now, as the sender knows it (the radio:
    /// its acquisition and the link's session); 0 for one that can't tell.
    target: u64,
}

impl ClockSched {
    /// A scheduler for a sender with its own [`Cadence`].
    pub fn with_cadence(cadence: Cadence) -> Self {
        ClockSched { cadence, ..Default::default() }
    }

    /// The target the next frames go to (see `target`).
    pub fn set_target(&mut self, target: u64) {
        self.target = target;
    }

    pub fn due(&self) -> Option<Instant> {
        self.due.map(|d| self.floor.map_or(d, |f| d.max(f)))
    }

    pub fn last_sent(&self) -> Option<Instant> {
        self.last_sent
    }

    /// A frame at `now` carries `CLOCK_F_STEPPED` (the board's frame trim):
    /// within the quarantine of a discontinuity no acknowledged USB set has
    /// followed, or before any observation.
    pub fn host_stepped(&self, now: Instant) -> bool {
        if self.taint.is_some_and(|(t, _)| now < t + QUARANTINE) {
            return true;
        }
        match self.stepped_at {
            None => true,
            Some(s) if self.cadence.one_step => {
                now < s + QUARANTINE && !self.stepped_applied.is_some_and(|(a, t)| a >= s && t == self.target)
            }
            Some(s) => now < s + QUARANTINE && self.usb_set.is_none_or(|u| u < s),
        }
    }

    /// The reference the next step check uses, and the offset it saw.
    pub fn wall_ref(&self) -> (Option<(Instant, i64)>, Option<i64>) {
        (self.wall_ref, self.offset)
    }

    /// A frame's build saw the host's clock off its reference at `now`.
    pub fn saw_step(&mut self, now: Instant) {
        self.stepped_at = Some(now);
    }

    /// The board acknowledged this process's USB clock set at `at`.
    pub fn usb_set(&mut self, at: Instant) {
        self.usb_set = Some(self.usb_set.map_or(at, |u| u.max(at)));
    }

    /// A new acquisition: the first frame after the handover (`not_before`)
    /// and, where the cadence keeps it ([`Cadence::owner_floor`]), the
    /// board's refusal window after `usb_clock_last`.
    pub fn acquired(&mut self, not_before: Instant, usb_clock_last: Option<Instant>) {
        let owner_end = usb_clock_last.filter(|_| self.cadence.owner_floor).map(|t| t + OWNER_FLOOR);
        let floor = owner_end.map_or(not_before, |e| e.max(not_before));
        self.floor = Some(floor);
        self.due = Some(floor);
    }

    /// The radio's acquisition (RADIO-CLOCK-PLAN A2): as [`Self::acquired`],
    /// and never sooner than [`MIN_GAP`] after the last frame that may have
    /// been applied, so neither a requalification nor a run of short
    /// acquisitions can set the board more often (codex, revision 1's
    /// review, 3).
    pub fn reacquired(&mut self, not_before: Instant, usb_clock_last: Option<Instant>) {
        self.acquired(not_before, usb_clock_last);
        if let Some(s) = self.last_sent {
            let gap = s + self.cadence.min_gap;
            self.floor = self.floor.map(|f| f.max(gap));
            self.due = self.floor;
        }
    }

    /// Frames carry STEPPED from `at` (see `taint`).
    pub fn taint_next(&mut self, at: Instant) {
        self.taint = Some((at, self.target));
    }

    /// A frame the board confirmed it applied: one that carried STEPPED
    /// restarted the board's trim window, so the taint has done its work.
    pub fn applied(&mut self, carried_stepped: bool) {
        if carried_stepped {
            if self.taint.is_some_and(|(_, t)| t == self.target) {
                self.taint = None;
            }
            self.stepped_applied = self.last_sent.map(|a| (a, self.target));
        }
    }

    /// Possibly applied (no answer, a transport failure after the write):
    /// counted as sent for the gap, the next one after [`MIN_GAP`].
    pub fn maybe_sent(&mut self, done: Instant) {
        self.last_sent = Some(done);
        if self.due.is_some() {
            self.due = Some(done + self.cadence.min_gap);
        }
    }

    /// The channel was revoked: nothing is due until the next acquisition.
    /// A STEPPED frame's confirmation is forgotten: the next acquisition may
    /// be another keyboard, whose window still spans the discontinuity
    /// (codex, revision 3's third verify).
    pub fn revoked(&mut self) {
        self.due = None;
        self.floor = None;
        self.stepped_applied = None;
    }

    /// The wake guess fired at `now`.
    pub fn woke(&mut self, now: Instant) {
        if self.due.is_none() {
            return; // not acquired
        }
        let mut t = now + super::sender::WAKE_DELAY;
        if let Some(s) = self.last_sent {
            t = t.max(s + self.cadence.min_gap);
        }
        // The wake's delay is a lower bound whatever was due (codex, the
        // clock's second verify, 2): one held back by the idle gate, or due
        // a second from now, goes after it, not into the board's wake
        // recovery. Past it, the sooner of the two.
        let earliest = now + super::sender::WAKE_DELAY;
        self.due = self.due.map(|d| d.min(t).max(earliest));
    }

    /// Each step while acquired: the offset now and the wall clock against
    /// the monotonic one. True when either moved (a frame was made due).
    pub fn observe(&mut self, now: Instant, wall_ms: i64, offset_s: i64) -> bool {
        let stepped = self.wall_ref.is_some_and(|(at, w)| {
            let expect = w + now.saturating_duration_since(at).as_millis() as i64;
            (wall_ms - expect).abs() > STEP_SLACK_MS
        });
        let moved = self.offset.is_some_and(|o| o != offset_s);
        if stepped || moved || self.wall_ref.is_none() {
            self.stepped_at = Some(now);
        }
        self.wall_ref = Some((now, wall_ms));
        self.offset = Some(offset_s);
        if (stepped || moved) && self.due.is_some() {
            self.due = Some(now);
            return true;
        }
        false
    }

    /// The host's clock as a frame just carried it: the reference for the
    /// next step check, with nothing scheduled.
    pub fn rebase(&mut self, now: Instant, wall_ms: i64, offset_s: i64) {
        self.wall_ref = Some((now, wall_ms));
        self.offset = Some(offset_s);
    }

    /// Sent whole at `done`.
    pub fn sent(&mut self, done: Instant) {
        self.last_sent = Some(done);
        if self.due.is_some() {
            self.due = Some(done + self.cadence.every);
        }
    }

    /// Lost to chance: again at once.
    pub fn again(&mut self, done: Instant) {
        if self.due.is_some() {
            self.due = Some(done);
        }
    }

    /// A failed write, or nothing could be built: again after `wait`.
    pub fn later(&mut self, done: Instant, wait: Duration) {
        if self.due.is_some() {
            self.due = Some(done + wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::host::utc_local;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn the_offset_is_the_civil_fields_less_the_instant() {
        let t = 1_792_540_799; // 2026-10-20 23:59:59 UTC
        assert_eq!(utc_offset_s(&utc_local(t), t), 0);
        assert_eq!(utc_offset_s(&utc_local(t - 6 * 3600), t), -6 * 3600);
        assert_eq!(utc_offset_s(&utc_local(t + 5 * 3600 + 1800), t), 5 * 3600 + 1800);
        // Across a year end and a leap day.
        let ny = 1_798_761_600; // 2027-01-01 00:00:00 UTC
        assert_eq!(utc_offset_s(&utc_local(ny - 7 * 3600), ny), -7 * 3600);
        let leap = 1_835_395_200; // 2028-02-29 00:00:00 UTC
        assert_eq!(utc_offset_s(&utc_local(leap + 3600), leap), 3600);
    }

    #[test]
    fn the_body_is_the_wall_clock_at_the_anchor_plus_the_latency() {
        let t0 = Instant::now();
        let w0: i64 = 1_792_540_799_250; // 2026-10-20 23:59:59.250 UTC
        let wall = |a: Instant| Some(w0 + a.saturating_duration_since(t0).as_millis() as i64);
        // Steady: the reference agrees, the offset too: no STEPPED.
        let b = body(wall, |s| Some(utc_local(s)), t0, 800, false, Some((t0, w0)), Some(0)).unwrap();
        assert_eq!((b.local.second, b.ms, b.local.day), (0, 50, 21), "the latency carries it over midnight");
        assert_eq!(b.bytes[9], 0);
        assert!(!b.jumped);
        assert_eq!((b.wall_ms, b.offset_s), (w0, 0));
        // The quarantine's STEPPED, and a clock off its reference.
        assert_eq!(body(wall, |s| Some(utc_local(s)), t0, 0, true, Some((t0, w0)), Some(0)).unwrap().bytes[9], 1);
        let off = body(wall, |s| Some(utc_local(s)), t0, 0, false, Some((t0, w0 - 2000)), Some(0)).unwrap();
        assert!(off.jumped && off.bytes[9] == 1);
        // Nothing to compare with yet: STEPPED.
        assert!(body(wall, |s| Some(utc_local(s)), t0, 0, false, None, None).unwrap().jumped);
    }

    #[test]
    fn no_body_across_an_offset_change_or_without_a_clock() {
        let t0 = Instant::now();
        let w0: i64 = 1_792_540_799_000;
        let wall = |_: Instant| Some(w0);
        // The offset moves an hour 10 s after the anchor: inside SPAN.
        let shifted = |s: i64| Some(utc_local(if s >= w0 / 1000 + 10 { s + 3600 } else { s }));
        assert_eq!(body(wall, shifted, t0, 0, false, None, None).unwrap_err(), NoBody { wait: SPAN, jumped: false });
        assert_eq!(body(|_| None, |s| Some(utc_local(s)), t0, 0, false, None, None).unwrap_err().wait, RETRY);
        assert_eq!(body(wall, |_| None, t0, 0, false, None, None).unwrap_err().wait, RETRY);
    }

    #[test]
    fn the_radio_keeps_its_gap_across_acquisitions_and_a_taint_marks_one_frame() {
        let t0 = Instant::now();
        let mut c = ClockSched::default();
        c.reacquired(t0, None);
        assert_eq!(c.due(), Some(t0));
        c.sent(t0);
        assert_eq!(c.due(), Some(t0 + EVERY));
        // Lost and found again a minute later: not before MIN_GAP.
        c.revoked();
        assert_eq!(c.due(), None);
        c.reacquired(t0 + s(60), None);
        assert_eq!(c.due(), Some(t0 + MIN_GAP));
        // A USB set's window still wins when it is later.
        c.reacquired(t0 + s(60), Some(t0));
        assert_eq!(c.due(), Some(t0 + OWNER_FLOOR));
        // Possibly applied: the gap, and only the next frame tainted.
        c.reacquired(t0 + s(800), None);
        c.maybe_sent(t0 + s(800));
        assert_eq!(c.due(), Some(t0 + s(800) + MIN_GAP));
        c.rebase(t0, 0, 0);
        c.usb_set(t0 + s(1));
        c.saw_step(t0);
        assert!(!c.host_stepped(t0 + s(5)), "an acknowledged USB set after the step ends the quarantine");
        c.taint_next(t0 + s(5));
        assert!(c.host_stepped(t0 + s(5)));
        c.sent(t0 + s(1200));
        assert!(c.host_stepped(t0 + s(1201)), "sent is not applied: the taint stays");
        c.applied(false);
        assert!(c.host_stepped(t0 + s(1201)), "a plain frame applied doesn't clear it");
        c.applied(true);
        assert!(!c.host_stepped(t0 + s(1201)), "a STEPPED frame applied does");
        c.taint_next(t0);
        assert!(!c.host_stepped(t0 + QUARANTINE), "nor does it outlast the quarantine");
    }

    #[test]
    fn continuity_is_the_wall_clock_running_on_at_the_same_offset() {
        let t0 = Instant::now();
        let w0: i64 = 1_792_540_799_000;
        let steady = |a: Instant| Some(w0 + a.saturating_duration_since(t0).as_millis() as i64);
        assert!(continuous(steady, |s| Some(utc_local(s)), (t0, w0, 0), t0 + s(2)));
        let jumped = |a: Instant| Some(w0 + 5000 + a.saturating_duration_since(t0).as_millis() as i64);
        assert!(!continuous(jumped, |s| Some(utc_local(s)), (t0, w0, 0), t0 + s(2)));
        assert!(!continuous(steady, |s| Some(utc_local(s + 3600)), (t0, w0, 0), t0 + s(2)));
    }

    #[test]
    fn the_first_frame_waits_out_the_handover_and_the_boards_window() {
        let t0 = Instant::now();
        let mut c = ClockSched::default();
        assert_eq!(c.due(), None);
        c.acquired(t0 + s(12), None);
        assert_eq!(c.due(), Some(t0 + s(12)));
        // A USB sync 100 s before: the board refuses until 600 s after it.
        c.acquired(t0 + s(12), Some(t0 - s(100)));
        assert_eq!(c.due(), Some(t0 - s(100) + OWNER_FLOOR));
        // One long ago: the handover alone.
        c.acquired(t0 + s(12), Some(t0 - s(3600)));
        assert_eq!(c.due(), Some(t0 + s(12)));
    }

    #[test]
    fn the_dongles_first_frame_does_not_wait_out_the_boards_window() {
        let t0 = Instant::now();
        let mut c = ClockSched::with_cadence(Cadence { every: s(60), min_gap: s(60), one_step: true, owner_floor: false });
        // A USB sync 100 s before: the handover alone. A board that kept the
        // window refuses, and the next try is a minute on.
        c.acquired(t0 + s(12), Some(t0 - s(100)));
        assert_eq!(c.due(), Some(t0 + s(12)));
        c.sent(t0 + s(12));
        assert_eq!(c.due(), Some(t0 + s(72)));
        c.reacquired(t0 + s(80), Some(t0 - s(100)));
        assert_eq!(c.due(), Some(t0 + s(80)), "the handover after the gap, not the window");
    }

    #[test]
    fn no_reason_brings_a_frame_inside_the_boards_window() {
        let t0 = Instant::now();
        let w0 = 1_792_540_799_000;
        let mut c = ClockSched::default();
        c.acquired(t0 + s(12), Some(t0));
        let floor = t0 + OWNER_FLOOR;
        c.woke(t0 + s(40));
        assert_eq!(c.due(), Some(floor), "a wake");
        c.observe(t0 + s(50), w0, 0);
        assert!(c.observe(t0 + s(60), w0 + 10_000, 3600));
        assert_eq!(c.due(), Some(floor), "an offset change");
        c.again(t0 + s(70));
        assert_eq!(c.due(), Some(floor), "a loss");
        // Past the floor, the reasons act as before.
        c.sent(floor + s(1));
        c.woke(floor + s(400));
        assert_eq!(c.due(), Some(floor + s(400) + crate::lockchan::sender::WAKE_DELAY));
    }

    #[test]
    fn a_cadence_sets_the_period_and_the_gap() {
        let t0 = Instant::now();
        let s = |n: u64| Duration::from_secs(n);
        let minute = Cadence { every: s(60), min_gap: s(60), one_step: true, owner_floor: false };
        let mut c = ClockSched::with_cadence(minute);
        c.acquired(t0, None);
        c.sent(t0);
        assert_eq!(c.due(), Some(t0 + s(60)));
        // Possibly applied: the next after its gap.
        c.maybe_sent(t0 + s(10));
        assert_eq!(c.due(), Some(t0 + s(70)));
        // A requalification within the gap waits it out; past it, at once.
        c.revoked();
        c.reacquired(t0 + s(30), None);
        assert_eq!(c.due(), Some(t0 + s(70)));
        c.revoked();
        c.reacquired(t0 + s(200), None);
        assert_eq!(c.due(), Some(t0 + s(200)));
        // Bluetooth's, the default, unchanged.
        let mut b = ClockSched::default();
        b.acquired(t0, None);
        b.sent(t0);
        assert_eq!(b.due(), Some(t0 + EVERY));
        assert_eq!(Cadence::default(), Cadence { every: EVERY, min_gap: MIN_GAP, one_step: false, owner_floor: true });
    }

    #[test]
    fn one_step_ends_a_discontinuitys_stepped_at_its_first_confirmed_frame() {
        let t0 = Instant::now();
        let s = |n: u64| Duration::from_secs(n);
        for one_step in [true, false] {
            let mut c = ClockSched::with_cadence(Cadence { every: s(60), min_gap: s(60), one_step, owner_floor: false });
            c.acquired(t0, None);
            c.observe(t0, 1_000_000, 0); // the first observation: a discontinuity
            assert!(c.host_stepped(t0 + s(1)));
            // A STEPPED frame sent and confirmed.
            c.sent(t0 + s(2));
            c.applied(true);
            assert_eq!(c.host_stepped(t0 + s(62)), !one_step, "one_step {one_step}");
            // A plain frame confirmed changes nothing; a new step starts again.
            c.applied(false);
            assert_eq!(c.host_stepped(t0 + s(63)), !one_step);
            c.observe(t0 + s(100), 1_000_000 + 100_000 + 5_000, 0); // the wall clock jumped 5 s
            assert!(c.host_stepped(t0 + s(101)));
            c.sent(t0 + s(102));
            c.applied(true);
            assert_eq!(c.host_stepped(t0 + s(160)), !one_step);
            // A release forgets the confirmation: the next acquisition may be
            // another keyboard, so within the quarantine it marks one frame
            // again.
            c.revoked();
            c.reacquired(t0 + s(200), None);
            assert!(c.host_stepped(t0 + s(200)));
            if one_step {
                // A taint for target 3 outlives target 4's confirmation and
                // ends at its own (codex, revision 3's fifth verify).
                c.set_target(3);
                c.taint_next(t0 + s(200));
                c.set_target(4);
                c.sent(t0 + s(201));
                c.applied(true);
                assert!(c.host_stepped(t0 + s(202)), "another keyboard's confirmation");
                c.set_target(3);
                c.sent(t0 + s(203));
                c.applied(true);
                assert!(!c.host_stepped(t0 + s(204)));
                // Confirmed on target 1; another target (a swapped dongle's
                // new session) marks again, and a USB set doesn't end it.
                c.set_target(1);
                c.sent(t0 + s(201));
                c.applied(true);
                assert!(!c.host_stepped(t0 + s(210)));
                c.set_target(2);
                assert!(c.host_stepped(t0 + s(211)));
                c.usb_set(t0 + s(212));
                assert!(c.host_stepped(t0 + s(213)), "a USB set may be another keyboard's");
                c.set_target(1);
                assert!(!c.host_stepped(t0 + s(214)));
            }
            // Bluetooth's quarantine still ends on its own.
            assert!(!c.host_stepped(t0 + s(100) + QUARANTINE));
        }
    }

    #[test]
    fn sent_frames_repeat_every_ten_minutes_and_stop_when_revoked() {
        let t0 = Instant::now();
        let mut c = ClockSched::default();
        c.acquired(t0, None);
        c.sent(t0 + s(3));
        assert_eq!(c.due(), Some(t0 + s(3) + EVERY));
        c.revoked();
        assert_eq!(c.due(), None);
        c.sent(t0 + s(9)); // a frame finishing after the revoke schedules nothing
        assert_eq!(c.due(), None);
    }

    #[test]
    fn a_wake_sends_soon_but_not_inside_the_gap() {
        let t0 = Instant::now();
        let mut c = ClockSched::default();
        c.woke(t0); // not acquired: nothing
        assert_eq!(c.due(), None);
        c.acquired(t0, None);
        c.sent(t0);
        c.woke(t0 + s(400)); // past the gap: after the wake delay
        assert_eq!(c.due(), Some(t0 + s(400) + crate::lockchan::sender::WAKE_DELAY));
        c.sent(t0 + s(405));
        c.woke(t0 + s(500)); // inside it: at the gap's end
        assert_eq!(c.due(), Some(t0 + s(405) + MIN_GAP));
        // Overdue (held back while idle): after the wake delay, not at once.
        c.sent(t0 + s(1000));
        c.woke(t0 + s(2000));
        assert_eq!(c.due(), Some(t0 + s(2000) + crate::lockchan::sender::WAKE_DELAY));
        // Due a second after the wake: the delay still holds.
        c.sent(t0 + s(3000));
        c.woke(t0 + s(3000) + EVERY - s(1));
        assert_eq!(c.due(), Some(t0 + s(3000) + EVERY - s(1) + crate::lockchan::sender::WAKE_DELAY));
    }

    #[test]
    fn an_offset_change_or_a_wall_step_sends_at_once() {
        let t0 = Instant::now();
        let w0 = 1_792_540_799_000;
        let mut c = ClockSched::default();
        c.acquired(t0, None);
        c.sent(t0);
        assert!(!c.observe(t0, w0, -6 * 3600));
        assert!(!c.observe(t0 + s(10), w0 + 10_000 + 400, -6 * 3600)); // drift within the slack
        assert_eq!(c.due(), Some(t0 + EVERY));
        assert!(c.observe(t0 + s(11), w0 + 11_000 + 400 + 1000, -6 * 3600)); // a one-second step
        c.sent(t0);
        assert_eq!(c.due(), Some(t0 + EVERY));
        assert!(c.observe(t0 + s(20), w0 + 20_400, -7 * 3600)); // DST ends
        assert_eq!(c.due(), Some(t0 + s(20)));
        c.sent(t0 + s(22));
        assert!(c.observe(t0 + s(30), w0 + 20_400 + 10_000 + 60_000, -7 * 3600)); // a minute's step
        assert_eq!(c.due(), Some(t0 + s(30)));
        c.revoked();
        assert!(!c.observe(t0 + s(40), w0, 0)); // not acquired: nothing due
        assert_eq!(c.due(), None);
    }

    #[test]
    fn losses_go_again_at_once_and_failures_after_the_retry() {
        let t0 = Instant::now();
        let mut c = ClockSched::default();
        c.acquired(t0, None);
        c.again(t0 + s(2));
        assert_eq!(c.due(), Some(t0 + s(2)));
        c.later(t0 + s(3), RETRY);
        assert_eq!(c.due(), Some(t0 + s(33)));
    }

    #[test]
    fn a_new_process_is_quarantined_until_a_usb_set_or_the_quarantine_ends() {
        let t0 = Instant::now();
        let w0 = 1_792_540_799_000;
        let mut c = ClockSched::default();
        assert!(c.host_stepped(t0), "nothing observed: unknown");
        c.acquired(t0, None);
        c.observe(t0, w0, 0);
        c.observe(t0 + s(10), w0 + 10_000, 0);
        assert!(c.host_stepped(t0 + s(10)), "the first observation starts it");
        assert!(c.host_stepped(t0 + QUARANTINE - s(1)));
        assert!(!c.host_stepped(t0 + QUARANTINE));
        // Or an acknowledged USB set after it ends it at once; one before it
        // does not.
        let mut d = ClockSched::default();
        d.usb_set(t0 - s(1));
        d.observe(t0, w0, 0);
        assert!(d.host_stepped(t0 + s(5)));
        d.usb_set(t0 + s(5));
        assert!(!d.host_stepped(t0 + s(6)));
    }

    #[test]
    fn a_step_or_an_offset_change_marks_frames_for_the_quarantine() {
        let t0 = Instant::now();
        let w0 = 1_792_540_799_000;
        let mut c = ClockSched::default();
        c.acquired(t0, None);
        c.observe(t0, w0, 0);
        c.usb_set(t0 + s(1));
        c.observe(t0 + s(10), w0 + 10_000, 0);
        assert!(!c.host_stepped(t0 + s(10)), "the clock ran true");
        c.observe(t0 + s(20), w0 + 20_000 + STEP_SLACK_MS + 1, 0);
        assert!(c.host_stepped(t0 + s(20)), "a step");
        // Not cleared by a frame sent whole (it may be lost), nor a new
        // acquisition; through the quarantine.
        c.sent(t0 + s(31));
        c.revoked();
        c.acquired(t0 + s(50), Some(t0 + s(45)));
        assert!(c.host_stepped(t0 + s(20) + QUARANTINE - s(1)));
        assert!(!c.host_stepped(t0 + s(20) + QUARANTINE));
        // An offset change, and one the build saw.
        c.observe(t0 + s(40), w0 + 40_000 + STEP_SLACK_MS + 1, 3600);
        assert!(c.host_stepped(t0 + s(40) + QUARANTINE - s(1)));
        c.usb_set(t0 + s(41));
        assert!(!c.host_stepped(t0 + s(42)), "a USB set after it");
        c.saw_step(t0 + s(60));
        assert!(c.host_stepped(t0 + s(60) + QUARANTINE - s(1)));
    }
}
