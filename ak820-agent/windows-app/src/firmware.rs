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

// ---- What the firmware window reads from disk (Firmware.swift's statics) ----

/// The app's request inbox.
pub fn inbox() -> PathBuf {
    state_dir().join("requests")
}

/// Not there, by the file system's own answer, not by a look that failed.
pub fn definitely_absent(p: &Path) -> bool {
    matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

fn is_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
}

/// The owner's Cancel took this request's claim: its decision is Cancel,
/// and no journal was ever written beside it.
pub fn cancelled_before_claim(id: &str) -> bool {
    let dir = state_dir().join(id);
    txn::decision(&dir) == Ok(Some(txn::Decision::Cancel)) && definitely_absent(&dir.join("journal.json"))
}

/// An update runs in a live agent: its status says so, written in the last
/// minute by a process still running (a dead one's stale word doesn't hold
/// the app forever).
pub fn active(status: &AgentStatus) -> bool {
    status.get("firmware_active") == Some("true")
        && status.modified.and_then(|m| m.elapsed().ok()).is_some_and(|a| a < Duration::from_secs(60))
        && agent_running(status)
}

/// Every update's journal; `None` if one can't be read (other than one
/// proved to need none: the owner's Cancel before any claim, or a bare
/// claim recovery marked settled), since it could be the one that matters.
pub fn all_journals() -> Option<Vec<(String, txn::Journal)>> {
    let root = state_dir();
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut out = Vec::new();
    for e in entries {
        let name = e.ok()?.file_name().to_string_lossy().to_string();
        if !txn::valid_id(&name) {
            continue;
        }
        let dir = root.join(&name);
        match txn::journal_state(&dir) {
            Ok(txn::JournalState::Read(j)) => out.push((name, *j)),
            Ok(txn::JournalState::Missing) if is_file(&dir.join(txn::OWNER_CANCEL)) || is_file(&dir.join("recovered")) => {}
            _ => return None,
        }
    }
    Some(out)
}

/// One of its attempts may have run: anything but a spawn proved to have
/// failed (`not-started`, and neither the writer's record nor a result).
fn may_have_flashed(id: &str, j: &txn::Journal) -> bool {
    (1..=j.attempts).any(|k| {
        let a = state_dir().join(id).join(format!("attempt-{k}"));
        let never = is_file(&a.join(evidence::NOT_STARTED))
            && definitely_absent(&a.join(evidence::WRITER))
            && definitely_absent(&a.join(evidence::RESULT));
        !never
    })
}

/// A later update (this account's, or another's by its machine-wide
/// record) may have flashed the keyboard since `id` began: its backup isn't
/// offered over the newer settings, as the agent refuses it. A record that
/// can't be read counts.
pub fn superseded(id: &str, j: &txn::Journal, journals: &[(String, txn::Journal)]) -> bool {
    let since = j.first_run_ns();
    journals.iter().any(|(o, oj)| o != id && oj.first_run_ns() > since && may_have_flashed(o, oj))
        || !matches!(radio_lock::flashed_elsewhere_since(since), Ok(None))
}

/// Ended where the owner can finish it: held (Try Again), or failed in its
/// restore (Restore Again).
pub fn finishable(p: &txn::Phase) -> bool {
    match p {
        txn::Phase::Held { .. } => true,
        txn::Phase::Failed { at, .. } => at == "restoring",
        _ => false,
    }
}

/// The newest of the app's updates the owner can finish, if no later flash
/// overtook it.
pub fn recoverable() -> Option<String> {
    let journals = all_journals()?;
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for (id, j) in &journals {
        if !id.starts_with("app-") || !finishable(&j.phase) || superseded(id, j, &journals) {
            continue;
        }
        let m = std::fs::metadata(state_dir().join(id).join("journal.json"))
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(b, _)| m > *b) {
            best = Some((m, id.clone()));
        }
    }
    best.map(|(_, id)| id)
}

/// The request of the newest update (the CLI's too), if it stopped because
/// the macros won't fit. One that can't be read could be the newest: then
/// nothing.
pub fn newest_macro_stop() -> Option<txn::Request> {
    let journals = all_journals()?;
    let (_, j) = journals.iter().max_by_key(|(_, j)| j.claimed_ns.unwrap_or(0))?;
    match &j.phase {
        txn::Phase::Failed { why, .. } if why.contains("the macros use") => Some(j.request.clone()),
        _ => None,
    }
}

/// The app request the agent takes next: the oldest still in the inbox and
/// not answered (the agent's order: modification time, then ID).
pub fn queued_request() -> Option<String> {
    let inbox = inbox();
    let mut found: Vec<(std::time::SystemTime, String)> = Vec::new();
    for e in std::fs::read_dir(&inbox).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".json") else { continue };
        if !id.starts_with("app-") || !txn::valid_id(id) || inbox.join(format!("{id}.refused")).exists() {
            continue;
        }
        let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
        if m.file_type().is_file() {
            found.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), id.to_string()));
        }
    }
    found.into_iter().min().map(|(_, id)| id)
}

/// A keyboard some update still claims: in flight, held (it may be erased),
/// failed in its restore, an unreadable journal or one beside an attempt,
/// or another account's; any update of this account's, the app's or the
/// CLI's. "Unplug it" is never said for one of these.
pub fn claimed() -> bool {
    if in_flight_on_disk() || other_account_updating() || own_marker() {
        return true;
    }
    let root = state_dir();
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    };
    for e in entries {
        let Ok(e) = e else { return true };
        let name = e.file_name().to_string_lossy().to_string();
        if !txn::valid_id(&name) {
            continue;
        }
        let dir = root.join(&name);
        if let Ok(txn::JournalState::Read(j)) = txn::journal_state(&dir) {
            if finishable(&j.phase) {
                return true;
            }
            continue;
        }
        // Unreadable, or beside an attempt, or not listable: it can't be told.
        let Ok(names) = std::fs::read_dir(&dir) else { return true };
        if names.flatten().any(|n| n.file_name().to_string_lossy().starts_with("attempt-")) {
            return true;
        }
    }
    false
}

/// A keyboard in update mode on USB, and none on its firmware, from the
/// device tree with nothing opened.
pub fn in_update_mode() -> bool {
    let n = |vid, pid| fw_hw::usb_devices(vid, pid).map(|v| v.len()).unwrap_or(0);
    n(fw_hw::SONIX_VID, fw_hw::BOOTLOADER_PID) > 0 && n(fw_hw::KEYBOARD_VID, fw_hw::KEYBOARD_PID) == 0
}

/// The keyboard's USB location as the device tree has it (its first
/// location path, as the agent matches it), opening nothing: exactly one
/// keyboard, or none.
pub fn keyboard_location() -> Option<String> {
    match fw_hw::usb_locations(fw_hw::KEYBOARD_VID, fw_hw::KEYBOARD_PID).ok()?.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// Firmware updates offered from the app: on unless switched off
/// (`HKCU\Software\AK820Agent`, `FirmwareUpdatesEnabled` = 0), as the Mac's
/// `FirmwareUpdatesEnabled` default.
pub fn updates_enabled() -> bool {
    crate::ui::read_dword("Software\\AK820Agent", "FirmwareUpdatesEnabled") != Some(0)
}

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
