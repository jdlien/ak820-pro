//! The Mac's hardware for a firmware update (F2 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): the devices from the registry (nothing
//! opened, no HID enumeration), the power and a dev build's jump over the
//! board's own handle, our `sonixflasher` fork started in its own session, its
//! liveness by PID and start time, and the keyboard's return.
//!
//! Every board open here runs under the update's exclusive board lock, which
//! this process holds (`radio_lock`'s `Own`).

use std::cell::Cell;
use std::fs::File;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::firmware::evidence;
use crate::firmware::finish::{Finish, Liveness};
use crate::firmware::pipeline::{self, BootloaderSeen, Hardware, Jump, Power, POWER_FRESH};
use crate::firmware::txn::{self, Decision};

use super::device::{self, Device};
use super::discovery::{usb_devices, usb_locations};

/// The flasher fork's version this agent drives (`--registry-id` and the
/// strict open arrived in it): an older fork is refused.
pub const FLASHER_VERSION: &str = "2.0.8-ak820pro.10";

pub const SONIX_VID: i64 = 0x0C45;
/// How long update mode may take to appear after the keyboard leaves USB.
pub const LEFT_GAP: Duration = Duration::from_secs(10);
pub const BOOTLOADER_PID: i64 = 0x7140;
const KEYBOARD_VID: i64 = crate::hid::VID as i64;
const KEYBOARD_PID: i64 = crate::hid::PID as i64;

extern "C" {
    fn clock_gettime_nsec_np(clock_id: u32) -> u64;
    fn setsid() -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut std::ffi::c_void, size: i32) -> i32;
}

const PROC_PIDTBSDINFO: i32 = 3;
/// `<time.h>`'s `_CLOCK_MONOTONIC` on Darwin: it keeps counting while the Mac
/// sleeps (Rust's `Instant` here is `CLOCK_UPTIME_RAW`, which stops).
const CLOCK_MONOTONIC: u32 = 6;

/// Now, on a clock that counts through sleep: the continuity window and the
/// power reading's age can't be stretched by a sleeping Mac (F2's fourth
/// verify, 1).
pub fn awake_or_asleep() -> Duration {
    Duration::from_nanos(unsafe { clock_gettime_nsec_np(CLOCK_MONOTONIC) })
}

/// `<sys/proc_info.h>`'s `struct proc_bsdinfo`.
#[repr(C)]
struct ProcBsdInfo {
    flags: u32,
    status: u32,
    xstatus: u32,
    pid: u32,
    ppid: u32,
    uid: u32,
    gid: u32,
    ruid: u32,
    rgid: u32,
    svuid: u32,
    svgid: u32,
    rfu_1: u32,
    comm: [u8; 16],
    name: [u8; 32],
    nfiles: u32,
    pgid: u32,
    pjobc: u32,
    e_tdev: u32,
    e_tpgid: u32,
    nice: i32,
    start_tvsec: u64,
    start_tvusec: u64,
}

/// `<sys/proc.h>`'s SZOMB: exited, not yet reaped.
const SZOMB: u32 = 5;

/// A process's start time (seconds, microseconds) as the kernel keeps it
/// (the flasher writes its own into `writer.json` from the same record), and
/// whether it's a zombie.
pub fn proc_record(pid: i32) -> Result<((i64, i64), bool), Option<i32>> {
    let mut info = std::mem::MaybeUninit::<ProcBsdInfo>::zeroed();
    let size = std::mem::size_of::<ProcBsdInfo>() as i32;
    let n = unsafe { proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    if n != size {
        return Err(std::io::Error::last_os_error().raw_os_error());
    }
    let info = unsafe { info.assume_init() };
    Ok(((info.start_tvsec as i64, info.start_tvusec as i64), info.status == SZOMB))
}

pub fn start_time(pid: i32) -> Option<(i64, i64)> {
    proc_record(pid).ok().map(|(t, _)| t)
}

/// A writer by its PID and start time: alive, dead (gone, a zombie, or
/// another process under the PID), or not to be told.
pub fn liveness(pid: i32, start: (i64, i64)) -> Liveness {
    if pid <= 0 || start.0 <= 0 {
        return Liveness::Unknown;
    }
    let exists = unsafe { kill(pid, 0) } == 0;
    let errno = std::io::Error::last_os_error().raw_os_error();
    if !exists && errno == Some(3) {
        return Liveness::Dead; // ESRCH
    }
    if !exists && errno != Some(1) {
        return Liveness::Unknown; // not EPERM: can't tell
    }
    match proc_record(pid) {
        Ok((_, true)) => Liveness::Dead,
        Ok((t, false)) if t == start => Liveness::Alive,
        Ok(_) => Liveness::Dead, // another process under the PID
        // A zombie still answers kill(0), and its record is gone (ESRCH).
        Err(Some(3)) => Liveness::Dead,
        Err(_) => Liveness::Unknown,
    }
}

/// The keyboards (`0C45:8009`) and update modes (`0C45:7140`) on USB, by
/// location.
pub fn usb_now() -> Result<(Vec<String>, Vec<String>), String> {
    let s = |v: Vec<i64>| v.into_iter().map(|l| l.to_string()).collect::<Vec<_>>();
    Ok((s(usb_locations(KEYBOARD_VID, KEYBOARD_PID)?), s(usb_locations(SONIX_VID, BOOTLOADER_PID)?)))
}

/// One look at the registry: the keyboards' locations, and every update
/// mode with its registry ID.
pub struct UsbSnapshot {
    /// Each keyboard's location and registry entry ID.
    pub keyboards: Vec<(String, u64)>,
    pub bootloaders: Vec<(String, u64)>,
}

impl UsbSnapshot {
    pub fn now() -> Result<UsbSnapshot, String> {
        Ok(UsbSnapshot {
            keyboards: usb_devices(KEYBOARD_VID, KEYBOARD_PID)?.into_iter().map(|(l, id)| (l.to_string(), id)).collect(),
            bootloaders: usb_devices(SONIX_VID, BOOTLOADER_PID)?.into_iter().map(|(l, id)| (l.to_string(), id)).collect(),
        })
    }

    /// Update mode alone at `location`: exactly one on USB, there, and no
    /// keyboard. Its registry ID.
    pub fn alone_at(&self, location: &str) -> Option<u64> {
        match self.bootloaders.as_slice() {
            [(l, id)] if self.keyboards.is_empty() && l == location => Some(*id),
            _ => None,
        }
    }
}

/// The registry ID of update mode at `location` when it is alone.
pub fn bootloader_alone_at(location: &str) -> Result<Option<u64>, String> {
    Ok(UsbSnapshot::now()?.alone_at(location))
}

/// The owner's words for update mode, for the firmware the keyboard runs:
/// v0.6.0 and later have Bootloader under Diagnostics, v0.2.0 to v0.5.0 at
/// the top of the menu's second page, anything else Fn+Esc alone.
pub fn update_mode_prompt(source_tag: Option<&str>) -> String {
    let v = source_tag.and_then(|t| {
        let mut p = t.trim_start_matches('v').split('.').map(|x| x.parse::<u32>().ok());
        Some((p.next()??, p.next()??, p.next()??))
    });
    let menu = match v {
        Some(v) if v >= (0, 6, 0) => Some("or press Fn and click the knob, then choose Diagnostics > Bootloader"),
        Some(v) if v >= (0, 2, 0) => Some("or press Fn and click the knob, then choose Bootloader at the top of the menu's second page"),
        _ => None,
    };
    let how = match menu {
        Some(m) => format!("press Fn+Esc, {m}"),
        None => "press Fn+Esc".into(),
    };
    format!("Put the keyboard in update mode: {how}. The keyboard will look off until the update finishes.")
}

pub struct MacHw<'a> {
    /// The board's QMK handle: the power, and a dev build's jump (none on a
    /// resume, where neither is asked for).
    pub board: Option<&'a Device>,
    /// Our fork's `sonixflasher`.
    pub flasher: PathBuf,
    /// The transaction's directory, for the owner's Cancel during the wait.
    pub txn_dir: Option<PathBuf>,
    /// Progress for the window or the terminal.
    pub say: &'a dyn Fn(&str),
    /// The words for update mode, for the firmware the keyboard runs.
    pub prompt: String,
    /// The board's handle is gone (it left for update mode).
    pub left: Cell<bool>,
    /// The F2 gate's forced checksum failure on this update's first attempt
    /// (a debug build's `--test-flip` only).
    pub test_flip: bool,
}

impl MacHw<'_> {
    fn cancelled(&self) -> bool {
        self.txn_dir.as_deref().is_some_and(|d| matches!(txn::decision(d), Ok(Some(Decision::Cancel))))
    }

    fn manual_prompt(&self) {
        (self.say)(&self.prompt);
    }
}

impl Hardware for MacHw<'_> {
    fn devices(&self) -> Result<(usize, usize), String> {
        let (k, b) = usb_now()?;
        Ok((k.len(), b.len()))
    }

    fn power(&self) -> Power {
        match self.board {
            Some(b) if !self.left.get() => pipeline::read_power(b),
            _ => Power::Unknown,
        }
    }

    fn await_bootloader(&self, location: &str, deadline: Instant) -> Result<BootloaderSeen, String> {
        // The deadline on the clock that counts sleep, from the wait's entry:
        // a sleep anywhere in it (the BUSY retries included) uses it up
        // (F2's thirteenth verify, 2).
        let ends_at = awake_or_asleep() + deadline.saturating_duration_since(Instant::now());
        let Some(board) = self.board else { return Err("no keyboard handle to ask for update mode".into()) };
        // The source keyboard by its registry entry: only it, seen at its
        // location, keeps the continuity window open (F2's fourth verify, 1).
        let source = match UsbSnapshot::now()?.keyboards.as_slice() {
            [(l, id)] if l == location => *id,
            other => return Err(format!("the keyboard isn't alone at its location: {other:?}")),
        };
        // The BUSY minute on the clock that counts sleep.
        let busy_until = awake_or_asleep() + Duration::from_secs(60);
        let mut prompted = false;
        // Update mode may be on its way without a prompt: the owner's own
        // Fn+Esc in the BUSY wait, seen or not to be told apart.
        let mut leaving = false;
        let mut asked = false;
        let mut sent = false;
        // The power reading and its time, on the clock that counts sleep.
        // Unknown until the first reading (the loop's first pass always
        // takes one: the early way out is only on a retry).
        let (mut power, mut read_at) = (Power::Unknown, Duration::ZERO);
        // The last time the board itself answered, or its registry entry was
        // seen at its location: the continuity window runs from there, and
        // nothing else moves it (F2's fifth verify, 1).
        let mut keyboard_seen: Option<Duration> = Some(awake_or_asleep());
        // A jump needs room after it to be seen: one sent at the deadline
        // would leave an intact keyboard in update mode, timed out.
        let room = Duration::from_secs(30);
        let stop_now = || -> Option<String> {
            if self.cancelled() {
                Some("cancelled".into())
            } else if awake_or_asleep() + room >= ends_at {
                Some("no time left to ask for update mode".into())
            } else {
                None
            }
        };
        // On a retry (after a BUSY answer), the keyboard may be leaving on
        // the owner's own Fn+Esc, its splash still on USB: every stop and
        // every unanswered reading from there goes to the watch for update
        // mode (its grace, its retried looks), never a return that leaves it
        // unseen (F2's fourteenth to seventeenth verifies).
        loop {
            if let Some(why) = stop_now() {
                // After a BUSY answer the owner may have pressed Fn+Esc, its
                // splash still on USB: the watch's grace, whatever USB shows
                // now (F2's sixteenth verify, 4).
                if asked {
                    leaving = true;
                    // Stopped: no prompt for Fn+Esc from here.
                    prompted = true;
                    break;
                }
                return Err(why);
            }
            // The power, read and admitted immediately before every jump:
            // nothing leaves QMK on a reserve or an unknown supply. A reading
            // is the board answering: a positive sighting.
            // Timed from before the exchange: a reply that waited out a
            // sleep is as old as the request (F2's sixth verify, 3).
            let before = awake_or_asleep();
            let reading = self.power();
            // No answer on a retry, and the keyboard gone from its location:
            // the owner's own Fn+Esc in the BUSY wait. Watched for as update
            // mode, with the reading before it, never left unseen (F2's
            // fourteenth verify, 4).
            // The failed reading stands (Unknown): whatever is found next is
            // refused and sent back, never erased on the reading before it
            // (F2's fifteenth verify, 1).
            power = reading;
            read_at = before;
            // No answer on a retry: the keyboard may be in its Fn+Esc splash,
            // still listed on USB. The watch, whatever USB shows (F2's
            // seventeenth verify, 4).
            if asked && matches!(power, Power::Unknown) {
                leaving = true;
                break;
            }
            if !matches!(power, Power::Unknown) {
                keyboard_seen = Some(read_at);
            }
            if asked && awake_or_asleep() >= busy_until {
                // Busy to the end of its minute: the owner's turn, no more
                // jumps; never after a Cancel.
                if stop_now().is_some() {
                    // Stopped after a BUSY answer: the watch's grace, no
                    // prompt (F2's seventeenth verify, 4).
                    leaving = true;
                    prompted = true;
                    break;
                }
                self.manual_prompt();
                prompted = true;
                break;
            }
            power.admitted()?;
            let retry = asked;
            asked = true;
            // Permission checked again at the write itself, after the queue's
            // drain: a Cancel, the deadline, or the BUSY minute's end that
            // came meanwhile sends nothing (F2's verifies, 8 and 6).
            // The power reading must still be fresh at the write, on the
            // clock that counts sleep.
            let may_send = || {
                stop_now().is_none()
                    && !(retry && awake_or_asleep() >= busy_until)
                    && awake_or_asleep().saturating_sub(read_at) < Duration::from_secs(10)
            };
            match pipeline::request_bootloader(board, may_send) {
                Jump::Jumped => {
                    // Sent: no answer is no sighting; the window runs on from
                    // the last real one.
                    sent = true;
                    (self.say)("asked the keyboard to enter update mode");
                    break;
                }
                Jump::Withheld => {
                    if let Some(why) = stop_now() {
                        if retry {
                            leaving = true;
                            prompted = true;
                            break;
                        }
                        return Err(why);
                    }
                    self.manual_prompt();
                    prompted = true;
                    break;
                }
                Jump::Busy(why) if awake_or_asleep() < busy_until => {
                    keyboard_seen = Some(awake_or_asleep());
                    let why = if why == 1 { "a key moved in the last 2 s" } else { "Bluetooth key releases not yet delivered" };
                    (self.say)(&format!("the keyboard is busy ({why}): asking again"));
                    std::thread::sleep(Duration::from_secs(2).min(busy_until.saturating_sub(awake_or_asleep())));
                }
                Jump::Unhandled | Jump::Busy(_) | Jump::Failed(_) => {
                    if let Some(why) = stop_now() {
                        if retry {
                            leaving = true;
                            prompted = true;
                            break;
                        }
                        return Err(why);
                    }
                    self.manual_prompt();
                    prompted = true;
                    break;
                }
            }
        }
        let jumped_at = Instant::now();
        // When the wait was first told to end (a Cancel, or its deadline);
        // and since when the USB look has failed.
        let mut stop_seen: Option<Instant> = None;
        let mut failing_since: Option<Instant> = None;
        // Update mode on its way may still be seen for this long after the
        // wait is told to end: its device recorded, the keyboard sent back
        // (F2's ninth to eleventh verifies).
        const GRACE: Duration = Duration::from_secs(15);
        // Since when a look has shown update mode beside the source keyboard
        // still listed (one keyboard between modes, seen in both).
        let mut mixed_since: Option<Instant> = None;
        loop {
            // One snapshot: the count and the IDs from the same look. A look
            // that fails is tried again for a few seconds; nothing is
            // decided on it (F2's eleventh verify, 4).
            let snap = match UsbSnapshot::now() {
                Ok(s) => {
                    failing_since = None;
                    s
                }
                Err(e) => {
                    let since = *failing_since.get_or_insert_with(Instant::now);
                    let ending = stop_seen.is_some_and(|s| s.elapsed() > GRACE);
                    if since.elapsed() > Duration::from_secs(5) || ending {
                        return Err(format!(
                            "the USB devices: {e}; if the keyboard looks off, it's in update mode: the slider to the cable, unplug for 10 s"
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
            };
            // Past the deadline, judged once the look is complete (F2's
            // twelfth verify, 2).
            let past = awake_or_asleep() >= ends_at;
            let keyboards = &snap.keyboards;
            let source_here = keyboards.iter().any(|(l, id)| l == location && *id == source);
            // Another keyboard at its location: not this one, whatever comes
            // next (F2's fifth verify, 1).
            if keyboards.iter().any(|(l, id)| l == location && *id != source) {
                return Err("another keyboard appeared at the keyboard's USB location: nothing was written; start the update again".into());
            }
            if source_here {
                keyboard_seen = Some(awake_or_asleep());
            }
            let gap = keyboard_seen.map_or(Duration::MAX, |seen| awake_or_asleep().saturating_sub(seen));
            // Checked on the poll that finds update mode too, on the clock
            // that counts sleep: a wait that stalled or slept past the gap
            // can't accept what it finds (F2's verifies, 1).
            if !source_here && gap > LEFT_GAP {
                return Err(format!(
                    "{} more than {} s after the keyboard was last seen: {}nothing was written{}",
                    if snap.bootloaders.is_empty() { "update mode didn't appear" } else { "update mode appeared" },
                    LEFT_GAP.as_secs(),
                    if snap.bootloaders.is_empty() { "" } else { "it isn't known to be this keyboard; " },
                    if snap.bootloaders.is_empty() { "; start the update again" } else { "; leave update mode by hand: the slider to the cable, unplug for 10 s" },
                ));
            }
            // Update mode beside the source keyboard still listed: one board
            // between modes, its two lists read a moment apart. Looked at
            // again for up to 3 s before it's taken as two devices (F2's
            // twelfth verify, 5).
            if !snap.bootloaders.is_empty() && source_here {
                let since = *mixed_since.get_or_insert_with(Instant::now);
                if since.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            } else {
                mixed_since = None;
            }
            if !snap.bootloaders.is_empty() {
                self.left.set(true);
                let at = if snap.bootloaders.iter().any(|(b, _)| b == location) { location.to_string() } else { snap.bootloaders[0].0.clone() };
                return Ok(BootloaderSeen {
                    location: at,
                    keyboards: keyboards.len(),
                    bootloaders: snap.bootloaders.len(),
                    power,
                    power_age: awake_or_asleep().saturating_sub(read_at),
                    power_at: read_at,
                    id: snap.alone_at(location),
                    late: past,
                });
            }
            // A Cancel while update mode may be on its way (the jump sent, or
            // the keyboard already gone from USB: the owner's Fn+Esc in its
            // splash) waits for it a little, so its device is recorded and
            // the keyboard sent back; with the keyboard still on its
            // firmware and nothing sent, it ends the wait at once (F2's
            // ninth verify, 1).
            // The grace runs past the deadline too: a Cancel, or the
            // deadline itself, in the owner's Fn+Esc splash (F2's eleventh
            // verify, 4).
            let cancelled = self.cancelled();
            if cancelled || past {
                let since = *stop_seen.get_or_insert_with(Instant::now);
                // The owner was asked for Fn+Esc: the firmware shows its
                // splash for 1.5 s, on USB still, before it resets into update
                // mode (F2's tenth verify, 2).
                let on_its_way = sent || prompted || leaving || !source_here;
                if !on_its_way || since.elapsed() > GRACE {
                    return Err(if cancelled {
                        "cancelled".into()
                    } else {
                        "update mode didn't appear within 10 minutes; if the keyboard looks off, it's in update mode: the slider to the cable, unplug for 10 s".into()
                    });
                }
            }
            // A jump that didn't happen: the owner's turn, never after a
            // Cancel.
            if !prompted && !cancelled && !past && jumped_at.elapsed() > Duration::from_secs(10) {
                self.manual_prompt();
                prompted = true;
            }
            // While it waits in QMK, the power once more each minute: the
            // newest reading stands, an unreadable one too (F2's review, 6).
            if source_here && awake_or_asleep().saturating_sub(read_at) >= POWER_FRESH - Duration::from_secs(10) {
                let before = awake_or_asleep();
                power = pipeline::read_power(board);
                read_at = before;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn bootloader_id_at(&self, location: &str) -> Result<Option<u64>, String> {
        bootloader_alone_at(location)
    }

    fn clock(&self) -> Duration {
        awake_or_asleep()
    }

    fn start_flasher(&self, attempt: &Path, location: &str, bootloader_id: u64, image: &Path, length: u64, sha256: &str, not_after: Duration) -> Result<(), String> {
        // Recorded for every account before the writer can start: if it
        // can't be, nothing starts (the attempt never ran, the keyboard is
        // sent back), so no flash ever goes unrecorded (F2's sixteenth
        // verify, 1). A record whose spawn then fails only makes another
        // account's Restore Again refuse where it needn't have.
        match super::radio_lock::record_flash() {
            Ok(()) => {}
            // The first attempt's record already stands for a later one.
            Err(_) if !attempt.ends_with("attempt-1") => {}
            Err(e) => return Err(format!("this flash couldn't be recorded for other accounts, so it wasn't started: {e}")),
        }
        let args: Vec<std::ffi::OsString> = vec![
            "--vidpid".into(),
            "0c45/7140".into(),
            "--location".into(),
            location.into(),
            "--file".into(),
            image.into(),
            "--length".into(),
            length.to_string().into(),
            "--sha256".into(),
            sha256.into(),
            "--evidence".into(),
            attempt.into(),
            "--registry-id".into(),
            bootloader_id.to_string().into(),
            // The admitted power's window, checked by the flasher at the
            // erase itself (both clocks are CLOCK_MONOTONIC).
            "--not-after".into(),
            (not_after.as_nanos() as u64).to_string().into(),
        ];
        let mut args = args;
        // The F2 gate's forced checksum failure: this transaction's own flag
        // (a debug build's `ak820 firmware update --test-flip`), on its
        // first attempt only; nothing else can arm it (F2's seventh verify, 1).
        if self.test_flip && attempt.ends_with("attempt-1") {
            (self.say)("TEST: this attempt flips one byte in transit, so the board's checksum fails and the retry runs");
            args.extend(["--test-flip-byte".into(), "4096".into()]);
        }
        let pid = spawn_writer(&self.flasher, &args, attempt)?;
        (self.say)(&format!("the flasher started (PID {pid})"));
        Ok(())
    }
}

/// Start our fork as a writer the agent's job can't take down: its own
/// session (launchd signals the job's process group when it tears it down,
/// and the writer must outlive that; history/firmware-s1-launchd-20261208/),
/// its log beside its evidence in `dir`, reaped by a thread here so a
/// finished writer's PID is gone rather than a zombie, and its exit status
/// recorded durably beside its evidence (`exit-status`), which its result
/// must agree with.
pub fn spawn_writer(flasher: &Path, args: &[std::ffi::OsString], dir: &Path) -> Result<u32, String> {
    // Who starts it, recorded first: a later coordinator holds while this
    // one, which reaps the exit, still runs (F2's fifth verify, 3).
    let me = std::process::id() as i32;
    let (s, u) = start_time(me).ok_or("this process's start time can't be read")?;
    let who = dir.join(evidence::COORDINATOR);
    std::fs::write(&who, format!("{me} {s} {u}\n"))
        .and_then(|_| File::open(&who).and_then(|f| f.sync_all()))
        .map_err(|e| format!("{}: {e}", who.display()))?;
    crate::firmware::txn::sync_dir(dir)?;
    let log = File::create(dir.join(evidence::LOG)).map_err(|e| format!("{}: {e}", dir.display()))?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(flasher);
    cmd.args(args).stdin(Stdio::null()).stdout(log).stderr(err);
    unsafe {
        cmd.pre_exec(|| if setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", flasher.display()))?;
    let pid = child.id();
    let exit_file = dir.join(evidence::EXIT);
    let key = dir.to_path_buf();
    REAPED.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), None);
    std::thread::spawn(move || {
        let code = match child.wait() {
            Ok(status) => status.code().map_or_else(|| "signal".to_string(), |c| c.to_string()),
            Err(e) => format!("unknown ({e})"),
        };
        // In memory first: the record below may fail, and a Try Again in
        // this agent must still see the exit (F2's third verify, 3).
        REAPED.lock().unwrap_or_else(|e| e.into_inner()).insert(key, Some(code.clone()));
        // Recorded, tried again for a minute if it fails: a later coordinator
        // finds the exit here, or this process still runs and holds it.
        for wait in [0u64, 1, 2, 4, 8, 15, 30] {
            std::thread::sleep(Duration::from_secs(wait));
            let tmp = exit_file.with_extension("tmp");
            let written = std::fs::write(&tmp, format!("{code}\n"))
                .and_then(|_| File::open(&tmp).and_then(|f| f.sync_all()))
                .and_then(|_| std::fs::rename(&tmp, &exit_file));
            if written.is_ok() && exit_file.parent().is_none_or(|d| crate::firmware::txn::sync_dir(d).is_ok()) {
                break;
            }
        }
    });
    Ok(pid)
}

/// Every writer this process started, by its evidence directory: `None`
/// while it runs, then its exit as reaped.
static REAPED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Option<String>>>> =
    std::sync::LazyLock::new(Default::default);

/// The writer at `dir` as this process reaped it.
pub fn reaped(dir: &Path) -> crate::firmware::finish::Reaped {
    use crate::firmware::finish::Reaped;
    match REAPED.lock().unwrap_or_else(|e| e.into_inner()).get(dir).cloned() {
        None => Reaped::NotOurs,
        Some(None) => Reaped::Running,
        Some(Some(code)) => Reaped::Exited(code),
    }
}

/// The harmless writer of the installed-app teardown test (S1 part two): our
/// fork's `--test-writer`, started exactly as a flash is, opening nothing.
pub fn start_test_writer(flasher: &Path, dir: &Path, secs: u32) -> Result<u32, String> {
    let args: Vec<std::ffi::OsString> = vec!["--test-writer".into(), secs.to_string().into(), "--evidence".into(), dir.into()];
    spawn_writer(flasher, &args, dir)
}

impl Finish for MacHw<'_> {
    type Opened = Device;

    fn writer_state(&self, pid: i32, start_sec: i64, start_usec: i64) -> Liveness {
        liveness(pid, (start_sec, start_usec))
    }

    fn reaped(&self, attempt: &Path) -> crate::firmware::finish::Reaped {
        reaped(attempt)
    }

    fn keyboard_id_at(&self, location: &str) -> Result<Option<u64>, String> {
        Ok(match UsbSnapshot::now()?.keyboards.as_slice() {
            [(l, id)] if l == location => Some(*id),
            _ => None,
        })
    }

    fn await_keyboard(&self, location: &str, deadline: Instant) -> Result<Device, String> {
        let mut last = String::from("not on USB");
        let mut seen_at = None;
        while Instant::now() < deadline {
            let (keyboards, _) = usb_now()?;
            if keyboards.iter().any(|k| k == location) {
                // Let it settle once it's listed.
                let since = *seen_at.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(2) {
                    match device::open_board() {
                        Ok(d) => {
                            use crate::firmware::pipeline::Board;
                            match d.location() {
                                Ok(l) if l == location => return Ok(d),
                                Ok(l) => last = format!("opened at {l}"),
                                Err(e) => last = e,
                            }
                        }
                        Err(e) => last = e.to_string(),
                    }
                }
            } else {
                seen_at = None;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(last)
    }

}

/// The flasher runs, and is our fork: checked before an update is claimed,
/// so a flasher that can't start fails with nothing begun.
pub fn flasher_runs(flasher: &Path) -> Result<(), String> {
    let out = Command::new(flasher)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("the flasher {}: {e}", flasher.display()))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    // Its libusb build: only it opens by --location, so the hidapi build
    // would refuse after the keyboard had already left for update mode.
    if text.split_whitespace().any(|w| w == FLASHER_VERSION) && text.contains("(libusb)") {
        Ok(())
    } else {
        Err(format!("the flasher {} isn't our fork's {FLASHER_VERSION} libusb build (it says {:?})", flasher.display(), text.trim()))
    }
}

/// Send the keyboard in update mode at `location` back to its firmware,
/// nothing erased (`--reboot-only`), and wait for the flasher.
pub fn reboot_only(flasher: &Path, location: &str, bootloader_id: u64, dir: &Path) -> Result<(), String> {
    let log = File::create(dir.join("reboot-only.log")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let status = Command::new(flasher)
        .args(["--vidpid", "0c45/7140", "--location", location, "--reboot-only", "--registry-id", &bootloader_id.to_string()])
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err)
        .status()
        .map_err(|e| format!("{}: {e}", flasher.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the flasher's --reboot-only exited {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_mode_prompt_is_worded_for_the_running_firmware() {
        assert!(update_mode_prompt(Some("v0.6.0")).contains("Diagnostics > Bootloader"));
        assert!(update_mode_prompt(Some("v0.3.1")).contains("top of the menu's second page"));
        let plain = update_mode_prompt(None);
        assert!(plain.contains("Fn+Esc") && !plain.contains("knob"));
    }

    #[test]
    fn this_process_start_time_is_readable_and_another_pid_is_not_this_one() {
        let me = std::process::id() as i32;
        let (s, u) = start_time(me).expect("our own start time");
        assert!(s > 1_700_000_000 && (0..1_000_000).contains(&u));
        assert_eq!(liveness(me, (s, u)), Liveness::Alive);
        assert_eq!(liveness(me, (s, u + 1)), Liveness::Dead, "the same PID with another start time is another process");
        assert_eq!(liveness(me, (0, 0)), Liveness::Unknown, "no start time recorded: can't tell");
        // A child that has exited and isn't reaped is a zombie: dead.
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = child.id() as i32;
        let start = start_time(pid);
        std::thread::sleep(Duration::from_millis(300));
        if let Some(st) = start {
            assert_eq!(liveness(pid, st), Liveness::Dead, "a zombie");
        }
        child.wait().unwrap();
        assert_eq!(liveness(pid, start.unwrap_or((1, 1))), Liveness::Dead, "reaped");
    }
}
