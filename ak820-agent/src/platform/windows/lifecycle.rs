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
/// CLI's install and uninstall, and the PowerShell installer: this user and
/// SYSTEM may open it, no one else. Released (and closed) on drop, on the
/// thread that took it.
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
    /// observation). Busy past the wait is an error naming the controllers
    /// that could hold it.
    pub fn take(names: &Names, wait: Duration) -> Result<LifecycleLock, String> {
        let w = global(&names.lifecycle);
        let security = identity::UserOnly::new()?;
        let h = match unsafe { CreateMutexW(Some(&security.sa), false, PCWSTR(w.as_ptr())) } {
            Ok(h) => h,
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                return Err("busy: another account holds this user's lifecycle lock".into())
            }
            Err(e) => return Err(format!("the lifecycle lock: {e}")),
        };
        let ms = wait.as_millis().min(u32::MAX as u128 - 1) as u32;
        let r = unsafe { WaitForSingleObject(h, ms) };
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            return Ok(LifecycleLock(h));
        }
        unsafe { CloseHandle(h).ok() };
        let holders = Roots::get()
            .and_then(|roots| identity::find(&[APP_EXE, CLI_EXE, "powershell.exe", "pwsh.exe"], &roots))
            .map(|found| {
                found
                    .iter()
                    .filter(|(_, v)| matches!(v, Verdict::Ours(..)))
                    .map(|(e, _)| format!("{} (pid {})", e.exe, e.pid))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Err(format!(
            "busy: another AK820 Agent window, installer or command is switching the agent right now{}",
            if holders.is_empty() { String::new() } else { format!(" ({})", holders.join(", ")) }
        ))
    }
}

// ---------------------------------------------------------------------------
// What is there
// ---------------------------------------------------------------------------

/// The managed daemons running: `ak820-agent.exe` processes of ours whose
/// image is under the app's root. A process of that name that can't be
/// identified is an error: callers refuse rather than guess (codex, 3).
pub fn managed_daemons(roots: &Roots) -> Result<Vec<Proc>, String> {
    let mut ours = Vec::new();
    for (e, v) in identity::find(&[DAEMON_EXE], roots)? {
        match v {
            Verdict::Ours(p, image) if identity::is_under(&image, &roots.app) => ours.push(p),
            Verdict::Ours(..) | Verdict::NotOurs => {}
            Verdict::Unknown(why) => return Err(format!("could not identify {} (pid {}): {why}", e.exe, e.pid)),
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

fn same_place(a: &Path, b: &Path) -> bool {
    match (identity::final_path(a), identity::final_path(b)) {
        (Ok(x), Ok(y)) => identity::same_path(&x, &y),
        _ => identity::same_path(a, b),
    }
}

/// A registered definition, judged: this user's principal, exactly one
/// action, that action's program and arguments as expected (codex, 1: a
/// name with the SID in it proves neither).
pub fn definition_is(xml: &str, names: &Names, program: &dyn Fn(&Path) -> bool, args: &str) -> bool {
    let user_ok = task::user_of(xml).is_some_and(|u| u.eq_ignore_ascii_case(&names.sid));
    let one_action = xml.matches("<Exec>").count() == 1 && !xml.contains("<ComHandler>") && !xml.contains("<SendEmail>") && !xml.contains("<ShowMessage>");
    let cmd_ok = task::command_of(xml).is_some_and(|c| program(Path::new(&c)));
    let args_ok = task::arguments_of(xml).unwrap_or_default().trim() == args;
    user_ok && one_action && cmd_ok && args_ok
}

/// Is a registered definition the app task as this user's, running `copy`?
pub fn definition_is_ours(xml: &str, names: &Names, copy: &Path) -> bool {
    definition_is(xml, names, &|c| same_place(c, copy), DAEMON_ARGS)
}

/// What a task's name holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskCheck {
    Absent,
    /// Ours, with its definition and whether it's enabled.
    Ours { xml: String, enabled: bool },
    /// Something else under our name: never touched.
    Foreign(String),
}

/// The app task, checked.
pub fn check_app_task(names: &Names, roots: &Roots) -> Result<TaskCheck, String> {
    let copy = copy_path(roots);
    match task::xml(task::ROOT, &names.app_task)? {
        None => Ok(TaskCheck::Absent),
        Some(xml) if definition_is_ours(&xml, names, &copy) => {
            let enabled = task::enabled(task::ROOT, &names.app_task)?.unwrap_or(false);
            Ok(TaskCheck::Ours { xml, enabled })
        }
        Some(_) => Ok(TaskCheck::Foreign(format!(
            "the task \\{} runs something other than AK820 Agent's own copy; it is left alone (remove it in Task Scheduler)",
            names.app_task
        ))),
    }
}

/// The update task, checked: this user's, `--update-check` of an
/// `AK820 Agent.exe` under Velopack's root.
pub fn check_update_task(names: &Names, roots: &Roots) -> Result<TaskCheck, String> {
    let ours = |c: &Path| {
        identity::is_under(c, &roots.velopack) && c.file_name().is_some_and(|n| n.eq_ignore_ascii_case(APP_EXE))
    };
    match task::xml(task::ROOT, &names.update_task)? {
        None => Ok(TaskCheck::Absent),
        Some(xml) if definition_is(&xml, names, &ours, "--update-check") => Ok(TaskCheck::Ours { xml, enabled: true }),
        Some(_) => Ok(TaskCheck::Foreign(format!(
            "the task \\{} runs something other than AK820 Agent's update check; it is left alone",
            names.update_task
        ))),
    }
}

/// What the window shows about the agent, observed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    /// The app task: `None` not registered, else enabled or not.
    pub task: Option<bool>,
    /// A task under our name that isn't ours.
    pub foreign: bool,
    /// Running managed daemons (pids).
    pub daemons: Vec<u32>,
    /// The copy exists.
    pub copy: bool,
}

pub fn observe(roots: &Roots, names: &Names) -> Result<Observed, String> {
    let check = check_app_task(names, roots)?;
    Ok(Observed {
        task: match &check {
            TaskCheck::Ours { enabled, .. } => Some(*enabled),
            TaskCheck::Foreign(_) => Some(false),
            TaskCheck::Absent => None,
        },
        foreign: matches!(check, TaskCheck::Foreign(_)),
        daemons: managed_daemons(roots)?.iter().map(|p| p.pid).collect(),
        copy: copy_path(roots).is_file(),
    })
}

/// The two clean states: on (ours, enabled, the copy there) and off
/// (nothing registered, nothing running). Anything else wants Repair. (The
/// app adds what only it can see: a copy of another version, a start that
/// never reports.)
pub fn clean(o: &Observed) -> Option<bool> {
    if o.foreign {
        return None;
    }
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
        Ok(true) if !ours && !agent_held => found.push("Another program holds the keyboard's clock.".into()),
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
/// and exits), then the task's stop (only for our own task), then its
/// verified handle. Confirmed by the handles it was verified through, and
/// then by a fresh look (a start already on its way when the task was
/// fenced shows up there).
pub fn stop_managed(roots: &Roots, names: &Names, say: &dyn Fn(&str)) -> Result<(), String> {
    for _round in 0..3 {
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
            continue;
        }
        if matches!(check_app_task(names, roots)?, TaskCheck::Ours { .. }) {
            let _ = task::stop(task::ROOT, &names.app_task);
            if all_gone(Duration::from_secs(3)) {
                say("the agent stopped (its task was ended)");
                continue;
            }
        }
        for d in &daemons {
            d.terminate()?;
        }
        if !all_gone(Duration::from_secs(3)) {
            return Err("the agent did not exit after being asked, stopped and ended".into());
        }
        say("the agent was ended");
    }
    if managed_daemons(roots)?.is_empty() {
        Ok(())
    } else {
        Err("an agent kept starting again while being stopped".into())
    }
}

// ---------------------------------------------------------------------------
// On, Off
// ---------------------------------------------------------------------------

/// Why an operation didn't finish.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// Refused before anything changed, with the reasons.
    Refused(Vec<String>),
    /// Failed, and what was there before is back: proven (its task as it
    /// was, and a running agent running again and reporting).
    Restored(String),
    /// Failed, and what was there before isn't proven back: the task is
    /// left disabled where it is ours.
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

/// The status file's `started`, `pid` and age.
fn status_now(path: &Path) -> Option<(String, Option<u32>, Duration)> {
    let pairs = crate::status::read(path)?;
    let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    let age = std::fs::metadata(path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    Some((get("started")?, get("pid").and_then(|p| p.parse().ok()), age))
}

fn status_path() -> PathBuf {
    super::default_dir().join("ak820-agent.status")
}

/// What was there before an operation changed anything: what a restore
/// must prove back.
struct Before {
    xml: Option<String>,
    enabled: bool,
    running: bool,
    had_copy: bool,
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
    let (before_xml, before_enabled) = match check_app_task(&names, &roots).map_err(refuse)? {
        TaskCheck::Foreign(why) => return Err(refuse(why)),
        TaskCheck::Ours { xml, enabled } => (Some(xml), enabled),
        TaskCheck::Absent => (None, false),
    };
    let running = !managed_daemons(&roots).map_err(refuse)?.is_empty();
    if running && before_xml.is_none() {
        return Err(refuse(
            "an AK820 agent is running without its task; switch it off first (nothing can put it back as it was)".into(),
        ));
    }

    // 1. Stage and verify the copy: nothing running has been touched yet.
    std::fs::create_dir_all(&roots.app).map_err(|e| refuse(format!("{}: {e}", roots.app.display())))?;
    Roots::check(&roots.app).map_err(refuse)?;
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
    let before = Before { xml: before_xml, enabled: before_enabled, running, had_copy: copy.is_file() };
    let started_at = identity::now_filetime();

    // 2-6, any failure restored and proven, or Repair needed.
    let attempt = (|| -> Result<u32, String> {
        // 2. Fence.
        if before.xml.is_some() {
            task::set_enabled(task::ROOT, &names.app_task, false)?;
        }
        // 3. Stop ours.
        stop_managed(&roots, &names, say)?;
        // 4. Keep the old.
        if before.had_copy {
            let _ = std::fs::remove_file(&old);
            std::fs::rename(&copy, &old).map_err(|e| format!("keeping the old agent: {e}"))?;
        }
        // 5. Replace.
        std::fs::rename(&staged, &copy).map_err(|e| format!("putting the new agent in place: {e}"))?;
        task::register_in(task::ROOT, &names.app_task, &app_task_xml(&names, &copy))?;
        say("registered the agent's task");
        // 6. Start and prove.
        task::start(task::ROOT, &names.app_task)?;
        prove(&roots, &names, &copy, started_at, Duration::from_secs(20))
    })();

    match attempt {
        Ok(pid) => {
            let _ = std::fs::remove_file(&old);
            say("the agent is running");
            Ok(pid)
        }
        Err(why) => {
            let _ = std::fs::remove_file(&staged);
            say(&format!("switching on failed: {why}; putting back what was there"));
            Err(restore(&roots, &names, &copy, &old, &before, why, say))
        }
    }
}

/// Wait for the new generation: a process of ours running `copy`, started
/// after `since`, named by a status file written since, with the task still
/// ours and enabled.
fn prove(roots: &Roots, names: &Names, copy: &Path, since: u64, within: Duration) -> Result<u32, String> {
    let until = Instant::now() + within;
    let copy_final = identity::final_path(copy)?;
    let status = status_path();
    loop {
        if let Some((_, Some(pid), age)) = status_now(&status) {
            if age < within + Duration::from_secs(5) {
                if let Verdict::Ours(p, image) = identity::classify(pid, roots) {
                    let new_generation = p.created().is_some_and(|c| c >= since);
                    if identity::same_path(&image, &copy_final) && new_generation && !p.exited() {
                        match check_app_task(names, roots)? {
                            TaskCheck::Ours { enabled: true, .. } => return Ok(pid),
                            _ => return Err("the agent's task changed while it started".into()),
                        }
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
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(super::default_dir().join("ak820-agent.log")).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(4096))).ok()?;
    let mut tail = Vec::new();
    f.read_to_end(&mut tail).ok()?;
    String::from_utf8_lossy(&tail).lines().last().map(str::to_string)
}

/// Put back what was there before a failed On, and prove it; anything less
/// is Repair needed (codex, 7).
fn restore(roots: &Roots, names: &Names, copy: &Path, old: &Path, before: &Before, why: String, say: &dyn Fn(&str)) -> Failure {
    let since = identity::now_filetime();
    let result = (|| -> Result<(), String> {
        match check_app_task(names, roots)? {
            TaskCheck::Ours { .. } => task::set_enabled(task::ROOT, &names.app_task, false)?,
            TaskCheck::Foreign(w) => return Err(w),
            TaskCheck::Absent => {}
        }
        stop_managed(roots, names, say)?;
        if before.had_copy && old.is_file() {
            let _ = std::fs::remove_file(copy);
            std::fs::rename(old, copy).map_err(|e| format!("putting the old agent back: {e}"))?;
        } else if !before.had_copy {
            let _ = std::fs::remove_file(copy);
        }
        match &before.xml {
            Some(xml) => {
                task::register_in(task::ROOT, &names.app_task, xml)?;
                task::set_enabled(task::ROOT, &names.app_task, before.enabled)?;
            }
            None => task::delete(task::ROOT, &names.app_task)?,
        }
        // the registration as it was
        match (check_app_task(names, roots)?, &before.xml) {
            (TaskCheck::Ours { enabled, .. }, Some(_)) if enabled == before.enabled => {}
            (TaskCheck::Absent, None) => {}
            _ => return Err("the agent's task isn't as it was".into()),
        }
        if before.running {
            task::start(task::ROOT, &names.app_task)?;
            prove(roots, names, copy, since, Duration::from_secs(20)).map_err(|e| format!("the old agent: {e}"))?;
        } else if !managed_daemons(roots)?.is_empty() {
            return Err("an agent is running that wasn't before".into());
        }
        Ok(())
    })();
    match result {
        Ok(()) => Failure::Restored(why),
        Err(e) => {
            if matches!(check_app_task(names, roots), Ok(TaskCheck::Ours { .. })) {
                let _ = task::set_enabled(task::ROOT, &names.app_task, false);
            }
            Failure::RepairNeeded(format!("{why}; then putting it back: {e}"))
        }
    }
}

/// Switch the agent off: fence, stop, delete the app task, and check that
/// nothing of it runs or is registered. The copy stays.
pub fn switch_off(say: &dyn Fn(&str)) -> Result<(), Failure> {
    let refuse = |why: String| Failure::Refused(vec![why]);
    let roots = Roots::get().map_err(refuse)?;
    let names = Names::get().map_err(refuse)?;
    let _lock = LifecycleLock::take(&names, Duration::from_secs(2)).map_err(refuse)?;
    let ours = match check_app_task(&names, &roots).map_err(refuse)? {
        TaskCheck::Foreign(why) => return Err(refuse(why)),
        TaskCheck::Ours { .. } => true,
        TaskCheck::Absent => false,
    };
    // refuse on an agent that can't be identified before changing anything
    managed_daemons(&roots).map_err(refuse)?;
    let repair = |why: String| Failure::RepairNeeded(why);
    if ours {
        task::set_enabled(task::ROOT, &names.app_task, false).map_err(refuse)?;
    }
    stop_managed(&roots, &names, say).map_err(|e| repair(format!("stopping the agent: {e}")))?;
    if ours {
        task::wait_stopped(task::ROOT, &names.app_task, Duration::from_secs(5)).map_err(repair)?;
        task::delete(task::ROOT, &names.app_task).map_err(|e| repair(format!("removing its task: {e}")))?;
    }
    // the postcondition, observed
    let o = observe(&roots, &names).map_err(repair)?;
    if o.task.is_some() || !o.daemons.is_empty() {
        return Err(repair("the agent's task or process is still there".into()));
    }
    say("the agent is off");
    Ok(())
}

// ---------------------------------------------------------------------------
// Velopack's hooks, the daemon's cleanup, the leftovers
// ---------------------------------------------------------------------------

/// `--veloapp-install`: the weekly update task, for `app_exe` (Velopack's
/// `current\AK820 Agent.exe`). A task of another's under the name is left
/// alone and refused.
pub fn register_update_task(app_exe: &Path) -> Result<(), String> {
    let names = Names::get()?;
    let roots = Roots::get()?;
    let _lock = LifecycleLock::take(&names, Duration::from_secs(10))?;
    if let TaskCheck::Foreign(why) = check_update_task(&names, &roots)? {
        return Err(why);
    }
    task::register_in(task::ROOT, &names.update_task, &update_task_xml(&names, app_exe))
}

/// `--veloapp-uninstall`, with the lifecycle lock already held by the hook
/// and the app's other windows closed: the update task, the app task
/// (fenced first), the daemon, any bundled CLI still running, the copy.
/// Only what is verified as ours is touched; a root that resolves somewhere
/// else stops every deletion (codex, 4). Best effort and in that order, so
/// a hook cut short leaves least; every step's outcome is said.
pub fn uninstall_cleanup(_held: &LifecycleLock, say: &dyn Fn(&str)) {
    let (roots, names) = match (Roots::get(), Names::get()) {
        (Ok(r), Ok(n)) => (r, n),
        (Err(e), _) | (_, Err(e)) => {
            say(&format!("cleanup: {e}"));
            return;
        }
    };
    let roots_ok = match Roots::check(&roots.app).and(Roots::check(&roots.velopack)) {
        Ok(()) => true,
        Err(e) => {
            say(&format!("cleanup: not deleting any files: {e}"));
            false
        }
    };
    match check_update_task(&names, &roots) {
        Ok(TaskCheck::Ours { .. }) => match task::delete(task::ROOT, &names.update_task) {
            Ok(()) => say("removed the update task"),
            Err(e) => say(&format!("removing the update task: {e}")),
        },
        Ok(TaskCheck::Foreign(why)) => say(&why),
        Ok(TaskCheck::Absent) => {}
        Err(e) => say(&format!("the update task: {e}")),
    }
    let app_task = check_app_task(&names, &roots);
    if let Ok(TaskCheck::Ours { .. }) = app_task {
        let _ = task::set_enabled(task::ROOT, &names.app_task, false);
    }
    if let Err(e) = stop_managed(&roots, &names, say) {
        say(&format!("stopping the agent: {e}"));
    }
    match app_task {
        Ok(TaskCheck::Ours { .. }) => match task::delete(task::ROOT, &names.app_task) {
            Ok(()) => say("removed the agent's task"),
            Err(e) => say(&format!("removing the agent's task: {e}")),
        },
        Ok(TaskCheck::Foreign(why)) => say(&why),
        Ok(TaskCheck::Absent) => {}
        Err(e) => say(&format!("the agent's task: {e}")),
    }
    end_bundled_cli(&roots, say);
    if !roots_ok {
        return;
    }
    for p in [copy_path(&roots), sibling(&roots, ".old"), sibling(&roots, ".new")] {
        if p.exists() {
            match std::fs::remove_file(&p) {
                Ok(()) => say(&format!("removed {}", p.display())),
                Err(e) => say(&format!("removing {}: {e}", p.display())),
            }
        }
    }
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

/// Does a program path name a missing file? `None` when that can't be told
/// (an error other than not-found): not a leftover then.
fn missing(p: &Path) -> Option<bool> {
    match std::fs::metadata(p) {
        Ok(_) => Some(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(true),
        Err(_) => None,
    }
}

/// This user's app tasks whose program no longer exists: what a cut-short
/// uninstall leaves. Each is verified as one of ours (principal, one
/// action, the program's place under our roots and its arguments) before it
/// counts. Inert (they start nothing), listed by `ak820 status`, removed by
/// `ak820 uninstall --app-leftovers`.
pub fn leftovers(names: &Names) -> Result<Vec<String>, String> {
    let roots = Roots::get()?;
    let mut out = Vec::new();
    let app_prog = |c: &Path| identity::is_under(c, &roots.app) && missing(c) == Some(true);
    let update_prog = |c: &Path| identity::is_under(c, &roots.velopack) && missing(c) == Some(true);
    if let Some(xml) = task::xml(task::ROOT, &names.app_task)? {
        if definition_is(&xml, names, &app_prog, DAEMON_ARGS) {
            out.push(names.app_task.clone());
        }
    }
    if let Some(xml) = task::xml(task::ROOT, &names.update_task)? {
        if definition_is(&xml, names, &update_prog, "--update-check") {
            out.push(names.update_task.clone());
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
        let o = |task, daemons: Vec<u32>, copy| Observed { task, foreign: false, daemons, copy };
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
