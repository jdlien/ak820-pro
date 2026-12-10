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
            Verdict::Ours(p, image) if identity::is_under(&image, &roots.app) && identity::named_like(&image, DAEMON_EXE) => ours.push(p),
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

/// Where a task's program points (codex, the code's verify, 1): its final
/// path when it exists; its own form when it is confirmed missing, and only
/// a plain absolute path with no `.` or `..` components; otherwise not
/// judged, which never counts as ours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Found(PathBuf),
    Missing(PathBuf),
    Unknown,
}

pub fn place(program: &str) -> Place {
    let raw = program.trim().trim_matches('"');
    let p = Path::new(raw);
    // the text itself, not `components()`, which drops a `.` mid-path
    if !p.is_absolute() || raw.split(['\\', '/']).any(|c| c == "." || c == "..") {
        return Place::Unknown;
    }
    match std::fs::metadata(p) {
        Ok(_) => identity::final_path(p).map(Place::Found).unwrap_or(Place::Unknown),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Place::Missing(p.to_path_buf()),
        Err(_) => Place::Unknown,
    }
}

/// A registered task, judged from the scheduler's own objects: this user's
/// principal, exactly one action, an executable, its program where it
/// should be and its arguments as expected. A name with the SID in it
/// proves none of that.
pub fn facts_are(f: &task::Facts, names: &Names, program: &dyn Fn(&Place) -> bool, args: &str) -> bool {
    let user_ok = f.user_sid.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(&names.sid));
    match f.actions.as_slice() {
        [task::Action::Exec { path, arguments }] => user_ok && arguments.trim() == args && program(&place(path)),
        _ => false,
    }
}

/// The app task's program: this copy.
fn is_copy(roots: &Roots) -> impl Fn(&Place) -> bool + '_ {
    move |pl| {
        let copy = copy_path(roots);
        match pl {
            Place::Found(f) => identity::final_path(&copy).is_ok_and(|c| identity::same_path(f, &c)),
            Place::Missing(l) => identity::same_path(l, &copy),
            Place::Unknown => false,
        }
    }
}

/// The update task's program: an `AK820 Agent.exe` under Velopack's root.
fn is_update_check(roots: &Roots) -> impl Fn(&Place) -> bool + '_ {
    move |pl| match pl {
        Place::Found(p) | Place::Missing(p) => {
            identity::is_under(p, &roots.velopack) && p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(APP_EXE))
        }
        Place::Unknown => false,
    }
}

/// What a task's name holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskCheck {
    Absent,
    /// Ours: its definition (to put back as it was), its facts, enabled.
    Ours { xml: String, facts: task::Facts, enabled: bool },
    /// Something else under our name: never touched.
    Foreign(String),
}

fn check_task(
    name: &str,
    names: &Names,
    program: &dyn Fn(&Place) -> bool,
    args: &str,
    what: &str,
) -> Result<TaskCheck, String> {
    let Some(facts) = task::facts(task::ROOT, name)? else { return Ok(TaskCheck::Absent) };
    if !facts_are(&facts, names, program, args) {
        return Ok(TaskCheck::Foreign(format!(
            "the task \\{name} runs something other than {what}; it is left alone (remove it in Task Scheduler)"
        )));
    }
    let Some(xml) = task::xml(task::ROOT, name)? else { return Ok(TaskCheck::Absent) };
    let enabled = facts.enabled;
    Ok(TaskCheck::Ours { xml, facts, enabled })
}

/// The app task, checked. A root that resolves elsewhere is an error before
/// anything is judged: through a junction, a task running a program outside
/// the root would compare equal to the "copy" (codex, the second verify, 3),
/// so every caller that would change the task refuses instead.
pub fn check_app_task(names: &Names, roots: &Roots) -> Result<TaskCheck, String> {
    Roots::check(&roots.app)?;
    check_task(&names.app_task, names, &is_copy(roots), DAEMON_ARGS, "AK820 Agent's own copy of the agent")
}

/// The update task, checked: this user's, `--update-check` of an
/// `AK820 Agent.exe` under Velopack's root (checked as above).
pub fn check_update_task(names: &Names, roots: &Roots) -> Result<TaskCheck, String> {
    Roots::check(&roots.velopack)?;
    check_task(&names.update_task, names, &is_update_check(roots), "--update-check", "AK820 Agent's update check")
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
            // the retired Python agents (JD, 12-08): a leftover task of an old
            // install, removed in PowerShell
            format!(
                "A task of the retired Python agents is still registered ({py}). Remove it first, in PowerShell: \
                 Stop-ScheduledTask -TaskPath '\\ak820pro\\' -TaskName {py}; \
                 Unregister-ScheduledTask -TaskPath '\\ak820pro\\' -TaskName {py} -Confirm:$false"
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

/// Who wrote a status file: its `pid` and that process's `pid_created`.
/// A file without both proves nothing.
fn writer_of(pairs: &[(String, String)]) -> Option<(u32, u64)> {
    let get = |k: &str| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    Some((get("pid")?.parse().ok()?, get("pid_created")?.parse().ok()?))
}

/// The managed daemons running now, as identities (pid, creation time): a
/// generation the proof must not take for the new one.
/// Taken before the task can start anything (before it is registered or
/// re-enabled), so a start by its logon trigger in between is still the new
/// generation, never excluded; a creation time that can't be read fails
/// the snapshot rather than leave a hole in it (codex, the third verify, 2).
fn generations(roots: &Roots) -> Result<Vec<(u32, u64)>, String> {
    managed_daemons(roots)?
        .iter()
        .map(|p| p.created().map(|c| (p.pid, c)).ok_or_else(|| format!("the agent's start time (pid {})", p.pid)))
        .collect()
}

fn status_path() -> PathBuf {
    super::default_dir().join("ak820-agent.status")
}

/// What was there before an operation changed anything: what a restore
/// must prove back (codex, the code's verify, 2: the exact executable, the
/// complete definition, the enabled state, whether it ran).
struct Before {
    xml: Option<String>,
    facts: Option<task::Facts>,
    running: bool,
    /// The copy's bytes, by hash; `None` only when it was confirmed absent.
    copy_sha: Option<[u8; 32]>,
}

/// What this operation has done so far: a restore undoes exactly that.
#[derive(Default)]
struct Done {
    /// The copy was moved to `.old` by this operation.
    backed_up: bool,
    /// The task's registration was touched (fenced, replaced or deleted).
    task_touched: bool,
}

/// A file's hash. `Ok(None)` only when the file is confirmed not there: one
/// that can't be read is an error, never taken for absence, or a restore
/// would delete an original it couldn't read (codex, the second verify, 1).
fn sha_of(p: &Path) -> Result<Option<[u8; 32]>, String> {
    match std::fs::read(p) {
        Ok(b) => Ok(Some(sha256(&b))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("reading {}: {e}", p.display())),
    }
}

/// SHA-256, for telling copies apart (FIPS 180-4; the agent has no hash
/// crate, and this needs none).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
        0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
        0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
        0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// Before anything else, an earlier operation's leftovers settled under the
/// lock: a `.old` beside a copy is stale and goes (it is never taken for
/// this operation's backup); a `.old` with no copy is an interrupted
/// replacement, and becomes the copy again.
fn settle_leftovers(roots: &Roots, say: &dyn Fn(&str)) -> Result<(), String> {
    let (copy, old, staged) = (copy_path(roots), sibling(roots, ".old"), sibling(roots, ".new"));
    let _ = std::fs::remove_file(&staged);
    if old.is_file() {
        if copy.is_file() {
            std::fs::remove_file(&old).map_err(|e| format!("removing a stale {}: {e}", old.display()))?;
        } else {
            std::fs::rename(&old, &copy).map_err(|e| format!("recovering {}: {e}", old.display()))?;
            say("an interrupted switch's agent was put back in place");
        }
    }
    Ok(())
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
    let (before_xml, before_facts) = match check_app_task(&names, &roots).map_err(refuse)? {
        TaskCheck::Foreign(why) => return Err(refuse(why)),
        TaskCheck::Ours { xml, facts, .. } => (Some(xml), Some(facts)),
        TaskCheck::Absent => (None, None),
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
    settle_leftovers(&roots, say).map_err(refuse)?;
    let copy = copy_path(&roots);
    let staged = sibling(&roots, ".new");
    let old = sibling(&roots, ".old");
    std::fs::copy(source, &staged).map_err(|e| refuse(format!("copying {}: {e}", source.display())))?;
    if let Err(e) = verify(&staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(refuse(format!("the agent's executable failed its check: {e}")));
    }
    // Both hashes before anything is fenced: an original that can't be read
    // couldn't be put back, so nothing starts.
    let hashes = match (sha_of(&staged), sha_of(&copy)) {
        (Ok(Some(s)), Ok(c)) => Ok((s, c)),
        (Ok(None), _) => Err("the staged agent is gone".to_string()),
        (Err(e), _) => Err(e),
        (_, Err(e)) => Err(format!("the agent there now can't be read, so it couldn't be put back: {e}")),
    };
    let (staged_sha, copy_sha) = match hashes {
        Ok(h) => h,
        Err(e) => {
            let _ = std::fs::remove_file(&staged);
            return Err(refuse(e));
        }
    };
    say("the new agent copied and checked");
    let before = Before { xml: before_xml, facts: before_facts, running, copy_sha };
    let mut done = Done::default();

    // 2-6, any failure restored and proven, or Repair needed.
    let attempt = (|| -> Result<u32, String> {
        // 2. Fence.
        if before.xml.is_some() {
            done.task_touched = true;
            task::set_enabled(task::ROOT, &names.app_task, false)?;
        }
        // 3. Stop ours, and the scheduler's instance with them: one still
        // running would make the Run below a no-op under IgnoreNew (codex,
        // the second verify).
        stop_managed(&roots, &names, say)?;
        if before.xml.is_some() {
            task::wait_stopped(task::ROOT, &names.app_task, Duration::from_secs(5))?;
        }
        // What runs now, before the task can start anything again.
        let prior = generations(&roots)?;
        // 4. Keep the old.
        if before.copy_sha.is_some() {
            std::fs::rename(&copy, &old).map_err(|e| format!("keeping the old agent: {e}"))?;
            done.backed_up = true;
        }
        // 5. Replace.
        std::fs::rename(&staged, &copy).map_err(|e| format!("putting the new agent in place: {e}"))?;
        done.task_touched = true;
        task::register_in(task::ROOT, &names.app_task, &app_task_xml(&names, &copy))?;
        say("registered the agent's task");
        // 6. Start and prove.
        task::start(task::ROOT, &names.app_task)?;
        prove(&roots, &names, &copy, &staged_sha, &prior, Duration::from_secs(20))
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
            Err(restore(&roots, &names, &copy, &old, &before, &done, why, say))
        }
    }
}

/// Wait for the new generation (codex, the code's verify, 5, and its second
/// verify, 2): a status file written by exactly the process it names, its
/// `pid_created` equal to that process's own creation time (so neither a
/// dead generation's file nor a reused pid passes, and no clock is
/// compared); a process of ours that wasn't running before the start
/// (`prior`), running `copy`, whose bytes are still the ones staged and
/// checked; with the task still ours and enabled.
fn prove(roots: &Roots, names: &Names, copy: &Path, sha: &[u8; 32], prior: &[(u32, u64)], within: Duration) -> Result<u32, String> {
    let until = Instant::now() + within;
    let copy_final = identity::final_path(copy)?;
    let status = status_path();
    loop {
        if let Some((pid, created)) = crate::status::read(&status).as_deref().and_then(writer_of) {
            if let Verdict::Ours(p, image) = identity::classify(pid, roots) {
                let wrote_it = p.created() == Some(created);
                let new_generation = !prior.contains(&(pid, created));
                if wrote_it && new_generation && identity::same_path(&image, &copy_final) && !p.exited() {
                    if sha_of(copy)?.as_ref() != Some(sha) {
                        return Err("the agent's executable changed while it started".into());
                    }
                    match check_app_task(names, roots)? {
                        TaskCheck::Ours { enabled: true, .. } => return Ok(pid),
                        _ => return Err("the agent's task changed while it started".into()),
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

/// Put back what was there before a failed On, undoing exactly what this
/// operation did, and prove it: the executable by its hash, the complete
/// definition by its facts, the enabled state, and a running agent running
/// again as a new generation. Anything less is Repair needed (codex, the
/// code's verify, 2).
#[allow(clippy::too_many_arguments)]
fn restore(roots: &Roots, names: &Names, copy: &Path, old: &Path, before: &Before, done: &Done, why: String, say: &dyn Fn(&str)) -> Failure {
    let result = (|| -> Result<(), String> {
        let registered = match check_app_task(names, roots)? {
            TaskCheck::Ours { .. } => {
                task::set_enabled(task::ROOT, &names.app_task, false)?;
                true
            }
            TaskCheck::Foreign(w) => return Err(w),
            TaskCheck::Absent => false,
        };
        stop_managed(roots, names, say)?;
        if registered {
            task::wait_stopped(task::ROOT, &names.app_task, Duration::from_secs(5))?;
        }
        // what runs now, before the task is put back and can start anything
        let prior = generations(roots)?;
        // the executable: this operation's backup, and only that
        if done.backed_up {
            if sha_of(old)? != before.copy_sha {
                return Err("the old agent's backup isn't the agent that was there".into());
            }
            let _ = std::fs::remove_file(copy);
            std::fs::rename(old, copy).map_err(|e| format!("putting the old agent back: {e}"))?;
        } else if before.copy_sha.is_none() {
            // confirmed absent before (sha_of): this operation's copy goes
            let _ = std::fs::remove_file(copy);
        }
        // an unreadable copy is an error here, never "absent"
        if sha_of(copy)? != before.copy_sha {
            return Err("the agent's executable isn't the one that was there".into());
        }
        // the registration, complete
        if done.task_touched {
            match &before.xml {
                Some(xml) => task::register_in(task::ROOT, &names.app_task, xml)?,
                None => task::delete(task::ROOT, &names.app_task)?,
            }
        }
        match &before.facts {
            Some(f) => {
                task::set_enabled(task::ROOT, &names.app_task, f.enabled)?;
                if task::facts(task::ROOT, &names.app_task)?.as_ref() != Some(f) {
                    return Err("the agent's task isn't as it was".into());
                }
            }
            None => {
                if task::facts(task::ROOT, &names.app_task)?.is_some() {
                    return Err("a task is registered that wasn't".into());
                }
            }
        }
        // what ran, running again; what didn't, not running
        if before.running {
            let sha = before.copy_sha.ok_or("an agent ran without its copy")?;
            task::start(task::ROOT, &names.app_task)?;
            prove(roots, names, copy, &sha, &prior, Duration::from_secs(20)).map_err(|e| format!("the old agent: {e}"))?;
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
    // before any task is touched (codex, the second verify, 3)
    Roots::check(&roots.app).map_err(refuse)?;
    Roots::check(&roots.velopack).map_err(refuse)?;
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
    // A root that resolves elsewhere stops the cleanup before any task is
    // touched too: through it, a task running another program could be
    // judged ours (codex, the second verify, 3).
    if let Err(e) = Roots::check(&roots.app).and(Roots::check(&roots.velopack)) {
        say(&format!("cleanup: not touching any task or file: {e}"));
        return;
    }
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
    let flasher = flasher_path(&roots);
    for p in [copy_path(&roots), sibling(&roots, ".old"), sibling(&roots, ".new"), flasher.with_extension("exe.new"), flasher] {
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
                if identity::is_under(&image, &roots.velopack) && identity::named_like(&image, CLI_EXE) && p.terminate().is_ok() {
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

/// The flasher's copy beside the agent's (firmware updates, F4): the agent
/// starts it from its own folder (`fw_plat::FLASHER_EXE` beside its
/// executable), outside Velopack's, so applying an app update can't end a
/// flash.
pub fn flasher_path(roots: &Roots) -> PathBuf {
    roots.app.join(super::fw_hw::FLASHER_EXE)
}

/// Put this version's flasher (`source`, Velopack's `current\`) beside the
/// agent's copy: copied to `.new`, checked by `verify` (the app's own
/// signature, the kept manifest's hash), and moved over the old one. The
/// same bytes already there: nothing to do. The app calls this only while no
/// update runs (its hands-off rule); a flasher that is running can't be
/// replaced, so the move fails and it stays as it is. A version without a
/// flasher removes nothing: the agent refuses an update with none beside it.
pub fn install_flasher(source: &Path, verify: &dyn Fn(&Path) -> Result<(), String>, say: &dyn Fn(&str)) -> Result<(), String> {
    let roots = Roots::get()?;
    Roots::check(&roots.app)?;
    let names = Names::get()?;
    let _lock = LifecycleLock::take(&names, Duration::from_secs(2))?;
    let dst = flasher_path(&roots);
    let want = sha_of(source)?.ok_or_else(|| format!("this version has no flasher ({})", source.display()))?;
    if sha_of(&dst)? == Some(want) {
        return Ok(());
    }
    std::fs::create_dir_all(&roots.app).map_err(|e| format!("{}: {e}", roots.app.display()))?;
    Roots::check(&roots.app)?;
    let staged = dst.with_extension("exe.new");
    let _ = std::fs::remove_file(&staged);
    let checked = std::fs::copy(source, &staged)
        .map_err(|e| format!("copying {}: {e}", source.display()))
        .and_then(|_| verify(&staged).map_err(|e| format!("the flasher failed its check: {e}")))
        .and_then(|_| match sha_of(&staged)? {
            Some(s) if s == want => Ok(()),
            _ => Err("the flasher changed while it was copied".to_string()),
        })
        .and_then(|_| std::fs::rename(&staged, &dst).map_err(|e| format!("putting the flasher in place (is one running?): {e}")));
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&staged);
        return Err(e);
    }
    say("the flasher copied beside the agent");
    Ok(())
}

/// This user's app tasks whose program no longer exists: what a cut-short
/// uninstall leaves. Each is verified as one of ours from the scheduler's
/// own objects (principal, one action, its program confirmed missing in
/// its place under our roots, its arguments) before it counts. Inert (they
/// start nothing), listed by `ak820 status`, removed by `ak820 uninstall
/// --app-leftovers`.
pub fn leftovers(names: &Names) -> Result<Vec<String>, String> {
    let roots = Roots::get()?;
    // judged by where a missing program was: meaningless through a root
    // that resolves elsewhere (codex, the third verify, 3)
    Roots::check(&roots.app)?;
    Roots::check(&roots.velopack)?;
    let gone_from = |root: &Path| {
        let root = root.to_path_buf();
        move |pl: &Place| matches!(pl, Place::Missing(p) if identity::is_under(p, &root))
    };
    let mut out = Vec::new();
    if let Some(f) = task::facts(task::ROOT, &names.app_task)? {
        if facts_are(&f, names, &gone_from(&roots.app), DAEMON_ARGS) {
            out.push(names.app_task.clone());
        }
    }
    if let Some(f) = task::facts(task::ROOT, &names.update_task)? {
        if facts_are(&f, names, &gone_from(&roots.velopack), "--update-check") {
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
        // judged from facts: the user, one exec action, its program, its arguments
        let exec = |path: &str, args: &str| task::Action::Exec { path: path.into(), arguments: args.into() };
        let facts = |sid: &str, actions: Vec<task::Action>| task::Facts { user_sid: Some(sid.into()), actions, enabled: true };
        let here = |pl: &Place| matches!(pl, Place::Missing(p) if identity::same_path(p, copy));
        let c = copy.to_str().unwrap();
        assert!(facts_are(&facts("S-1-5-21-9", vec![exec(c, DAEMON_ARGS)]), &n, &here, DAEMON_ARGS));
        assert!(!facts_are(&facts("S-1-5-21-8", vec![exec(c, DAEMON_ARGS)]), &n, &here, DAEMON_ARGS), "another user");
        let two = facts("S-1-5-21-9", vec![exec(c, DAEMON_ARGS), exec(r"C:\x\evil.exe", "")]);
        assert!(!facts_are(&two, &n, &here, DAEMON_ARGS), "a second action");
        let com = facts("S-1-5-21-9", vec![exec(c, DAEMON_ARGS), task::Action::Other]);
        assert!(!facts_are(&com, &n, &here, DAEMON_ARGS), "a COM handler beside it");
        assert!(!facts_are(&facts("S-1-5-21-9", vec![exec(c, "--clock")]), &n, &here, DAEMON_ARGS), "other arguments");
        let elsewhere = facts("S-1-5-21-9", vec![exec(r"C:\elsewhere\ak820-agent.exe", DAEMON_ARGS)]);
        assert!(!facts_are(&elsewhere, &n, &here, DAEMON_ARGS), "another program");
        let user_none = task::Facts { user_sid: None, actions: vec![exec(c, DAEMON_ARGS)], enabled: true };
        assert!(!facts_are(&user_none, &n, &here, DAEMON_ARGS), "a principal that can't be resolved");
    }

    #[test]
    fn a_program_path_is_judged_resolved_or_plainly_missing() {
        assert_eq!(place(r"relative\x.exe"), Place::Unknown, "relative");
        assert_eq!(place(r"C:\Users\x\AK820Agent\..\other\AK820 Agent.exe"), Place::Unknown, "a .. component");
        assert_eq!(place(r"C:\Users\x\.\y.exe"), Place::Unknown, "a . component");
        assert!(matches!(place(r"C:\ak820-no-such-dir-4f2a\x.exe"), Place::Missing(_)));
        let me = std::env::current_exe().unwrap();
        assert!(matches!(place(&format!("\"{}\"", me.display())), Place::Found(_)), "quoted, existing");
    }

    #[test]
    fn sha256_known_answers() {
        let hex = |b: [u8; 32]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(hex(sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let long = vec![b'a'; 1_000];
        assert_eq!(hex(sha256(&long)), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
    }

    #[test]
    fn a_status_names_its_writer() {
        let f = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        assert_eq!(writer_of(&f(&[("pid", "42"), ("pid_created", "1234")])), Some((42, 1234)));
        // an older daemon's file names no creation time: never taken as proof
        assert_eq!(writer_of(&f(&[("pid", "42")])), None);
        assert_eq!(writer_of(&f(&[("pid", "x"), ("pid_created", "1234")])), None);
    }

    #[test]
    fn a_hash_is_absence_only_when_confirmed() {
        let dir = std::env::temp_dir().join(format!("ak820-sha-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert_eq!(sha_of(&dir.join("missing")), Ok(None));
        let file = dir.join("present");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(sha_of(&file), Ok(Some(sha256(b"abc"))));
        // a directory can't be read as a file: an error, not "absent"
        assert!(sha_of(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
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
