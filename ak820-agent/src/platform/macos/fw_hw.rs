//! The Mac's own calls for a firmware update (F2 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`), for the shared `crate::firmware::hw` as
//! `crate::platform::fw`: the clock that counts sleep, a process's start time
//! and liveness by PID, our `sonixflasher` fork started in its own session and
//! reaped, its version checked, and `--reboot-only`. The devices come from
//! the registry (`discovery`: nothing opened, no HID enumeration).

use std::fs::File;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::firmware::evidence;
use crate::firmware::finish::Liveness;

/// The flasher fork's version this agent drives (`--registry-id` and the
/// strict open arrived in it): an older fork is refused.
pub const FLASHER_VERSION: &str = "2.0.8-ak820pro.12";

pub const SONIX_VID: i64 = 0x0C45;
pub const BOOTLOADER_PID: i64 = 0x7140;
pub const KEYBOARD_VID: i64 = crate::hid::VID as i64;
pub const KEYBOARD_PID: i64 = crate::hid::PID as i64;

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
