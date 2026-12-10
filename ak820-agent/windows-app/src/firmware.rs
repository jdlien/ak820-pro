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
/// heartbeat), and is the process that wrote it: its creation time is the
/// status's `pid_created`, when the status has one, so a reused PID isn't
/// taken for the agent (codex, F4's second round).
pub fn agent_running(status: &AgentStatus) -> bool {
    let Some(pid) = status.get("pid").and_then(|p| p.parse::<i64>().ok()) else { return false };
    if !runs(pid, lifecycle::DAEMON_EXE) {
        return false;
    }
    let Some(created) = status.get("pid_created").and_then(|c| c.parse::<u64>().ok()) else { return true };
    match Proc::try_open(pid as u32) {
        Ok(p) => p.created().is_none_or(|c| c == created),
        Err(OpenError::Gone) => false,
        Err(_) => true,
    }
}

/// The agent proved running since `since`, positively: its status written
/// after then, by a process alive under the status's PID, named as the
/// agent, created when the status says (`pid_created`, required). Nothing
/// that can't be looked at counts (codex, F4's third round, 4).
pub fn agent_proven(since: std::time::SystemTime) -> bool {
    let status = AgentStatus::read();
    let (Some(pid), Some(created)) =
        (status.get("pid").and_then(|p| p.parse::<u32>().ok()), status.get("pid_created").and_then(|c| c.parse::<u64>().ok()))
    else {
        return false;
    };
    if !status.modified.is_some_and(|m| m > since) {
        return false;
    }
    match Proc::try_open(pid) {
        Ok(p) => {
            !p.exited()
                && p.created() == Some(created)
                && p.image().ok().is_some_and(|i| i.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(lifecycle::DAEMON_EXE)))
        }
        Err(_) => false,
    }
}

/// Any process named like our flasher, anyone's: what decides when a
/// writer's own record can't (a damaged record, or a writer started and not
/// yet recorded). None running proves no writer runs; one that can't be
/// looked for counts as running (codex, F4's second round, 3 and 4).
fn any_flasher_process() -> bool {
    let Ok(roots) = ak820_agent::platform::windows::identity::Roots::get() else { return true };
    ak820_agent::platform::windows::identity::find(&[fw_hw::FLASHER_EXE], &roots).map(|found| !found.is_empty()).unwrap_or(true)
}

/// An attempt's writer may still be running: its record's PID alive under
/// its own start time, and no result of its own (the same PID and start)
/// written. When the record can't say (damaged, or not yet written by a
/// writer started a moment ago, with no result and no failed start beside
/// it), any flasher process running at all counts (codex, F4's first and
/// second rounds).
fn writer_may_run(attempt: &Path) -> bool {
    let w = match evidence::writer(attempt) {
        Ok(Some(w)) => w,
        Ok(None) => {
            // Settled only by what is positively there: a failed look proves nothing.
            let settled = is_file(&attempt.join(evidence::NOT_STARTED)) || is_file(&attempt.join(evidence::RESULT));
            return !settled && any_flasher_process();
        }
        Err(_) => return any_flasher_process(),
    };
    if let Ok(Some(r)) = evidence::result(attempt) {
        if r.pid == w.pid && r.start_sec == w.start_sec && r.start_usec == w.start_usec {
            return false;
        }
    }
    !matches!(fw_hw::liveness(w.pid, (w.start_sec, w.start_usec)), ak820_agent::firmware::finish::Liveness::Dead)
}

/// What's on disk about updates: a journal in a running phase, and a writer
/// of any update that may still run (one that outlived its agent, or a
/// hold). A folder that can't be listed (other than absent) can't be told:
/// both count.
struct OnDisk {
    running_journal: bool,
    /// A journal (or the folder of them) that can't be read: it may be one in
    /// flight, so Off waits; it holds nothing else, or a damaged old record
    /// would hold On, Repair and app updates for good (codex, F4's third
    /// round, 3). The agent's recovery keeps the update itself blocked.
    unreadable: bool,
    writer: bool,
}

fn on_disk() -> OnDisk {
    let mut seen = OnDisk { running_journal: false, unreadable: false, writer: false };
    let root = state_dir();
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return seen,
        Err(_) => return OnDisk { running_journal: false, unreadable: true, writer: any_flasher_process() },
    };
    for e in entries {
        let Ok(e) = e else { return OnDisk { running_journal: false, unreadable: true, writer: any_flasher_process() } };
        let name = e.file_name().to_string_lossy().to_string();
        if !txn::valid_id(&name) {
            continue;
        }
        let dir = root.join(&name);
        match txn::journal_state(&dir) {
            Ok(txn::JournalState::Read(j)) => {
                if RUNNING.contains(&txn::phase_name(&j.phase)) {
                    seen.running_journal = true;
                }
            }
            Ok(txn::JournalState::Missing) => {}
            // A journal that can't be read may be one in flight: Off waits
            // (the agent's recovery holds it for the owner).
            _ => seen.unreadable = true,
        }
        // What can't be listed can't be told: any flasher running decides.
        match std::fs::read_dir(&dir) {
            Ok(attempts) => {
                for a in attempts {
                    match a {
                        Ok(a) if a.file_name().to_string_lossy().starts_with("attempt-") => {
                            if writer_may_run(&a.path()) {
                                seen.writer = true;
                            }
                        }
                        Ok(_) => {}
                        Err(_) => seen.writer |= any_flasher_process(),
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.kind() == std::io::ErrorKind::NotADirectory => {}
            Err(_) => seen.writer |= any_flasher_process(),
        }
    }
    seen
}

/// An update in flight by what's on disk: a journal in a running phase, or a
/// writer of any update that may still run. Ended ones (done, cancelled,
/// failed, held) don't count: they'd keep the app's hands off forever.
pub fn in_flight_on_disk() -> bool {
    let d = on_disk();
    d.running_journal || d.writer
}

/// The test for everything that could interrupt an update or replace what
/// it runs: On, Repair, the refresh after an app update, the flasher's
/// replacement. An update the live agent runs; or a writer that may still
/// run, whether its agent lives or not (it outlives its agent by design, and
/// nothing may be replaced under it: codex, F4's first round, 3).
pub fn busy() -> bool {
    let status = AgentStatus::read();
    let d = on_disk();
    (agent_running(&status) && (status.get("firmware_active") == Some("true") || d.running_journal)) || d.writer
}

/// Off is refused while any update is unfinished on disk, even with its
/// agent gone: Off would remove the task that finishes it (its restore).
/// On and Repair stay possible then, to start the agent that finishes it.
pub fn off_blocked() -> bool {
    let d = on_disk();
    d.writer || d.running_journal || d.unreadable
}

/// What holds On, Repair, the flasher's replacement and an app update's
/// handoff, decided **under the board lock**: only a writer that may still
/// run. An update's coordinator (the agent's worker, or the CLI) holds that
/// lock from before its recovery to its restore's end, so with the lock in
/// hand none is doing board work; an agent waiting to retry (its status
/// still saying active, a journal it can't read) or an older agent that
/// can't recover isn't interrupted by being replaced with this version's,
/// whose own recovery takes the update on. Its status is never the test
/// here: it can say active for good (codex, F4's fourth round, 3 and 4).
pub fn busy_locked() -> bool {
    on_disk().writer
}

/// [`busy_locked`] and any update's marker, this account's (its agent's or
/// its CLI's, held from the claim to the end, a hold included) or another's:
/// what an app update's handoff and the uninstall wait for, under the board
/// lock.
pub fn unfinished_locked() -> bool {
    busy_locked() || own_marker() || other_account_updating()
}

/// An app update's wait, one look: the board lock taken for it (2 s), and
/// nothing unfinished under it. Never the agent's status alone, which can
/// say active for good.
pub fn handoff_clear() -> bool {
    match radio_lock::take_board_waiting(Duration::from_secs(2)) {
        Ok(Some(_lock)) => !unfinished_locked(),
        _ => false,
    }
}

/// An update unfinished on disk with no agent running to finish it, and no
/// writer still running: On and Repair start the agent as it is, so its
/// recovery finishes the update, replacing nothing under it (codex, F4's
/// first round, 3).
pub fn needs_recovery_start() -> bool {
    let status = AgentStatus::read();
    let d = on_disk();
    !agent_running(&status) && d.running_journal && !d.writer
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
    under_board_lock_unless(busy_locked, body)
}

/// [`under_board_lock`] with its own test of what holds it off (Off's is
/// [`off_blocked`]).
pub fn under_board_lock_unless<T>(blocked: fn() -> bool, body: impl FnOnce() -> T) -> Option<T> {
    let lock = radio_lock::take_board_waiting(Duration::from_secs(2)).ok().flatten()?;
    if blocked() {
        return None;
    }
    let out = body();
    drop(lock);
    Some(out)
}

/// The app's own files about to be replaced (an app update's handoff to
/// Update.exe): the board lock, for the handoff to hold to this process's
/// end (its exit lets it go, once Update.exe has the package), so no update
/// can be claimed between this look and the handoff; refused while any
/// update of this account's or another's runs (codex, F4's first round, 2).
/// A handoff that fails drops it at once: held, it would stop the agent's
/// own traffic. The agent's copy and its flasher live outside the app's
/// folder, so an update the agent claims after this process ends runs
/// nothing Update.exe replaces.
pub fn hold_for_handoff() -> Result<radio_lock::BoardLock, String> {
    let lock = radio_lock::take_board_waiting(Duration::from_secs(2))
        .map_err(|e| format!("the keyboard's lock: {e}"))?
        .ok_or("Not now: the keyboard is busy. Try again in a moment.")?;
    if unfinished_locked() {
        return Err("Not now: the keyboard's firmware is being updated. Install when it's done.".into());
    }
    Ok(lock)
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

/// The keyboard on USB as the device tree has it, opening nothing: its
/// location (its first location path, as the agent matches it) and its
/// arrival time (the registry entry the agent checks before the claim).
/// Exactly one keyboard, or none.
pub fn the_keyboard() -> Option<(String, u64)> {
    match fw_hw::usb_devices(fw_hw::KEYBOARD_VID, fw_hw::KEYBOARD_PID).ok()?.as_slice() {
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
    fn a_writer_runs_by_its_pid_and_start_time_until_its_own_result() {
        let d = std::env::temp_dir().join(format!("ak820-app-attempt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert!(!writer_may_run(&d), "no writer.json");
        // This test process stands in for a writer.
        let pid = std::process::id() as i32;
        let (sec, usec) = fw_hw::start_time(pid).unwrap();
        let record = |s: i64, u: i64| format!("{{\"pid\": {pid}, \"start_sec\": {s}, \"start_usec\": {u}, \"sha256\": \"ab\"}}");
        std::fs::write(d.join(evidence::WRITER), record(1, 0)).unwrap();
        assert!(!writer_may_run(&d), "its PID alive under another start time: another process");
        std::fs::write(d.join(evidence::WRITER), record(sec, usec)).unwrap();
        assert!(writer_may_run(&d), "alive under its own start time");
        // A whole result, as the fork writes one (the J run's, 12-09).
        let result = |p: i32| {
            format!(
                "{{\"pid\": {p}, \"start_sec\": {sec}, \"start_usec\": {usec}, \"mode\": \"flash\", \"exit\": 0, \"stage\": \"done\", \"cause\": \"none\", \
                 \"erase_started\": true, \"programmed\": true, \"checksum\": \"ok\", \"rebooted\": true, \"sha256\": \"ab\", \"detail\": \"\", \
                 \"parent\": 1, \"ended_sec\": {sec}}}"
            )
        };
        std::fs::write(d.join(evidence::RESULT), result(pid + 4)).unwrap();
        assert!(matches!(evidence::result(&d), Ok(Some(_))), "the record parses");
        assert!(writer_may_run(&d), "a result that isn't its own doesn't end it");
        std::fs::write(d.join(evidence::RESULT), result(pid)).unwrap();
        assert!(!writer_may_run(&d), "its own result written");
        std::fs::remove_file(d.join(evidence::RESULT)).unwrap();
        std::fs::write(d.join(evidence::WRITER), "{ not json").unwrap();
        assert_eq!(writer_may_run(&d), any_flasher_process(), "a record that can't be read: any flasher process decides");
        std::fs::remove_file(d.join(evidence::WRITER)).unwrap();
        assert_eq!(writer_may_run(&d), any_flasher_process(), "started, not yet recorded: any flasher process decides");
        std::fs::write(d.join(evidence::NOT_STARTED), "spawn failed\n").unwrap();
        assert!(!writer_may_run(&d), "a start that failed ran nothing");
        let _ = std::fs::remove_dir_all(&d);
    }
}
