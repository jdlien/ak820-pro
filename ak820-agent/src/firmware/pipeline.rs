//! An update from its request to the flasher's handoff: F1 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`.
//!
//! Lock, claim, verify (the feed's signature, the build, the staged image, the
//! board it was asked for, read over the handle the backup uses), guard (one
//! keyboard, power), back up (published; `fits`; the target's layers and
//! macro room), wait for the bootloader at the board's location with fresh,
//! admitted power, decide (Cancel or the erase, once), then hand the verified
//! image to the flasher. Every refusal is before the handoff and leaves the
//! flasher uncalled; earlier backup sets are never touched. A request is
//! refused while any earlier update is unfinished, held or unreadable. On a
//! handoff the board lock goes to the caller, who holds it through the flash
//! and the restore (F2).
//!
//! The parts that need hardware (the bootloader's detection, the flasher, the
//! power reading, the device count) come in as [`Hardware`], and the board's
//! handle as a [`Board`], so F1's gate runs on fakes and F2 brings the real
//! ones.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::hid::exchange::{self, Outstanding, Wire};
use crate::proto::Channel;

use super::backup;
use super::feed;
use super::keymap;
use super::profiles;
use super::txn::{self, BoardLock, Claim, Decision, Phase, Request, Txn};

/// The board's supply, as last read.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Power {
    /// On USB power (the slider on the cable).
    Usb,
    /// On the battery: its level known or not, the RGB cut latched or not.
    Battery { level_known: bool, cut_latched: bool },
    /// Not readable.
    Unknown,
}

impl Power {
    /// Admitted only on positive evidence.
    pub fn admitted(self) -> Result<(), String> {
        match self {
            Power::Usb | Power::Battery { level_known: true, cut_latched: false } => Ok(()),
            Power::Battery { cut_latched: true, .. } => {
                Err("the battery is on its reserve: charge the keyboard, or move its slider to the cable".into())
            }
            Power::Battery { level_known: false, .. } | Power::Unknown => Err(
                "the keyboard's power can't be established: move its slider to the cable, or charge it until its level shows".into(),
            ),
        }
    }
}

/// The power reading the handoff needs: newer than this, strictly.
pub const POWER_FRESH: Duration = Duration::from_secs(60);

/// The board's own handle: the one the token, the backup and the location
/// all come from, so none can describe another keyboard.
pub trait Board: Wire {
    /// The USB location this handle was opened at.
    fn location(&self) -> Result<String, String>;
}

/// What the wait for the bootloader saw when it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootloaderSeen {
    /// Where the bootloader appeared.
    pub location: String,
    /// The AK820s (`0C45:8009`) and Sonix bootloaders (`0C45:7140`) on the
    /// bus at that moment.
    pub keyboards: usize,
    pub bootloaders: usize,
    /// The last power reading before the board left QMK, and its age.
    pub power: Power,
    pub power_age: Duration,
    /// The registry's entry for the update mode at the location, when it was
    /// alone there: the device instance the decision is about.
    pub id: Option<u64>,
    /// When the power was read, on [`Hardware::clock`].
    pub power_at: Duration,
    /// Seen only in the grace after the wait's end, kept so the keyboard is
    /// identified and sent back: never erased.
    pub late: bool,
}

/// What the update needs from the machine, beyond the board's handle.
pub trait Hardware {
    /// How many AK820s and Sonix bootloaders are on the bus.
    fn devices(&self) -> Result<(usize, usize), String>;
    /// The board's supply, read fresh.
    fn power(&self) -> Power;
    /// Wait for the bootloader until `deadline`, reading the power each minute
    /// while the board is still in QMK, and immediately before any jump this
    /// side makes itself (a dev build's): `power_age` is the age of the last
    /// reading taken in QMK when the bootloader appeared.
    fn await_bootloader(&self, location: &str, deadline: Instant) -> Result<BootloaderSeen, String>;
    /// The update's own backup of the keymap, before the wait for update
    /// mode: the prompt for update mode is worded by its Fn+Esc.
    fn keymap_backed_up(&self, _keymap: &keymap::Keymap) {}
    /// The registry's entry for update mode at `location` now, when it is
    /// alone: exactly one update mode on USB, there, and no keyboard.
    fn bootloader_id_at(&self, location: &str) -> Result<Option<u64>, String>;
    /// Now, on a clock that counts sleep (the authorization's time).
    fn clock(&self) -> Duration;
    /// Start the flasher (its own process): the attempt's directory for its
    /// evidence, the location, the verified image, its length and SHA-256.
    /// The flasher checks the length and digest itself, on the bytes it will
    /// program.
    /// `not_after`: on [`Hardware::clock`], the last moment the flasher may
    /// send a destructive command (the admitted power reading's window).
    #[allow(clippy::too_many_arguments)]
    fn start_flasher(&self, attempt: &Path, location: &str, bootloader_id: u64, image: &Path, length: u64, sha256: &str, not_after: Duration) -> Result<(), String>;
}

pub struct Inputs<'a> {
    pub root: &'a Path,
    pub lock: &'a Path,
    pub feed: &'a [u8],
    pub feed_sig: &'a str,
    /// The wall clock in Unix seconds, read at the claim itself: a request
    /// picked up just before its expiry and claimed after a sleep or a
    /// stall is expired (F2's thirteenth verify, 2).
    pub now_unix: &'a dyn Fn() -> u64,
    /// When the request arrived (the inbox's publication, the CLI's entry):
    /// its run is recorded from there, so a second request made while this
    /// one was being prepared falls inside it (F2's thirteenth verify, 3).
    pub arrived_ns: Option<u64>,
    pub saved: &'a str,
}

/// How the run ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The flasher started: F2's reconciliation takes it from here, with the
    /// image and the update-mode device authorized, kept in memory.
    HandedOff { attempt: PathBuf, authorized: super::finish::Authorized },
    /// This ID ran before: its recorded phase (`None`: claimed and never
    /// journaled, cancelled at the agent's start).
    Recorded(Option<Phase>),
    /// Refused or failed before anything was erased, with why.
    Stopped(Phase),
    /// Another client holds the board.
    Busy,
    /// Earlier updates are unfinished, held or unreadable: their IDs and
    /// states. Nothing was claimed.
    Blocked(Vec<(String, String)>),
    /// This ID is being claimed by another arrival of it, which holds the
    /// board: ask again for its record.
    InProgress,
}

/// A run's outcome, and on a handoff the board lock, which the caller holds
/// until the restore has ended.
#[derive(Debug)]
pub struct Run {
    pub outcome: Outcome,
    pub lock: Option<BoardLock>,
}

fn ended(outcome: Outcome) -> Result<Run, String> {
    Ok(Run { outcome, lock: None })
}

/// A stop before the decision: the owner's Cancel, if it stands, is the
/// record (the reason a note), so the app's choice and the journal agree.
fn stop(t: &mut Txn, at: &str, why: String) -> Result<Outcome, String> {
    txn::stop_before_decision(t, at, why)?;
    Ok(Outcome::Stopped(t.journal.phase.clone()))
}

/// The owner's Cancel, honoured between steps.
fn cancelled(t: &mut Txn) -> Result<Option<Outcome>, String> {
    if txn::decision(&t.dir)? != Some(Decision::Cancel) {
        return Ok(None);
    }
    t.journal.notes.push("cancelled before the flash; nothing was written".into());
    t.set(Phase::Cancelled)?;
    Ok(Some(Outcome::Stopped(Phase::Cancelled)))
}

/// Health page 6's build token, over the board's own handle.
pub fn read_token(wire: &impl Wire) -> Result<u32, String> {
    let reply = exchange::exchange(wire, &Outstanding::new(), Channel::Health, crate::health::GET6, &[], Duration::from_secs(3), |_| {})
        .map_err(|e| format!("health page 6: {e}"))?;
    crate::health::Page6::decode(&reply.report).map(|p| p.build_token).map_err(|e| e.to_string())
}

/// Health's `HC_CONN`: the link, then the battery.
pub const HC_CONN: u8 = 0x02;
/// Health's `HC_BOOTLOADER`: a dev build's jump to update mode, `BOOT`.
pub const HC_BOOTLOADER: u8 = 0x79;

/// The supply from `HC_CONN`'s battery bytes (`ak820battery.py`'s `status`):
/// v3 and later only (byte 31); the flags at 23 (on battery 0x01, the RGB
/// cut 0x10, external power 0x80), the level at 24..25 (0xFFFF unknown).
pub fn power_of(r: &[u8]) -> Power {
    if r.len() < 32 || r[31] < 3 {
        return Power::Unknown;
    }
    let flags = r[23];
    let level = u16::from_le_bytes([r[24], r[25]]);
    if flags & 0x01 != 0 {
        Power::Battery { level_known: level != 0xFFFF, cut_latched: flags & 0x10 != 0 }
    } else if flags & 0x80 != 0 {
        Power::Usb
    } else {
        Power::Unknown
    }
}

/// The board's supply, read now over its own handle; unreadable is Unknown.
pub fn read_power(wire: &impl Wire) -> Power {
    match exchange::exchange(wire, &Outstanding::new(), Channel::Health, HC_CONN, &[], Duration::from_secs(2), |_| {}) {
        Ok(reply) => power_of(&reply.report),
        Err(_) => Power::Unknown,
    }
}

/// How a request for update mode went (`ak820bootloader.py`'s `ask`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Jump {
    /// No answer: the board resets into update mode without one (the caller
    /// still waits to see it).
    Jumped,
    /// A build without the jump (daily, fpb): the owner's `Fn`+`Esc`.
    Unhandled,
    /// A key moved in the last 2 s (1), or Bluetooth key releases not yet
    /// delivered (2): ask again.
    Busy(u8),
    Failed(String),
    /// Not sent: its permission lapsed before the write.
    Withheld,
}

/// The jump, asked for only if `may_send` still allows it at the instant
/// before the write (after the queue's drain): a Cancel or a deadline that
/// lapsed meanwhile sends nothing (F2's fourth verify, 6).
pub fn request_bootloader(wire: &impl Wire, may_send: impl FnOnce() -> bool) -> Jump {
    use crate::hid::Error;
    // Whether the write was attempted: only then can the board have jumped
    // (F2's fifth verify, 4). An error before it (the queue's drain) sent
    // nothing.
    let wrote = std::cell::Cell::new(false);
    let ask = |_| may_send().then(|| b"BOOT".to_vec());
    match exchange::exchange_withholding(wire, &Outstanding::new(), Channel::Health, HC_BOOTLOADER, Duration::from_millis(2500), None, &wrote, ask) {
        Err(Error::Withheld) => Jump::Withheld,
        Ok(reply) if &reply.report[3..7] == b"BUSY" => Jump::Busy(reply.report[7]),
        Ok(reply) => Jump::Failed(format!("an answer that isn't the jump's: {:02x?}", &reply.report[..8])),
        Err(Error::Unhandled { .. }) => Jump::Unhandled,
        // Sent, and no answer: the splash holds 1.5 s, then the board leaves
        // the bus mid-read (a timeout, an I/O error, a vanished device).
        Err(_) if wrote.get() => Jump::Jumped,
        Err(e) => Jump::Failed(e.to_string()),
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut f = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    f.sync_all().map_err(|e| format!("{}: {e}", path.display()))
}

/// An update, with the pinned update key.
pub fn run(board: &impl Board, hw: &impl Hardware, req: Request, inp: &Inputs) -> Result<Run, String> {
    run_keyed(board, hw, req, inp, &feed::UPDATE_KEY)
}

/// The board lock, tried for up to 3 s: an ordinary interaction holds its
/// share of it for milliseconds.
fn lock_board(path: &Path) -> Result<Option<BoardLock>, String> {
    for _ in 0..60 {
        if let Some(l) = txn::try_lock_board(path)? {
            return Ok(Some(l));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(None)
}

/// An ID's record, if it has a directory, judged as recovery judges it (a
/// record its evidence contradicts is blocked, never replayed): its
/// journal's phase, or a claim marked never journaled. With no journal yet,
/// `None` while its claimer may be live (`locked` false), blocked once this
/// side holds the lock (no live claimer is left).
fn record_of(root: &Path, id: &str, locked: bool) -> Option<Outcome> {
    let dir = root.join(id);
    if !txn::valid_id(id) || !dir.exists() {
        return None;
    }
    let blocked = |why: String| Some(Outcome::Blocked(vec![(id.into(), why)]));
    // A live run writes as this reads: two readings that agree, so one
    // doesn't straddle a publication (the listing before an attempt
    // directory, the journal after it).
    let mut state = None;
    for _ in 0..20 {
        let a = txn::classify(&dir);
        let b = txn::classify(&dir);
        if format!("{a:?}") == format!("{b:?}") {
            state = Some(b);
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let Some(state) = state else { return Some(Outcome::InProgress) };
    match state {
        Ok(txn::State::Blocked(why)) | Err(why) => blocked(why),
        Ok(txn::State::Unjournaled { marked: true }) => Some(Outcome::Recorded(None)),
        Ok(txn::State::Unjournaled { marked: false }) | Ok(txn::State::StoppedUnrecorded(_)) if !locked => None,
        Ok(txn::State::Unjournaled { marked: false }) => blocked("claimed, no journal".into()),
        Ok(txn::State::StoppedUnrecorded(_)) => blocked("stopped, its record lost: recovered at the agent's start".into()),
        // The phase that was judged, never a reread.
        Ok(txn::State::Finished(p)) => Some(Outcome::Recorded(Some(p))),
        Ok(txn::State::BeforeDecision(t) | txn::State::AuthorizedNotStarted(t) | txn::State::Open(t)) => {
            Some(Outcome::Recorded(Some(t.journal.phase)))
        }
    }
}

fn run_keyed(board: &impl Board, hw: &impl Hardware, req: Request, inp: &Inputs, key: &[u8; 32]) -> Result<Run, String> {
    // An ID that has run is answered from its record, lock or no lock: the
    // update holding it may be this very ID's. Asked again once the lock is
    // settled, so two arrivals of one ID both get its record.
    if let Some(o) = record_of(inp.root, &req.id, false) {
        return ended(o);
    }
    let Some(lock) = lock_board(inp.lock)? else {
        let claiming = txn::valid_id(&req.id) && inp.root.join(&req.id).exists();
        return ended(record_of(inp.root, &req.id, false).unwrap_or(if claiming { Outcome::InProgress } else { Outcome::Busy }));
    };
    let outcome = run_locked_keyed(board, hw, req, inp, &lock, key)?;
    // On a handoff the lock goes to the caller, for the flash and the restore.
    let handed = matches!(outcome, Outcome::HandedOff { .. } | Outcome::Stopped(Phase::Held { .. }));
    Ok(Run { outcome, lock: handed.then_some(lock) })
}

/// An update under a board lock the caller holds exclusively, taken before
/// the board's handle was opened and kept, in the caller's scope, past every
/// handle and through the flash and the restore: one guard from recovery to
/// the end (F2; codex, F2's review, 11).
pub fn run_locked(board: &impl Board, hw: &impl Hardware, req: Request, inp: &Inputs, lock: &BoardLock) -> Result<Outcome, String> {
    run_locked_keyed(board, hw, req, inp, lock, &feed::UPDATE_KEY)
}

/// [`run_locked`] with the key given: the update key, or a debug build's
/// test key (`ak820 firmware update --test-key`).
pub fn run_locked_keyed_pub(board: &impl Board, hw: &impl Hardware, req: Request, inp: &Inputs, lock: &BoardLock, key: &[u8; 32]) -> Result<Outcome, String> {
    run_locked_keyed(board, hw, req, inp, lock, key)
}

/// A request's record, if its ID has run, judged as recovery judges it:
/// answered before anything is opened.
pub fn recorded(root: &Path, id: &str) -> Option<Outcome> {
    record_of(root, id, true)
}

fn run_locked_keyed(board: &impl Board, hw: &impl Hardware, req: Request, inp: &Inputs, _lock: &BoardLock, key: &[u8; 32]) -> Result<Outcome, String> {
    if let Some(o) = record_of(inp.root, &req.id, true) {
        return Ok(o);
    }
    let blockers = txn::blockers(inp.root)?;
    if !blockers.is_empty() {
        return Ok(Outcome::Blocked(blockers));
    }
    let mut t = match txn::claim(inp.root, req, inp.now_unix, inp.arrived_ns)? {
        Claim::New(t) => t,
        Claim::Existing(j) => return Ok(Outcome::Recorded(Some(j.phase))),
        Claim::Unjournaled => return Ok(Outcome::Recorded(None)),
    };
    if t.journal.phase.finished() {
        return Ok(Outcome::Stopped(t.journal.phase.clone()));
    }

    // ---- verify: the feed, the build, the image, the board it was asked for ----
    let release = match feed::open(inp.feed, inp.feed_sig, key) {
        Ok(r) => r,
        Err(e) => return stop(&mut t, "verified", e),
    };
    let r = t.journal.request.clone();
    if release.tag != r.tag {
        return stop(&mut t, "verified", format!("the feed is {}, the request {}", release.tag, r.tag));
    }
    let token = match read_token(board) {
        Ok(x) => x,
        Err(e) => return stop(&mut t, "verified", format!("the keyboard's build: {e}")),
    };
    let location = match board.location() {
        Ok(l) => l,
        Err(e) => return stop(&mut t, "verified", format!("the keyboard's USB location: {e}")),
    };
    if format!("0x{token:08x}") != r.source_token.to_ascii_lowercase() || location != r.location {
        return stop(&mut t, "verified", "the keyboard isn't the one the request named".into());
    }
    let source = feed::identify(&release, token);
    let build = match feed::select(&release, &source, &r.flavor, r.unknown_confirmed) {
        Ok(b) => b.clone(),
        Err(e) => return stop(&mut t, "verified", e),
    };
    let image = match std::fs::read(&r.image) {
        Ok(i) => i,
        Err(e) => return stop(&mut t, "verified", format!("the staged image: {e}")),
    };
    if let Err(e) = feed::check_image(&image, &build) {
        return stop(&mut t, "verified", e);
    }
    // What was verified, kept: the signed feed for a resume's check, and the
    // image's own bytes, so the app's staged file can't change under the
    // handoff.
    let kept_image = t.dir.join("image.bin");
    write_synced(&t.dir.join("firmware-release.json"), inp.feed)?;
    write_synced(&t.dir.join("firmware-release.json.sig"), inp.feed_sig.as_bytes())?;
    write_synced(&kept_image, &image)?;
    t.journal.length = Some(build.length);
    t.journal.sha256 = Some(build.sha256.clone());
    t.journal.target_token = Some(build.token.clone());
    t.set(Phase::Verified)?;

    // ---- guards ----
    match hw.devices() {
        Ok((1, 0)) => {}
        Ok((k, b)) => {
            return stop(
                &mut t,
                "verified",
                format!("{k} keyboard(s) and {b} in update mode on USB: exactly one keyboard, and none in update mode"),
            )
        }
        Err(e) => return stop(&mut t, "verified", format!("the USB devices: {e}")),
    }
    if let Err(e) = hw.power().admitted() {
        return stop(&mut t, "verified", e);
    }

    // ---- the backup set, and whether it restores onto the target ----
    let set = match backup::take(board, inp.saved, token, &location) {
        Ok(s) => s,
        Err(e) => return stop(&mut t, "backed-up", e),
    };
    if let Some(p) = &set.profiles {
        if let Err(e) = profiles::fits(&p.block) {
            return stop(&mut t, "backed-up", e);
        }
    }
    if set.keymap.layers != build.layers {
        return stop(
            &mut t,
            "backed-up",
            format!("the keymap has {} layers and {} keeps {}: it wouldn't restore", set.keymap.layers, release.tag, build.layers),
        );
    }
    // Macros too big for the target stay in the backup, said before the
    // owner starts (the plan's "What the owner keeps"): a note the window
    // shows while it waits for update mode, where Cancel still erases nothing.
    let used = set.keymap.macros.as_deref().map(keymap::macros_used).unwrap_or(&[]);
    // QMK's capacity: the last macro's NUL may be the buffer's last byte,
    // its validity byte (dynamic_keymap.h).
    let room = build.macro_buffer;
    if used.len() > room && used.iter().any(|&b| b != 0) {
        // Never by default: the owner agrees first, before anything changes
        // (F2's eleventh verify; a dev build's jump needs no key press, so a
        // note alone would come too late).
        if !t.journal.request.macros_dropped_ok {
            return stop(
                &mut t,
                "backed-up",
                format!(
                    "the macros use {} bytes and {} keeps {room}: nothing was changed, and they're still on the keyboard. To update without them, start again agreeing to it (the window's \"Update without the macros\", the CLI's --drop-macros): the update's backup then keeps them",
                    used.len(),
                    release.tag
                ),
            );
        }
        t.journal.notes.push(format!(
            "the macros use {} bytes and {} keeps {room}: they stay in the backup and won't be restored",
            used.len(),
            release.tag
        ));
    }
    let dir = t.dir.join("backup");
    if let Err(e) = backup::publish(&dir, &set) {
        return stop(&mut t, "backed-up", e);
    }
    t.journal.backup = Some(dir);
    hw.keymap_backed_up(&set.keymap);
    t.set(Phase::BackedUp)?;
    if let Some(run) = cancelled(&mut t)? {
        return Ok(run);
    }

    // ---- the bootloader: at this location, alone, with fresh admitted power ----
    t.set(Phase::AwaitingBootloader)?;
    let seen = match hw.await_bootloader(&location, Instant::now() + Duration::from_secs(600)) {
        Ok(s) => s,
        Err(e) => return stop(&mut t, "awaiting-bootloader", e),
    };
    // Only a bootloader identified as this board's may later be sent
    // --reboot-only; one elsewhere, or one of two, gets the manual cold exit.
    let identified = seen.location == location && (seen.keyboards, seen.bootloaders) == (0, 1) && seen.id.is_some();
    t.journal.bootloader_id = if identified { seen.id } else { None };
    // Kept at once: a stop before the decision leaves recovery the device
    // to send back (F2's twelfth verify, 5). Tried again while this run can
    // still prove it; if it can't be kept, the owner is told the way out
    // (F2's fourteenth verify, 4).
    let mut kept = txn::write_journal(&t.dir, &t.journal);
    for _ in 0..3 {
        if kept.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
        kept = txn::write_journal(&t.dir, &t.journal);
    }
    if let Err(e) = kept {
        return Err(format!(
            "{e}: the update stopped before anything was written; leave update mode by hand: the slider to the cable, unplug for 10 s"
        ));
    }
    let refuse = if seen.location != location {
        Some(format!("update mode appeared at USB location {}, not the keyboard's {location}", seen.location))
    } else if (seen.keyboards, seen.bootloaders) != (0, 1) {
        Some(format!(
            "{} keyboard(s) and {} in update mode on USB: exactly one in update mode, and no keyboard",
            seen.keyboards, seen.bootloaders
        ))
    } else if seen.late {
        Some("update mode appeared after the wait's end".into())
    } else if let Err(e) = seen.power.admitted() {
        Some(e)
    } else if seen.power_age >= POWER_FRESH {
        Some("the keyboard's power wasn't read in the last minute before update mode".into())
    } else {
        None
    };
    let cold_exit = "nothing was written; leave update mode by hand: the slider to the cable, unplug for 10 s";
    if let Some(why) = refuse {
        t.journal.left_in_update_mode = identified;
        t.journal.notes.push(if identified {
            "nothing was written; the keyboard is left in update mode, and is sent back to its firmware".into()
        } else {
            cold_exit.into()
        });
        return stop(&mut t, "awaiting-bootloader", why);
    }
    // The backup set, read back from disk, still restores onto the target:
    // the wait for update mode can be long (F2's second verify, 5).
    // And still this keyboard's, taken by this update (as the restore will
    // check it): the source build and the location.
    let owned = backup::restorable(&t.dir.join("backup"), build.layers).and_then(|set| {
        let native = backup::provenance(&set.set)? == backup::Provenance::Native;
        if native && set.set.source_token.eq_ignore_ascii_case(&t.journal.request.source_token) && set.set.location == location {
            Ok(())
        } else {
            Err("the backup set isn't this keyboard's, taken by this update".to_string())
        }
    });
    if let Err(e) = owned {
        t.journal.left_in_update_mode = identified;
        t.journal.notes.push(if identified { "nothing was written; the keyboard is sent back to its firmware".into() } else { cold_exit.into() });
        return stop(&mut t, "awaiting-bootloader", format!("the backup can't be restored, so nothing is erased: {e}"));
    }
    // The same device instance still there, alone, at the decision: one that
    // left and came back, or another, isn't the one seen (F2's review, 3).
    match hw.bootloader_id_at(&location) {
        Ok(Some(id)) if Some(id) == seen.id => {}
        Ok(_) => {
            t.journal.notes.push(cold_exit.into());
            return stop(&mut t, "awaiting-bootloader", "update mode changed before the flash".into());
        }
        Err(e) => {
            // The device just seen was identified; a lookup that failed
            // leaves its send-back pending for the settling, which proves it
            // again before sending anything (F2's tenth verify, 3).
            t.journal.left_in_update_mode = identified;
            t.journal.notes.push(cold_exit.into());
            return stop(&mut t, "awaiting-bootloader", format!("the USB devices: {e}"));
        }
    }

    // ---- Cancel or the erase: once ----
    match txn::decide(&t.dir, Decision::Authorize)? {
        Decision::Cancel => {
            t.journal.left_in_update_mode = true;
            t.journal.notes.push("cancelled before the flash; nothing was written; the keyboard is sent back to its firmware".into());
            t.set(Phase::Cancelled)?;
            return Ok(Outcome::Stopped(Phase::Cancelled));
        }
        Decision::Authorize => {}
        Decision::Stopped => return Err(format!("{}: stopped, by nobody but this run", t.dir.display())),
    }
    t.set(Phase::Authorized)?;

    // ---- the handoff ----
    t.journal.attempts += 1;
    let attempt = t.dir.join(format!("attempt-{}", t.journal.attempts));
    std::fs::create_dir(&attempt).map_err(|e| format!("{}: {e}", attempt.display()))?;
    t.set(Phase::Flashing)?;
    let id = seen.id.expect("identified");
    // The power reading's own time: every erase of this update happens
    // inside its window, checked by the flasher at the erase itself (F2's
    // seventh verify, 3).
    let at = seen.power_at;
    let not_after = at + super::finish::RETRY_WINDOW;
    if let Err(e) = hw.start_flasher(&attempt, &location, id, &kept_image, build.length, &build.sha256, not_after) {
        // The start's own failure: the flasher never ran (a spawn that
        // fails ran nothing). Recorded as such, the keyboard is intact and
        // sent back (F2's sixth verify, 4); if even that record fails, held.
        let marked = std::fs::write(attempt.join(super::evidence::NOT_STARTED), format!("{e}\n"))
            .map_err(|x| x.to_string())
            .and_then(|_| txn::sync_dir(&attempt));
        if marked.is_err() {
            t.hold(format!("the flasher's start: {e}"))?;
            return Ok(Outcome::Stopped(t.journal.phase.clone()));
        }
        t.journal.left_in_update_mode = true;
        t.journal.notes.push("the flasher never started; nothing was written; the keyboard is sent back to its firmware".into());
        t.fail("flashing", format!("the flasher never started: {e}"))?;
        return Ok(Outcome::Stopped(t.journal.phase.clone()));
    }
    Ok(Outcome::HandedOff {
        attempt,
        authorized: super::finish::Authorized { length: build.length, sha256: build.sha256, bootloader_id: id, at },
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, VecDeque};
    use std::time::Duration;

    use super::*;
    use crate::firmware::feed::{test_key, tests::sample_release};
    use crate::firmware::keymap::fake::Board as KeymapBoard;
    use crate::firmware::lighting::{fake::Board as LightingBoard, Lighting};
    use crate::firmware::profiles::{board::Board as ProfilesBoard, Geometry, Side, MAGIC_V4, REC};
    use crate::firmware::txn::tests::{request, scratch};
    use crate::hid::exchange::Sent;
    use crate::hid::Error as HidError;
    use crate::proto::REPORT_LEN;

    const HERE: &str = "0x01120000";

    /// A keyboard answering VIA's keymap and lighting, our HC_PROFILES and
    /// health page 6, each from its own fake.
    struct Keyboard {
        token: u32,
        km: KeymapBoard,
        light: LightingBoard,
        prof: ProfilesBoard,
        /// The keymap's reads and writes fail at the transport.
        keymap_fails: Cell<bool>,
        own: RefCell<VecDeque<Vec<u8>>>,
    }

    impl Keyboard {
        fn new() -> Keyboard {
            Keyboard {
                token: 0xD9F6C353,
                km: KeymapBoard::new(4, 18),
                light: LightingBoard::new(Lighting { animation_index: 9, hue: 191, sat: 255, val: 125, speed: 60 }),
                prof: ProfilesBoard::new(Geometry { slots: 8, magic: MAGIC_V4, side: Some(Side::Mac), takes_side: false }),
                keymap_fails: Cell::new(false),
                own: RefCell::new(VecDeque::new()),
            }
        }
        fn with_token(token: u32) -> Keyboard {
            Keyboard { token, ..Keyboard::new() }
        }
    }

    impl Wire for Keyboard {
        fn write_report(&self, data: &[u8], t: Duration) -> Result<Sent, HidError> {
            match (data[1], data[2], data[3]) {
                (0x07, 0x13, 0x10) => self.prof.write_report(data, t),
                (0x07, 0x13, 0x09) => {
                    let mut r = vec![0u8; REPORT_LEN + 1];
                    r[1..4].copy_from_slice(&data[1..4]);
                    r[4] = 7;
                    r[9..13].copy_from_slice(&self.token.to_le_bytes());
                    self.own.borrow_mut().push_back(r);
                    Ok(Sent::Yes)
                }
                (0x07..=0x09, 3, _) => self.light.write_report(data, t),
                _ if self.keymap_fails.get() => Err(HidError::Stuck),
                _ => self.km.write_report(data, t),
            }
        }
        fn read_report(&self, t: Duration) -> Result<Option<Vec<u8>>, HidError> {
            if let Some(r) = self.own.borrow_mut().pop_front() {
                return Ok(Some(r));
            }
            if let Some(r) = self.km.read_report(t)? {
                return Ok(Some(r));
            }
            if let Some(r) = self.light.read_report(t)? {
                return Ok(Some(r));
            }
            self.prof.read_report(t)
        }
    }

    impl Board for Keyboard {
        fn location(&self) -> Result<String, String> {
            Ok(HERE.into())
        }
    }

    /// What one started flasher leaves: its result's exit, stage, whether
    /// the erase started, whether it programmed, its checksum; or no result.
    type Step = Option<(i32, &'static str, bool, bool, &'static str)>;

    struct Hw {
        devices: (usize, usize),
        power: Power,
        seen: BootloaderSeen,
        flashes: Cell<u32>,
        args: RefCell<Vec<(PathBuf, String, u64, String)>>,
        /// The app's Cancel, raced in during the wait.
        cancel_in: Option<PathBuf>,
        /// The published backup's keymap shortened during the wait.
        break_backup_in: Option<PathBuf>,
        /// F2: what each started flasher leaves (its result, or none), in
        /// order; whether its process still runs; update mode at the
        /// location; the keyboard that comes back (none: it doesn't).
        script: RefCell<VecDeque<Step>>,
        alive: Cell<bool>,
        /// What the registry says is alone in update mode at the location
        /// now (the seen instance is 7).
        boot_id: Cell<Option<u64>>,
        back: RefCell<Option<std::rc::Rc<Keyboard>>>,
        /// Each attempt's flasher as this process reaped it.
        reaped: RefCell<std::collections::HashMap<PathBuf, crate::firmware::finish::Reaped>>,
        /// The registry entries the keyboard at the location reads as, in
        /// turn (1 once they run out).
        kb_ids: RefCell<VecDeque<u64>>,
        /// The clock that counts sleep, and whether a flasher fails to start.
        now: Cell<Duration>,
        start_fails: Cell<bool>,
        /// Each started flasher's deadline.
        not_after: RefCell<Vec<Duration>>,
        /// The keymap handed over for the prompt, and whether it came before
        /// the wait for update mode.
        keymap_seen: RefCell<Option<Vec<u8>>>,
        keymap_before_wait: Cell<bool>,
    }

    impl Hw {
        fn good() -> Hw {
            Hw {
                devices: (1, 0),
                power: Power::Usb,
                seen: BootloaderSeen {
                    location: HERE.into(),
                    keyboards: 0,
                    bootloaders: 1,
                    power: Power::Usb,
                    power_age: Duration::from_secs(5),
                    power_at: Duration::from_secs(995),
                    id: Some(7),
                    late: false,
                },
                flashes: Cell::new(0),
                args: RefCell::new(Vec::new()),
                cancel_in: None,
                break_backup_in: None,
                script: RefCell::new(VecDeque::new()),
                alive: Cell::new(false),
                boot_id: Cell::new(Some(7)),
                back: RefCell::new(None),
                reaped: RefCell::new(std::collections::HashMap::new()),
                kb_ids: RefCell::new(VecDeque::new()),
                now: Cell::new(Duration::from_secs(1000)),
                start_fails: Cell::new(false),
                not_after: RefCell::new(Vec::new()),
                keymap_seen: RefCell::new(None),
                keymap_before_wait: Cell::new(false),
            }
        }
        fn seeing(f: impl FnOnce(&mut BootloaderSeen)) -> Hw {
            let mut h = Hw::good();
            f(&mut h.seen);
            h
        }
    }

    impl Hardware for Hw {
        fn devices(&self) -> Result<(usize, usize), String> {
            Ok(self.devices)
        }
        fn power(&self) -> Power {
            self.power
        }
        fn keymap_backed_up(&self, keymap: &keymap::Keymap) {
            *self.keymap_seen.borrow_mut() = Some(keymap.keymap.clone());
        }
        fn await_bootloader(&self, location: &str, deadline: Instant) -> Result<BootloaderSeen, String> {
            self.keymap_before_wait.set(self.keymap_seen.borrow().is_some());
            assert_eq!(location, HERE, "waits at the keyboard's location");
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(left > Duration::from_secs(590) && left <= Duration::from_secs(600), "a ten-minute wait: {left:?}");
            if let Some(d) = &self.cancel_in {
                txn::decide(d, Decision::Cancel).unwrap();
            }
            if let Some(d) = &self.break_backup_in {
                let p = d.join("backup").join("keymap.json");
                let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
                let hex = v["keymap"].as_str().expect("the keymap's hex").to_string();
                v["keymap"] = serde_json::Value::String(hex[..hex.len() - 4].to_string());
                std::fs::write(&p, v.to_string()).unwrap();
            }
            Ok(self.seen.clone())
        }
        fn bootloader_id_at(&self, location: &str) -> Result<Option<u64>, String> {
            assert_eq!(location, HERE);
            Ok(self.boot_id.get())
        }
        fn clock(&self) -> Duration {
            self.now.get()
        }
        fn start_flasher(&self, attempt: &Path, location: &str, bootloader_id: u64, image: &Path, length: u64, sha256: &str, not_after: Duration) -> Result<(), String> {
            assert_eq!(bootloader_id, 7, "the seen instance");
            self.not_after.borrow_mut().push(not_after);
            if self.start_fails.get() {
                return Err("the spawn failed".into());
            }
            self.flashes.set(self.flashes.get() + 1);
            assert!(attempt.is_dir());
            self.args.borrow_mut().push((image.to_path_buf(), location.into(), length, sha256.into()));
            if let Some(step) = self.script.borrow_mut().pop_front() {
                use crate::firmware::evidence::{self, tests::{result_json, writer_json}};
                std::fs::write(attempt.join(evidence::WRITER), writer_json(4242, sha256, length)).unwrap();
                use crate::firmware::finish::Reaped;
                let mut reaped = self.reaped.borrow_mut();
                match step {
                    Some((exit, stage, erase, programmed, checksum)) => {
                        std::fs::write(attempt.join(evidence::RESULT), result_json(exit, stage, erase, programmed, checksum, sha256)).unwrap();
                        // The live caller's reaper: in memory, and recorded.
                        std::fs::write(attempt.join(evidence::EXIT), format!("{exit}\n")).unwrap();
                        reaped.insert(attempt.to_path_buf(), Reaped::Exited(exit.to_string()));
                    }
                    None => {
                        reaped.insert(attempt.to_path_buf(), Reaped::Running);
                    }
                }
            }
            Ok(())
        }
    }

    /// The keyboard as it comes back, shared so the test can look at it
    /// after the restore has its handle.
    struct Back(std::rc::Rc<Keyboard>);

    impl Wire for Back {
        fn write_report(&self, data: &[u8], t: Duration) -> Result<Sent, HidError> {
            self.0.write_report(data, t)
        }
        fn read_report(&self, t: Duration) -> Result<Option<Vec<u8>>, HidError> {
            self.0.read_report(t)
        }
    }

    impl Board for Back {
        fn location(&self) -> Result<String, String> {
            Ok(HERE.into())
        }
    }

    impl crate::firmware::finish::Finish for Hw {
        type Opened = Back;
        fn writer_state(&self, pid: i32, _s: i64, _u: i64) -> crate::firmware::finish::Liveness {
            assert_eq!(pid, 4242);
            if self.alive.get() {
                crate::firmware::finish::Liveness::Alive
            } else {
                crate::firmware::finish::Liveness::Dead
            }
        }
        fn await_keyboard(&self, location: &str, _deadline: Instant) -> Result<Back, String> {
            assert_eq!(location, HERE);
            self.back.borrow().clone().map(Back).ok_or_else(|| "not back".to_string())
        }
        fn reaped(&self, attempt: &Path) -> crate::firmware::finish::Reaped {
            self.reaped.borrow().get(attempt).cloned().unwrap_or(crate::firmware::finish::Reaped::NotOurs)
        }
        fn keyboard_id_at(&self, location: &str) -> Result<Option<u64>, String> {
            assert_eq!(location, HERE);
            Ok(Some(self.kb_ids.borrow_mut().pop_front().unwrap_or(1)))
        }
    }

    struct Rig {
        root: PathBuf,
        image: Vec<u8>,
        feed: Vec<u8>,
        sig: String,
    }

    impl Rig {
        fn new(name: &str) -> Rig {
            let root = scratch(name);
            std::fs::create_dir_all(&root).unwrap();
            let image: Vec<u8> = (0..4096u32).map(|i| (i * 7) as u8).collect();
            std::fs::write(root.join("image.bin"), &image).unwrap();
            let feed = sample_release(&image);
            let sig = test_key::sign_b64(&feed);
            Rig { root, image, feed, sig }
        }
        /// The feed edited and signed again with the tests' key.
        fn refeed(&mut self, f: impl FnOnce(String) -> String) {
            self.feed = f(String::from_utf8(self.feed.clone()).unwrap()).into_bytes();
            self.sig = test_key::sign_b64(&self.feed);
        }
        fn req(&self, id: &str, kb: &Keyboard) -> Request {
            let mut r = request(id);
            r.image = self.root.join("image.bin");
            r.source_token = format!("0x{:08x}", kb.token);
            r
        }
        fn run(&self, kb: &Keyboard, hw: &Hw, id: &str) -> Run {
            self.run_req(kb, hw, self.req(id, kb))
        }
        fn run_req(&self, kb: &Keyboard, hw: &Hw, r: Request) -> Run {
            let lock = self.root.join("board.lock");
            let inp = Inputs {
                root: &self.root.join("txn"),
                lock: &lock,
                feed: &self.feed,
                feed_sig: &self.sig,
                now_unix: &|| 1_000,
                arrived_ns: None,
                saved: "2026-12-08 16:00:00",
            };
            run_keyed(kb, hw, r, &inp, &test_key::public()).unwrap()
        }
        fn txn(&self, id: &str) -> PathBuf {
            self.root.join("txn").join(id)
        }
        /// A finished earlier update, its backup set's bytes kept to compare.
        fn seed_previous(&self) -> BTreeMap<PathBuf, Vec<u8>> {
            let run = self.run(&Keyboard::new(), &Hw::good(), "prev");
            assert!(matches!(run.outcome, Outcome::HandedOff { .. }), "{:?}", run.outcome);
            drop(run.lock);
            let mut t = Txn { dir: self.txn("prev"), journal: txn::read_journal(&self.txn("prev")).unwrap() };
            t.set(Phase::Done).unwrap();
            self.previous()
        }
        fn previous(&self) -> BTreeMap<PathBuf, Vec<u8>> {
            std::fs::read_dir(self.txn("prev").join("backup"))
                .unwrap()
                .map(|e| e.unwrap().path())
                .map(|p| (p.clone(), std::fs::read(p).unwrap()))
                .collect()
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// The valid control: without it, a zero count below could be a broken
    /// rig rather than a working guard.
    #[test]
    fn a_good_request_reaches_the_flasher_exactly_once_with_the_lock_held() {
        let rig = Rig::new("control");
        let kb = Keyboard::new();
        let hw = Hw::good();
        let run = rig.run(&kb, &hw, "u1");
        match &run.outcome {
            Outcome::HandedOff { attempt, .. } => assert!(attempt.ends_with("attempt-1")),
            other => panic!("{other:?}"),
        }
        assert!(run.lock.is_some(), "the lock goes to the caller");
        assert_eq!(hw.flashes.get(), 1);
        let (image, loc, len, sha) = hw.args.borrow()[0].clone();
        assert_eq!((loc.as_str(), len), (HERE, rig.image.len() as u64));
        assert_eq!(sha, feed::sha256_hex(&rig.image));
        assert_eq!(image, rig.txn("u1").join("image.bin"), "the transaction's own copy");
        assert_eq!(std::fs::read(&image).unwrap(), rig.image);
        assert_eq!(std::fs::read(rig.txn("u1").join("firmware-release.json")).unwrap(), rig.feed, "the signed feed kept");
        assert_eq!(txn::read_journal(&rig.txn("u1")).unwrap().phase, Phase::Flashing);
        let set = backup::read(&rig.txn("u1").join("backup")).unwrap();
        assert_eq!(set.keymap.keymap, *kb.km.keymap.borrow());
        assert_eq!(set.set.source_token, "0xd9f6c353", "the token read over the board's own handle");
        // The prompt for update mode is worded by the update's own backup,
        // handed over before the wait.
        assert_eq!(hw.keymap_seen.borrow().as_deref(), Some(&set.keymap.keymap[..]));
        assert!(hw.keymap_before_wait.get());

        // While the caller holds the lock: the same ID gets its record,
        // another ID is busy.
        assert_eq!(rig.run(&kb, &hw, "u1").outcome, Outcome::Recorded(Some(Phase::Flashing)));
        let hw2 = Hw::good();
        assert_eq!(rig.run(&kb, &hw2, "u2").outcome, Outcome::Busy);
        // A Cancel after the decision learns the erase won.
        assert_eq!(txn::decide(&rig.txn("u1"), Decision::Cancel).unwrap(), Decision::Authorize);
        drop(run.lock);
        // The same ID again: its record, no second flash.
        assert_eq!(rig.run(&kb, &hw, "u1").outcome, Outcome::Recorded(Some(Phase::Flashing)));
        // Another ID while u1 is unfinished: blocked, nothing claimed.
        match rig.run(&kb, &hw2, "u2").outcome {
            Outcome::Blocked(b) => assert_eq!(b[0].0, "u1"),
            other => panic!("{other:?}"),
        }
        assert!(!rig.txn("u2").exists());
        assert_eq!(hw.flashes.get() + hw2.flashes.get(), 1);
    }

    #[test]
    fn a_second_id_hands_off_once_the_first_is_done_and_its_backup_is_untouched() {
        let rig = Rig::new("second");
        let before = rig.seed_previous();
        let hw = Hw::good();
        assert!(matches!(rig.run(&Keyboard::new(), &hw, "next").outcome, Outcome::HandedOff { .. }));
        assert_eq!(hw.flashes.get(), 1);
        assert_eq!(rig.previous(), before);
    }

    /// Each refusal: its own reason, zero flasher calls, the earlier backup
    /// set byte for byte as it was.
    fn refused(name: &str, kb: Keyboard, hw: Hw, tweak: impl FnOnce(&mut Rig)) -> String {
        let mut rig = Rig::new(name);
        let before = rig.seed_previous();
        tweak(&mut rig);
        let run = rig.run(&kb, &hw, "f1");
        assert_eq!(hw.flashes.get(), 0, "{name}: the flasher was called");
        assert!(run.lock.is_none(), "{name}: a refusal keeps no lock");
        assert_eq!(rig.previous(), before, "{name}: the earlier backup changed");
        match run.outcome {
            Outcome::Stopped(Phase::Failed { why, .. }) => why,
            Outcome::Stopped(p) => format!("{p:?}"),
            other => panic!("{name}: {other:?}"),
        }
    }

    fn expect(why: String, part: &str) {
        assert!(why.contains(part), "expected {part:?} in: {why}");
    }

    #[test]
    fn the_boards_own_state_refuses() {
        // A damaged profile record on the board.
        let kb = Keyboard::new();
        kb.prof.block.borrow_mut()[2] = 1; // slot 1 claims a record, its crc wrong
        expect(refused("damaged", kb, Hw::good(), |_| {}), "damaged");

        // Eight profiles (a 0xA2 board's), into a firmware of seven.
        let kb = Keyboard {
            prof: ProfilesBoard::new(Geometry { slots: 8, magic: profiles::MAGIC_V2, side: None, takes_side: false }),
            ..Keyboard::new()
        };
        {
            let mut b = kb.prof.block.borrow_mut();
            for s in 0..8 {
                let o = 2 + s * REC;
                b[o] = 1;
                b[o + 26] = profiles::crc8(&b[o + 1..o + 26]);
            }
        }
        expect(refused("eight", kb, Hw::good(), |_| {}), "keeps 7");

        // The keymap's read failing at the transport.
        let kb = Keyboard::new();
        kb.keymap_fails.set(true);
        expect(refused("keymap", kb, Hw::good(), |_| {}), "the keymap's backup failed");

        // A keymap the target can't hold: other layers; macros past its room.
        expect(
            refused("layers", Keyboard::new(), Hw::good(), |r| r.refeed(|f| f.replace(r#""layers": 4"#, r#""layers": 5"#))),
            "layers",
        );
    }

    #[test]
    fn macros_too_big_stop_before_anything_changes_unless_the_owner_agreed() {
        let mut rig = Rig::new("macros");
        rig.refeed(|f| f.replace(r#""macro_buffer": 18"#, r#""macro_buffer": 8"#));
        let kb = Keyboard::new();
        kb.km.macros.borrow_mut().iter_mut().take(17).for_each(|b| *b = b'x');
        let hw = Hw::good();
        // Not agreed: stopped before the jump, nothing changed.
        let run = rig.run(&kb, &hw, "m0");
        assert!(matches!(&run.outcome, Outcome::Stopped(Phase::Failed { why, .. }) if why.contains("the macros use")), "{:?}", run.outcome);
        assert_eq!(hw.flashes.get(), 0);
        // Agreed: the update goes on, the macros kept in the backup.
        let mut r = rig.req("m1", &kb);
        r.macros_dropped_ok = true;
        assert!(matches!(rig.run_req(&kb, &hw, r).outcome, Outcome::HandedOff { .. }));
        let j = txn::read_journal(&rig.txn("m1")).unwrap();
        assert!(j.notes.iter().any(|n| n.contains("stay in the backup")), "{:?}", j.notes);
        let set = backup::read(&rig.txn("m1").join("backup")).unwrap();
        assert_eq!(set.keymap.macros.as_deref().map(|m| m[0]), Some(b'x'), "kept in the backup");
    }

    #[test]
    fn power_refuses_unless_positive_and_fresh() {
        let at_start = |p| Hw { power: p, ..Hw::good() };
        expect(refused("reserve", Keyboard::new(), at_start(Power::Battery { level_known: true, cut_latched: true }), |_| {}), "reserve");
        for p in [Power::Battery { level_known: false, cut_latched: false }, Power::Unknown] {
            expect(refused("power", Keyboard::new(), at_start(p), |_| {}), "can't be established");
        }
        // During the wait: the reserve latched; a reading 90 s old; exactly 60 s.
        let latched = Hw::seeing(|s| s.power = Power::Battery { level_known: true, cut_latched: true });
        expect(refused("latched", Keyboard::new(), latched, |_| {}), "reserve");
        expect(refused("stale", Keyboard::new(), Hw::seeing(|s| s.power_age = Duration::from_secs(90)), |_| {}), "last minute");
        expect(refused("sixty", Keyboard::new(), Hw::seeing(|s| s.power_age = POWER_FRESH), |_| {}), "last minute");
        // Seen only in the grace after the wait's end: identified, sent
        // back, never erased.
        expect(refused("late", Keyboard::new(), Hw::seeing(|s| s.late = true), |_| {}), "after the wait's end");
    }

    #[test]
    fn the_feed_and_the_image_refuse() {
        expect(refused("sig", Keyboard::new(), Hw::good(), |r| r.sig = test_key::sign_b64(b"something else")), "signature");
        expect(refused("bent", Keyboard::new(), Hw::good(), |r| r.feed[30] ^= 1), "signature");
        let why = refused("image", Keyboard::new(), Hw::good(), |r| {
            let mut i = r.image.clone();
            i[100] ^= 1;
            std::fs::write(r.root.join("image.bin"), i).unwrap();
        });
        expect(why, "SHA-256");
        // A downgrade from a later release (the fixture's invented v9.0.0, clear of
        // any real tag); the other panel's build.
        expect(refused("downgrade", Keyboard::with_token(0x77777777), Hw::good(), |_| {}), "no downgrades");
        expect(refused("panel", Keyboard::with_token(0x3F74B1D3), Hw::good(), |_| {}), "fpb");
    }

    #[test]
    fn the_bus_refuses_unless_one_board_end_to_end() {
        let at_start = |d| Hw { devices: d, ..Hw::good() };
        expect(refused("two", Keyboard::new(), at_start((2, 0)), |_| {}), "exactly one keyboard, and none in update mode");
        expect(refused("boot", Keyboard::new(), at_start((1, 1)), |_| {}), "exactly one keyboard, and none in update mode");
        // When the bootloader appears: elsewhere; two of them; the keyboard still there.
        expect(refused("where", Keyboard::new(), Hw::seeing(|s| s.location = "0x02220000".into()), |_| {}), "not the keyboard's");
        expect(refused("boots", Keyboard::new(), Hw::seeing(|s| s.bootloaders = 2), |_| {}), "exactly one in update mode");
        expect(refused("stayed", Keyboard::new(), Hw::seeing(|s| s.keyboards = 1), |_| {}), "exactly one in update mode");
    }

    #[test]
    fn a_keyboard_other_than_the_one_named_is_refused() {
        let rig = Rig::new("named");
        let hw = Hw::good();
        let kb = Keyboard::new();
        let mut r = rig.req("n1", &kb);
        r.source_token = "0x3f74b1d3".into();
        match rig.run_req(&kb, &hw, r).outcome {
            Outcome::Stopped(Phase::Failed { why, .. }) => expect(why, "isn't the one"),
            other => panic!("{other:?}"),
        }
        // n1 failed, so it no longer blocks.
        let mut r = rig.req("n2", &kb);
        r.location = "0x02220000".into();
        match rig.run_req(&kb, &hw, r).outcome {
            Outcome::Stopped(Phase::Failed { why, .. }) => expect(why, "isn't the one"),
            other => panic!("{other:?}"),
        }
        assert_eq!(hw.flashes.get(), 0);
    }

    #[test]
    fn cancel_before_the_decision_wins_and_nothing_flashes() {
        let rig = Rig::new("cancel");
        let hw = Hw { cancel_in: Some(rig.txn("c1")), ..Hw::good() };
        assert_eq!(rig.run(&Keyboard::new(), &hw, "c1").outcome, Outcome::Stopped(Phase::Cancelled));
        assert_eq!(hw.flashes.get(), 0);
    }

    #[test]
    fn two_arrivals_of_one_id_both_get_its_record() {
        let rig = Rig::new("twice");
        let kb = Keyboard::new();
        let hw = Hw::good();
        // The second arrives while the first holds the lock mid-claim (its
        // directory made, no journal yet): in progress, never a second claim.
        let lock = txn::try_lock_board(&rig.root.join("board.lock")).unwrap().unwrap();
        std::fs::create_dir_all(rig.txn("t1")).unwrap();
        assert_eq!(rig.run(&kb, &hw, "t1").outcome, Outcome::InProgress);
        // Its claimer died there: once the lock is free, blocked.
        drop(lock);
        assert!(matches!(rig.run(&kb, &hw, "t1").outcome, Outcome::Blocked(_)));
        assert_eq!(hw.flashes.get(), 0);
    }

    #[test]
    fn a_cancel_during_the_wait_is_the_record_even_when_the_wait_fails() {
        let rig = Rig::new("cancel-fail");
        let hw = Hw { cancel_in: Some(rig.txn("cf")), ..Hw::seeing(|s| s.power_age = Duration::from_secs(90)) };
        assert_eq!(rig.run(&Keyboard::new(), &hw, "cf").outcome, Outcome::Stopped(Phase::Cancelled));
        assert_eq!(hw.flashes.get(), 0);
        assert!(txn::blockers(&rig.root.join("txn")).unwrap().is_empty(), "no blocker left behind");
    }

    #[test]
    fn a_replayed_id_whose_evidence_contradicts_its_record_is_blocked() {
        let rig = Rig::new("replay");
        let kb = Keyboard::new();
        let hw = Hw::good();
        let run = rig.run(&kb, &hw, "r1");
        drop(run.lock);
        // Done with no flash on disk: its record isn't replayed.
        let dir = rig.txn("r1");
        std::fs::remove_dir_all(dir.join("attempt-1")).unwrap();
        let mut t = Txn { dir: dir.clone(), journal: txn::read_journal(&dir).unwrap() };
        t.set(Phase::Done).unwrap();
        assert!(matches!(rig.run(&kb, &hw, "r1").outcome, Outcome::Blocked(_)));
        assert_eq!(hw.flashes.get(), 1);
    }

    #[test]
    fn a_held_board_lock_is_busy() {
        let rig = Rig::new("busy");
        let _held = txn::try_lock_board(&rig.root.join("board.lock")).unwrap().unwrap();
        let hw = Hw::good();
        assert_eq!(rig.run(&Keyboard::new(), &hw, "b1").outcome, Outcome::Busy);
        assert_eq!(hw.flashes.get(), 0);
    }

    // ---- F2: finishing ----

    use crate::firmware::finish::{finish, Timing};

    fn quick() -> Timing {
        Timing {
            writer_start: Duration::from_millis(100),
            writer_limit: Duration::from_millis(300),
            keyboard_return: Duration::from_millis(10),
            reopen_pause: Duration::from_millis(1),
            reaper_grace: Duration::from_millis(10),
            poll: Duration::from_millis(5),
        }
    }

    /// Handed off, with `script` for the flashers; the keyboard that comes
    /// back is the target's build, its keymap and lighting not yet restored.
    fn handed_off(rig: &Rig, id: &str, script: Vec<Step>) -> (Hw, Txn, std::rc::Rc<Keyboard>) {
        let hw = Hw::good();
        *hw.script.borrow_mut() = script.into();
        let back = std::rc::Rc::new(Keyboard::with_token(0x11111111));
        back.km.keymap.borrow_mut().fill(0x01);
        *hw.back.borrow_mut() = Some(back.clone());
        let run = rig.run(&Keyboard::new(), &hw, id);
        assert!(matches!(run.outcome, Outcome::HandedOff { .. }), "{:?}", run.outcome);
        let t = Txn { dir: rig.txn(id), journal: txn::read_journal(&rig.txn(id)).unwrap() };
        (hw, t, back)
    }

    const OK: Step = Some((0, "done", true, true, "ok"));
    const BAD_SUM: Step = Some((1, "verify", true, true, "failed"));
    const NOT_OPENED: Step = Some((1, "open", false, false, "none"));

    fn classified(t: &Txn) -> String {
        format!("{:?}", txn::classify(&t.dir).unwrap())
    }

    #[test]
    fn a_verified_flash_comes_back_as_the_target_and_restores() {
        let rig = Rig::new("f2-ok");
        let (hw, mut t, back) = handed_off(&rig, "u1", vec![OK]);
        let original = Keyboard::new();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert_eq!(phase, Phase::Done, "{:?}", t.journal.notes);
        assert_eq!(*back.km.keymap.borrow(), *original.km.keymap.borrow(), "the keymap restored");
        assert_eq!(hw.flashes.get(), 1);
        assert!(classified(&t).starts_with("Finished(Done)"), "{}", classified(&t));
    }

    #[test]
    fn a_failed_checksum_flashes_once_more_from_the_same_image_then_holds() {
        let rig = Rig::new("f2-retry");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM, OK]);
        let a = live(&t, &hw);
        assert_eq!(finish(&mut t, &hw, &test_key::public(), Some(&a), false, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        assert_eq!(hw.flashes.get(), 2);
        let args = hw.args.borrow();
        assert_eq!(args[0], args[1], "the same verified image, location, length and digest");
        assert_eq!(t.journal.attempts, 2);
        assert!(t.dir.join("attempt-2").join("writer-result.json").exists());

        let rig = Rig::new("f2-retry2");
        let (hw, mut t, back) = handed_off(&rig, "u1", vec![BAD_SUM, BAD_SUM, OK]);
        let a = live(&t, &hw);
        let phase = finish(&mut t, &hw, &test_key::public(), Some(&a), false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(phase, Phase::Held { .. }), "{phase:?}");
        assert_eq!(hw.flashes.get(), 2, "two attempts, no third");
        assert!(back.km.keymap.borrow().iter().all(|&b| b == 0x01), "nothing restored");
        assert!(classified(&t).starts_with("Blocked"), "a hold blocks new updates");
    }

    #[test]
    fn a_resume_never_flashes_again() {
        let rig = Rig::new("f2-resume");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM, OK]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(phase, Phase::Held { .. }), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
    }

    #[test]
    fn nothing_erased_and_alone_in_update_mode_fails_rather_than_holds() {
        let rig = Rig::new("f2-unopened");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![NOT_OPENED, NOT_OPENED]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Failed { at, .. } if at == "flashing"), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1, "a failure before the erase is never retried: a second erase needs the board's own failure");
        assert!(classified(&t).starts_with("Finished(Failed"), "{}", classified(&t));
        assert!(t.journal.left_in_update_mode, "its own unerased keyboard, sent back");
        // Not the same device alone in update mode: no retry; nothing was
        // erased, so it fails. Its send-back stays pending for the settling,
        // which sends only to the recorded device (7), never to this one.
        let rig = Rig::new("f2-unopened2");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![NOT_OPENED]);
        hw.boot_id.set(Some(8));
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Failed { at, .. } if at == "flashing"), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1, "another device instance gets no retry");
        assert!(t.journal.left_in_update_mode, "pending, for the settling's own check");
        assert_eq!(t.journal.bootloader_id, Some(7), "the only device the settling may send back");
    }

    #[test]
    fn a_writer_without_its_result_holds_and_a_live_one_is_waited_for() {
        let rig = Rig::new("f2-lost");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![None]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("without its result")), "{phase:?}");
        // Alive past the limit: held, never flashed again.
        let rig = Rig::new("f2-slow");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![None]);
        hw.alive.set(true);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("still running")), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
        // No evidence at all.
        let rig = Rig::new("f2-none");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![]);
        assert!(matches!(finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap(), Phase::Held { .. }));
    }

    #[test]
    fn the_wrong_build_back_or_none_holds_before_any_restore_write() {
        let rig = Rig::new("f2-token");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let other = std::rc::Rc::new(Keyboard::with_token(0x22222222));
        other.km.keymap.borrow_mut().fill(0x01);
        *hw.back.borrow_mut() = Some(other.clone());
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("0x22222222")), "{phase:?}");
        assert!(other.km.writes.borrow().is_empty(), "nothing written to it");

        let rig = Rig::new("f2-gone");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        *hw.back.borrow_mut() = None;
        assert!(matches!(finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap(), Phase::Held { .. }));
    }

    #[test]
    fn a_retrys_directory_made_and_never_journaled_is_cleared_on_the_resume() {
        // Attempt 1 failed after its erase began; the retry made its
        // directory and the agent died before journaling it.
        let rig = Rig::new("f2-orphan");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM]);
        std::fs::create_dir(t.dir.join("attempt-2")).unwrap();
        assert!(classified(&t).starts_with("Open"), "the pipeline's own order: {}", classified(&t));
        let phase = finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(phase, Phase::Held { .. }), "a resume never reflashes: {phase:?}");
        assert!(!t.dir.join("attempt-2").exists());
        assert_eq!(hw.flashes.get(), 1);
    }

    #[test]
    fn an_erase_by_any_attempt_holds_even_when_the_last_erased_nothing() {
        let rig = Rig::new("f2-erased-before");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM, NOT_OPENED]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(phase, Phase::Held { .. }), "{phase:?}");
        assert!(classified(&t).starts_with("Blocked"));
    }

    #[test]
    fn evidence_that_doesnt_pair_holds_and_never_retries() {
        use crate::firmware::evidence::{self, tests::{result_json, writer_json}};
        // A result with no writer.json (and not a refusal before it).
        let rig = Rig::new("f2-nowriter");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        std::fs::remove_file(t.dir.join("attempt-1").join(evidence::WRITER)).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("without writer.json")), "{phase:?}");
        // writer.json from another process.
        let rig = Rig::new("f2-otherpid");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let sha = t.journal.sha256.clone().unwrap();
        std::fs::write(t.dir.join("attempt-1").join(evidence::WRITER), writer_json(999, &sha, t.journal.length.unwrap())).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("different runs")), "{phase:?}");
        // A failed result for another image: held, not retried.
        let rig = Rig::new("f2-otherimage");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        std::fs::write(
            t.dir.join("attempt-1").join(evidence::RESULT),
            result_json(1, "verify", true, true, "failed", &"ab".repeat(32)),
        )
        .unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(phase, Phase::Held { .. }), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
    }

    #[test]
    fn the_digest_comes_from_the_kept_signed_feed_and_the_restore_from_this_updates_own_set() {
        // The journal's digest changed after the handoff: held, nothing flashed again.
        let rig = Rig::new("f2-journal-sha");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM, OK]);
        t.journal.sha256 = Some("cd".repeat(32));
        t.set(Phase::Flashing).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("signed feed")), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
        // A journal naming another backup set: nothing restored.
        let rig = Rig::new("f2-other-set");
        let (hw, mut t, back) = handed_off(&rig, "u1", vec![OK]);
        t.journal.backup = Some(rig.root.join("elsewhere"));
        t.set(Phase::Flashing).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("own")), "{phase:?}");
        assert!(back.km.writes.borrow().is_empty(), "nothing written");
    }

    #[test]
    fn a_hold_is_retried_by_the_owner_from_where_it_was_taken() {
        let rig = Rig::new("f2-retry-held");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        *hw.back.borrow_mut() = None; // late: held
        assert!(matches!(finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap(), Phase::Held { .. }));
        assert_eq!(t.journal.held_from.as_deref(), Some("flashed"));
        *hw.back.borrow_mut() = Some(std::rc::Rc::new(Keyboard::with_token(0x11111111)));
        t.retry_by_owner().unwrap();
        assert_eq!(finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        assert_eq!(hw.flashes.get(), 1, "the retry finishes from the evidence");
    }

    #[test]
    fn update_mode_replaced_before_the_decision_stops_with_nothing_written() {
        let rig = Rig::new("f2-replaced");
        let hw = Hw::good();
        hw.boot_id.set(Some(8));
        let run = rig.run(&Keyboard::new(), &hw, "u1");
        assert!(matches!(&run.outcome, Outcome::Stopped(Phase::Failed { at, .. }) if at == "awaiting-bootloader"), "{:?}", run.outcome);
        assert_eq!(hw.flashes.get(), 0);
        let j = txn::read_journal(&rig.txn("u1")).unwrap();
        assert!(!j.left_in_update_mode, "not provably this keyboard's: the cold exit");
    }

    #[test]
    fn a_resume_at_restoring_checks_the_build_again_and_restores() {
        let rig = Rig::new("f2-restoring");
        let (hw, mut t, back) = handed_off(&rig, "u1", vec![OK]);
        t.set(Phase::Flashed).unwrap();
        t.set(Phase::Restoring).unwrap();
        assert_eq!(finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        assert_eq!(*back.km.keymap.borrow(), *Keyboard::new().km.keymap.borrow());
    }

    #[test]
    fn hc_conns_battery_bytes_give_the_power_and_older_ones_unknown() {
        let mut r = vec![0u8; 32];
        r[31] = 4;
        r[23] = 0x80;
        assert_eq!(power_of(&r), Power::Usb);
        r[23] = 0x01;
        r[24..26].copy_from_slice(&900u16.to_le_bytes());
        assert_eq!(power_of(&r), Power::Battery { level_known: true, cut_latched: false });
        r[23] = 0x11;
        assert_eq!(power_of(&r), Power::Battery { level_known: true, cut_latched: true });
        r[23] = 0x01;
        r[24..26].copy_from_slice(&0xFFFFu16.to_le_bytes());
        assert_eq!(power_of(&r), Power::Battery { level_known: false, cut_latched: false });
        r[23] = 0x00;
        assert_eq!(power_of(&r), Power::Unknown, "neither flag");
        r[23] = 0x80;
        r[31] = 2;
        assert_eq!(power_of(&r), Power::Unknown, "a firmware before the gauge's v3");
    }

    #[test]
    fn a_result_that_contradicts_itself_holds_and_a_refusal_is_never_retried() {
        let rig = Rig::new("f2-contradiction");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![Some((0, "verify", true, true, "failed"))]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("contradicts")), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
        // Refused at its open (another update mode on USB): nothing touched,
        // and never a second attempt.
        let rig = Rig::new("f2-refused");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![Some((2, "open", false, false, "none"))]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Failed { at, .. } if at == "flashing"), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
        // The authorized image at the handoff must be the kept feed's.
        let rig = Rig::new("f2-authorized");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let phase = finish(
            &mut t,
            &hw,
            &test_key::public(),
            Some(&crate::firmware::finish::Authorized { length: 1, sha256: "ab".into(), bootloader_id: 7, at: Duration::from_secs(1000) }),
            false,
            &quick(),
            &mut |_| {},
        ).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("authorized")), "{phase:?}");
    }

    #[test]
    fn the_owners_retry_is_checked_as_recovery_judges_it() {
        let rig = Rig::new("f2-owner-retry");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        *hw.back.borrow_mut() = None;
        assert!(matches!(finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap(), Phase::Held { .. }));
        let lock = txn::try_lock_board(&rig.root.join("own.lock")).unwrap().unwrap();
        let root = rig.root.join("txn");
        // Another update standing refuses it.
        std::fs::create_dir_all(root.join("other")).unwrap();
        std::fs::write(root.join("other").join("journal.json"), "{").unwrap();
        assert!(txn::owner_retry(&root, "u1", &lock).unwrap_err().contains("other updates"));
        std::fs::remove_dir_all(root.join("other")).unwrap();
        // The erase's decision gone: refused.
        std::fs::rename(t.dir.join("decision"), t.dir.join("decision.away")).unwrap();
        assert!(txn::owner_retry(&root, "u1", &lock).is_err());
        std::fs::rename(t.dir.join("decision.away"), t.dir.join("decision")).unwrap();
        let mut t2 = txn::owner_retry(&root, "u1", &lock).unwrap();
        assert!(matches!(t2.journal.phase, Phase::Held { .. }), "checked, not reopened: the caller marks the account first");
        t2.retry_by_owner().unwrap();
        assert_eq!(t2.journal.phase, Phase::Flashed);
    }

    #[test]
    fn only_the_boards_own_failure_after_the_erase_flashes_again() {
        // The host's failure at the open, or the handshake's, before the
        // erase: untouched, never a second attempt.
        let rig = Rig::new("f2-untouched-init");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![Some((1, "init", false, false, "none")), OK]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Failed { at, .. } if at == "flashing"), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
        // Results the protocol can't produce hold, never flash again.
        for (step, what) in [
            (Some((1, "done", true, true, "none")), "exit 1 done"),
            (Some((1, "erase", false, false, "none")), "an erase that didn't start"),
            (Some((1, "program", true, true, "none")), "programmed at the program stage"),
            (Some((1, "verify", true, true, "ok")), "exit 1 with the checksum OK"),
            (Some((2, "erase", true, false, "none")), "a refusal after the erase began"),
        ] {
            let rig = Rig::new("f2-impossible");
            let (hw, mut t, _) = handed_off(&rig, "u1", vec![step, OK]);
            let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
            assert!(matches!(&phase, Phase::Held { why } if why.contains("contradicts")), "{what}: {phase:?}");
            assert_eq!(hw.flashes.get(), 1, "{what}");
        }
        // The board's own failure while programming: once more.
        let rig = Rig::new("f2-program-fail");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![Some((1, "program", true, false, "none")), OK]);
        let a = live(&t, &hw);
        assert_eq!(finish(&mut t, &hw, &test_key::public(), Some(&a), false, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        assert_eq!(hw.flashes.get(), 2);
    }

    #[test]
    fn every_attempt_is_tied_to_the_device_authorized() {
        use crate::firmware::evidence;
        let rig = Rig::new("f2-foreign-device");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let w = t.dir.join("attempt-1").join(evidence::WRITER);
        let text = std::fs::read_to_string(&w).unwrap().replace("\"registry_id\": 7", "\"registry_id\": 8");
        std::fs::write(&w, text).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("update-mode device 8")), "{phase:?}");
        // A journal naming another device than the live handoff's: held.
        let rig = Rig::new("f2-journal-device");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        t.journal.bootloader_id = Some(9);
        let a = crate::firmware::finish::Authorized {
            length: t.journal.length.unwrap(),
            sha256: t.journal.sha256.clone().unwrap(),
            bootloader_id: 7,
            at: Duration::from_secs(1000),
        };
        let phase = finish(&mut t, &hw, &test_key::public(), Some(&a), false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("authorized at the handoff")), "{phase:?}");
    }

    #[test]
    fn the_live_caller_waits_for_the_exit_it_reaped_and_it_must_agree() {
        use crate::firmware::evidence;
        use crate::firmware::finish::Reaped;
        // The result says done, the writer's gone, and no exit was ever
        // recorded: the live caller waits its grace, then the result, the
        // authority, stands alone.
        let rig = Rig::new("f2-no-exit");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let a1 = t.dir.join("attempt-1");
        std::fs::remove_file(a1.join(evidence::EXIT)).unwrap();
        hw.reaped.borrow_mut().insert(a1.clone(), Reaped::Running);
        assert_eq!(finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        // Killed by a signal after its result: held.
        let rig = Rig::new("f2-signal");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        std::fs::write(t.dir.join("attempt-1").join(evidence::EXIT), "signal\n").unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("process exited signal")), "{phase:?}");
        // The signal held only in memory (its record couldn't be written):
        // the same agent's Try Again still sees it (F2's third verify, 3).
        let rig = Rig::new("f2-signal-memory");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let a1 = t.dir.join("attempt-1");
        std::fs::remove_file(a1.join(evidence::EXIT)).unwrap();
        hw.reaped.borrow_mut().insert(a1.clone(), Reaped::Exited("signal".into()));
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { .. }), "{phase:?}");
        t.retry_by_owner().unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("process exited signal")), "{phase:?}");
        // Another process's flasher (a restart since): the result stands.
        let rig = Rig::new("f2-resumed-no-exit");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        std::fs::remove_file(t.dir.join("attempt-1").join(evidence::EXIT)).unwrap();
        hw.reaped.borrow_mut().clear();
        assert_eq!(finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        // An unreadable record holds.
        let rig = Rig::new("f2-exit-dir");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let e = t.dir.join("attempt-1").join(evidence::EXIT);
        std::fs::remove_file(&e).unwrap();
        std::fs::create_dir(&e).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("unreadable")), "{phase:?}");
    }

    #[test]
    fn a_lost_transfer_after_the_erase_began_holds_and_never_flashes_again() {
        use crate::firmware::evidence;
        for (stage, programmed, checksum) in [("erase", false, "none"), ("program", false, "none"), ("verify", true, "none")] {
            let rig = Rig::new(&format!("f2-transport-{stage}"));
            let (hw, mut t, _) = handed_off(&rig, "u1", vec![Some((1, stage, true, programmed, checksum)), OK]);
            let r = t.dir.join("attempt-1").join(evidence::RESULT);
            std::fs::write(&r, std::fs::read_to_string(&r).unwrap().replace("\"cause\": \"board\"", "\"cause\": \"transport\"")).unwrap();
            let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
            assert!(matches!(&phase, Phase::Held { why } if why.contains("lost its connection")), "{stage}: {phase:?}");
            assert_eq!(hw.flashes.get(), 1, "{stage}");
        }
    }

    #[test]
    fn more_attempts_than_two_hold() {
        let rig = Rig::new("f2-three");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        t.journal.attempts = 3;
        let phase = finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("at most 2")), "{phase:?}");
    }

    #[test]
    fn a_contradicted_end_is_never_proved_untouched() {
        // Cancelled, with an attempt directory beside it: recovery blocks it,
        // so nothing may send its keyboard back.
        let rig = Rig::new("f2-cancel-contradicted");
        let hw = Hw { cancel_in: Some(rig.txn("c1")), ..Hw::good() };
        assert_eq!(rig.run(&Keyboard::new(), &hw, "c1").outcome, Outcome::Stopped(Phase::Cancelled));
        let dir = rig.txn("c1");
        assert!(txn::ended_untouched(&dir).is_ok(), "an honest cancel is untouched");
        std::fs::create_dir(dir.join("attempt-1")).unwrap();
        assert!(txn::ended_untouched(&dir).is_err(), "contradicted: blocked, never sent back");
        // A failure whose attempt began the erase isn't untouched.
        let rig = Rig::new("f2-failed-erased");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![NOT_OPENED]);
        finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(txn::ended_untouched(&t.dir).is_ok());
        let r = t.dir.join("attempt-1").join(crate::firmware::evidence::RESULT);
        std::fs::write(&r, std::fs::read_to_string(&r).unwrap().replace("\"erase_started\": false", "\"erase_started\": true")).unwrap();
        assert!(txn::ended_untouched(&t.dir).is_err());
    }

    #[test]
    fn a_backup_that_wont_restore_stops_before_the_erase() {
        // The published keymap shortened while the keyboard waited in update
        // mode: the set is read back at the decision, and nothing is erased.
        let rig = Rig::new("f2-backup-broken");
        let hw = Hw { break_backup_in: Some(rig.txn("b1")), ..Hw::good() };
        let run = rig.run(&Keyboard::new(), &hw, "b1");
        assert!(matches!(&run.outcome, Outcome::Stopped(Phase::Failed { at, why }) if at == "awaiting-bootloader" && why.contains("can't be restored")), "{:?}", run.outcome);
        assert_eq!(hw.flashes.get(), 0, "nothing erased");
        let j = txn::read_journal(&rig.txn("b1")).unwrap();
        assert!(j.left_in_update_mode, "its own update mode, sent back");
        assert!(txn::ended_untouched(&rig.txn("b1")).is_ok());
    }

    #[test]
    fn a_contradictory_exit_one_coordinator_saw_binds_the_next() {
        use crate::firmware::evidence;
        use crate::firmware::finish::Reaped;
        // The live agent reaped a signal it couldn't record beside the
        // evidence; it holds, and the journal keeps what it saw.
        let rig = Rig::new("f2-exit-binds");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let a1 = t.dir.join("attempt-1");
        std::fs::remove_file(a1.join(evidence::EXIT)).unwrap();
        hw.reaped.borrow_mut().insert(a1.clone(), Reaped::Exited("signal".into()));
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { .. }), "{phase:?}");
        assert_eq!(txn::read_journal(&t.dir).unwrap().exits.get(&1).map(String::as_str), Some("signal"));
        // Another coordinator (a restart, or the CLI) has no memory of it:
        // the owner's retry still holds on the journal's record.
        hw.reaped.borrow_mut().clear();
        let mut t = Txn { dir: t.dir.clone(), journal: txn::read_journal(&t.dir).unwrap() };
        t.retry_by_owner().unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("process exited signal")), "{phase:?}");
    }

    #[test]
    fn a_reply_to_another_command_is_never_the_boards_failure() {
        use crate::firmware::evidence;
        let rig = Rig::new("f2-unrelated");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![Some((1, "erase", true, false, "none")), OK]);
        let r = t.dir.join("attempt-1").join(evidence::RESULT);
        std::fs::write(&r, std::fs::read_to_string(&r).unwrap().replace("\"cause\": \"board\"", "\"cause\": \"unrelated\"")).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { .. }), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
    }

    #[test]
    fn a_keymap_retry_never_writes_to_a_replacement_keyboard() {
        // The returned keyboard reads as entry 1; its keymap write fails at
        // the transport; at the reopen, another keyboard (entry 2) is there.
        let rig = Rig::new("f2-replacement");
        let (hw, mut t, back) = handed_off(&rig, "u1", vec![OK]);
        back.keymap_fails.set(true);
        hw.kb_ids.borrow_mut().extend([1, 2]);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Failed { at, why } if at == "restoring" && why.contains("another keyboard")), "{phase:?}");
        // The same keyboard at the reopen: the retry goes on.
        let rig = Rig::new("f2-same-keyboard");
        let (hw, mut t, back) = handed_off(&rig, "u1", vec![OK]);
        back.keymap_fails.set(true);
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Failed { at, why } if at == "restoring" && why.contains("3 attempts")), "{phase:?}");
    }

    /// The live caller's authorization for `t`, at the fake's clock now.
    fn live(t: &Txn, hw: &Hw) -> crate::firmware::finish::Authorized {
        crate::firmware::finish::Authorized {
            length: t.journal.length.unwrap(),
            sha256: t.journal.sha256.clone().unwrap(),
            bootloader_id: 7,
            at: hw.now.get(),
        }
    }

    #[test]
    fn a_second_erase_only_soon_after_the_authorization() {
        // Soon: the retry runs.
        let rig = Rig::new("f2-window-soon");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM, OK]);
        let a = live(&t, &hw);
        assert_eq!(finish(&mut t, &hw, &test_key::public(), Some(&a), false, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        assert_eq!(hw.flashes.get(), 2);
        // The Mac slept past the window: the power can't vouch; held.
        let rig = Rig::new("f2-window-slept");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM, OK]);
        let a = live(&t, &hw);
        hw.now.set(hw.now.get() + crate::firmware::finish::RETRY_WINDOW);
        let phase = finish(&mut t, &hw, &test_key::public(), Some(&a), false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { .. }), "{phase:?}");
        assert_eq!(hw.flashes.get(), 1);
    }

    #[test]
    fn a_test_attempt_is_never_a_flash() {
        use crate::firmware::evidence;
        let rig = Rig::new("f2-test-flip");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![OK]);
        let w = t.dir.join("attempt-1").join(evidence::WRITER);
        let text = std::fs::read_to_string(&w).unwrap().replace("\"registry_id\": 7,", "\"registry_id\": 7,\n  \"test_flip\": 4096,");
        std::fs::write(&w, text).unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, false, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Held { why } if why.contains("test attempt")), "{phase:?}");
    }

    #[test]
    fn a_flasher_that_never_started_fails_and_sends_the_keyboard_back() {
        let rig = Rig::new("f2-not-started");
        let hw = Hw::good();
        hw.start_fails.set(true);
        let run = rig.run(&Keyboard::new(), &hw, "n1");
        assert!(matches!(&run.outcome, Outcome::Stopped(Phase::Failed { at, why }) if at == "flashing" && why.contains("never started")), "{:?}", run.outcome);
        let j = txn::read_journal(&rig.txn("n1")).unwrap();
        assert!(j.left_in_update_mode);
        assert!(txn::ended_untouched(&rig.txn("n1")).is_ok(), "nothing ran: provably untouched");
    }

    #[test]
    fn every_erase_carries_the_power_readings_window() {
        // The first attempt's deadline: the reading's time plus the window.
        let rig = Rig::new("f2-not-after");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![BAD_SUM, OK]);
        let want = Duration::from_secs(995) + crate::firmware::finish::RETRY_WINDOW;
        assert_eq!(hw.not_after.borrow().as_slice(), &[want]);
        // The retry's, the same: one reading, one window.
        let a = crate::firmware::finish::Authorized { at: Duration::from_secs(995), ..live(&t, &hw) };
        assert_eq!(finish(&mut t, &hw, &test_key::public(), Some(&a), false, &quick(), &mut |_| {}).unwrap(), Phase::Done);
        assert_eq!(hw.not_after.borrow().as_slice(), &[want, want]);
    }

    #[test]
    fn a_never_started_attempt_found_by_recovery_fails_and_sends_back() {
        use crate::firmware::evidence;
        // The coordinator recorded not-started and died before journaling
        // the failure: the journal still says flashing.
        let rig = Rig::new("f2-not-started-recovery");
        let (hw, mut t, _) = handed_off(&rig, "u1", vec![]);
        let a1 = t.dir.join("attempt-1");
        let _ = std::fs::remove_file(a1.join(evidence::WRITER));
        std::fs::write(a1.join(evidence::NOT_STARTED), "the spawn failed\n").unwrap();
        let phase = finish(&mut t, &hw, &test_key::public(), None, true, &quick(), &mut |_| {}).unwrap();
        assert!(matches!(&phase, Phase::Failed { at, why } if at == "flashing" && why.contains("never started")), "{phase:?}");
        assert!(t.journal.left_in_update_mode, "the same device alone there: sent back");
        assert!(txn::ended_untouched(&t.dir).is_ok());
    }

    #[test]
    fn a_request_that_arrived_while_another_ran_is_busy() {
        let rig = Rig::new("f2-arrived");
        let (_hw, t, _) = handed_off(&rig, "u1", vec![OK]);
        let root = rig.root.join("txn");
        let claimed = t.journal.claimed_ns.expect("claimed");
        // While it runs (not ended): busy.
        assert_eq!(txn::arrived_during(&root, "b1", claimed + 1).unwrap(), Some("u1".to_string()));
        // Before it, but picked up after it began: busy too, since it ran
        // between that arrival and this claim (F2's fourteenth verify, 2).
        assert_eq!(txn::arrived_during(&root, "b1", claimed - 1).unwrap(), Some("u1".to_string()));
        // Its own ID: never its own blocker.
        assert_eq!(txn::arrived_during(&root, "u1", claimed + 1).unwrap(), None);
        // Once ended: busy only up to its end.
        let mut t = Txn { dir: t.dir.clone(), journal: txn::read_journal(&t.dir).unwrap() };
        t.set(Phase::Done).unwrap();
        let ended = t.journal.ended_ns.expect("ended");
        assert_eq!(txn::arrived_during(&root, "b1", ended).unwrap(), Some("u1".to_string()));
        assert_eq!(txn::arrived_during(&root, "b1", ended + 1).unwrap(), None);
    }

    #[test]
    fn a_claim_that_never_journaled_still_counts_for_busy_and_a_reopening_keeps_its_runs() {
        let rig = Rig::new("f2-arrived-unjournaled");
        let root = rig.root.join("txn");
        std::fs::create_dir_all(&root).unwrap();
        // A claim whose coordinator died before its journal.
        let before = txn::wall_ns();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::create_dir(root.join("x1")).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let during = txn::wall_ns();
        assert_eq!(txn::arrived_during(&root, "b1", during).unwrap(), Some("x1".to_string()), "unmarked: still running");
        assert_eq!(txn::arrived_during(&root, "b1", before).unwrap(), Some("x1".to_string()), "it began after, and ran before this claim");
        // The owner's Cancel before any claim (it made the directory and
        // says so): not a run, and recovery reads it as a bare claim.
        std::fs::create_dir(root.join("c1")).unwrap();
        std::fs::write(root.join("c1").join(txn::OWNER_CANCEL), "ak820 firmware cancel\n").unwrap();
        txn::decide(&root.join("c1"), Decision::Cancel).unwrap();
        std::fs::remove_dir_all(root.join("x1")).unwrap();
        assert_eq!(txn::arrived_during(&root, "b1", txn::wall_ns()).unwrap(), None);
        assert!(format!("{:?}", txn::classify(&root.join("c1")).unwrap()).starts_with("Unjournaled"), "not blocked by its marker");
        // A Cancel beside a claim the agent made and never journaled (no
        // marker): that claim ran.
        std::fs::create_dir(root.join("a1")).unwrap();
        txn::decide(&root.join("a1"), Decision::Cancel).unwrap();
        assert_eq!(txn::arrived_during(&root, "b1", txn::wall_ns()).unwrap(), Some("a1".to_string()));

        // A run, ended, then reopened (Restore Again): the idle gap between
        // isn't a run; both runs are.
        let rig = Rig::new("f2-arrived-reopen");
        let (_hw, t, _) = handed_off(&rig, "u1", vec![OK]);
        let root = rig.root.join("txn");
        let mut t = Txn { dir: t.dir.clone(), journal: txn::read_journal(&t.dir).unwrap() };
        let first = t.journal.claimed_ns.unwrap();
        t.set(Phase::Failed { at: "restoring".into(), why: "x".into() }).unwrap();
        let ended = t.journal.ended_ns.unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let gap = txn::wall_ns();
        std::thread::sleep(Duration::from_millis(20));
        t.set(Phase::Restoring).unwrap();
        assert_eq!(t.journal.earlier_runs, vec![(first, ended)]);
        assert_eq!(txn::arrived_during(&root, "b1", first + 1).unwrap(), Some("u1".to_string()), "the first run");
        assert_eq!(txn::arrived_during(&root, "b1", gap).unwrap(), Some("u1".to_string()), "the idle gap, picked up after the second run began");
        assert_eq!(txn::arrived_during(&root, "b1", txn::wall_ns()).unwrap(), Some("u1".to_string()), "the second run");
    }

    #[test]
    fn an_end_is_stamped_after_its_publication_and_a_stop_between_falls_back_to_the_journal() {
        let rig = Rig::new("f2-end-stamp");
        let (_hw, t, _) = handed_off(&rig, "u1", vec![OK]);
        let root = rig.root.join("txn");
        let mut t = Txn { dir: t.dir.clone(), journal: txn::read_journal(&t.dir).unwrap() };
        let before_end = txn::wall_ns();
        t.set(Phase::Cancelled).unwrap();
        let ended = t.journal.ended_ns.expect("stamped");
        // (Not a proof of the order: both orders pass this; the order is the
        // code's, and the fallback below covers a stop between.)
        assert!(ended >= before_end);
        assert_eq!(txn::read_journal(&t.dir).unwrap().ended_ns, Some(ended), "and published");
        // A stop between the two writes: finished, no stamp; the journal's
        // own change time is the end.
        let mut j = txn::read_journal(&t.dir).unwrap();
        j.ended_ns = None;
        txn::write_journal(&t.dir, &j).unwrap();
        let published = txn::changed_ns(&t.dir.join("journal.json")).unwrap();
        assert_eq!(txn::arrived_during(&root, "b1", published).unwrap(), Some("u1".to_string()));
        assert_eq!(txn::arrived_during(&root, "b1", published + 1).unwrap(), None);
        // Reopened from there (Restore Again): the unstamped run is kept with
        // its publication as its end, so the idle gap stays idle.
        let first = j.claimed_ns.unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let gap = txn::wall_ns();
        std::thread::sleep(Duration::from_millis(20));
        let mut t = Txn { dir: t.dir.clone(), journal: j };
        t.set(Phase::Restoring).unwrap();
        assert_eq!(t.journal.earlier_runs, vec![(first, published)]);
        assert_eq!(txn::arrived_during(&root, "b1", gap).unwrap(), Some("u1".to_string()), "the idle gap, picked up after the second run began");
        assert_eq!(txn::arrived_during(&root, "b1", txn::wall_ns()).unwrap(), Some("u1".to_string()), "the new run");
    }

    #[test]
    fn a_restore_again_is_refused_once_a_later_update_flashed_the_keyboard() {
        let rig = Rig::new("f2-superseded");
        let (_hw, t, _) = handed_off(&rig, "u1", vec![OK]);
        let root = rig.root.join("txn");
        let mut t = Txn { dir: t.dir.clone(), journal: txn::read_journal(&t.dir).unwrap() };
        t.set(Phase::Failed { at: "restoring".into(), why: "x".into() }).unwrap();
        assert_eq!(txn::superseded_by(&root, "u1").unwrap(), None, "nothing later");
        // A later update that flashed (an attempt): this one's backup is older.
        std::thread::sleep(Duration::from_millis(20));
        let mut later = request("u2");
        later.image = rig.root.join("image.bin");
        let txn::Claim::New(mut t2) = txn::claim(&root, later, &|| 1_000, None).unwrap() else { panic!() };
        assert_eq!(txn::superseded_by(&root, "u1").unwrap(), None, "a later claim that flashed nothing");
        t2.journal.attempts = 1;
        t2.set(Phase::Done).unwrap();
        assert_eq!(txn::superseded_by(&root, "u1").unwrap(), Some("u2".to_string()));
        assert_eq!(txn::superseded_by(&root, "u2").unwrap(), None, "the later one isn't superseded by the earlier");
    }
}
