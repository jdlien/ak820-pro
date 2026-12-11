//! The Linux's own calls for a firmware update (F2 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`), for the shared `crate::firmware::hw` as
//! `crate::platform::fw`: the clock that counts sleep, a process's start time
//! and liveness by PID, our `sonixflasher` fork started in its own session and
//! reaped, its version checked, and `--reboot-only`. The devices come from
//! sysfs without opening unrelated HID interfaces.

use std::fs::File;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::firmware::evidence;
use crate::firmware::finish::Liveness;

/// The flasher fork's version this agent drives (`--registry-id` and the
/// strict open arrived in it): an older fork is refused.
pub const FLASHER_VERSION: &str = "2.0.8-ak820pro.12-linux.1";

pub const SONIX_VID: i64 = 0x0C45;
pub const BOOTLOADER_PID: i64 = 0x7140;
pub const KEYBOARD_VID: i64 = crate::hid::VID as i64;
pub const KEYBOARD_PID: i64 = crate::hid::PID as i64;

/// CLOCK_BOOTTIME includes time spent suspended.
pub fn awake_or_asleep() -> Duration {
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) }, 0);
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

fn proc_record(pid: i32) -> Result<((i64, i64), bool), std::io::Error> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
    let (_, fields) = stat.rsplit_once(')').ok_or_else(|| std::io::Error::other("invalid process record"))?;
    let fields: Vec<_> = fields.split_whitespace().collect();
    let ticks: i64 = fields.get(19).ok_or_else(|| std::io::Error::other("missing process start"))?
        .parse().map_err(std::io::Error::other)?;
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if hz <= 0 { return Err(std::io::Error::last_os_error()); }
    // Evidence survives a reboot. Absolute start time distinguishes a later
    // boot's PID/tick reuse from the original writer.
    let boot: i64 = std::fs::read_to_string("/proc/stat")?.lines()
        .find_map(|line| line.strip_prefix("btime "))
        .ok_or_else(|| std::io::Error::other("missing boot time"))?
        .trim().parse().map_err(std::io::Error::other)?;
    Ok(((boot + ticks / hz, (ticks % hz) * 1_000_000 / hz), fields.first().is_some_and(|s| *s == "Z")))
}

pub fn start_time(pid: i32) -> Option<(i64, i64)> { proc_record(pid).ok().map(|(time, _)| time) }

pub fn liveness(pid: i32, start: (i64, i64)) -> Liveness {
    if pid <= 0 || start.0 <= 0 { return Liveness::Unknown; }
    match proc_record(pid) {
        Ok((_, true)) => Liveness::Dead,
        Ok((found, false)) if found == start => Liveness::Alive,
        Ok(_) => Liveness::Dead,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Liveness::Dead,
        Err(_) => Liveness::Unknown,
    }
}

/// Start our fork as a writer the agent's job can't take down: its own
/// systemd scope outside the Agent service's control group,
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
    let unit = format!("ak820-writer-{}-{}", std::process::id(), awake_or_asleep().as_nanos());
    let mut cmd = Command::new("systemd-run");
    cmd.args(["--user", "--scope", "--quiet", "--unit", &unit, "--"]).arg(flasher);
    cmd.args(args).stdin(Stdio::null()).stdout(log).stderr(err);
    unsafe {
        cmd.pre_exec(|| if libc::setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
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
        assert!(s > 0 && (0..1_000_000).contains(&u));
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
