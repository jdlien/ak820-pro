//! The AK820 Agent app's side of the daemon's life
//! (plans/WINDOWS-INSTALLER-PLAN.md, "Operations"): switching it on (and
//! Repair), off, the uninstall hook's cleanup, and the leftovers a cut-short
//! hook can leave.
//!
//! The app's daemon runs from its own copy, `%LOCALAPPDATA%\ak820pro\app\
//! ak820-agent.exe`, never from Velopack's `current\` (W1: Velopack
//! force-stops every process under its install root before an update), as
//! the per-user root-folder task `\AK820Agent-app-<SID>`. Its existence is
//! the wanted state: on means registered.
//!
//! **On**, under the user's lifecycle mutex:
//! 1. the preflight, then the source copied beside its destination and the
//!    **copy** verified (the caller's check: Authenticode and the kept
//!    manifest), so what runs is what was checked;
//! 2. **fence**: the task disabled, so no logon or restart starts a daemon
//!    mid-way;
//! 3. **stop** a daemon of ours: its generation's stop event, then the task,
//!    then its verified handle; the exit confirmed;
//! 4. **keep the old**: the copy renamed to `.old`, the task's definition
//!    kept;
//! 5. **replace**: the new copy renamed into place, the task registered;
//! 6. **start and prove**: a fresh status from a process of ours within 20
//!    s, or it failed;
//! 7. **on failure** at 5 or 6: what started stopped, the old copy and
//!    definition put back and started if they ran, and if that fails too,
//!    the task left disabled and **Repair needed**.
//!
//! The CLI's `install` keeps its own audited procedure (`cli.rs`): its task,
//! folder, stop and migration all differ, so it shares the fences and the
//! lifecycle mutex rather than this code.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenEventW, ReleaseMutex, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
};

use super::identity::{self, Proc, Roots, Verdict};
use super::{clock_lock, instance, task};

/// The daemon's image name, in both installs.
pub const DAEMON_EXE: &str = "ak820-agent.exe";
/// The bundled diagnostic CLI.
pub const CLI_EXE: &str = "ak820.exe";
/// The window app's image name, as Velopack's `--mainExe`.
pub const APP_EXE: &str = "AK820 Agent.exe";
/// The app daemon's arguments: everything on, the logs at their defaults.
pub const DAEMON_ARGS: &str = "--clock --radio --lockchan";
pub const APP_TASK_DESCRIPTION: &str =
    "AK820 Agent: now playing and the clock on the AK820 Pro's screen (switched in the AK820 Agent app).";
pub const UPDATE_TASK_DESCRIPTION: &str = "AK820 Agent: the weekly check for an update (asks before installing).";

/// Velopack's uninstall entry, `HKCU\...\Uninstall\<packId>`: present from
/// the install through every update, removed last at an uninstall (W1). The
/// installation-presence fact.
pub const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\AK820Agent";

/// The per-user names: tasks, the lifecycle mutex, the stop events.
#[derive(Clone, Debug)]
pub struct Names {
    pub sid: String,
    pub app_task: String,
    pub update_task: String,
    pub lifecycle: String,
}

impl Names {
    pub fn get() -> Result<Names, String> {
        Ok(Names::for_sid(&identity::user_sid()?))
    }

    pub fn for_sid(sid: &str) -> Names {
        Names {
            sid: sid.to_string(),
            app_task: format!("AK820Agent-app-{sid}"),
            update_task: format!("AK820Agent-update-{sid}"),
            lifecycle: format!("ak820pro-lifecycle-{sid}"),
        }
    }

    /// The managed daemon's stop event for one generation (its pid).
    pub fn stop_event(&self, pid: u32) -> String {
        format!("ak820pro-agent-stop-{}-{pid}", self.sid)
    }
}

fn global(name: &str) -> Vec<u16> {
    format!("Global\\{name}").encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// The lifecycle mutex
// ---------------------------------------------------------------------------

/// The user's lifecycle mutex, held for a whole operation by the app, the
/// CLI's install and uninstall, and the PowerShell installer. Released (and
/// closed) on drop, on the thread that took it.
pub struct LifecycleLock(HANDLE);

impl Drop for LifecycleLock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0).ok();
            CloseHandle(self.0).ok();
        }
    }
}

impl LifecycleLock {
    /// Wait up to `wait` for it. A holder that died leaves it abandoned,
    /// which is taken like a free one (the next operation starts from
    /// observation). Busy past the wait is an error naming that.
    pub fn take(names: &Names, wait: Duration) -> Result<LifecycleLock, String> {
        let w = global(&names.lifecycle);
        let h = match unsafe { CreateMutexW(None, false, PCWSTR(w.as_ptr())) } {
            Ok(h) => h,
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                return Err("busy: another account holds this user's lifecycle lock".into())
            }
            Err(e) => return Err(format!("the lifecycle lock: {e}")),
        };
        let ms = wait.as_millis().min(u32::MAX as u128 - 1) as u32;
        let r = unsafe { WaitForSingleObject(h, ms) };
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            Ok(LifecycleLock(h))
        } else {
            unsafe { CloseHandle(h).ok() };
            Err("busy: another AK820 Agent window, installer or command is switching the agent right now".into())
        }
    }
}

// ---------------------------------------------------------------------------
// What is there
// ---------------------------------------------------------------------------

/// The managed daemons running: `ak820-agent.exe` processes of ours whose
/// image is the app's copy (or anywhere under the app's root). Unknown ones
/// are returned as errors: callers refuse rather than guess.
pub fn managed_daemons(roots: &Roots) -> Result<Vec<Proc>, String> {
    let mut ours = Vec::new();
    for (e, v) in identity::find(&[DAEMON_EXE], roots)? {
        match v {
            Verdict::Ours(p, image) if identity::is_under(&image, &roots.app) => ours.push(p),
            Verdict::Ours(..) | Verdict::NotOurs => {}
            Verdict::Unknown(why) => {
                // Another account's daemon can't be opened; it isn't ours to
                // stop, and the preflight's mutex check reports it. Only a
                // process of ours we can't identify blocks.
                if !why.contains("access denied") {
                    return Err(format!("could not identify {} (pid {}): {why}", e.exe, e.pid));
                }
            }
        }
    }
    Ok(ours)
}

/// The daemon's copy, and its neighbours during an operation.
pub fn copy_path(roots: &Roots) -> PathBuf {
    roots.app.join(DAEMON_EXE)
}

fn sibling(roots: &Roots, suffix: &str) -> PathBuf {
    roots.app.join(format!("{DAEMON_EXE}{suffix}"))
}

/// The app task's definition for this user, running `copy`.
pub fn app_task_xml(names: &Names, copy: &Path) -> String {
    let dir = copy.parent().map(|d| d.display().to_string()).unwrap_or_default();
    task::task_xml(&task::Definition {
        description: APP_TASK_DESCRIPTION,
        user: &names.sid,
        command: &copy.display().to_string(),
        arguments: DAEMON_ARGS,
        working_directory: &dir,
    })
}

/// The weekly update task's definition, running the app's `--update-check`.
pub fn update_task_xml(names: &Names, app_exe: &Path) -> String {
    let dir = app_exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
    task::weekly_task_xml(
        &task::Definition {
            description: UPDATE_TASK_DESCRIPTION,
            user: &names.sid,
            command: &app_exe.display().to_string(),
            arguments: "--update-check",
            working_directory: &dir,
        },
        12,
    )
}

/// Is a registered definition this user's, running exactly `copy`?
pub fn definition_is_ours(xml: &str, names: &Names, copy: &Path) -> bool {
    let user_ok = task::user_of(xml).is_some_and(|u| u.eq_ignore_ascii_case(&names.sid));
    let cmd_ok = task::command_of(xml).is_some_and(|c| {
        let c = PathBuf::from(c);
        identity::final_path(&c)
            .ok()
            .zip(identity::final_path(copy).ok())
            .map(|(a, b)| identity::same_path(&a, &b))
            .unwrap_or_else(|| identity::same_path(&c, copy))
    });
    user_ok && cmd_ok
}

/// What the window shows about the agent, observed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    /// The app task: `None` not registered, else enabled or not.
    pub task: Option<bool>,
    /// Running managed daemons (pids).
    pub daemons: Vec<u32>,
    /// The copy exists.
    pub copy: bool,
}

pub fn observe(roots: &Roots, names: &Names) -> Result<Observed, String> {
    Ok(Observed {
        task: task::enabled(task::ROOT, &names.app_task)?,
        daemons: managed_daemons(roots)?.iter().map(|p| p.pid).collect(),
        copy: copy_path(roots).is_file(),
    })
}

/// The two clean states: on (registered, enabled, the copy there) and off
/// (nothing registered, nothing running). Anything else wants Repair.
pub fn clean(o: &Observed) -> Option<bool> {
    match (o.task, o.daemons.is_empty(), o.copy) {
        (Some(true), _, true) => Some(true),
        (None, true, _) => Some(false),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// The preflight
// ---------------------------------------------------------------------------

/// What stops the window's On: each a sentence the window can show.
pub fn preflight_on(roots: &Roots) -> Vec<String> {
    let mut found = Vec::new();
    let mut ask = |r: Result<Option<task::Info>, String>, what: &str, finding: String| match r {
        Ok(None) => {}
        Ok(Some(_)) => found.push(finding),
        Err(e) => found.push(format!("could not ask the Task Scheduler about {what} ({e})")),
    };
    ask(
        task::info(task::FOLDER, task::AGENT),
        task::AGENT,
        format!(
            "An agent installed with ak820 install is registered ({}\\{}). Remove it first: \
             \"%LOCALAPPDATA%\\ak820pro\\bin\\ak820.exe\" uninstall",
            task::FOLDER,
            task::AGENT
        ),
    );
    for py in [task::TIMEKEEPER, task::NOWPLAYING] {
        ask(
            task::info(task::FOLDER, py),
            py,
            format!(
                "The repository's Python agent {py} is registered. Remove it first: \
                 powershell -File <repo>\\hostagent\\install-agents-windows.ps1 -Uninstall"
            ),
        );
    }
    let ours = match managed_daemons(roots) {
        Ok(d) => !d.is_empty(),
        Err(e) => {
            found.push(e);
            return found;
        }
    };
    let held = |name: &str| clock_lock::mutex_exists(name);
    // A registered older agent already explains a held name; say it once.
    let explained = !found.is_empty();
    let agent_held = match held(instance::AGENT) {
        Ok(h) => h,
        Err(e) => {
            found.push(e);
            true
        }
    };
    if agent_held && !ours && !explained {
        found.push("Another AK820 agent is running (an older install, or another user's): only one may run on this PC.".into());
    }
    // Every agent holds the now-playing name too: on its own it is the
    // Python agent.
    match held(instance::NOWPLAYING) {
        Ok(true) if !ours && !agent_held => found.push("The Python now-playing agent is running.".into()),
        Ok(_) => {}
        Err(e) => found.push(e),
    }
    match clock_lock::held() {
        Ok(true) if !ours => found.push("Another program holds the keyboard's clock.".into()),
        Ok(_) => {}
        Err(e) => found.push(e),
    }
    if !ours {
        found.extend(clock_lock::entry_checks());
    }
    found
}

// ---------------------------------------------------------------------------
// Stopping a daemon of ours
// ---------------------------------------------------------------------------

/// Ask, then end: its generation's stop event (it puts the lock lights back
/// and exits), then the task's stop, then its verified handle. Confirmed by
/// the handle it was verified through.
pub fn stop_managed(roots: &Roots, names: &Names, say: &dyn Fn(&str)) -> Result<(), String> {
    let daemons = managed_daemons(roots)?;
    if daemons.is_empty() {
        return Ok(());
    }
    for d in &daemons {
        let w = global(&names.stop_event(d.pid));
        if let Ok(h) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(w.as_ptr())) } {
            unsafe {
                SetEvent(h).ok();
                CloseHandle(h).ok();
            }
        }
    }
    let all_gone = |t: Duration| {
        let until = Instant::now() + t;
        daemons.iter().all(|d| d.wait(until.saturating_duration_since(Instant::now())))
    };
    if all_gone(Duration::from_secs(6)) {
        say("the agent stopped");
        return Ok(());
    }
    let _ = task::stop(task::ROOT, &names.app_task);
    if all_gone(Duration::from_secs(3)) {
        say("the agent stopped (its task was ended)");
        return Ok(());
    }
    for d in &daemons {
        if !d.exited() {
            d.terminate()?;
        }
    }
    if all_gone(Duration::from_secs(3)) {
        say("the agent was ended");
        return Ok(());
    }
    Err("the agent did not exit after being asked, stopped and ended".into())
}

// ---------------------------------------------------------------------------
// On, Off
// ---------------------------------------------------------------------------

/// Why an operation didn't finish.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// Refused before anything changed, with the reasons.
    Refused(Vec<String>),
    /// Failed, and what was there before is back.
    Restored(String),
    /// Failed, and putting things back failed too: the task is left disabled.
    RepairNeeded(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Failure::Refused(why) => write!(f, "{}", why.join("\n")),
            Failure::Restored(why) => write!(f, "{why}; the agent is back as it was"),
            Failure::RepairNeeded(why) => write!(f, "{why}; Repair needed"),
        }
    }
}

/// The status file's `started` and `pid`, and how old it is.
fn status_now(path: &Path) -> Option<(String, Option<u32>, Duration)> {
    let pairs = crate::status::read(path)?;
    let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    let age = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    Some((get("started")?, get("pid").and_then(|p| p.parse().ok()), age))
}

/// Switch the agent on, or repair it: install the daemon's copy from
/// `source` (Velopack's `current\ak820-agent.exe`), register the app task,
/// start it and prove it. `verify` checks the staged copy (Authenticode,
/// the kept manifest) before anything is stopped. `say` narrates.
pub fn switch_on(
    source: &Path,
    verify: &dyn Fn(&Path) -> Result<(), String>,
    say: &dyn Fn(&str),
) -> Result<u32, Failure> {
    let refuse = |why: String| Failure::Refused(vec![why]);
    let roots = Roots::get().map_err(refuse)?;
    Roots::check(&roots.app).map_err(refuse)?;
    Roots::check(&roots.velopack).map_err(refuse)?;
    let names = Names::get().map_err(refuse)?;
    let _lock = LifecycleLock::take(&names, Duration::from_secs(2)).map_err(refuse)?;

    let found = preflight_on(&roots);
    if !found.is_empty() {
        return Err(Failure::Refused(found));
    }

    // 1. Stage and verify the copy: nothing running has been touched yet.
    std::fs::create_dir_all(&roots.app).map_err(|e| refuse(format!("{}: {e}", roots.app.display())))?;
    let copy = copy_path(&roots);
    let staged = sibling(&roots, ".new");
    let old = sibling(&roots, ".old");
    let _ = std::fs::remove_file(&staged);
    std::fs::copy(source, &staged).map_err(|e| refuse(format!("copying {}: {e}", source.display())))?;
    if let Err(e) = verify(&staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(refuse(format!("the agent's executable failed its check: {e}")));
    }
    say("the new agent copied and checked");

    // 2. Fence.
    let before_xml = task::xml(task::ROOT, &names.app_task).map_err(refuse)?;
    let before_enabled = task::enabled(task::ROOT, &names.app_task).map_err(refuse)?.unwrap_or(false);
    let was_running = !managed_daemons(&roots).map_err(refuse)?.is_empty();
    if before_xml.is_some() {
        task::set_enabled(task::ROOT, &names.app_task, false).map_err(refuse)?;
    }
    let unfence = || {
        if before_xml.is_some() && before_enabled {
            let _ = task::set_enabled(task::ROOT, &names.app_task, true);
        }
    };

    // 3. Stop ours.
    if let Err(e) = stop_managed(&roots, &names, say) {
        unfence();
        let _ = std::fs::remove_file(&staged);
        return Err(Failure::Refused(vec![e]));
    }

    // 4. Keep the old.
    let had_copy = copy.is_file();
    if had_copy {
        let _ = std::fs::remove_file(&old);
        if let Err(e) = std::fs::rename(&copy, &old) {
            unfence();
            let _ = std::fs::remove_file(&staged);
            if was_running {
                let _ = task::start(task::ROOT, &names.app_task);
            }
            return Err(Failure::Restored(format!("keeping the old agent: {e}")));
        }
    }

    // 5 and 6. Replace, start, prove.
    let status_path = super::default_dir().join("ak820-agent.status");
    let before = status_now(&status_path).map(|(s, _, _)| s);
    let attempt = (|| -> Result<u32, String> {
        std::fs::rename(&staged, &copy).map_err(|e| format!("putting the new agent in place: {e}"))?;
        task::register_in(task::ROOT, &names.app_task, &app_task_xml(&names, &copy))?;
        say("registered the agent's task");
        task::start(task::ROOT, &names.app_task)?;
        prove(&roots, &copy, &status_path, before.as_deref(), Duration::from_secs(20))
    })();

    match attempt {
        Ok(pid) => {
            let _ = std::fs::remove_file(&old);
            say("the agent is running");
            Ok(pid)
        }
        Err(why) => {
            say(&format!("switching on failed: {why}; putting the old agent back"));
            Err(roll_back(&roots, &names, &copy, &old, had_copy, before_xml.as_deref(), before_enabled, was_running, why, say))
        }
    }
}

/// Wait for a fresh status from a process of ours running `copy`.
fn prove(roots: &Roots, copy: &Path, status: &Path, before: Option<&str>, within: Duration) -> Result<u32, String> {
    let until = Instant::now() + within;
    let copy_final = identity::final_path(copy)?;
    loop {
        if let Some((started, Some(pid), age)) = status_now(status) {
            if Some(started.as_str()) != before && age < Duration::from_secs(60) {
                if let Verdict::Ours(p, image) = identity::classify(pid, roots) {
                    if identity::same_path(&image, &copy_final) && !p.exited() {
                        return Ok(pid);
                    }
                }
            }
        }
        if Instant::now() >= until {
            let last = last_log_line().map(|l| format!(" (its log: {l})")).unwrap_or_default();
            return Err(format!("the agent didn't report itself running within {} s{last}", within.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The daemon's log's last line: why a daemon that started didn't run.
pub fn last_log_line() -> Option<String> {
    let text = std::fs::read_to_string(super::default_dir().join("ak820-agent.log")).ok()?;
    text.lines().last().map(str::to_string)
}

#[allow(clippy::too_many_arguments)]
fn roll_back(
    roots: &Roots,
    names: &Names,
    copy: &Path,
    old: &Path,
    had_copy: bool,
    before_xml: Option<&str>,
    before_enabled: bool,
    was_running: bool,
    why: String,
    say: &dyn Fn(&str),
) -> Failure {
    let result = (|| -> Result<(), String> {
        if task::xml(task::ROOT, &names.app_task)?.is_some() {
            task::set_enabled(task::ROOT, &names.app_task, false)?;
        }
        stop_managed(roots, names, say)?;
        if had_copy {
            let _ = std::fs::remove_file(copy);
            std::fs::rename(old, copy).map_err(|e| format!("putting the old agent back: {e}"))?;
        } else {
            let _ = std::fs::remove_file(copy);
        }
        match before_xml {
            Some(xml) => {
                task::register_in(task::ROOT, &names.app_task, xml)?;
                if !before_enabled {
                    task::set_enabled(task::ROOT, &names.app_task, false)?;
                }
            }
            None => task::delete(task::ROOT, &names.app_task)?,
        }
        if was_running && before_xml.is_some() {
            task::start(task::ROOT, &names.app_task)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => Failure::Restored(why),
        Err(e) => {
            let _ = task::set_enabled(task::ROOT, &names.app_task, false);
            Failure::RepairNeeded(format!("{why}; then {e}"))
        }
    }
}

/// Switch the agent off: fence, stop, delete the app task. The copy stays.
pub fn switch_off(say: &dyn Fn(&str)) -> Result<(), Failure> {
    let refuse = |why: String| Failure::Refused(vec![why]);
    let roots = Roots::get().map_err(refuse)?;
    let names = Names::get().map_err(refuse)?;
    let _lock = LifecycleLock::take(&names, Duration::from_secs(2)).map_err(refuse)?;
    if task::xml(task::ROOT, &names.app_task).map_err(refuse)?.is_some() {
        task::set_enabled(task::ROOT, &names.app_task, false).map_err(refuse)?;
    }
    stop_managed(&roots, &names, say).map_err(|e| Failure::RepairNeeded(format!("stopping the agent: {e}")))?;
    task::delete(task::ROOT, &names.app_task).map_err(|e| Failure::RepairNeeded(format!("removing its task: {e}")))?;
    say("the agent is off");
    Ok(())
}

// ---------------------------------------------------------------------------
// Velopack's hooks, the daemon's cleanup, the leftovers
// ---------------------------------------------------------------------------

/// `--veloapp-install`: the weekly update task, for `app_exe` (Velopack's
/// `current\AK820 Agent.exe`).
pub fn register_update_task(app_exe: &Path) -> Result<(), String> {
    let names = Names::get()?;
    task::register_in(task::ROOT, &names.update_task, &update_task_xml(&names, app_exe))
}

/// `--veloapp-uninstall`, after the app has closed its other windows: the
/// update task, the app task (fenced first), the daemon, any bundled CLI
/// still running, the copy. Best effort and in that order, so a hook cut
/// short leaves least; every step's outcome is said.
pub fn uninstall_cleanup(say: &dyn Fn(&str)) {
    let (roots, names) = match (Roots::get(), Names::get()) {
        (Ok(r), Ok(n)) => (r, n),
        (Err(e), _) | (_, Err(e)) => {
            say(&format!("cleanup: {e}"));
            return;
        }
    };
    let _lock = LifecycleLock::take(&names, Duration::from_secs(5)).map_err(|e| say(&format!("cleanup: {e}")));
    match task::delete(task::ROOT, &names.update_task) {
        Ok(()) => say("removed the update task"),
        Err(e) => say(&format!("removing the update task: {e}")),
    }
    if let Ok(Some(_)) = task::xml(task::ROOT, &names.app_task) {
        let _ = task::set_enabled(task::ROOT, &names.app_task, false);
    }
    if let Err(e) = stop_managed(&roots, &names, say) {
        say(&format!("stopping the agent: {e}"));
    }
    match task::delete(task::ROOT, &names.app_task) {
        Ok(()) => say("removed the agent's task"),
        Err(e) => say(&format!("removing the agent's task: {e}")),
    }
    end_bundled_cli(&roots, say);
    for p in [copy_path(&roots), sibling(&roots, ".old"), sibling(&roots, ".new")] {
        if p.exists() {
            match std::fs::remove_file(&p) {
                Ok(()) => say(&format!("removed {}", p.display())),
                Err(e) => say(&format!("removing {}: {e}", p.display())),
            }
        }
    }
    let _ = std::fs::remove_dir(&roots.app);
}

/// End a running bundled `ak820.exe` (ours, under Velopack's root): it never
/// owns a task change, so ending it is safe.
fn end_bundled_cli(roots: &Roots, say: &dyn Fn(&str)) {
    if let Ok(found) = identity::find(&[CLI_EXE], roots) {
        for (_, v) in found {
            if let Verdict::Ours(p, image) = v {
                if identity::is_under(&image, &roots.velopack) && p.terminate().is_ok() {
                    p.wait(Duration::from_secs(2));
                    say(&format!("ended the bundled ak820.exe (pid {})", p.pid));
                }
            }
        }
    }
}

/// Is AK820 Agent installed? Velopack's uninstall entry. `Err` when the
/// registry can't say (callers count that as installed).
pub fn installed() -> Result<bool, String> {
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ};
    let w: Vec<u16> = UNINSTALL_KEY.encode_utf16().chain(std::iter::once(0)).collect();
    let mut key = HKEY::default();
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr()), None, KEY_READ, &mut key) };
    if r.is_ok() {
        unsafe {
            let _ = RegCloseKey(key);
        }
        return Ok(true);
    }
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    Err(format!("reading the uninstall entry: {}", windows::core::Error::from(r.to_hresult())))
}

/// This user's app tasks whose program no longer exists: what a cut-short
/// uninstall leaves. Inert (they start nothing), listed by `ak820 status`,
/// removed by `ak820 uninstall --app-leftovers`.
pub fn leftovers(names: &Names) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for name in task::names_in(task::ROOT)? {
        if name != names.app_task && name != names.update_task {
            continue;
        }
        let Some(xml) = task::xml(task::ROOT, &name)? else { continue };
        let user_ok = task::user_of(&xml).is_some_and(|u| u.eq_ignore_ascii_case(&names.sid));
        let missing = task::command_of(&xml).is_none_or(|c| !Path::new(&c).exists());
        if user_ok && missing {
            out.push(name);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_carry_the_sid() {
        let n = Names::for_sid("S-1-5-21-1-2-3-1001");
        assert_eq!(n.app_task, "AK820Agent-app-S-1-5-21-1-2-3-1001");
        assert_eq!(n.update_task, "AK820Agent-update-S-1-5-21-1-2-3-1001");
        assert_eq!(n.lifecycle, "ak820pro-lifecycle-S-1-5-21-1-2-3-1001");
        assert_eq!(n.stop_event(42), "ak820pro-agent-stop-S-1-5-21-1-2-3-1001-42");
    }

    #[test]
    fn the_app_task_runs_the_copy_as_the_user_with_everything_on() {
        let n = Names::for_sid("S-1-5-21-9");
        let copy = Path::new("C:\\Users\\u\\AppData\\Local\\ak820pro\\app\\ak820-agent.exe");
        let xml = app_task_xml(&n, copy);
        assert_eq!(task::user_of(&xml).as_deref(), Some("S-1-5-21-9"));
        assert_eq!(task::command_of(&xml).as_deref(), Some(copy.to_str().unwrap()));
        assert!(xml.contains("<Arguments>--clock --radio --lockchan</Arguments>"));
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<Count>999</Count>"));
        assert!(definition_is_ours(&xml, &n, copy));
        assert!(!definition_is_ours(&xml, &Names::for_sid("S-1-5-21-8"), copy));
        assert!(!definition_is_ours(&xml, &n, Path::new("C:\\elsewhere\\ak820-agent.exe")));
    }

    #[test]
    fn the_update_task_is_weekly_without_restarts_or_logon() {
        let n = Names::for_sid("S-1-5-21-9");
        let xml = update_task_xml(&n, Path::new("C:\\x\\current\\AK820 Agent.exe"));
        assert!(xml.contains("<ScheduleByWeek>"));
        assert!(xml.contains("<Arguments>--update-check</Arguments>"));
        assert!(xml.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
        assert!(!xml.contains("RestartOnFailure"));
        assert!(!xml.contains("LogonTrigger"));
    }

    #[test]
    fn clean_states() {
        let o = |task, daemons: Vec<u32>, copy| Observed { task, daemons, copy };
        assert_eq!(clean(&o(Some(true), vec![1], true)), Some(true));
        assert_eq!(clean(&o(Some(true), vec![], true)), Some(true), "on, between restarts");
        assert_eq!(clean(&o(None, vec![], true)), Some(false), "off keeps the copy");
        assert_eq!(clean(&o(None, vec![], false)), Some(false));
        assert_eq!(clean(&o(None, vec![7], true)), None, "a daemon without a task");
        assert_eq!(clean(&o(Some(false), vec![], true)), None, "left fenced");
        assert_eq!(clean(&o(Some(true), vec![], false)), None, "a task without a copy");
    }

    #[test]
    fn the_lifecycle_lock_is_exclusive_and_waits() {
        let n = Names::for_sid(&format!("TEST-{}", std::process::id()));
        let a = LifecycleLock::take(&n, Duration::from_millis(10)).unwrap();
        let n2 = n.clone();
        let t = std::thread::spawn(move || LifecycleLock::take(&n2, Duration::from_millis(50)).is_err());
        assert!(t.join().unwrap(), "busy while held by another thread");
        drop(a);
        let n3 = n.clone();
        let t = std::thread::spawn(move || LifecycleLock::take(&n3, Duration::from_millis(50)).is_ok());
        assert!(t.join().unwrap(), "free once released");
    }

    /// Nothing of the app is installed on a development machine by default;
    /// the probes answer either way without error.
    #[test]
    fn the_probes_answer() {
        installed().unwrap();
        let roots = Roots::get().unwrap();
        managed_daemons(&roots).unwrap();
        observe(&roots, &Names::get().unwrap()).unwrap();
        leftovers(&Names::get().unwrap()).unwrap();
    }
}
