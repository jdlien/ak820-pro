//! `ak820 install [--clock] [--radio] [--lockchan]` / `uninstall` / `status` on macOS: Phases 4a and 4b.
//!
//! The Windows installer's shape (`windows/cli.rs`), with launchd's mechanics:
//!
//! - **Stage before stopping anything.** Copies land beside their destinations
//!   as `.new` and the plist is linted before any agent is touched, so a full
//!   disk or a bad path leaves whatever was running as it was (the Windows
//!   phase-3a/4a audit's finding 3).
//! - **The retired agents go, whatever the flags.** The bash now-playing
//!   agent and the Python timekeeper were retired on 12-08 (the daemon beat
//!   both on every measure). A leftover LaunchAgent of either is booted out
//!   and `disable`d before the daemon starts (the timekeeper between syncs
//!   where it can: `stop_retired` says what a cut-off sync costs), and its
//!   plist is removed once the daemon runs. Nothing here ever starts either again. The daemon takes the
//!   bash agent's lock, and refuses `--clock` beside a loaded or enabled
//!   timekeeper (`daemon::clock_is_ours`).
//! - **Without `--clock` nothing syncs the keyboard's clock**, and it says so.
//! - **Every failure after something was stopped puts the previous daemon
//!   back**, if there was one. A retired agent stays off: disabled, its plist
//!   left for the next install or `uninstall` to remove.
//! - **Strip `com.apple.quarantine`** from what it installs: a quarantined
//!   helper dylib hangs perl behind a Gatekeeper dialog, at every restart (S3).
//!
//! `ak820 uninstall` removes the daemon's agent and any leftover of the
//! retired agents, and starts nothing in their place.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::launchd::{self, AGENT, NOWPLAYING, TIMEKEEPER};
use super::{daemon, instance, media};

const WAIT: Duration = Duration::from_secs(20);

extern "C" {
    fn removexattr(path: *const std::os::raw::c_char, name: *const std::os::raw::c_char, options: i32) -> i32;
}

/// Remove the quarantine attribute. `Ok(true)` if there was one.
fn unquarantine(path: &Path) -> Result<bool, String> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let rc = unsafe { removexattr(c.as_ptr(), c"com.apple.quarantine".as_ptr(), 0) };
    if rc == 0 {
        return Ok(true);
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(93) => Ok(false), // ENOATTR: never quarantined
        _ => Err(format!("removing the quarantine attribute from {}: {}", path.display(), std::io::Error::last_os_error())),
    }
}

/// Is this binary signed by a Developer ID? TCC keys Automation consent on the
/// designated requirement, so an ad-hoc signature re-asks at every rebuild (S3).
fn developer_id(path: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/codesign").args(["-dv", "--verbose=2"]).arg(path).output().ok()?;
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .find_map(|l| l.strip_prefix("Authority=Developer ID Application: ").map(str::to_owned))
}

/// A path as one shell word, for a command a reader pastes: the app's own
/// CLI lives under "AK820 Agent.app".
fn sh_quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

fn started_stamp(path: &Path) -> Option<String> {
    crate::status::read(path)?.into_iter().find(|(k, _)| k == "started").map(|(_, v)| v)
}

/// Wait until no `ak820ctl` runs: the Python timekeeper's sync is a separate
/// process, and cutting one off mid-transaction, or starting a second clock
/// writer beside it, is what the ordering exists to prevent.
fn wait_no_ak820ctl(timeout: Duration) -> Result<(), String> {
    let until = Instant::now() + timeout;
    while super::process::running_named("ak820ctl")? > 0 {
        if Instant::now() >= until {
            return Err(format!("an ak820ctl process was still running {} s later", timeout.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn wait_unlocked(timeout: Duration) -> Result<(), String> {
    let until = Instant::now() + timeout;
    while let Some((pid, _)) = instance::any_holder() {
        if Instant::now() >= until {
            return Err(format!("pid {pid} still holds the now-playing lock {} s later", timeout.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Stop a leftover of a retired agent and keep launchd from loading it at the
/// next login. `Ok(true)` if there was anything of it. Fails closed: a
/// launchd that cannot be asked is an error, never "not loaded".
fn stop_retired(label: &str) -> Result<bool, String> {
    let loaded = launchd::print_checked(label)?.is_some();
    let has_plist = launchd::plist_path(label).is_file();
    if !loaded && !has_plist {
        return Ok(false);
    }
    // Disabled first, so a KeepAlive restart or the next login can't bring it
    // back while it is being stopped, wherever its plist lives.
    launchd::disable(label).map_err(|e| format!("{e}; {label} may load again at the next login"))?;
    if loaded {
        if label == TIMEKEEPER {
            // Between syncs where it can. A sync that starts in the moment
            // between this wait and the bootout is cut off. The set is a
            // single report, so the board's clock is never left half-written;
            // what can be lost is that sync and `ak820ctl`'s calibration cache
            // (written after the set), which costs the daemon a reseed of
            // about 15 min, accepted in the 4b audit (review-fable-4b).
            wait_no_ak820ctl(Duration::from_secs(30))?;
        }
        launchd::bootout(label, WAIT)?;
        println!("stopped {label}, a leftover of the retired agents");
        if label == TIMEKEEPER {
            // An ak820ctl left running past its parent still finishes before
            // anything else touches the clock.
            wait_no_ak820ctl(Duration::from_secs(15))?;
        }
    }
    Ok(true)
}

/// Remove a retired agent's plist, once it is stopped and disabled.
fn remove_retired(label: &str) -> Result<(), String> {
    let p = launchd::plist_path(label);
    if !p.is_file() {
        return Ok(());
    }
    std::fs::remove_file(&p).map_err(|e| format!("could not remove {} ({e}); it stays disabled", p.display()))?;
    println!("removed {}, a leftover of the retired agents", p.display());
    Ok(())
}

pub fn install(flags: &[&str]) -> Result<(), String> {
    let mut in_place = false;
    let mut clock = false;
    let mut radio = false;
    let mut lockchan = false;
    let mut dylib_flag: Option<PathBuf> = None;
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        match *flag {
            "--in-place" => in_place = true,
            "--clock" => clock = true,
            "--radio" => radio = true,
            "--lockchan" => lockchan = true,
            "--dylib" => dylib_flag = Some(it.next().ok_or("--dylib takes a path")?.into()),
            other => {
                return Err(format!(
                    "install: unknown flag {other}; the flags are --in-place, --clock, --radio, --lockchan and --dylib PATH"
                ))
            }
        }
    }

    // AK820 Agent.app's job is the app's to run: installing this way beside
    // it would make two agents (the Mac app plan's review, P0 2). Fails closed.
    match launchd::print_checked(launchd::APP_AGENT) {
        Ok(None) => {}
        Ok(Some(_)) => {
            return Err(format!(
                "AK820 Agent.app runs the agent ({}): switch it off in the app before installing this way",
                launchd::APP_AGENT
            ))
        }
        Err(e) => return Err(format!("cannot establish whether AK820 Agent.app's agent {} is loaded ({e})", launchd::APP_AGENT)),
    }

    let here = std::env::current_exe().map_err(|e| format!("locating ak820: {e}"))?;
    let here_dir = here.parent().ok_or("ak820 has no parent directory")?.to_path_buf();
    let daemon_src = here_dir.join("ak820-agent");
    if !daemon_src.is_file() {
        return Err(format!("{} must sit beside ak820 (both are built together)", daemon_src.display()));
    }
    let dylib_src = dylib_flag
        .or_else(|| std::env::var_os(media::DYLIB_ENV).map(PathBuf::from))
        .unwrap_or_else(|| media::beside(&here, |p| p.is_file()));
    let dylib_src = dylib_src.canonicalize().map_err(|e| {
        format!(
            "the MediaRemote helper {}: {e}; pass --dylib PATH (build it with scripts/build-helper-macos.sh)",
            dylib_src.display()
        )
    })?;

    // ---- stage: nothing running is touched yet ----
    let state = daemon::state_dir();
    let logs = daemon::log_dir();
    for d in [&state, &logs] {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let (daemon_path, dylib_path, staged) = if in_place {
        (daemon_src.clone(), dylib_src.clone(), Vec::new())
    } else {
        let bin = state.join("bin");
        std::fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
        let mut staged = Vec::new();
        for (src, name) in [(&daemon_src, "ak820-agent"), (&here, "ak820"), (&dylib_src, media::DYLIB)] {
            let dst = bin.join(name);
            if same_file(src, &dst) {
                continue;
            }
            let tmp = bin.join(format!("{name}.new"));
            std::fs::copy(src, &tmp).map_err(|e| format!("copying to {}: {e}", tmp.display()))?;
            staged.push((tmp, dst));
        }
        (bin.join("ak820-agent"), bin.join(media::DYLIB), staged)
    };
    // In place, the helper is used where it is, so that copy is the one to
    // clear; otherwise only this installer's own copies are touched.
    let in_use = in_place.then_some(dylib_src.as_path());
    for p in staged.iter().map(|(tmp, _)| tmp.as_path()).chain(in_use) {
        if unquarantine(p)? {
            println!("removed the quarantine attribute from {}", p.display());
        }
    }
    let log = logs.join("ak820-agent.log");
    let stdio = logs.join("ak820-agent.stdio.log");
    let beside = daemon_path.parent().map(|d| d.join(media::DYLIB));
    let plist_text = launchd::plist(&launchd::Definition {
        daemon: &daemon_path,
        log: &log,
        stdio: &stdio,
        dylib: (beside.as_deref() != Some(dylib_path.as_path())).then_some(dylib_path.as_path()),
        clock,
        radio,
        lockchan,
    });
    let plist = launchd::plist_path(AGENT);
    if let Some(dir) = plist.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // Staged outside ~/Library/LaunchAgents: launchd scans that directory at
    // login, and a failed install must not leave a half-named plist there.
    let plist_new = state.join(format!("{AGENT}.plist.new"));
    std::fs::write(&plist_new, &plist_text).map_err(|e| format!("{}: {e}", plist_new.display()))?;
    let lint = Command::new("/usr/bin/plutil").arg("-lint").arg(&plist_new).output().map_err(|e| format!("plutil: {e}"))?;
    if !lint.status.success() {
        return Err(format!("the generated plist does not lint: {}", String::from_utf8_lossy(&lint.stdout).trim()));
    }
    match developer_id(&daemon_src) {
        Some(who) => println!("ak820-agent is signed by Developer ID Application: {who}"),
        None => println!(
            "⚠️  ak820-agent is not signed with a Developer ID: Automation consent is tied to the\n\
             \x20   signature, so every rebuild asks again. Sign it first (plan, S3):\n\
             \x20   scripts/sign-agent-macos.sh"
        ),
    }

    // ---- from here an agent may be stopped, so failures put one back ----
    let previous = launchd::print_checked(AGENT)?.is_some() && plist.is_file();
    // The plist's text, loaded or not, so a failure after the new plist is
    // written puts back what was there rather than the new one (4b audit, F1).
    // Unreadable is an error: rollback must not guess.
    let previous_text = if plist.is_file() {
        Some(std::fs::read_to_string(&plist).map_err(|e| format!("reading {}: {e}", plist.display()))?)
    } else {
        None
    };
    // "Could not ask" counts as present: the rollback's report then asks again.
    let retired_present = [NOWPLAYING, TIMEKEEPER]
        .into_iter()
        .any(|l| launchd::plist_path(l).is_file() || !matches!(launchd::print_checked(l), Ok(None)));
    let wrote_plist = std::cell::Cell::new(false);
    let put_back = |why: String| -> String {
        let mut said = vec![why];
        // The plist as it was: the previous one back, or, where there was none,
        // the new one gone (RunAtLoad: left in place, the daemon that just
        // failed would start at the next login).
        let plist_back = match (&previous_text, wrote_plist.get()) {
            (Some(text), true) => std::fs::write(&plist, text).map_err(|e| format!("restoring {}: {e}", plist.display())),
            (None, true) => std::fs::remove_file(&plist).map_err(|e| format!("removing {} ({e}): it may start at the next login", plist.display())),
            (_, false) => Ok(()),
        };
        if previous {
            // ⚠️ The binaries may already be the new ones (they are replaced
            // before the retired agents are stopped); the plist is the old one.
            match plist_back.and_then(|()| launchd::bootstrap(&plist)) {
                Ok(()) => said.push("the previous daemon's plist was put back and started again".into()),
                Err(e) => said.push(format!("and putting the previous daemon back failed too: {e}")),
            }
        } else if let Err(e) = plist_back {
            said.push(format!("and {e}"));
        }
        if retired_present {
            let mut still = Vec::new();
            for label in [NOWPLAYING, TIMEKEEPER] {
                match launchd::print_checked(label) {
                    Ok(Some(_)) => still.push(format!("{label} is still loaded")),
                    Ok(None) => {}
                    Err(e) => still.push(format!("whether {label} is still loaded is unknown ({e})")),
                }
            }
            if !still.is_empty() {
                said.push(format!("{}; `{} uninstall` removes the retired agents", still.join(" and "), sh_quoted(&here)));
            } else if !previous {
                said.push("the retired agents are stopped, so nothing shows now playing or syncs the clock until an install succeeds".into());
            }
        }
        said.join("; ")
    };

    if let Err(e) = launchd::bootout(AGENT, WAIT) {
        return Err(put_back(e));
    }
    for (tmp, dst) in &staged {
        if let Err(e) = std::fs::rename(tmp, dst) {
            return Err(put_back(format!("replacing {}: {e}", dst.display())));
        }
    }
    if !staged.is_empty() {
        println!("installed ak820-agent, ak820 and {} in {}", media::DYLIB, daemon_path.parent().unwrap_or(&state).display());
    }

    // The retired agents: bootout AND disable, or launchd loads them again at
    // the next login. Their plists go once the daemon runs.
    for label in [NOWPLAYING, TIMEKEEPER] {
        if let Err(e) = stop_retired(label) {
            return Err(put_back(e));
        }
    }
    if let Err(e) = wait_unlocked(Duration::from_secs(10)) {
        return Err(put_back(e));
    }

    // The clock: exactly one owner, and never two at once.
    if clock {
        if let Err(e) = wait_no_ak820ctl(Duration::from_secs(15)) {
            return Err(put_back(e));
        }
        if let Err(e) = daemon::clock_is_ours() {
            return Err(put_back(format!("the clock is still not the daemon's to take: {e}")));
        }
    } else {
        println!("⚠️  --clock was not given: nothing will sync the keyboard's clock. Pass --clock.");
    }

    let status_path = state.join("ak820-agent.status");
    let before = started_stamp(&status_path);
    if let Err(e) = std::fs::rename(&plist_new, &plist) {
        return Err(put_back(format!("writing {}: {e}", plist.display())));
    }
    wrote_plist.set(true);
    if let Err(e) = launchd::bootstrap(&plist) {
        return Err(put_back(e));
    }
    println!(
        "started {AGENT} from {}{}\nlog: {}",
        plist.display(),
        if clock { ", owning the clock" } else { "" },
        log.display()
    );
    for label in [NOWPLAYING, TIMEKEEPER] {
        if let Err(e) = remove_retired(label) {
            println!("⚠️  {e}");
        }
    }

    let until = Instant::now() + WAIT;
    while started_stamp(&status_path) == before && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250));
    }
    println!();
    if started_stamp(&status_path) == before {
        println!("(the daemon has not written its status file yet; `ak820 status` in a moment)\n");
    }
    status()
}

pub fn uninstall(flags: &[&str]) -> Result<(), String> {
    for flag in flags {
        match *flag {
            // From before the old agents were retired, when uninstall started
            // them again. Nothing is put back now, so these change nothing;
            // accepted so older instructions still run.
            "--keep-bash-off" | "--keep-timekeeper-off" => {}
            other => return Err(format!("uninstall: unknown flag {other}; it takes none")),
        }
    }
    let plist = launchd::plist_path(AGENT);
    let owned_clock = std::fs::read_to_string(&plist).is_ok_and(|t| launchd::plist_owns_clock(&t));
    // Checked both ways: "could not ask" never reads as "not loaded", so the
    // plist is never removed from under a running job.
    if launchd::print_checked(AGENT)?.is_some() {
        launchd::bootout(AGENT, WAIT)?;
        println!("stopped {AGENT}");
    } else {
        println!("{AGENT} was not loaded");
    }
    if plist.is_file() {
        std::fs::remove_file(&plist).map_err(|e| format!("{}: {e}", plist.display()))?;
        println!("removed {}", plist.display());
    }
    for label in [NOWPLAYING, TIMEKEEPER] {
        stop_retired(label)?;
        remove_retired(label)?;
    }
    println!("binaries, log and status left in {} and {}", daemon::state_dir().display(), daemon::log_dir().display());
    if owned_clock {
        println!("⚠️  it owned the clock; nothing syncs it now: `ak820 install --clock` again, or AK820 Agent");
    }
    Ok(())
}

/// The daemon's state (and any leftover of the retired agents), what the
/// daemon last did, and its log's tail.
pub fn status() -> Result<(), String> {
    for label in [AGENT, TIMEKEEPER, NOWPLAYING] {
        let retired = label != AGENT;
        let loaded = launchd::print(label);
        if retired && loaded.is_none() && !launchd::plist_path(label).is_file() {
            continue;
        }
        let disabled = launchd::is_disabled(label).unwrap_or(false);
        let note = if retired { "  (a leftover of the retired agents: `ak820 install` or `uninstall` removes it)" } else { "" };
        match loaded {
            None if disabled => println!("{label:<34} disabled{note}"),
            None => println!("{label:<34} not loaded{note}"),
            Some(s) => println!(
                "{label:<34} {:<12} pid {:<6} last exit {}{}{note}",
                s.state,
                s.pid.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                s.last_exit.as_deref().unwrap_or("-"),
                if disabled { "  (disabled at login)" } else { "" }
            ),
        }
    }
    if let Some((pid, path)) = instance::any_holder() {
        println!("now-playing lock held by pid {pid} ({})", path.display());
    }

    let status_path = daemon::state_dir().join("ak820-agent.status");
    println!();
    match crate::status::read(&status_path) {
        None => println!("no status file yet at {}", status_path.display()),
        Some(pairs) => {
            for (k, v) in pairs {
                println!("{k:<18} {v}");
            }
        }
    }
    let log = daemon::log_dir().join("ak820-agent.log");
    if let Ok(text) = std::fs::read_to_string(&log) {
        println!("\nlast lines of {}:", log.display());
        let lines: Vec<&str> = text.lines().collect();
        for line in lines.iter().rev().take(8).rev() {
            println!("  {line}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_path_is_one_shell_word() {
        assert_eq!(sh_quoted(Path::new("/Applications/AK820 Agent.app/Contents/MacOS/ak820")), "'/Applications/AK820 Agent.app/Contents/MacOS/ak820'");
        assert_eq!(sh_quoted(Path::new("/x/it's")), "'/x/it'\\''s'");
    }

    #[test]
    fn quarantine_is_stripped_and_absence_is_fine() {
        let p = std::env::temp_dir().join(format!("ak820-q-{}", std::process::id()));
        std::fs::write(&p, b"x").unwrap();
        assert_eq!(unquarantine(&p), Ok(false));
        let set = Command::new("/usr/bin/xattr").args(["-w", "com.apple.quarantine", "0081;00000000;test;"]).arg(&p).status().unwrap();
        assert!(set.success());
        assert_eq!(unquarantine(&p), Ok(true));
        assert_eq!(unquarantine(&p), Ok(false));
        let _ = std::fs::remove_file(&p);
    }
}
