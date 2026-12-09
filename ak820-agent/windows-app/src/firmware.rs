//! Firmware updates in the app (F4 of `plans/FIRMWARE-UPDATE-PLAN.md`): the
//! Mac's `Firmware.swift`, ported. The agent runs every update; the app asks
//! for one, follows it, and keeps its hands off while one runs.
//!
//! The hands-off rule: while an update runs, the app doesn't switch the agent
//! off or on, repair or refresh it, replace the flasher, or let an app update
//! replace the bundle. An update runs when the agent is alive and its status
//! says so, or a journal on disk is in a running phase, or a flasher of any
//! update still runs. A dead agent isn't interrupted (the flasher outlives it
//! and the agent's restart resumes from the evidence), so the app stays able
//! to repair it then.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ak820_agent::firmware::{evidence, txn};
use ak820_agent::platform::windows::identity::{OpenError, Proc};
use ak820_agent::platform::windows::{fw_hw, lifecycle, radio_lock};

use crate::model::AgentStatus;

/// `%LOCALAPPDATA%\ak820pro\firmware`: the agent's transactions and the
/// app's request inbox (`requests\`).
pub fn state_dir() -> PathBuf {
    ak820_agent::platform::fw::state_dir().join("firmware")
}

/// The phases an update runs through, from its claim to its restore.
const RUNNING: [&str; 8] = ["claimed", "verified", "backed-up", "awaiting-bootloader", "authorized", "flashing", "flashed", "restoring"];

/// A process alive under `pid` whose image is named `exe`. A process the
/// app may not look at counts as alive (it can't be told otherwise).
fn runs(pid: i64, exe: &str) -> bool {
    let Ok(pid) = u32::try_from(pid) else { return false };
    if pid == 0 {
        return false;
    }
    match Proc::try_open(pid) {
        Ok(p) => {
            !p.exited()
                && p.image().ok().and_then(|i| i.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(exe))).unwrap_or(true)
        }
        Err(OpenError::Gone) => false,
        Err(_) => true,
    }
}

/// The agent the status file names is running (by its PID, not its
/// heartbeat).
pub fn agent_running(status: &AgentStatus) -> bool {
    status.get("pid").and_then(|p| p.parse::<i64>().ok()).is_some_and(|p| runs(p, lifecycle::DAEMON_EXE))
}

/// An attempt's flasher still running: its writer's PID a live
/// `sonixflasher.exe`, and no result written.
fn flasher_runs(attempt: &Path) -> bool {
    if attempt.join(evidence::RESULT).exists() {
        return false;
    }
    match evidence::writer(attempt) {
        Ok(Some(w)) => runs(w.pid as i64, fw_hw::FLASHER_EXE),
        _ => false,
    }
}

/// An update in flight by what's on disk: a journal in a running phase, or a
/// flasher of any update still running (one that outlived a hold). Ended
/// ones (done, cancelled, failed, held) don't count: they'd keep the app's
/// hands off forever.
pub fn in_flight_on_disk() -> bool {
    let root = state_dir();
    let Ok(entries) = std::fs::read_dir(&root) else { return false };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !txn::valid_id(&name) {
            continue;
        }
        let dir = root.join(&name);
        if let Ok(j) = txn::read_journal(&dir) {
            if RUNNING.contains(&txn::phase_name(&j.phase)) {
                return true;
            }
        }
        if let Ok(attempts) = std::fs::read_dir(&dir) {
            for a in attempts.flatten() {
                if a.file_name().to_string_lossy().starts_with("attempt-") && flasher_runs(&a.path()) {
                    return true;
                }
            }
        }
    }
    false
}

/// The one test for everything that could interrupt an update: the switch,
/// Repair, the refresh after an app update, the flasher's replacement.
pub fn busy() -> bool {
    let status = AgentStatus::read();
    agent_running(&status) && (status.get("firmware_active") == Some("true") || in_flight_on_disk())
}

/// This account's own marker: its agent or its CLI between a claim and the
/// update's end. One that can't be read counts.
pub fn own_marker() -> bool {
    !matches!(radio_lock::marked_update(), Ok(None))
}

/// Another account's update, by the machine-wide marker its agent keeps.
/// A directory that can't be read counts as one.
pub fn other_account_updating() -> bool {
    !matches!(radio_lock::other_account_updating(), Ok(None))
}

/// The app's files are in use by an update, this account's or another's:
/// what replaces them (an app update) waits.
pub fn bundle_busy() -> bool {
    busy() || own_marker() || other_account_updating()
}

/// `body` run under the board lock (the agent's own exclusive lock, held by
/// an update from before its recovery to its end), so no update can be
/// claimed while the app stops or restarts the agent; tried for up to 2 s
/// (ordinary board traffic holds its share for milliseconds). `None`, and
/// `body` not run, if the lock stays taken or an update is found under it.
pub fn under_board_lock<T>(body: impl FnOnce() -> T) -> Option<T> {
    let lock = radio_lock::take_board_waiting(Duration::from_secs(2)).ok().flatten()?;
    if busy() {
        return None;
    }
    let out = body();
    drop(lock);
    Some(out)
}

/// What the window says when the hands-off rule holds the switch.
pub const HELD: &str = "A keyboard update is running: the agent can't be switched off, on or repaired until it ends.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_is_known_by_its_pid_and_its_image_name() {
        let me = std::process::id() as i64;
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_string_lossy().to_string();
        assert!(runs(me, &name));
        assert!(!runs(me, "sonixflasher.exe"), "another image under the PID isn't it");
        assert!(!runs(0, &name));
        assert!(!runs(-5, &name));
    }

    #[test]
    fn an_ended_or_absent_attempt_isnt_a_running_flasher() {
        let d = std::env::temp_dir().join(format!("ak820-app-attempt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(!flasher_runs(&d), "no writer.json");
        // This test process stands in for a writer: not a sonixflasher.exe.
        let w = format!("{{\"pid\": {}, \"start_sec\": 1, \"start_usec\": 0, \"sha256\": \"ab\"}}", std::process::id());
        std::fs::write(d.join(evidence::WRITER), w).unwrap();
        assert!(!flasher_runs(&d), "a PID that isn't the flasher's image");
        std::fs::write(d.join(evidence::RESULT), "{}").unwrap();
        assert!(!flasher_runs(&d), "a result written");
        let _ = std::fs::remove_dir_all(&d);
    }
}
