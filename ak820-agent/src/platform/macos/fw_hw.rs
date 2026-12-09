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
use crate::firmware::finish::Finish;
use crate::firmware::pipeline::{self, BootloaderSeen, Hardware, Jump, Power, POWER_FRESH};
use crate::firmware::txn::{self, Decision};

use super::device::{self, Device};
use super::discovery::usb_locations;

pub const SONIX_VID: i64 = 0x0C45;
pub const BOOTLOADER_PID: i64 = 0x7140;
const KEYBOARD_VID: i64 = crate::hid::VID as i64;
const KEYBOARD_PID: i64 = crate::hid::PID as i64;

extern "C" {
    fn setsid() -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut std::ffi::c_void, size: i32) -> i32;
}

const PROC_PIDTBSDINFO: i32 = 3;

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

/// A process's start time (seconds, microseconds), as the kernel keeps it:
/// the flasher writes its own into `writer.json` from the same record.
pub fn start_time(pid: i32) -> Option<(i64, i64)> {
    let mut info = std::mem::MaybeUninit::<ProcBsdInfo>::zeroed();
    let size = std::mem::size_of::<ProcBsdInfo>() as i32;
    let n = unsafe { proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    if n != size {
        return None;
    }
    let info = unsafe { info.assume_init() };
    Some((info.start_tvsec as i64, info.start_tvusec as i64))
}

/// The keyboards (`0C45:8009`) and update modes (`0C45:7140`) on USB, by
/// location.
pub fn usb_now() -> Result<(Vec<String>, Vec<String>), String> {
    let s = |v: Vec<i64>| v.into_iter().map(|l| l.to_string()).collect::<Vec<_>>();
    Ok((s(usb_locations(KEYBOARD_VID, KEYBOARD_PID)?), s(usb_locations(SONIX_VID, BOOTLOADER_PID)?)))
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
    /// The board's handle is gone (it left for update mode).
    pub left: Cell<bool>,
}

impl MacHw<'_> {
    fn cancelled(&self) -> bool {
        self.txn_dir.as_deref().is_some_and(|d| matches!(txn::decision(d), Ok(Some(Decision::Cancel))))
    }

    fn manual_prompt(&self) {
        (self.say)(
            "Put the keyboard in update mode: press Fn+Esc, or press Fn and click the knob, then choose Diagnostics > Bootloader. \
             The keyboard will look off until the update finishes.",
        );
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
        let Some(board) = self.board else { return Err("no keyboard handle to ask for update mode".into()) };
        // The power, read immediately before the jump.
        let mut power = self.power();
        let mut read_at = Instant::now();
        let busy_until = Instant::now() + Duration::from_secs(60);
        let mut prompted = false;
        loop {
            match pipeline::request_bootloader(board) {
                Jump::Jumped => {
                    (self.say)("asked the keyboard to enter update mode");
                    break;
                }
                Jump::Busy(why) if Instant::now() < busy_until => {
                    let why = if why == 1 { "a key moved in the last 2 s" } else { "Bluetooth key releases not yet delivered" };
                    (self.say)(&format!("the keyboard is busy ({why}): asking again"));
                    std::thread::sleep(Duration::from_secs(2));
                    if self.cancelled() {
                        return Err("cancelled".into());
                    }
                    power = self.power();
                    read_at = Instant::now();
                }
                Jump::Unhandled | Jump::Busy(_) | Jump::Failed(_) => {
                    self.manual_prompt();
                    prompted = true;
                    break;
                }
            }
        }
        let jumped_at = Instant::now();
        while Instant::now() < deadline {
            let (keyboards, bootloaders) = usb_now()?;
            if !bootloaders.is_empty() {
                self.left.set(true);
                let at = if bootloaders.iter().any(|b| b == location) { location.to_string() } else { bootloaders[0].clone() };
                return Ok(BootloaderSeen {
                    location: at,
                    keyboards: keyboards.len(),
                    bootloaders: bootloaders.len(),
                    power,
                    power_age: read_at.elapsed(),
                });
            }
            if self.cancelled() {
                return Err("cancelled".into());
            }
            // A jump that didn't happen: the owner's turn.
            if !prompted && jumped_at.elapsed() > Duration::from_secs(10) {
                self.manual_prompt();
                prompted = true;
            }
            // While it waits in QMK, the power once more each minute.
            if keyboards.iter().any(|k| k == location) && read_at.elapsed() >= POWER_FRESH - Duration::from_secs(10) {
                let p = pipeline::read_power(board);
                if p != Power::Unknown {
                    power = p;
                    read_at = Instant::now();
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err("update mode didn't appear within 10 minutes".into())
    }

    fn start_flasher(&self, attempt: &Path, location: &str, image: &Path, length: u64, sha256: &str) -> Result<(), String> {
        let log = File::create(attempt.join(evidence::LOG)).map_err(|e| format!("{}: {e}", attempt.display()))?;
        let err = log.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(&self.flasher);
        cmd.arg("--vidpid")
            .arg("0c45/7140")
            .arg("--location")
            .arg(location)
            .arg("--file")
            .arg(image)
            .arg("--length")
            .arg(length.to_string())
            .arg("--sha256")
            .arg(sha256)
            .arg("--evidence")
            .arg(attempt)
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(err);
        // Its own session: launchd signals the agent's process group when it
        // tears the job down, and the flash must outlive that
        // (history/firmware-s1-launchd-20261208/).
        unsafe {
            cmd.pre_exec(|| if setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
        }
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", self.flasher.display()))?;
        (self.say)(&format!("the flasher started (PID {})", child.id()));
        // Reaped here, so a finished flasher's PID is gone, not a zombie.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

impl Finish for MacHw<'_> {
    type Opened = Device;

    fn writer_alive(&self, pid: i32, start_sec: i64, start_usec: i64) -> bool {
        if pid <= 0 {
            return false;
        }
        let exists = unsafe { kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(1); // EPERM
        exists && start_time(pid) == Some((start_sec, start_usec))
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

    fn in_update_mode(&self, location: &str) -> Result<bool, String> {
        let (keyboards, bootloaders) = usb_now()?;
        Ok(keyboards.is_empty() && bootloaders.len() == 1 && bootloaders[0] == location)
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
    if text.contains("ak820pro") {
        Ok(())
    } else {
        Err(format!("the flasher {} isn't our fork (it says {:?})", flasher.display(), text.trim()))
    }
}

/// Send the keyboard in update mode at `location` back to its firmware,
/// nothing erased (`--reboot-only`), and wait for the flasher.
pub fn reboot_only(flasher: &Path, location: &str, dir: &Path) -> Result<(), String> {
    let log = File::create(dir.join("reboot-only.log")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let status = Command::new(flasher)
        .args(["--vidpid", "0c45/7140", "--location", location, "--reboot-only"])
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
    fn this_process_start_time_is_readable_and_another_pid_is_not_this_one() {
        let me = std::process::id() as i32;
        let (s, u) = start_time(me).expect("our own start time");
        assert!(s > 1_700_000_000 && (0..1_000_000).contains(&u));
        let hw_alive = |pid: i32, s: i64, u: i64| unsafe { kill(pid, 0) } == 0 && start_time(pid) == Some((s, u));
        assert!(hw_alive(me, s, u));
        assert!(!hw_alive(me, s, u + 1), "the same PID with another start time is another process");
    }
}
