//! Scheduled Task state, through the Task Scheduler COM API.
//!
//! Exists because of the phase-2 audit's P1. `ak820 clock` reads the board's
//! clock, and its reply reaches **every** open handle — including the Python
//! timekeeper's, whose `ak820ctl xfer()` takes the first report that arrives.
//! A well-formed GET reply of ours becomes one of its five measurement
//! samples, paired with *its* timestamps, and can win its min-RTT selection
//! precisely because it did not include its round trip. The interference is
//! bidirectional, and no mutex of ours can see a Python process. What can:
//! whether the Scheduled Task that runs it is `Running`.
//!
//! The COM API rather than `schtasks /Query`, because that command's output
//! is localized and a parse of it would silently pass on a non-English
//! Windows. This opens no device; it talks to the Task Scheduler service and
//! nothing else. Phase 4's self-installation will use the same API.

use windows::core::{BSTR, HRESULT};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::TaskScheduler::{
    IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE,
    TASK_LOGON_INTERACTIVE_TOKEN, TASK_STATE_RUNNING,
};
use windows::Win32::System::Variant::VARIANT;

/// The folder `ak820 install` registers its agent in (and the retired Python
/// agents' PowerShell installer registered theirs).
pub const FOLDER: &str = "\\ak820pro";
/// The Python timekeeper's task — today's owner of the clock.
pub const TIMEKEEPER: &str = "AK820Pro-timekeeper";
/// The Python now-playing agent's task, which the daemon replaces.
pub const NOWPLAYING: &str = "AK820Pro-nowplaying";
/// The daemon's task.
pub const AGENT: &str = "AK820Pro-agent";
pub const AGENT_DESCRIPTION: &str =
    "AK820 Pro: the host agent -- now playing on the keyboard LCD (the clock follows).";

/// What the scheduler says about a registered task.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    /// Not running; carries the raw `TASK_STATE` (ready, disabled, queued,
    /// unknown) for a caller that wants to print it.
    Idle(i32),
}

/// State plus the two things `-Status` printed: when it last ran, and how
/// that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub state: State,
    /// Local time, `YYYY-MM-DD HH:MM:SS`; `None` if it has never run.
    pub last_run: Option<String>,
    /// `0x41301` while running, `0` after a clean exit, an HRESULT otherwise.
    pub last_result: u32,
}

/// The task's state, or `None` when the folder or the task is not registered.
///
/// `Err` means the scheduler could not be asked at all, which is a different
/// thing from "not installed" and is reported as such.
pub fn state(folder: &str, name: &str) -> Result<Option<State>, String> {
    Ok(info(folder, name)?.map(|i| i.state))
}

/// Everything `-Status` showed about one task.
pub fn info(folder: &str, name: &str) -> Result<Option<Info>, String> {
    with_service(|service| {
        let Some(task) = get_task(service, folder, name)? else {
            return Ok(None);
        };
        let st = unsafe { task.State() }.map_err(|e| format!("state of {name}: {e}"))?;
        let last_run = unsafe { task.LastRunTime() }
            .ok()
            .filter(|&t| t != 0.0)
            .and_then(ole_date);
        let last_result = unsafe { task.LastTaskResult() }.unwrap_or(0) as u32;
        Ok(Some(Info {
            state: if st == TASK_STATE_RUNNING {
                State::Running
            } else {
                State::Idle(st.0)
            },
            last_run,
            last_result,
        }))
    })
}

/// Is the Python timekeeper running? `None` when it is not installed.
pub fn timekeeper_running() -> Result<Option<bool>, String> {
    Ok(state(FOLDER, TIMEKEEPER)?.map(|s| s == State::Running))
}

/// The `<Arguments>` a registered task runs its command with, `None` when
/// the task is not registered or has none. Read back from the scheduler's
/// own XML, so it says what is actually registered rather than what an
/// earlier `install` meant to register.
pub fn arguments(folder: &str, name: &str) -> Result<Option<String>, String> {
    with_service(|service| {
        let Some(task) = get_task(service, folder, name)? else {
            return Ok(None);
        };
        let xml = unsafe { task.Xml() }.map_err(|e| format!("xml of {name}: {e}"))?;
        let xml = xml.to_string();
        Ok(between(&xml, "<Arguments>", "</Arguments>").map(xml_unescape))
    })
}

/// Does the daemon's registered task run the clock loop?
///
/// Quotes are stripped before comparing: Windows strips them before the
/// daemon's `args()` sees the flag, so `"--clock"` in the registration runs
/// the clock loop just as `--clock` does (the phase-3a/4a audit's finding 2).
pub fn agent_owns_clock() -> Result<bool, String> {
    Ok(arguments(FOLDER, AGENT)?.is_some_and(|a| {
        a.split_whitespace().any(|w| w.trim_matches('"') == "--clock")
    }))
}

fn between<'a>(s: &'a str, after: &str, before: &str) -> Option<&'a str> {
    let i = s.find(after)? + after.len();
    let rest = &s[i..];
    Some(&rest[..rest.find(before)?])
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

// ---------------------------------------------------------------------------
// Registration, from XML
// ---------------------------------------------------------------------------

/// What a task runs, as whom, and where.
pub struct Definition<'a> {
    pub description: &'a str,
    /// `DOMAIN\user`, as the PowerShell installer spells it.
    pub user: &'a str,
    pub command: &'a str,
    pub arguments: &'a str,
    pub working_directory: &'a str,
}

/// The task as a Task Scheduler XML document.
///
/// Element for element what `Export-ScheduledTask` produced for the task the
/// PowerShell installer registered — the test below pins that: interactive
/// token, logon trigger for the user, both battery settings off, no execution
/// time limit, restart 999 times at one-minute intervals, ignore new
/// instances, start when available. A document is a string a test can read;
/// a definition built through a dozen COM interfaces is not.
pub fn task_xml(d: &Definition) -> String {
    let user = xml_escape(d.user);
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n",
            "<Task version=\"1.3\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n",
            "  <RegistrationInfo>\n",
            "    <Description>{description}</Description>\n",
            "  </RegistrationInfo>\n",
            "  <Principals>\n",
            "    <Principal id=\"Author\">\n",
            "      <UserId>{user}</UserId>\n",
            "      <LogonType>InteractiveToken</LogonType>\n",
            "    </Principal>\n",
            "  </Principals>\n",
            "  <Settings>\n",
            "    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n",
            "    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n",
            "    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\n",
            "    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n",
            "    <RestartOnFailure>\n",
            "      <Count>999</Count>\n",
            "      <Interval>PT1M</Interval>\n",
            "    </RestartOnFailure>\n",
            "    <StartWhenAvailable>true</StartWhenAvailable>\n",
            "    <IdleSettings>\n",
            "      <Duration>PT10M</Duration>\n",
            "      <WaitTimeout>PT1H</WaitTimeout>\n",
            "      <StopOnIdleEnd>true</StopOnIdleEnd>\n",
            "      <RestartOnIdle>false</RestartOnIdle>\n",
            "    </IdleSettings>\n",
            "    <UseUnifiedSchedulingEngine>true</UseUnifiedSchedulingEngine>\n",
            "  </Settings>\n",
            "  <Triggers>\n",
            "    <LogonTrigger>\n",
            "      <UserId>{user}</UserId>\n",
            "    </LogonTrigger>\n",
            "  </Triggers>\n",
            "  <Actions Context=\"Author\">\n",
            "    <Exec>\n",
            "      <Command>{command}</Command>\n",
            "      <Arguments>{arguments}</Arguments>\n",
            "      <WorkingDirectory>{working_directory}</WorkingDirectory>\n",
            "    </Exec>\n",
            "  </Actions>\n",
            "</Task>"
        ),
        description = xml_escape(d.description),
        user = user,
        command = xml_escape(d.command),
        arguments = xml_escape(d.arguments),
        working_directory = xml_escape(d.working_directory),
    )
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// Register (or replace) a task in [`FOLDER`] from its XML, to run as the
/// interactive user. Creates the folder if it is missing.
pub fn register(name: &str, xml: &str) -> Result<(), String> {
    register_in(FOLDER, name, xml)
}

/// Register (or replace) a task in `folder` (`\` for the root, which the
/// app's tasks use: its creation rights don't depend on who made a
/// subfolder) from its XML. Creates a missing subfolder.
pub fn register_in(folder_name: &str, name: &str, xml: &str) -> Result<(), String> {
    with_service(|service| {
        let folder = match unsafe { service.GetFolder(&BSTR::from(folder_name)) } {
            Ok(f) => f,
            Err(e) if is_missing(&e) && folder_name != ROOT => {
                let root = unsafe { service.GetFolder(&BSTR::from(ROOT)) }
                    .map_err(|e| format!("Task Scheduler root folder: {e}"))?;
                unsafe { root.CreateFolder(&BSTR::from(folder_name.trim_start_matches('\\')), &VARIANT::default()) }
                    .map_err(|e| format!("creating folder {folder_name}: {e}"))?
            }
            Err(e) => return Err(format!("Task Scheduler folder {folder_name}: {e}")),
        };
        unsafe {
            folder.RegisterTask(
                &BSTR::from(name),
                &BSTR::from(xml),
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::default(),
                &VARIANT::default(),
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::default(),
            )
        }
        .map_err(|e| format!("registering {name}: {e}"))?;
        Ok(())
    })
}

/// Start a registered task now, as `Start-ScheduledTask` does.
pub fn start(folder: &str, name: &str) -> Result<(), String> {
    with_service(|service| {
        let task = get_task(service, folder, name)?.ok_or_else(|| format!("{name} is not registered"))?;
        unsafe { task.Run(&VARIANT::default()) }.map_err(|e| format!("starting {name}: {e}"))?;
        Ok(())
    })
}

/// Stop every running instance of a task, as `Stop-ScheduledTask` does. Not
/// an error if it is not running or not registered.
pub fn stop(folder: &str, name: &str) -> Result<(), String> {
    with_service(|service| {
        if let Some(task) = get_task(service, folder, name)? {
            unsafe { task.Stop(0) }.map_err(|e| format!("stopping {name}: {e}"))?;
        }
        Ok(())
    })
}

/// How many instances of a task the scheduler says are running.
pub fn instances(folder: &str, name: &str) -> Result<usize, String> {
    with_service(|service| {
        let Some(task) = get_task(service, folder, name)? else {
            return Ok(0);
        };
        let running = unsafe { task.GetInstances(0) }.map_err(|e| format!("instances of {name}: {e}"))?;
        let n = unsafe { running.Count() }.map_err(|e| format!("instances of {name}: {e}"))?;
        Ok(n.max(0) as usize)
    })
}

/// Wait until the scheduler reports no running instance of a task.
///
/// ⚠️ `Stop-ScheduledTask` — and `IRegisteredTask::Stop`, which may even
/// return `S_FALSE` for "could not stop" and have it read as success by the
/// binding — ends the process asynchronously. The first live `install`
/// started the daemon while the Python agent it had just stopped was still
/// alive. This is the scheduler's own answer to "has it gone", polled.
pub fn wait_stopped(folder: &str, name: &str, timeout: std::time::Duration) -> Result<(), String> {
    let until = std::time::Instant::now() + timeout;
    loop {
        let n = instances(folder, name)?;
        if n == 0 {
            return Ok(());
        }
        if std::time::Instant::now() >= until {
            return Err(format!(
                "{name} still has {n} running instance(s) {} s after being stopped",
                timeout.as_secs()
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Unregister a task. Not an error if it is not registered.
pub fn delete(folder: &str, name: &str) -> Result<(), String> {
    with_service(|service| {
        let f = match unsafe { service.GetFolder(&BSTR::from(folder)) } {
            Ok(f) => f,
            Err(e) if is_missing(&e) => return Ok(()),
            Err(e) => return Err(format!("Task Scheduler folder {folder}: {e}")),
        };
        match unsafe { f.DeleteTask(&BSTR::from(name), 0) } {
            Ok(()) => Ok(()),
            Err(e) if is_missing(&e) => Ok(()),
            Err(e) => Err(format!("removing {name}: {e}")),
        }
    })
}

/// The Task Scheduler's root folder.
pub const ROOT: &str = "\\";

/// A registered task's definition as the scheduler holds it, `None` when it
/// isn't registered.
pub fn xml(folder: &str, name: &str) -> Result<Option<String>, String> {
    with_service(|service| {
        let Some(task) = get_task(service, folder, name)? else {
            return Ok(None);
        };
        let xml = unsafe { task.Xml() }.map_err(|e| format!("xml of {name}: {e}"))?;
        Ok(Some(xml.to_string()))
    })
}

/// Enable or disable a registered task (a disabled task neither starts at
/// logon nor restarts). An error if it isn't registered.
pub fn set_enabled(folder: &str, name: &str, enabled: bool) -> Result<(), String> {
    with_service(|service| {
        let task = get_task(service, folder, name)?.ok_or_else(|| format!("{name} is not registered"))?;
        unsafe { task.SetEnabled(enabled.into()) }
            .map_err(|e| format!("{} {name}: {e}", if enabled { "enabling" } else { "disabling" }))
    })
}

/// Is a registered task enabled? `None` when it isn't registered.
pub fn enabled(folder: &str, name: &str) -> Result<Option<bool>, String> {
    with_service(|service| {
        let Some(task) = get_task(service, folder, name)? else {
            return Ok(None);
        };
        let on = unsafe { task.Enabled() }.map_err(|e| format!("whether {name} is enabled: {e}"))?;
        Ok(Some(on.as_bool()))
    })
}

/// The names of the tasks in a folder, hidden ones included. An empty list
/// when the folder doesn't exist.
pub fn names_in(folder: &str) -> Result<Vec<String>, String> {
    use windows::Win32::System::TaskScheduler::TASK_ENUM_HIDDEN;
    with_service(|service| {
        let f: ITaskFolder = match unsafe { service.GetFolder(&BSTR::from(folder)) } {
            Ok(f) => f,
            Err(e) if is_missing(&e) => return Ok(Vec::new()),
            Err(e) => return Err(format!("Task Scheduler folder {folder}: {e}")),
        };
        let tasks = unsafe { f.GetTasks(TASK_ENUM_HIDDEN.0) }.map_err(|e| format!("listing {folder}: {e}"))?;
        let n = unsafe { tasks.Count() }.map_err(|e| format!("listing {folder}: {e}"))?;
        let mut out = Vec::new();
        for i in 1..=n {
            let t = unsafe { tasks.get_Item(&VARIANT::from(i)) }.map_err(|e| format!("listing {folder}: {e}"))?;
            out.push(unsafe { t.Name() }.map_err(|e| format!("listing {folder}: {e}"))?.to_string());
        }
        Ok(out)
    })
}

/// The `<Command>` of a definition's (first) action, unescaped.
pub fn command_of(xml: &str) -> Option<String> {
    between(xml, "<Command>", "</Command>").map(xml_unescape).map(|c| c.trim_matches('"').to_string())
}

/// A registered task as the scheduler holds it, through its own objects
/// rather than its XML's text (codex, the code's verify, 1: a second
/// `<Exec id=...>` slipped past a count of the literal tag).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The principal's user, as a SID (resolved when the scheduler gives a
    /// name).
    pub user_sid: Option<String>,
    pub actions: Vec<Action>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Exec { path: String, arguments: String },
    /// Any other kind of action (COM handler, mail, message).
    Other,
}

pub fn facts(folder: &str, name: &str) -> Result<Option<Facts>, String> {
    use windows::core::Interface;
    use windows::Win32::System::TaskScheduler::{IExecAction, TASK_ACTION_EXEC};
    with_service(|service| {
        let Some(task) = get_task(service, folder, name)? else {
            return Ok(None);
        };
        let err = |e: windows::core::Error| format!("the definition of {name}: {e}");
        let def = unsafe { task.Definition() }.map_err(err)?;
        let principal = unsafe { def.Principal() }.map_err(err)?;
        let mut user = BSTR::new();
        unsafe { principal.UserId(&mut user) }.map_err(err)?;
        let user = user.to_string();
        let coll = unsafe { def.Actions() }.map_err(err)?;
        let mut n = 0i32;
        unsafe { coll.Count(&mut n) }.map_err(err)?;
        let mut actions = Vec::new();
        for i in 1..=n {
            let a = unsafe { coll.get_Item(i) }.map_err(err)?;
            let mut kind = Default::default();
            unsafe { a.Type(&mut kind) }.map_err(err)?;
            if kind == TASK_ACTION_EXEC {
                let e: IExecAction = a.cast().map_err(err)?;
                let (mut path, mut arguments) = (BSTR::new(), BSTR::new());
                unsafe { e.Path(&mut path) }.map_err(err)?;
                unsafe { e.Arguments(&mut arguments) }.map_err(err)?;
                actions.push(Action::Exec { path: path.to_string(), arguments: arguments.to_string() });
            } else {
                actions.push(Action::Other);
            }
        }
        let enabled = unsafe { task.Enabled() }.map_err(err)?.as_bool();
        Ok(Some(Facts { user_sid: sid_of_account(&user), actions, enabled }))
    })
}

/// A principal's user written as a SID. By bytes: slicing the text could
/// split a character of an account name such as 李明 and panic (codex, the
/// Windows app's second verify, 7).
fn is_sid_text(user: &str) -> bool {
    user.len() > 4 && user.as_bytes()[..4].eq_ignore_ascii_case(b"S-1-")
}

/// A principal's user as a SID string: itself when it is one, else the
/// account name looked up.
fn sid_of_account(user: &str) -> Option<String> {
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{LookupAccountNameW, PSID, SID_NAME_USE};
    let user = user.trim();
    if is_sid_text(user) {
        return Some(user.to_string());
    }
    let w: Vec<u16> = user.encode_utf16().chain(Some(0)).collect();
    let (mut sid_len, mut dom_len) = (0u32, 0u32);
    let mut use_ = SID_NAME_USE::default();
    unsafe {
        let _ = LookupAccountNameW(None, windows::core::PCWSTR(w.as_ptr()), None, &mut sid_len, None, &mut dom_len, &mut use_);
    }
    if sid_len == 0 {
        return None;
    }
    let mut sid = vec![0u8; sid_len as usize];
    let mut dom = vec![0u16; dom_len.max(1) as usize];
    unsafe {
        LookupAccountNameW(
            None,
            windows::core::PCWSTR(w.as_ptr()),
            Some(PSID(sid.as_mut_ptr() as *mut _)),
            &mut sid_len,
            Some(windows::core::PWSTR(dom.as_mut_ptr())),
            &mut dom_len,
            &mut use_,
        )
    }
    .ok()?;
    let mut s = windows::core::PWSTR::null();
    unsafe { ConvertSidToStringSidW(PSID(sid.as_mut_ptr() as *mut _), &mut s) }.ok()?;
    let out = unsafe { s.to_string() }.ok();
    unsafe {
        let _ = windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(s.0 as *mut _)));
    }
    out
}

/// The `<Arguments>` of a definition's (first) action, unescaped.
pub fn arguments_of(xml: &str) -> Option<String> {
    between(xml, "<Arguments>", "</Arguments>").map(xml_unescape)
}

/// The `<UserId>` of a definition's principal: a SID once the scheduler has
/// resolved it, or the name it was registered with.
pub fn user_of(xml: &str) -> Option<String> {
    let principals = between(xml, "<Principals>", "</Principals>")?;
    between(principals, "<UserId>", "</UserId>").map(xml_unescape)
}

/// A weekly task (the app's update check): Sundays at `hour`:00 local, run
/// as soon as possible after a missed start, on battery too, a new instance
/// ignored while one runs, no time limit, no restarts, no logon trigger.
pub fn weekly_task_xml(d: &Definition, hour: u32) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n",
            "<Task version=\"1.3\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n",
            "  <RegistrationInfo>\n",
            "    <Description>{description}</Description>\n",
            "  </RegistrationInfo>\n",
            "  <Principals>\n",
            "    <Principal id=\"Author\">\n",
            "      <UserId>{user}</UserId>\n",
            "      <LogonType>InteractiveToken</LogonType>\n",
            "    </Principal>\n",
            "  </Principals>\n",
            "  <Settings>\n",
            "    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n",
            "    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n",
            "    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\n",
            "    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n",
            "    <StartWhenAvailable>true</StartWhenAvailable>\n",
            "    <UseUnifiedSchedulingEngine>true</UseUnifiedSchedulingEngine>\n",
            "  </Settings>\n",
            "  <Triggers>\n",
            "    <CalendarTrigger>\n",
            "      <StartBoundary>2026-01-04T{hour:02}:00:00</StartBoundary>\n",
            "      <ScheduleByWeek>\n",
            "        <DaysOfWeek><Sunday /></DaysOfWeek>\n",
            "        <WeeksInterval>1</WeeksInterval>\n",
            "      </ScheduleByWeek>\n",
            "    </CalendarTrigger>\n",
            "  </Triggers>\n",
            "  <Actions Context=\"Author\">\n",
            "    <Exec>\n",
            "      <Command>{command}</Command>\n",
            "      <Arguments>{arguments}</Arguments>\n",
            "      <WorkingDirectory>{working_directory}</WorkingDirectory>\n",
            "    </Exec>\n",
            "  </Actions>\n",
            "</Task>"
        ),
        description = xml_escape(d.description),
        user = xml_escape(d.user),
        hour = hour.min(23),
        command = xml_escape(d.command),
        arguments = xml_escape(d.arguments),
        working_directory = xml_escape(d.working_directory),
    )
}

// ---------------------------------------------------------------------------
// The COM plumbing
// ---------------------------------------------------------------------------

/// Initialise COM on this thread, connect to the scheduler, run `f`, and
/// balance the initialisation. Every COM object `f` makes is dropped before
/// `CoUninitialize` because they are locals of `f`.
fn with_service<T>(f: impl FnOnce(&ITaskService) -> Result<T, String>) -> Result<T, String> {
    unsafe {
        // S_FALSE — already initialised on this thread — is fine.
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|e| format!("COM initialisation: {e}"))?;
    }
    let result = (|| {
        let service: ITaskService =
            unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| format!("Task Scheduler service: {e}"))?;
        unsafe {
            service.Connect(
                &VARIANT::default(),
                &VARIANT::default(),
                &VARIANT::default(),
                &VARIANT::default(),
            )
        }
        .map_err(|e| format!("Task Scheduler connect: {e}"))?;
        f(&service)
    })();
    unsafe { CoUninitialize() };
    result
}

fn get_task(service: &ITaskService, folder: &str, name: &str) -> Result<Option<IRegisteredTask>, String> {
    let folder: ITaskFolder = match unsafe { service.GetFolder(&BSTR::from(folder)) } {
        Ok(f) => f,
        Err(e) if is_missing(&e) => return Ok(None),
        Err(e) => return Err(format!("Task Scheduler folder {folder}: {e}")),
    };
    match unsafe { folder.GetTask(&BSTR::from(name)) } {
        Ok(t) => Ok(Some(t)),
        Err(e) if is_missing(&e) => Ok(None),
        Err(e) => Err(format!("Task Scheduler task {name}: {e}")),
    }
}

fn is_missing(e: &windows::core::Error) -> bool {
    e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0)
        || e.code() == HRESULT::from_win32(ERROR_PATH_NOT_FOUND.0)
}

/// An OLE automation date — days since 1899-12-30, already in local time,
/// which is what `IRegisteredTask::LastRunTime` returns — as text.
///
/// Plain arithmetic rather than `VariantTimeToSystemTime`: the value is a
/// day count with a fraction, and the civil-date helper the clock uses
/// turns a second count into a date. 25569 is 1899-12-30 to 1970-01-01.
fn ole_date(date: f64) -> Option<String> {
    if !date.is_finite() || date < 0.0 {
        return None;
    }
    let days = date.floor();
    let secs = ((date - days) * 86400.0).round() as i64;
    let unix = (days as i64 - 25569) * 86400 + secs;
    let lt = crate::clock::host::utc_local(unix);
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        lt.year, lt.month, lt.day, lt.hour, lt.minute, lt.second
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task that does not exist is "not installed", not an error — and
    /// neither is a folder that does not exist.
    #[test]
    fn an_unregistered_task_is_none_not_an_error() {
        assert_eq!(state(FOLDER, "AK820Pro-no-such-task-4f2a").unwrap(), None);
        assert_eq!(state("\\ak820pro-no-such-folder-4f2a", "x").unwrap(), None);
    }

    /// The scheduler can be asked at all, whatever it answers on this machine.
    #[test]
    fn the_scheduler_answers() {
        timekeeper_running().unwrap();
    }

    /// Asking twice on one thread is fine: COM initialisation is balanced.
    #[test]
    fn asking_twice_is_fine() {
        timekeeper_running().unwrap();
        timekeeper_running().unwrap();
    }

    /// `Export-ScheduledTask -TaskPath '\ak820pro\' -TaskName 'AK820Pro-nowplaying'`
    /// on 2026-09-06, for the task the PowerShell installer registered — with
    /// the service's own additions taken out: the `<URI>` it adds, and the
    /// principal's account name, which it had resolved to a SID. Everything
    /// the installer set is here, element for element and in the service's
    /// own order.
    const EXPORTED: &str = "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
<Task version=\"1.3\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
\x20 <RegistrationInfo>\n\
\x20   <Description>AK820 Pro: push the currently playing track to the keyboard LCD.</Description>\n\
\x20 </RegistrationInfo>\n\
\x20 <Principals>\n\
\x20   <Principal id=\"Author\">\n\
\x20     <UserId>GREMLIN\\jdlien</UserId>\n\
\x20     <LogonType>InteractiveToken</LogonType>\n\
\x20   </Principal>\n\
\x20 </Principals>\n\
\x20 <Settings>\n\
\x20   <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n\
\x20   <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n\
\x20   <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\n\
\x20   <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n\
\x20   <RestartOnFailure>\n\
\x20     <Count>999</Count>\n\
\x20     <Interval>PT1M</Interval>\n\
\x20   </RestartOnFailure>\n\
\x20   <StartWhenAvailable>true</StartWhenAvailable>\n\
\x20   <IdleSettings>\n\
\x20     <Duration>PT10M</Duration>\n\
\x20     <WaitTimeout>PT1H</WaitTimeout>\n\
\x20     <StopOnIdleEnd>true</StopOnIdleEnd>\n\
\x20     <RestartOnIdle>false</RestartOnIdle>\n\
\x20   </IdleSettings>\n\
\x20   <UseUnifiedSchedulingEngine>true</UseUnifiedSchedulingEngine>\n\
\x20 </Settings>\n\
\x20 <Triggers>\n\
\x20   <LogonTrigger>\n\
\x20     <UserId>GREMLIN\\jdlien</UserId>\n\
\x20   </LogonTrigger>\n\
\x20 </Triggers>\n\
\x20 <Actions Context=\"Author\">\n\
\x20   <Exec>\n\
\x20     <Command>C:\\Users\\jdlien\\code\\ak820-pro\\venv-win\\Scripts\\pythonw.exe</Command>\n\
\x20     <Arguments>&quot;C:\\Users\\jdlien\\code\\ak820-pro\\hostagent\\nowplaying-windows.py&quot; --log C:\\Users\\jdlien\\AppData\\Local\\ak820pro\\ak820pro-nowplaying.log</Arguments>\n\
\x20     <WorkingDirectory>C:\\Users\\jdlien\\code\\ak820-pro</WorkingDirectory>\n\
\x20   </Exec>\n\
\x20 </Actions>\n\
</Task>";

    /// The XML this builds for the Python task's own values is the document
    /// the scheduler exported for it. That is the parity test for the
    /// installer: same principal, trigger, battery settings, time limit,
    /// restart policy, instance policy, and start-when-available.
    #[test]
    fn the_xml_is_what_the_scheduler_exported_for_the_powershell_task() {
        let xml = task_xml(&Definition {
            description: "AK820 Pro: push the currently playing track to the keyboard LCD.",
            user: "GREMLIN\\jdlien",
            command: "C:\\Users\\jdlien\\code\\ak820-pro\\venv-win\\Scripts\\pythonw.exe",
            arguments: "\"C:\\Users\\jdlien\\code\\ak820-pro\\hostagent\\nowplaying-windows.py\" --log C:\\Users\\jdlien\\AppData\\Local\\ak820pro\\ak820pro-nowplaying.log",
            working_directory: "C:\\Users\\jdlien\\code\\ak820-pro",
        });
        assert_eq!(xml, EXPORTED);
    }

    #[test]
    fn arguments_of_an_unregistered_task_are_none() {
        assert_eq!(arguments(FOLDER, "AK820Pro-no-such-task-4f2a").unwrap(), None);
        assert_eq!(instances(FOLDER, "AK820Pro-no-such-task-4f2a").unwrap(), 0);
        wait_stopped(FOLDER, "AK820Pro-no-such-task-4f2a", std::time::Duration::from_millis(10)).unwrap();
    }

    #[test]
    fn a_sid_is_told_from_a_name_without_splitting_characters() {
        assert!(is_sid_text("S-1-5-21-1-2-3-1001"));
        assert!(is_sid_text("s-1-5-18"));
        assert!(!is_sid_text("jdlien"));
        assert!(!is_sid_text("S-1-"));
        // the first character is three bytes: a slice at 4 would panic
        assert!(!is_sid_text("李明"));
        assert!(!is_sid_text("GREMLIN\\李明"));
    }

    #[test]
    fn unescaping_reverses_escaping() {
        let raw = "--log \"C:\\a & b\\log\" <x>";
        assert_eq!(xml_unescape(&xml_escape(raw)), raw);
    }

    #[test]
    fn xml_special_characters_are_escaped() {
        let xml = task_xml(&Definition {
            description: "a & b <c>",
            user: "D\\u",
            command: "C:\\x y\\ak820-agent.exe",
            arguments: "--log \"C:\\a & b\\log\"",
            working_directory: "C:\\x y",
        });
        assert!(xml.contains("<Description>a &amp; b &lt;c&gt;</Description>"));
        assert!(xml.contains("<Arguments>--log &quot;C:\\a &amp; b\\log&quot;</Arguments>"));
    }

    /// 1899-12-30 is day 0; 2026-09-06 is day 46271; a half day is noon.
    #[test]
    fn ole_dates_are_days_since_1899_with_a_fraction() {
        assert_eq!(ole_date(0.0).as_deref(), Some("1899-12-30 00:00:00"));
        assert_eq!(ole_date(25569.0).as_deref(), Some("1970-01-01 00:00:00"));
        assert_eq!(ole_date(46271.0).as_deref(), Some("2026-09-06 00:00:00"));
        assert_eq!(ole_date(46271.5).as_deref(), Some("2026-09-06 12:00:00"));
        // 23:00:23, the Python tasks' last start
        assert_eq!(ole_date(46270.0 + (23.0 * 3600.0 + 23.0) / 86400.0).as_deref(), Some("2026-09-05 23:00:23"));
        assert_eq!(ole_date(f64::NAN), None);
    }
}
