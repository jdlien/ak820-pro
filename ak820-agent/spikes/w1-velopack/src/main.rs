//! W1's stub app (plans/WINDOWS-INSTALLER-PLAN.md, "Spikes"): staged as
//! `AK820 Agent.exe` beside the real daemon and CLI, packed by vpk, installed
//! from a local feed. It does nothing but record what Velopack does to it:
//!
//! - every lifecycle hook (`--veloapp-*`): when, from where, which version,
//!   and, if `w1\hook-<name>.txt` says `sleep=N exit=M`, a second-by-second
//!   "alive" line while it sleeps, so a hook Velopack kills shows its last
//!   second;
//! - `--check-update <feed dir> [--restart]`: an update through
//!   `UpdateManager` from a local `FileSource`, handed to `Update.exe apply`
//!   with this process's pid and the exact package path, as Blaze Viewer does;
//! - `--watch <pack id> <ms> <seconds>`: from a copy outside the install,
//!   the presence of `current\AK820 Agent.exe` and of Velopack's uninstall
//!   entry, logged at every change, to see whether either ever goes missing
//!   during an apply.
//!
//! The log is `%LOCALAPPDATA%\ak820pro\w1\log.txt`.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const VERSION: &str = match option_env!("W1_VERSION") {
    Some(v) => v,
    None => "0.0.0-dev",
};

fn dir() -> PathBuf {
    let d = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("ak820pro").join("w1");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn now() -> String {
    // Local time to the millisecond, from the system clock; no chrono.
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "Get-Date -Format 'HH:mm:ss.fff'"])
        .output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(_) => "?".into(),
    }
}

fn log(line: &str) {
    let stamp = format!("{} pid {} v{}", now(), std::process::id(), VERSION);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir().join("log.txt")) {
        let _ = writeln!(f, "{stamp} {line}");
    }
}

fn uninstall_key(pack_id: &str) -> bool {
    std::process::Command::new("reg")
        .args(["query", &format!("HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{pack_id}")])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn hook(name: &str) -> ! {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
    log(&format!("hook {name} begin exe={exe} cwd={cwd} args={:?}", std::env::args().collect::<Vec<_>>()));
    let ctl = std::fs::read_to_string(dir().join(format!("hook-{name}.txt"))).unwrap_or_default();
    let field = |k: &str| ctl.split_whitespace().find_map(|w| w.strip_prefix(k)?.parse::<u64>().ok());
    let sleep = field("sleep=").unwrap_or(0);
    let code = field("exit=").unwrap_or(0) as i32;
    let start = Instant::now();
    for s in 0..sleep {
        std::thread::sleep(Duration::from_secs(1));
        log(&format!("hook {name} alive {}s", s + 1));
    }
    log(&format!("hook {name} end after {:.1}s, exit {code}", start.elapsed().as_secs_f64()));
    std::process::exit(code);
}

fn check_update(feed: &str, restart: bool) {
    use velopack::sources::FileSource;
    use velopack::UpdateManager;
    let um = match UpdateManager::new(FileSource::new(feed), None) {
        Ok(um) => um,
        Err(e) => return log(&format!("check-update: UpdateManager: {e}")),
    };
    let info = match um.check_for_updates() {
        Ok(Some(info)) => info,
        Ok(None) => return log("check-update: no update"),
        Err(e) => return log(&format!("check-update: check: {e}")),
    };
    log(&format!("check-update: offered {}", info.TargetFullRelease.Version));
    if let Err(e) = um.download_updates(&info, |_| {}) {
        return log(&format!("check-update: download: {e}"));
    }
    let install = match velopack::locator::auto_locate() {
        Ok(i) => i,
        Err(e) => return log(&format!("check-update: locate: {e}")),
    };
    let package = install.packages_dir.join(&info.TargetFullRelease.FileName);
    let mut args: Vec<std::ffi::OsString> =
        vec!["apply".into(), "--waitPid".into(), std::process::id().to_string().into(), "--package".into(), package.clone().into()];
    if !restart {
        args.push("--norestart".into());
    }
    log(&format!("check-update: handing {} to {}", package.display(), install.update_exe_path.display()));
    match std::process::Command::new(&install.update_exe_path).args(&args).current_dir(&install.root_app_dir).spawn() {
        Ok(c) => log(&format!("check-update: Update.exe pid {}; exiting", c.id())),
        Err(e) => log(&format!("check-update: spawn: {e}")),
    }
    std::process::exit(0);
}

fn watch(pack_id: &str, every_ms: u64, seconds: u64) {
    let main_exe = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap())
        .join(pack_id)
        .join("current")
        .join("AK820 Agent.exe");
    log(&format!("watch {} and the uninstall entry every {every_ms} ms for {seconds} s", main_exe.display()));
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut last = (None, None);
    let mut polls = 0u64;
    while Instant::now() < end {
        let state = (Some(main_exe.exists()), Some(uninstall_key(pack_id)));
        if state != last {
            log(&format!("watch: current exe {:?}, uninstall entry {:?}", state.0.unwrap(), state.1.unwrap()));
            last = state;
        }
        polls += 1;
        std::thread::sleep(Duration::from_millis(every_ms));
    }
    log(&format!("watch: done, {polls} polls"));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Velopack's hooks first, before its own startup, as the plan says.
    if let Some(a) = args.get(1) {
        match a.to_ascii_lowercase().as_str() {
            "--veloapp-install" => hook("install"),
            "--veloapp-updated" => hook("updated"),
            "--veloapp-uninstall" => hook("uninstall"),
            "--veloapp-obsolete" => hook("obsolete"),
            _ => {}
        }
    }
    velopack::VelopackApp::build().run();
    match args.get(1).map(String::as_str) {
        Some("--check-update") => check_update(&args[2], args.iter().any(|a| a == "--restart")),
        Some("--watch") => watch(&args[2], args[3].parse().unwrap(), args[4].parse().unwrap()),
        _ => log(&format!("launched normally args={:?}", &args[1..])),
    }
}
