//! The app's behaviour behind the window: what it observes every two
//! seconds (on a worker, since the Task Scheduler's COM wants its own
//! apartment), what the switch and Repair do (on a worker, under the
//! lifecycle lock), the first launch's On, the refresh after an update, and
//! the updates (plans/WINDOWS-INSTALLER-PLAN.md, "Operations", "Updates").

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use ak820_agent::platform::windows::identity::{self, Roots};
use ak820_agent::platform::windows::lifecycle::{self, Failure, Names, Observed};

use crate::model::{self, AgentStatus};
use crate::ui::{self, Hit, View};
use crate::{log, trust, update};

/// What the observer saw last.
#[derive(Clone, Default)]
pub struct Snapshot {
    pub status: AgentStatus,
    pub observed: Option<Observed>,
    pub observe_error: Option<String>,
    /// Why On would be refused (only looked for while the agent is off).
    pub findings: Vec<String>,
    /// Is the running copy this version's agent? `None`: not installed, or
    /// no copy.
    pub copy_current: Option<bool>,
    /// The keyboard's firmware updates, as seen on disk and on USB.
    pub fw: FwSeen,
    /// This version carries a flasher and the one beside the agent isn't
    /// it (missing, or another): firmware updates need Repair.
    pub flasher_stale: bool,
}

/// What the Firmware row needs to know of updates (the Mac's
/// `firmwareText` and its button), looked at by the observer.
#[derive(Clone, Default)]
pub struct FwSeen {
    /// An update runs in the live agent.
    pub active: bool,
    /// The keyboard is in update mode, and none on its firmware.
    pub update_mode: bool,
    /// In update mode, an update may still be writing (its agent finishes
    /// it): never "unplug" then.
    pub writing: bool,
    /// In update mode, an update still claims it.
    pub claimed: bool,
    /// An update of the app's ended where the owner can finish it.
    pub finishable: bool,
    /// A request published and not yet taken.
    pub queued: bool,
    /// An update's result the owner hasn't seen.
    pub unseen: bool,
}

fn fw_seen(status: &AgentStatus) -> FwSeen {
    use crate::firmware as fw;
    let active = fw::active(status);
    let update_mode = !active && fw::in_update_mode();
    FwSeen {
        active,
        update_mode,
        writing: update_mode && (fw::in_flight_on_disk() || fw::other_account_updating()),
        claimed: update_mode && fw::claimed(),
        finishable: !active && fw::recoverable().is_some(),
        queued: fw::queued_request().is_some(),
        unseen: crate::fw_update::unseen_result(),
    }
}

#[derive(Clone)]
pub enum Updates {
    Idle,
    Unavailable(String),
    Checking,
    UpToDate,
    Available(update::Offer),
    Downloading(i16),
    /// The check failed: why.
    Failed(String),
    /// The download or its checks failed, before anything was installed: why.
    InstallFailed(String),
}

pub struct Shared {
    pub snap: Snapshot,
    pub busy: Option<&'static str>,
    pub failure: Option<String>,
    pub updates: Updates,
    /// The window asked to close during a switch or an update: it closes
    /// when that is done.
    pub close_pending: bool,
    /// The window is going: no new work starts (codex, the code's verify, 6).
    pub closing: bool,
    /// When the agent was last switched (or the app started): a start that
    /// hasn't reported 90 s after it wants Repair.
    pub since: std::time::Instant,
    /// The agent was checked by its signature alone though earlier versions
    /// kept their signed manifests.
    pub proof_note: Option<String>,
}

static SHARED: OnceLock<Arc<Mutex<Shared>>> = OnceLock::new();
static HWND_RAW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub fn shared() -> Arc<Mutex<Shared>> {
    SHARED
        .get_or_init(|| {
            Arc::new(Mutex::new(Shared {
                snap: Snapshot::default(),
                busy: None,
                failure: None,
                updates: Updates::Idle,
                close_pending: false,
                closing: false,
                since: std::time::Instant::now(),
                proof_note: None,
            }))
        })
        .clone()
}

/// Ask the UI thread to rebuild the view.
pub fn poke() {
    let h = HWND_RAW.load(std::sync::atomic::Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), ui::WM_APP_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

/// Is this copy Velopack's installed one (`%LOCALAPPDATA%\AK820Agent\current\`)?
/// Only that copy may switch the agent on (the Mac's `6db1915`).
pub fn installed_root() -> Result<bool, String> {
    let roots = Roots::get()?;
    let me = identity::final_path(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    Ok(identity::is_under(&me, &roots.velopack.join("current")))
}

/// The daemon's source: `ak820-agent.exe` beside this app.
pub fn daemon_source() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(lifecycle::DAEMON_EXE))).unwrap_or_default()
}

fn observe() -> Snapshot {
    let status = AgentStatus::read();
    let (observed, observe_error) = match Roots::get().and_then(|r| Names::get().and_then(|n| lifecycle::observe(&r, &n))) {
        Ok(o) => (Some(o), None),
        Err(e) => (None, Some(e)),
    };
    let findings = match &observed {
        Some(o) if o.task.is_none() && o.daemons.is_empty() => Roots::get().map(|r| lifecycle::preflight_on(&r)).unwrap_or_default(),
        _ => Vec::new(),
    };
    let copy_current = match (&observed, installed_root()) {
        (Some(o), Ok(true)) if o.copy => Some(!copy_differs()),
        _ => None,
    };
    let fw = fw_seen(&status);
    let flasher_stale = matches!(&observed, Some(o) if o.task.is_some()) && matches!(installed_root(), Ok(true)) && flasher_differs();
    Snapshot { status, observed, observe_error, findings, copy_current, fw, flasher_stale }
}

/// The observer: every two seconds, then a poke. The firmware feed is read
/// again every six hours.
pub fn start_observer() {
    std::thread::Builder::new()
        .name("observer".into())
        .spawn(|| loop {
            crate::fw_update::check_feed(false);
            // An update the app follows is followed with its window closed
            // too, so the Firmware row comes off "Updating…" at its end
            // (codex, F4's first round, 10).
            {
                let mut u = crate::fw_update::lock();
                if u.following {
                    u.poll();
                }
            }
            let snap = observe();
            shared().lock().unwrap().snap = snap;
            poke();
            std::thread::sleep(Duration::from_secs(2));
        })
        .ok();
}

/// The first launch switches the agent on (the Mac's `84b77dd`): once, from
/// the installed copy, if nothing refuses. After that the switch is the
/// owner's. And after an update, a registered agent whose copy differs from
/// this version's is refreshed.
pub fn start_launch_duties() {
    std::thread::Builder::new()
        .name("launch".into())
        .spawn(|| {
            if !matches!(installed_root(), Ok(true)) {
                return;
            }
            let snap = observe();
            let Some(o) = snap.observed else { return };
            if !decided() && o.task.is_none() && o.daemons.is_empty() && snap.findings.is_empty() {
                log::line("first launch: switching the agent on");
                set_decided();
                switch(true);
                return;
            }
            // Never under a keyboard update: the refresh restarts the agent.
            if o.task.is_some() && (copy_differs() || flasher_differs()) && crate::firmware::busy() {
                log::line("a keyboard update is running: the refresh waits for the app's next start");
                return;
            }
            if o.task.is_some() && copy_differs() {
                log::line("this version's agent differs from the running copy: refreshing it");
                switch(true);
            } else if o.task.is_some() && flasher_differs() {
                log::line("this version's flasher differs from the copy beside the agent: replacing it");
                let say = |m: &str| log::line(m);
                match crate::firmware::under_board_lock(|| install_flasher(&say)) {
                    None => log::line("a keyboard update is running: the flasher is replaced at the app's next start"),
                    Some(Err(e)) => {
                        shared().lock().unwrap().failure = Some(e);
                        poke();
                    }
                    Some(Ok(())) => {}
                }
            }
        })
        .ok();
}

fn copy_differs() -> bool {
    let (Ok(roots), src) = (Roots::get(), daemon_source()) else { return false };
    let copy = lifecycle::copy_path(&roots);
    match (crate::manifest::sha256_file(&src), crate::manifest::sha256_file(&copy)) {
        (Ok(a), Ok(b)) => a != b,
        (Ok(_), Err(_)) => true,
        _ => false,
    }
}

/// This version carries a flasher, and the one beside the agent isn't it.
fn flasher_differs() -> bool {
    let (Ok(roots), src) = (Roots::get(), flasher_source()) else { return false };
    match (crate::manifest::sha256_file(&src), crate::manifest::sha256_file(&lifecycle::flasher_path(&roots))) {
        (Ok(a), Ok(b)) => a != b,
        (Ok(_), Err(_)) => true,
        _ => false,
    }
}

const DECIDED_KEY: &str = "Software\\AK820Agent";
const DECIDED_VALUE: &str = "AgentSwitchDecided";

fn decided() -> bool {
    ui::read_dword(DECIDED_KEY, DECIDED_VALUE) == Some(1)
}

fn set_decided() {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD};
    let k: Vec<u16> = DECIDED_KEY.encode_utf16().chain(Some(0)).collect();
    let v: Vec<u16> = DECIDED_VALUE.encode_utf16().chain(Some(0)).collect();
    let one = 1u32;
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), REG_DWORD.0, Some(&one as *const u32 as *const _), 4);
    }
}

/// Forget the app's own settings (the uninstall hook).
pub fn forget_settings() {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    let k: Vec<u16> = DECIDED_KEY.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()));
    }
}

/// The check On applies to the staged copy: the signature as this app's
/// own (`trust::require_like_me`), and the kept signed manifest's hash for
/// this version when there is one.
fn verify(staged: &std::path::Path) -> Result<(), String> {
    trust::require_like_me(staged)?;
    match update::daemon_matches_proof(staged)? {
        true => Ok(()),
        false => {
            log::line("no kept manifest for this version: the agent's signature alone");
            // after an update a proof is expected: say so in the window
            let others = update::proof_dir().ok().and_then(|p| std::fs::read_dir(p).ok()).is_some_and(|d| d.count() > 0);
            if others {
                shared().lock().unwrap().proof_note = Some(
                    "This version's signed manifest wasn't kept, so the agent was checked by its signature alone.".into(),
                );
            }
            Ok(())
        }
    }
}

/// The flasher this version carries: Velopack's `current\sonixflasher.exe`.
pub fn flasher_source() -> PathBuf {
    daemon_source().with_file_name(ak820_agent::platform::windows::fw_hw::FLASHER_EXE)
}

/// The check the flasher's copy gets: the signature as this app's own, and
/// the kept signed manifest's hash for this version when there is one.
fn verify_flasher(staged: &std::path::Path) -> Result<(), String> {
    trust::require_like_me(staged)?;
    if !update::member_matches_proof(staged, ak820_agent::platform::windows::fw_hw::FLASHER_EXE, "the flasher")? {
        log::line("no kept manifest for this version: the flasher's signature alone");
    }
    Ok(())
}

/// This version's flasher beside the agent's copy (F4): after On or Repair,
/// and after an app update. Firmware updates need it; the agent itself
/// doesn't, so On stands without it, but the window says so (never a
/// Repair that reports success with updates still broken: codex, F4's first
/// round).
fn install_flasher(say: &dyn Fn(&str)) -> Result<(), String> {
    lifecycle::install_flasher(&flasher_source(), &verify_flasher, say).map(|_| ()).map_err(|e| {
        log::line(&format!("the flasher wasn't put beside the agent: {e}"));
        format!("The agent is on, but keyboard firmware updates won't work: its flasher couldn't be put in place ({e}). Repair tries again.")
    })
}

/// A recovery start that wasn't proved: the next Repair reinstalls (the
/// verified On) rather than dispatching the same task again (codex, F4's
/// third round, 4).
static RECOVERY_START_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// For an unfinished update with no agent and no writer running (proved
/// under the board lock): the agent's task started as it is, under the
/// lifecycle lock, nothing copied or replaced; `Ok(Some(when))`, when the
/// start was asked for. A task that's missing or switched off, an agent
/// executable that's gone, a start that fails, or a start before it that
/// wasn't proved: the ordinary On puts the agent back, verified (nothing
/// runs under the update to replace); `Ok(None)` (codex, F4's second and
/// third rounds, 3 and 4).
fn start_for_recovery(say: &dyn Fn(&str)) -> Result<Option<std::time::SystemTime>, Failure> {
    let refuse = |e: String| Failure::Refused(vec![e]);
    let (roots, names) = (Roots::get().map_err(refuse)?, Names::get().map_err(refuse)?);
    let retry_failed = RECOVERY_START_FAILED.swap(false, std::sync::atomic::Ordering::SeqCst);
    let started = if retry_failed {
        say("the last start to finish a keyboard update wasn't proved: putting the agent back instead");
        None
    } else {
        let _lifecycle = lifecycle::LifecycleLock::take(&names, Duration::from_secs(5)).map_err(refuse)?;
        match lifecycle::check_app_task(&names, &roots).map_err(refuse)? {
            // Only this version's agent, there and unchanged: an older copy may
            // start and report and still not recover a Windows update (codex,
            // F4's fourth round, 4).
            lifecycle::TaskCheck::Ours { enabled: true, .. } if lifecycle::copy_path(&roots).is_file() && !copy_differs() => {
                let when = std::time::SystemTime::now();
                match ak820_agent::platform::windows::task::start(ak820_agent::platform::windows::task::ROOT, &names.app_task) {
                    Ok(()) => Some(when),
                    Err(e) => {
                        say(&format!("starting the agent's task to finish a keyboard update: {e}: putting the agent back instead"));
                        None
                    }
                }
            }
            lifecycle::TaskCheck::Foreign(why) => return Err(refuse(why)),
            _ => None,
        }
    };
    if started.is_some() {
        say("a keyboard update is unfinished: started the agent as it is, to finish it");
        return Ok(started);
    }
    say("a keyboard update is unfinished: putting the agent back (its task, its copy, its flasher), to finish it");
    lifecycle::switch_on(&daemon_source(), &verify, say)?;
    install_flasher(say).map_err(|e| Failure::Refused(vec![e]))?;
    Ok(None)
}

/// The agent started for recovery, proved running within 20 s, positively:
/// a status written since the start by the process it names (a task's
/// start only dispatches it). Not proved: said, and the next Repair
/// reinstalls.
fn await_recovery_agent(since: std::time::SystemTime) -> Result<(), Failure> {
    for _ in 0..40 {
        if crate::firmware::agent_proven(since) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    RECOVERY_START_FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
    Err(Failure::Refused(vec![
        "The agent was started to finish a keyboard update, but it didn't report running: Repair puts it back.".into(),
    ]))
}

/// Switch on (or Repair) or off, on a worker.
pub fn switch(on: bool) {
    {
        let s = shared();
        let mut s = s.lock().unwrap();
        // never beside another switch or an update's download and handoff
        // (codex, the code's review, 6)
        if s.closing || s.busy.is_some() || matches!(s.updates, Updates::Downloading(_)) {
            return;
        }
        s.busy = Some(if on { "Switching on…" } else { "Switching off…" });
        s.failure = None;
    }
    poke();
    let work = move || {
        let say = |m: &str| log::line(m);
        // Never under a keyboard update: both stop the agent that runs it.
        // Under the board lock, so none can be claimed meanwhile (the Mac's
        // rule, F2's ninth verify, 4).
        let result = if on {
            // Decided under the board lock (a coordinator holding it, the
            // CLI's or another's, refuses this), with no writer running
            // (busy() under the lock): an update unfinished with no agent to
            // finish it starts the agent as it is, nothing replaced under it;
            // anything else is the ordinary On (codex, F4's first and second
            // rounds, 3).
            let r = crate::firmware::under_board_lock(|| {
                if crate::firmware::needs_recovery_start() {
                    start_for_recovery(&say)
                } else {
                    lifecycle::switch_on(&daemon_source(), &verify, &say)
                        .and_then(|_| install_flasher(&say).map_err(|e| Failure::Refused(vec![e])))
                        .map(|_| None)
                }
            })
            .unwrap_or_else(|| Err(Failure::Refused(vec![crate::firmware::HELD.into()])));
            // A start is only a dispatch: proved by the agent running, waited
            // for outside the lock (its recovery takes it).
            match r {
                Ok(Some(since)) => await_recovery_agent(since),
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            }
        } else {
            // Off also waits for an update unfinished with its agent gone:
            // Off would remove the task that finishes it.
            crate::firmware::under_board_lock_unless(crate::firmware::off_blocked, || lifecycle::switch_off(&say))
                .unwrap_or_else(|| Err(Failure::Refused(vec![crate::firmware::HELD.into()])))
        };
        let snap = observe();
        let s = shared();
        let mut s = s.lock().unwrap();
        s.busy = None;
        s.snap = snap;
        s.since = std::time::Instant::now();
        if let Err(f) = result {
            log::line(&format!("{}: {f}", if on { "switching on" } else { "switching off" }));
            s.failure = Some(match f {
                Failure::Refused(why) => why.join("\n"),
                other => other.to_string(),
            });
        }
        drop(s);
        poke();
    };
    std::thread::Builder::new().name("switch".into()).spawn(work).ok();
}

pub fn check_updates() {
    {
        let s = shared();
        let mut s = s.lock().unwrap();
        if s.closing || matches!(s.updates, Updates::Checking | Updates::Downloading(_)) {
            return;
        }
        s.updates = Updates::Checking;
    }
    poke();
    std::thread::Builder::new()
        .name("update-check".into())
        .spawn(|| {
            let r = update::check();
            let s = shared();
            let mut s = s.lock().unwrap();
            s.updates = match r {
                Ok(Some(offer)) => Updates::Available(offer),
                Ok(None) => Updates::UpToDate,
                Err(e) if update::own_version().is_none() => Updates::Unavailable(e),
                Err(e) => {
                    log::line(&format!("update check: {e}"));
                    Updates::Failed(e)
                }
            };
            drop(s);
            poke();
        })
        .ok();
}

/// Ask, then download, authenticate and hand off (the app exits). Never
/// during a switch (codex, the code's review, 6).
pub fn offer_install(owner: Option<HWND>) {
    let offer = {
        let s = shared();
        let s = s.lock().unwrap();
        if s.closing || s.busy.is_some() {
            return;
        }
        match &s.updates {
            Updates::Available(o) => o.clone(),
            _ => return,
        }
    };
    if !crate::dialog::confirm_update(owner, &offer.version, &offer.notes) {
        return;
    }
    {
        let s = shared();
        let mut s = s.lock().unwrap();
        if s.closing || s.busy.is_some() {
            return;
        }
        s.updates = Updates::Downloading(0);
    }
    poke();
    std::thread::Builder::new()
        .name("update".into())
        .spawn(move || {
            let r = update::download(&offer, |p| {
                shared().lock().unwrap().updates = Updates::Downloading(p);
                poke();
            });
            // Never under a keyboard update, this account's or another's: the
            // handoff replaces the app's files and ends its processes. The
            // installation waits for it to end (the Mac's Sparkle rule).
            // Waited for up to ten minutes, then given back with its reason:
            // an update held for the owner keeps its marker, and an endless
            // wait would hold the switch and Repair too (codex, F4's second
            // round, 4).
            let r = r.and_then(|file| {
                let mut waited = 0;
                while !crate::firmware::handoff_clear() {
                    if waited == 0 {
                        log::line("update: a keyboard update is running: the installation waits for it to end");
                    }
                    if waited >= 600 {
                        return Err(
                            "Not installed: a keyboard firmware update is still running or unfinished. Finish it from the Firmware row, then install."
                                .to_string(),
                        );
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    waited += 2;
                }
                Ok(file)
            });
            // Nor under the settings window's last change: the handoff ends
            // this process (moments: each request is bounded by 12 s).
            // Still busy after half a minute: not installed, said, rather
            // than ending the app under a change (codex, the settings
            // window's Windows review).
            let r = r.and_then(|file| {
                let mut waited = 0;
                while crate::settings_window::busy() && waited < 60 {
                    std::thread::sleep(Duration::from_millis(500));
                    waited += 1;
                }
                if crate::settings_window::busy() {
                    return Err("Not installed: Keyboard Settings is still saving a change. Try again in a moment.".to_string());
                }
                Ok(file)
            });
            match r.and_then(|file| update::hand_off(&offer, &file).map(|_| ())) {
                Ok(()) => {}
                Err(e) => {
                    log::line(&format!("update: {e}"));
                    shared().lock().unwrap().updates = Updates::InstallFailed(e);
                    poke();
                }
            }
        })
        .ok();
}

/// A start that hasn't reported this long after the last switch (or the
/// app's start) wants Repair.
const START_GRACE: std::time::Duration = std::time::Duration::from_secs(90);

/// The view, from the shared state.
pub fn view() -> View {
    let s = shared();
    let s = s.lock().unwrap();
    let snap = &s.snap;
    let installed = matches!(installed_root(), Ok(true));
    let empty = Observed { task: None, foreign: false, daemons: Vec::new(), copy: false };
    let o = snap.observed.as_ref().unwrap_or(&empty);
    let t = model::texts(&snap.status, o);
    let fresh = snap.status.fresh(o);
    let clean = lifecycle::clean(o);
    let on = o.task.is_some();
    let busy = s.busy.is_some() || matches!(s.updates, Updates::Downloading(_));
    // what only the app can see: another version's agent running, or a
    // start that never reports (codex, 14)
    let stale_copy = on && snap.copy_current == Some(false);
    let not_reporting = on && !fresh && s.since.elapsed() > START_GRACE;
    let mut warnings = Vec::new();
    if !installed {
        warnings.push(
            "This copy of AK820 Agent isn't installed, so it can't switch the agent on. Install it with AK820Agent-win-Setup.exe."
                .to_string(),
        );
    }
    if let Some(e) = &snap.observe_error {
        warnings.push(format!("Can't see the agent's state: {e}"));
    }
    if !on {
        warnings.extend(snap.findings.iter().cloned());
    }
    if stale_copy {
        warnings.push("The agent running isn't this version's: Repair puts this version's in place.".into());
    }
    if on && snap.flasher_stale && !stale_copy {
        warnings.push("Keyboard firmware updates need this version's flasher beside the agent: Repair puts it in place.".into());
    }
    if let Some(n) = &s.proof_note {
        warnings.push(n.clone());
    }
    if let Some(f) = &s.failure {
        warnings.push(f.clone());
    }
    if s.close_pending {
        warnings.push(if s.busy.is_none() && crate::settings_window::busy() { "Closing when the keyboard has your last settings change." } else { "Closing when the switch is done." }.into());
    }
    let status = match (s.busy, on, clean) {
        (Some(b), _, _) => b.to_string(),
        (None, _, None) if snap.observed.is_some() => "Needs repair".into(),
        (None, true, _) if fresh && stale_copy => "Running an older agent".into(),
        (None, true, _) if fresh => "Running".into(),
        (None, true, _) => match lifecycle::last_log_line() {
            Some(l) if l.contains("waiting for the clock") => "Waiting for the clock: held by another program".into(),
            Some(l) if l.contains("not starting") => "Not starting (see the log)".into(),
            _ if not_reporting => "Not running (see the log)".into(),
            _ => "Starting…".into(),
        },
        (None, false, _) => "Off".into(),
    };
    // Never switched under a keyboard update (the switch itself refuses one
    // under the board lock; this says so before it's tried).
    let toggle_enabled = installed && !busy && !snap.fw.active && snap.observed.is_some() && !o.foreign && (on || snap.findings.is_empty());
    let (firmware, firmware_button) = firmware_row(snap, fresh, t.firmware);
    let (updates, update_button) = match &s.updates {
        Updates::Idle => (update::own_version().map(|v| format!("Version {v}")).unwrap_or_else(|| "Development build".into()), Some(("Check", Hit::Check))),
        Updates::Unavailable(_) => ("Development build".into(), None),
        Updates::Checking => ("Checking…".into(), None),
        Updates::UpToDate => (update::own_version().map(|v| format!("Up to date ({v})")).unwrap_or_else(|| "Up to date".into()), Some(("Check", Hit::Check))),
        Updates::Available(o) if s.busy.is_none() => (format!("{} is ready", o.version), Some(("Install", Hit::Install))),
        Updates::Available(o) => (format!("{} is ready", o.version), None),
        Updates::Downloading(p) => (format!("Downloading… {p}%"), None),
        Updates::Failed(_) => ("Couldn't check".into(), Some(("Check", Hit::Check))),
        Updates::InstallFailed(_) => ("Couldn't install".into(), Some(("Check", Hit::Check))),
    };
    // Why, whole, on its own line under the row (JD, 12-09: cut to one line,
    // the part that mattered was lost).
    let update_detail = match &s.updates {
        Updates::Failed(e) | Updates::InstallFailed(e) => Some(e.clone()),
        _ => None,
    };
    View {
        status,
        on,
        toggle_enabled,
        repair: installed && !busy && snap.observed.is_some() && !o.foreign && (clean.is_none() || stale_copy || not_reporting || (on && snap.flasher_stale)),
        warnings,
        keyboard: t.keyboard,
        settings_button: true,
        now_playing: t.now_playing,
        clock: t.clock,
        lighting: "Effects and colors".to_string(),
        firmware,
        firmware_button,
        healthy: t.healthy,
        bluetooth: t.bluetooth,
        updates,
        update_button,
        update_detail,
    }
}

/// The Firmware row (the Mac's `firmwareText` and its button): in update
/// mode, whether an update still owns the keyboard; an update to finish;
/// else the build and its health, with the window's button for an update
/// running, waiting, to finish or on offer.
fn firmware_row(snap: &Snapshot, fresh: bool, build: String) -> (String, Option<String>) {
    let fw = &snap.fw;
    let text = if fw.update_mode {
        // Never "unplug" while an update's writer may run, or its agent will
        // finish it.
        if fw.writing {
            "Updating: keep it plugged in".to_string()
        } else if fw.claimed {
            "Update unfinished: keep it plugged in".into()
        } else {
            "In update mode: slider to cable, unplug 10 s".into()
        }
    } else if fw.finishable {
        "Update unfinished".into()
    } else {
        build
    };
    let mine = matches!(crate::fw_update::lock().step, crate::fw_update::Step::Downloading | crate::fw_update::Step::Waiting(_));
    let button = if fw.active || mine {
        Some("Updating…".to_string())
    } else if fw.queued {
        // Asked for and not yet taken: its window, and its Cancel, are
        // reachable.
        Some("Waiting…".into())
    } else if fw.finishable {
        Some("Finish…".into())
    } else if fw.unseen {
        // How the last update ended, not yet seen (closed before its end,
        // or the app restarted since).
        Some("Result…".into())
    } else if fresh {
        crate::fw_update::offer(snap.status.current_build_token())
            .map(|o| if o.unknown { "Update…".to_string() } else { format!("Update to {}…", o.tag) })
    } else {
        None
    };
    (text, button)
}

pub fn on_hit(hwnd: HWND, h: Hit) {
    match h {
        Hit::Toggle => {
            let on = shared().lock().unwrap().snap.observed.as_ref().is_some_and(|o| o.task.is_some());
            set_decided();
            switch(!on);
        }
        Hit::Repair => switch(true),
        // The app's update and the keyboard's firmware, both looked for now.
        Hit::Check => {
            check_updates();
            crate::fw_update::check_feed(true);
        }
        Hit::Install => offer_install(Some(hwnd)),
        Hit::Firmware => crate::fw_dialog::show(hwnd),
        Hit::Settings => crate::settings_window::open(hwnd),
        Hit::Editor | Hit::GifEditor | Hit::SyncClock => {
            let args=if h==Hit::SyncClock {vec!["studio","sync"]}else{vec!["studio","gui",if h==Hit::GifEditor {"gif"}else{"lighting"}]};
            std::thread::spawn(move || {
                let result=(|| -> Result<(),String> {
                    use std::os::windows::process::CommandExt;
                    let cli=std::env::current_exe().map_err(|e|e.to_string())?.with_file_name("ak820.exe");
                    let output=std::process::Command::new(cli).args(args).creation_flags(0x0800_0000).output().map_err(|e|e.to_string())?;
                    if output.status.success(){Ok(())}else{Err(String::from_utf8_lossy(&output.stderr).trim().into())}
                })();
                if let Err(error)=result { shared().lock().unwrap().failure=Some(error);poke(); }
            });
        }
        Hit::OpenLog => crate::dialog::open(&model::log_path().to_string_lossy()),
        Hit::Help => crate::dialog::open("https://github.com/jdlien/ak820-pro#readme"),
    }
}

/// The window asked to close: at once, unless a switch or an update is
/// under way, which would leave no agent if cut short (codex, 6); then it
/// closes when that is done. The settings window closes with it, and the app
/// waits for its last change and the keyboard's save (moments, each bounded
/// by the pipe's 12 s).
pub fn on_close(hwnd: HWND) {
    crate::settings_window::close();
    let s = shared();
    let mut s = s.lock().unwrap();
    if s.busy.is_some() || matches!(s.updates, Updates::Downloading(_)) || crate::settings_window::busy() {
        s.close_pending = true;
        drop(s);
        poke();
        return;
    }
    s.closing = true;
    drop(s);
    ui::destroy(hwnd);
}

/// After a refresh: a pending close whose work is done.
pub fn close_if_due(hwnd: HWND) {
    let s = shared();
    let s = s.lock().unwrap();
    let due = s.close_pending && s.busy.is_none() && !matches!(s.updates, Updates::Downloading(_)) && !crate::settings_window::busy();
    let mut s = s;
    if due {
        s.closing = true;
    }
    drop(s);
    if due {
        ui::destroy(hwnd);
    }
}

/// Is a switch under way (the uninstall hook waits for it)?
pub fn busy() -> bool {
    shared().lock().unwrap().busy.is_some()
}

pub fn set_window(hwnd: HWND) {
    HWND_RAW.store(hwnd.0 as isize, std::sync::atomic::Ordering::Relaxed);
}
