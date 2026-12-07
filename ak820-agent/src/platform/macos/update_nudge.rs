//! The weekly update check for AK820 Agent.app (`plans/MAC-APP-PLAN.md`).
//!
//! Sparkle lives in the app, and the app mostly sits closed: the login item
//! is this daemon, not the app. So once a week, when this daemon runs from
//! inside the app's bundle, it opens the app hidden with `--check-updates`.
//! Sparkle then shows its own window only if there's an update, and the app
//! quits when the check is over. A daemon installed by `ak820 install` (no
//! bundle) never does it. The first start only stamps the time, so a fresh
//! install isn't checked twice in its first minutes.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const WEEK: Duration = Duration::from_secs(7 * 24 * 3600);
pub const STAMP: &str = "update-check.stamp";

/// The `.app` an executable at `.../X.app/Contents/MacOS/exe` belongs to.
pub fn app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let is_app = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension().is_some_and(|e| e == "app");
    is_app.then(|| app.to_path_buf())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Due {
    /// No stamp yet: write one, check a week from now.
    Start,
    Now,
    NotYet,
}

/// When the stamp was last written decides; a stamp in the future (a clock
/// set back) counts as just written.
pub fn due(stamp: Option<SystemTime>, now: SystemTime) -> Due {
    match stamp {
        None => Due::Start,
        Some(t) => match now.duration_since(t) {
            Ok(age) if age >= WEEK => Due::Now,
            _ => Due::NotYet,
        },
    }
}

/// Check, and open the app if a week has passed: the line to log, if any.
pub fn maybe(state_dir: &Path) -> Option<String> {
    let app = app_bundle(&std::env::current_exe().ok()?)?;
    let stamp = state_dir.join(STAMP);
    let modified = std::fs::metadata(&stamp).and_then(|m| m.modified()).ok();
    let touch = || std::fs::write(&stamp, b"");
    match due(modified, SystemTime::now()) {
        Due::NotYet => None,
        Due::Start => {
            let _ = std::fs::create_dir_all(state_dir);
            touch().err().map(|e| format!("[warn] updates: {}: {e}", stamp.display()))
        }
        Due::Now => {
            let _ = touch();
            let run = std::process::Command::new("/usr/bin/open")
                .args(["-g", "-j", "-a"])
                .arg(&app)
                .args(["--args", "--check-updates"])
                .status();
            Some(match run {
                Ok(s) if s.success() => format!("updates: the weekly check (opened {} hidden)", app.display()),
                Ok(s) => format!("[warn] updates: open exited {s}"),
                Err(e) => format!("[warn] updates: open: {e}"),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_executable_inside_an_app_bundle_has_one() {
        let app = app_bundle(Path::new("/Applications/AK820 Agent.app/Contents/MacOS/ak820-agent"));
        assert_eq!(app, Some(PathBuf::from("/Applications/AK820 Agent.app")));
        assert_eq!(app_bundle(Path::new("/Users/u/Library/Application Support/ak820pro/bin/ak820-agent")), None);
        assert_eq!(app_bundle(Path::new("/tmp/Contents/MacOS/ak820-agent")), None, "a Contents/MacOS outside an .app");
    }

    #[test]
    fn a_week_after_the_stamp_and_not_before() {
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_eq!(due(None, t0), Due::Start);
        assert_eq!(due(Some(t0), t0 + WEEK - Duration::from_secs(1)), Due::NotYet);
        assert_eq!(due(Some(t0), t0 + WEEK), Due::Now);
        assert_eq!(due(Some(t0 + Duration::from_secs(60)), t0), Due::NotYet, "a stamp ahead of the clock");
    }
}
