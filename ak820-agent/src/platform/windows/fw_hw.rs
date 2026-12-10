//! Windows' hardware for a firmware update (F4 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): the platform calls the Mac's
//! `macos/fw_hw.rs` makes, under the same names and types, so the shared
//! update code calls either. The devices through the device tree
//! ([`super::usb_tree`], nothing opened, no HID enumeration); the clock that
//! counts sleep; a writer's liveness by PID and creation time; our
//! `sonixflasher` fork started as a plain child the agent's scheduled task
//! can't take down (S1-W: `history/firmware-s1w-taskscheduler-20261209/`),
//! its exit reaped and recorded; `--reboot-only`.

use std::fs::File;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::firmware::evidence;
use crate::firmware::finish::Liveness;

use super::identity::{OpenError, Proc};
use super::usb_tree;

/// The flasher fork's version this agent drives: its Windows support (the
/// device-tree open, the evidence's start time) arrived in `.11`, the
/// numbers' digit-first parse in `.12`. An older fork is refused.
pub const FLASHER_VERSION: &str = "2.0.8-ak820pro.12";
/// Beside the agent's copy.
pub const FLASHER_EXE: &str = "sonixflasher.exe";

pub const SONIX_VID: i64 = 0x0C45;
pub const BOOTLOADER_PID: i64 = 0x7140;
pub const KEYBOARD_VID: i64 = crate::hid::VID as i64;
pub const KEYBOARD_PID: i64 = crate::hid::PID as i64;

/// No console for the flasher, which is a console program started by a
/// windowless agent (one would open), and its own process group.
const SPAWN_FLAGS: u32 = 0x0800_0000 /* CREATE_NO_WINDOW */ | 0x0000_0200 /* CREATE_NEW_PROCESS_GROUP */;

/// Now, on a clock that counts through sleep (`GetTickCount64`): the power
/// reading's age and the update-mode window can't be stretched by a PC that
/// slept. The flasher's `--not-after` is on the same clock.
pub fn awake_or_asleep() -> Duration {
    Duration::from_millis(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() })
}

/// A FILETIME (100 ns ticks since 1601) as Unix seconds and microseconds,
/// as the flasher writes its own start time into its evidence.
pub fn unix_of_filetime(t: u64) -> Option<(i64, i64)> {
    const EPOCH: u64 = 116_444_736_000_000_000;
    let us = t.checked_sub(EPOCH).filter(|&d| d > 0)? / 10;
    Some(((us / 1_000_000) as i64, (us % 1_000_000) as i64))
}

/// A process's start time (seconds, microseconds since 1970), from its
/// creation time as the kernel keeps it.
pub fn start_time(pid: i32) -> Option<(i64, i64)> {
    let p = Proc::try_open(u32::try_from(pid).ok()?).ok()?;
    unix_of_filetime(p.created()?)
}

/// A writer by its PID and start time: alive, dead (gone, ended, or another
/// process under the PID), or not to be told (no right to look).
pub fn liveness(pid: i32, start: (i64, i64)) -> Liveness {
    if pid <= 0 || start.0 <= 0 {
        return Liveness::Unknown;
    }
    let p = match Proc::try_open(pid as u32) {
        Ok(p) => p,
        Err(OpenError::Gone) => return Liveness::Dead,
        Err(_) => return Liveness::Unknown,
    };
    match p.created().and_then(unix_of_filetime) {
        // Another process under the PID.
        Some(t) if t != start => Liveness::Dead,
        // Ended, its handle still held somewhere: not running.
        Some(_) if p.exited() => Liveness::Dead,
        Some(_) => Liveness::Alive,
        None => Liveness::Unknown,
    }
}

/// The present USB devices with this VID and PID: each one's location (its
/// first location path) and ID (its arrival time). The Mac's
/// `discovery::usb_devices`, by the device tree.
pub fn usb_devices(vid: i64, pid: i64) -> Result<Vec<(String, u64)>, String> {
    let (v, p) = (u16::try_from(vid).map_err(|e| e.to_string())?, u16::try_from(pid).map_err(|e| e.to_string())?);
    let found = usb_tree::usb_devices(v, p)?;
    for (loc, _) in &found {
        usable_location(loc)?;
    }
    Ok(found)
}

/// Their locations alone.
pub fn usb_locations(vid: i64, pid: i64) -> Result<Vec<String>, String> {
    Ok(usb_devices(vid, pid)?.into_iter().map(|(l, _)| l).collect())
}

/// This agent's job, for the writer: whether a child of this process
/// would die with it. `Err` names the limit that would end the writer.
/// S1-W measured the scheduled task's job with no limits at all; a job that
/// kills its processes when it closes, and lets none break away, refuses the
/// flash before anything starts. The limits, said, go into the attempt's
/// evidence (`job`).
pub fn job_limits() -> Result<String, String> {
    use windows::Win32::System::JobObjects::{
        IsProcessInJob, JobObjectExtendedLimitInformation, QueryInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut in_job = windows::core::BOOL(0);
    unsafe { IsProcessInJob(GetCurrentProcess(), None, &mut in_job) }.map_err(|e| format!("whether this agent is in a job: {e}"))?;
    if !in_job.as_bool() {
        return Ok("not in a job".into());
    }
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    unsafe {
        QueryInformationJobObject(
            None,
            JobObjectExtendedLimitInformation,
            &mut info as *mut _ as *mut _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            None,
        )
    }
    .map_err(|e| format!("this agent's job's limits: {e}"))?;
    let f = info.BasicLimitInformation.LimitFlags.0;
    const PROCESS_TIME: u32 = 0x0002;
    const JOB_TIME: u32 = 0x0004;
    const BREAKAWAY_OK: u32 = 0x0800;
    const SILENT_BREAKAWAY_OK: u32 = 0x1000;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;
    let said = format!("in a job, limit flags 0x{f:08x}");
    if f & KILL_ON_JOB_CLOSE != 0 && f & SILENT_BREAKAWAY_OK == 0 {
        return Err(format!(
            "{said}: its processes are killed when it closes{}, so a flash started here might not outlive the agent: nothing was started",
            if f & BREAKAWAY_OK != 0 { " (breakaway allowed, not used)" } else { "" }
        ));
    }
    // A CPU-time limit ends a process (or the whole job) when it's used up,
    // whatever its job's closing does: a writer could be ended mid-erase
    // (codex, F4's first round).
    if f & (PROCESS_TIME | JOB_TIME) != 0 {
        return Err(format!("{said}: it limits its processes' CPU time, so a flash started here could be ended part-way: nothing was started"));
    }
    Ok(said)
}

/// What the fork can take on Windows, checked before anything is claimed or
/// the keyboard leaves its firmware: its arguments are read through the
/// ANSI code page and written into its evidence as they come, so a path
/// outside plain ASCII (a profile folder named `René`) could flash and then
/// leave evidence the agent can't read (codex, F4's first round, 4). The
/// agent's own folder holds every path it passes (the image, the attempt's
/// evidence); the flasher is its own.
pub fn plain_paths(flasher: &Path) -> Result<(), String> {
    // The longest image path the agent passes: firmware\<a 64-character
    // ID>\image.bin under its folder.
    let longest_image = super::default_dir().join("firmware").join("x".repeat(64)).join("image.bin");
    // And the longest evidence it writes there: its result's temporary in
    // a late attempt, named with its PID (codex, F4's third round): one
    // that fails after programming would hold the update.
    let longest_evidence = super::default_dir().join("firmware").join("x".repeat(64)).join("attempt-99").join(".writer-result.json.4294967295.tmp");
    for p in [flasher.to_path_buf(), super::default_dir()] {
        let s = p.to_string_lossy();
        if !s.is_ascii() {
            return Err(format!(
                "the path {s} has characters the flasher can't take yet (only plain ASCII): firmware updates can't run from this Windows account; nothing was changed"
            ));
        }
    }
    for p in [flasher.to_path_buf(), longest_image, longest_evidence] {
        if p.as_os_str().len() > PATH_MAX {
            return Err(format!(
                "the path {} is longer than the flasher can take ({PATH_MAX} characters): firmware updates can't run from this Windows account; nothing was changed",
                p.display()
            ));
        }
    }
    Ok(())
}

/// The longest location the fork keeps whole in its evidence: `.12`'s
/// `json_escape` into `loc[256]` stops at 249 plain bytes, and a location
/// cut there would hold a successful flash before its restore (codex, F4's
/// second round, 5). Real paths run to about 100.
const LOCATION_MAX: usize = 200;

/// The longest path the fork's `GetFullPathName` takes into its `MAX_PATH`
/// buffer (260 with its terminator), with room to spare.
const PATH_MAX: usize = 240;

/// A location the fork takes: its `--location` is a `PCIROOT(` path,
/// compared whole with the device's first location path and kept whole in
/// its evidence ([`LOCATION_MAX`]). A port whose path the fork would refuse
/// or cut is refused here, before the keyboard is sent into update mode, not
/// after (codex, F4's first and second rounds).
fn usable_location(loc: &str) -> Result<(), String> {
    if !loc.starts_with("PCIROOT(") || loc.len() > LOCATION_MAX || !loc.is_ascii() {
        return Err(format!(
            "the keyboard's USB port has a location ({loc}) the flasher can't use: plug the keyboard into another USB port; nothing was changed"
        ));
    }
    Ok(())
}

/// Start our fork as a writer the agent's task can't take down: a plain
/// child with no console and its own process group (S1-W: the task's Stop,
/// a kill of the agent and an Off-then-On all leave it running), its log
/// beside its evidence in `dir`, reaped by a thread here so a finished
/// writer's exit is recorded durably beside its evidence (`exit-status`),
/// which its result must agree with. The coordinator (this process: its PID
/// and start time) is recorded first, and the job's limits after it.
pub fn spawn_writer(flasher: &Path, args: &[std::ffi::OsString], dir: &Path) -> Result<u32, String> {
    let me = std::process::id() as i32;
    let (s, u) = start_time(me).ok_or("this process's start time can't be read")?;
    let who = dir.join(evidence::COORDINATOR);
    write_synced(&who, &format!("{me} {s} {u}\n"))
        .map_err(|e| format!("{}: {e}", who.display()))?;
    let job = job_limits()?;
    let _ = std::fs::write(dir.join("job"), format!("{job}\n"));
    crate::firmware::txn::sync_dir(dir)?;
    let log = File::create(dir.join(evidence::LOG)).map_err(|e| format!("{}: {e}", dir.display()))?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new(flasher)
        .args(args)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err)
        .creation_flags(SPAWN_FLAGS)
        .spawn()
        .map_err(|e| format!("{}: {e}", flasher.display()))?;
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
        // this agent must still see the exit.
        REAPED.lock().unwrap_or_else(|e| e.into_inner()).insert(key, Some(code.clone()));
        // Recorded, tried again for a minute if it fails.
        for wait in [0u64, 1, 2, 4, 8, 15, 30] {
            std::thread::sleep(Duration::from_secs(wait));
            let tmp = exit_file.with_extension("tmp");
            let written = write_synced(&tmp, &format!("{code}\n"))
                .and_then(|_| std::fs::rename(&tmp, &exit_file));
            if written.is_ok() {
                break;
            }
        }
    });
    Ok(pid)
}

/// `text` written to `p` and flushed to the disk. On Windows a flush needs a
/// handle opened for writing (`FlushFileBuffers`); a read-only reopen, as on
/// the Mac, is refused.
fn write_synced(p: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(p)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()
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

/// The flasher runs, and is our fork's Windows build: checked before an
/// update is claimed, so a flasher that can't start fails with nothing begun.
pub fn flasher_runs(flasher: &Path) -> Result<(), String> {
    // What would refuse a writer later refuses the update now, before the
    // claim: the paths, and the job (codex, F4's first round, 4).
    plain_paths(flasher)?;
    job_limits()?;
    writer_placed(flasher)?;
    is_our_fork(flasher)
}

/// Where a writer may run from: a file named `sonixflasher.exe` (what the
/// app's check for a running writer looks for when a writer's record can't
/// say), never inside AK820 Agent's own folder, which Velopack replaces and
/// whose processes it force-stops when it applies an app update (codex, F4's
/// third round, 2). The agent's copy, beside it, is outside that folder.
fn writer_placed(flasher: &Path) -> Result<(), String> {
    // A full path, so the file checked here is the one every launch runs
    // (a bare name is searched for by Windows when it starts it), judged by
    // what it resolves to, links and aliases followed (codex, F4's fourth
    // round, 2).
    if !flasher.is_absolute() {
        return Err(format!("give the flasher's full path, not {}: nothing was changed", flasher.display()));
    }
    let image = super::identity::final_path(flasher)?;
    for p in [flasher, image.as_path()] {
        if !p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(FLASHER_EXE)) {
            return Err(format!("the flasher {} must be named {FLASHER_EXE}: nothing was changed", p.display()));
        }
    }
    let roots = super::identity::Roots::get()?;
    if super::identity::is_under(&image, &roots.velopack) {
        return Err(format!(
            "the flasher {} is AK820 Agent's own, which its updates replace and stop: run the agent's copy or a build of your own; nothing was changed",
            flasher.display()
        ));
    }
    Ok(())
}

/// The flasher answers `--version` with our fork's Windows banner.
pub fn is_our_fork(flasher: &Path) -> Result<(), String> {
    let out = Command::new(flasher)
        .arg("--version")
        .stdin(Stdio::null())
        .creation_flags(SPAWN_FLAGS)
        .output()
        .map_err(|e| format!("the flasher {}: {e}", flasher.display()))?;
    // Its banner exactly, and nothing else, with the exit status .12 gives
    // it (1, as for its usage): anything else is another program (codex,
    // F4's second round).
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if text.trim() == expected_banner() && out.status.code() == Some(1) {
        Ok(())
    } else {
        Err(format!("the flasher {} isn't our fork's {FLASHER_VERSION} (it says {:?})", flasher.display(), text.trim()))
    }
}

/// What our fork's Windows build prints for `--version`.
pub fn expected_banner() -> String {
    format!("sonixflasher {FLASHER_VERSION} (hidapi)")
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
        .creation_flags(SPAWN_FLAGS)
        .status()
        .map_err(|e| format!("{}: {e}", flasher.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the flasher's --reboot-only exited {status}"))
    }
}

/// The harmless writer of the installed-app teardown test (S1-W part two):
/// our fork's `--test-writer`, started exactly as a flash is, opening nothing.
pub fn start_test_writer(flasher: &Path, dir: &Path, secs: u32) -> Result<u32, String> {
    let args: Vec<std::ffi::OsString> = vec!["--test-writer".into(), secs.to_string().into(), "--evidence".into(), dir.into()];
    spawn_writer(flasher, &args, dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filetime_becomes_the_flashers_unix_seconds_and_microseconds() {
        // 2026-12-09 09:32:05.3347056 UTC, the dongle's arrival on gremlin.
        assert_eq!(unix_of_filetime(134_412_823_253_347_056), Some((1_796_808_725, 334_705)));
        assert_eq!(unix_of_filetime(116_444_736_000_000_000), None, "1970 itself: no time");
        assert_eq!(unix_of_filetime(5), None);
    }

    #[test]
    fn this_process_is_alive_and_another_start_time_is_another_process() {
        let me = std::process::id() as i32;
        let st = start_time(me).expect("our own start time");
        assert!(st.0 > 1_700_000_000 && (0..1_000_000).contains(&st.1));
        assert_eq!(liveness(me, st), Liveness::Alive);
        assert_eq!(liveness(me, (st.0, st.1 + 1)), Liveness::Dead, "the same PID, another start time");
        assert_eq!(liveness(me, (0, 0)), Liveness::Unknown, "no start time recorded: can't tell");
        // A child that ended, its handle still held by its Child: dead.
        let mut child = Command::new("cmd.exe").args(["/c", "exit 3"]).creation_flags(SPAWN_FLAGS).spawn().unwrap();
        let pid = child.id() as i32;
        let start = start_time(pid);
        std::thread::sleep(Duration::from_millis(500));
        if let Some(st) = start {
            assert_eq!(liveness(pid, st), Liveness::Dead, "ended");
        }
        child.wait().unwrap();
    }

    /// The test process runs outside any task: no job, or one this check
    /// admits (a CI runner's may be in one).
    #[test]
    fn the_jobs_limits_can_be_read() {
        let _ = job_limits();
    }

    /// Our fork's harmless writer, started as a flash's is, where the fork
    /// is built beside this repository (`SonixFlasherC/sonixflasher.exe`):
    /// its own start time is the one the agent reads, it's alive while it
    /// runs and dead after, and its exit is reaped and recorded.
    #[test]
    fn the_forks_test_writer_agrees_with_the_agent_on_who_it_is() {
        let flasher = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("SonixFlasherC").join(FLASHER_EXE);
        if is_our_fork(&flasher).is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("ak820-test-writer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        eprintln!("this test's job: {:?}", job_limits());
        // Under a job that kills its processes when it closes (cargo's
        // own, 0x2000): refused, nothing started.
        if job_limits().is_err() {
            assert!(start_test_writer(&flasher, &dir, 2).is_err());
            assert!(!dir.join(evidence::WRITER).exists() && !dir.join(evidence::LOG).exists(), "nothing started");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let pid = start_test_writer(&flasher, &dir, 2).unwrap() as i32;
        let mut w = None;
        for _ in 0..40 {
            if let Ok(Some(found)) = evidence::writer(&dir) {
                w = Some(found);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let w = w.expect("writer.json");
        assert_eq!(w.pid, pid);
        assert_eq!(start_time(pid), Some((w.start_sec, w.start_usec)), "the fork's start time is the agent's");
        assert_eq!(liveness(pid, (w.start_sec, w.start_usec)), Liveness::Alive);
        assert_eq!(w.launcher, std::process::id() as i32, "its launcher is this process");
        assert_eq!(reaped(&dir), crate::firmware::finish::Reaped::Running);
        assert!(std::fs::read_to_string(dir.join(evidence::COORDINATOR)).unwrap().starts_with(&format!("{} ", std::process::id())));
        assert!(std::fs::read_to_string(dir.join("job")).is_ok(), "the job's limits recorded");
        for _ in 0..100 {
            if dir.join(evidence::EXIT).exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(std::fs::read_to_string(dir.join(evidence::EXIT)).unwrap().trim(), "0");
        assert_eq!(reaped(&dir), crate::firmware::finish::Reaped::Exited("0".into()));
        let r = evidence::result(&dir).unwrap().expect("writer-result.json");
        assert_eq!((r.pid, r.start_sec, r.start_usec, r.exit, r.stage.as_str()), (pid, w.start_sec, w.start_usec, 0, "done"));
        assert_eq!(liveness(pid, (w.start_sec, w.start_usec)), Liveness::Dead);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_flasher_that_isnt_our_fork_is_refused() {
        // Placed where a writer may run: named so, and not in the app's own
        // folder (the repo's build, where there is one, passes).
        assert!(writer_placed(Path::new(r"C:\Windows\System32\where.exe")).is_err(), "not named sonixflasher.exe");
        if let Ok(roots) = super::super::identity::Roots::get() {
            let bundled = roots.velopack.join("current").join(FLASHER_EXE);
            if bundled.is_file() {
                assert!(writer_placed(&bundled).is_err(), "the app's own flasher, under Velopack's folder");
            }
        }
        let fork = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("SonixFlasherC").join(FLASHER_EXE);
        if fork.is_file() {
            assert_eq!(writer_placed(&fork), Ok(()));
        }
        assert!(flasher_runs(Path::new(r"C:\Windows\System32\where.exe")).is_err());
        assert!(flasher_runs(Path::new(r"C:\no\such\sonixflasher.exe")).is_err());
        assert!(is_our_fork(Path::new(r"C:\Windows\System32\where.exe")).is_err());
        // The repo's own build, where there is one: exactly its banner.
        let fork = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("SonixFlasherC").join(FLASHER_EXE);
        if fork.is_file() {
            assert_eq!(is_our_fork(&fork), Ok(()), "{}", expected_banner());
        }
    }

    #[test]
    fn only_paths_and_locations_the_fork_takes_are_let_through() {
        assert!(plain_paths(Path::new(r"C:\Users\jd\AppData\Local\ak820pro\app\sonixflasher.exe")).is_ok() || !super::super::default_dir().to_string_lossy().is_ascii());
        assert!(plain_paths(Path::new(r"C:\Users\René\AppData\Local\ak820pro\app\sonixflasher.exe")).is_err());
        assert!(usable_location("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(6)#USB(4)").is_ok());
        assert!(usable_location("ACPI(_SB_)#ACPI(PCI0)#ACPI(XHC_)#ACPI(RHUB)#ACPI(HS06)").is_err(), "the fork takes PCIROOT( only");
        assert!(usable_location(&format!("PCIROOT(0)#{}", "USB(1)#".repeat(40))).is_err(), "kept whole in the fork's evidence");
        assert!(usable_location(&format!("PCIROOT(0)#{}", "U".repeat(240))).is_err(), "250 bytes: past what .12 keeps (249)");
        assert!(plain_paths(&std::path::PathBuf::from(format!("C:\\{}\\sonixflasher.exe", "a".repeat(240)))).is_err(), "past MAX_PATH's room");
        assert!(usable_location("").is_err());
    }
}
