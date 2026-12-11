//! AK820 Agent for Windows (plans/WINDOWS-INSTALLER-PLAN.md): the window
//! that switches the agent on and off, shows what it's doing, and keeps it
//! updated. Velopack installs it per user as `AK820 Agent.exe`.
//!
//! ```text
//! AK820 Agent.exe                  the window
//! AK820 Agent.exe --update-check   the weekly task's check: a prompt only for an update
//! AK820 Agent.exe --veloapp-*      Velopack's install, update and uninstall hooks
//! ```
#![windows_subsystem = "windows"]

use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};

use ak820_agent::platform::windows::identity::{self, Roots, Verdict};
use ak820_agent::platform::windows::lifecycle;
use ak820_agent_app::{app, dialog, log, ui, update};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // Velopack's hooks, matched first: before its own startup and before the
    // single-instance mutex (the plan's "Velopack's hooks").
    match args.get(1).map(|a| a.to_ascii_lowercase()).as_deref() {
        Some("--veloapp-install") => {
            hook_install();
            std::process::exit(0)
        }
        Some("--veloapp-updated") | Some("--veloapp-obsolete") => std::process::exit(0),
        Some("--veloapp-uninstall") => {
            hook_uninstall();
            std::process::exit(0)
        }
        // W2's probe, in a development build only (a release has no test
        // key, so this arm never matches there): the real check and download
        // against AK820_UPDATE_FEED, with no window and no handoff, the
        // outcome as one line in the file named after it.
        Some("--update-probe") if option_env!("AK820_UPDATE_TEST_KEY").is_some() => {
            let line = match update::check() {
                Ok(None) => "up-to-date".to_string(),
                Ok(Some(offer)) => match update::download(&offer, |_| {}) {
                    Ok(file) => format!("accepted {} {}", offer.version, file.display()),
                    Err(e) => format!("refused at download: {e}"),
                },
                Err(e) => format!("refused at check: {e}"),
            };
            log::line(&format!("update probe: {line}"));
            if let Some(out) = args.get(2) {
                let _ = std::fs::write(out, &line);
            }
            std::process::exit(0)
        }
        _ => {}
    }
    velopack::VelopackApp::build().run();

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let weekly = args.iter().any(|a| a == "--update-check");
    // A debug build's previews do nothing, so they open beside the app.
    let preview = cfg!(debug_assertions) && args.iter().any(|a| a == "--preview" || a == "--fw-preview" || a == "--describe");
    // One window or check per user; a second launch brings the window forward.
    let _instance = single_instance();
    if _instance.is_none() && !preview {
        if !weekly {
            ui::activate_existing();
        }
        return;
    }
    if weekly {
        weekly_check();
    } else {
        window();
    }
}

struct Held(HANDLE);
impl Drop for Held {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0).ok() };
    }
}

fn single_instance() -> Option<Held> {
    let sid = identity::user_sid().unwrap_or_default();
    let name: Vec<u16> = format!("Global\\ak820pro-app-{sid}").encode_utf16().chain(Some(0)).collect();
    let h = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }.ok()?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(h).ok() };
        return None;
    }
    Some(Held(h))
}

fn window() {
    // A debug build's render of the settings window from a saved describe
    // answer: no window, no agent.
    #[cfg(debug_assertions)]
    if let (Some(i), Some(j)) = (
        std::env::args().position(|a| a == "--settings-snapshot"),
        std::env::args().position(|a| a == "--describe"),
    ) {
        let (out, file) = (std::env::args().nth(i + 1).unwrap_or_default(), std::env::args().nth(j + 1).unwrap_or_default());
        let dark = std::env::args().any(|a| a == "--dark");
        let r = std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
            .and_then(|d| ak820_agent_app::settings_window::render_from(std::path::Path::new(&out), dark, d).map_err(|e| e.to_string()));
        if let Err(e) = r {
            log::line(&format!("settings snapshot from {file}: {e}"));
        }
        return;
    }
    let hwnd = match ui::create(Box::new(|e| {
        let hwnd = unsafe { FindWindowW(ui::CLASS, None) }.unwrap_or_default();
        match e {
            ui::Event::Hit(h) => app::on_hit(hwnd, h),
            ui::Event::Refresh => {
                ui::set_view(hwnd, app::view());
                app::close_if_due(hwnd);
            }
            ui::Event::Close => app::on_close(hwnd),
        }
    })) {
        Ok(h) => h,
        Err(e) => {
            log::line(&format!("the window: {e}"));
            dialog::info(None, "AK820 Agent couldn't open its window", &e.to_string());
            return;
        }
    };
    // A debug build's design preview: sample rows, the switch on, nothing
    // observed or done.
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--preview") {
        ui::set_view(
            hwnd,
            ui::View {
                status: "Running".into(),
                on: true,
                toggle_enabled: true,
                keyboard: "USB".into(),
                now_playing: Some((true, "Time Passing By".into(), "Timecop1983".into())),
                clock: "In sync (2 ms)".into(),
                firmware: "v0.5.0 · healthy".into(),
                firmware_button: Some("Update to v0.6.1…".into()),
                healthy: Some(true),
                bluetooth: "Not in use".into(),
                updates: "Up to date (0.6.0)".into(),
                update_button: Some(("Check", ui::Hit::Check)),
                update_detail: None,
                ..Default::default()
            },
        );
        ui::show(hwnd);
        ui::run();
        return;
    }
    // A debug build's firmware window, one page in a set state, over the
    // main window: nothing fetched, followed or sent to the agent.
    // `--fw-preview intro|steps|ended|failed|stopped`.
    #[cfg(debug_assertions)]
    if let Some(i) = std::env::args().position(|a| a == "--fw-preview") {
        use ak820_agent_app::fw_update::{self, Step};
        let page = std::env::args().nth(i + 1).unwrap_or_else(|| "intro".into());
        let feed = fw_update::preview_feed();
        let notes = vec!["backed up build 0x265f9aef".to_string(), "flashed v0.6.0 daily (attempt 1)".into(), "restored the keymap, the lighting and the profiles".into()];
        match page.as_str() {
            "steps" => fw_update::preview(feed, Step::Waiting("app-preview-1".into()), "flashing", 3, vec![]),
            "ended" => fw_update::preview(feed, Step::Finished("app-preview-1".into(), true), "done", 5, notes),
            "stopped" => {
                fw_update::preview(feed, Step::Finished("app-preview-1".into(), false), "failed", 4, notes);
                fw_update::lock().progress = "The update stopped: the keyboard didn't come back after the flash".into();
            }
            "failed" => fw_update::preview(feed, Step::Failed("Connect exactly one AK820 Pro by USB, then try again.".into()), "", 0, vec![]),
            _ => fw_update::preview(feed, Step::Idle, "", 0, vec![]),
        }
        ui::show(hwnd);
        ak820_agent_app::fw_dialog::show(hwnd);
        return;
    }
    app::set_window(hwnd);
    ui::set_view(hwnd, app::view());
    app::start_observer();
    app::start_launch_duties();
    if update::own_version().is_some() {
        app::check_updates();
    }
    ui::show(hwnd);
    // A debug build's test of the real window: the firmware window opened at
    // once, over the main window, on the live model.
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--fw-open") {
        app::on_hit(hwnd, ui::Hit::Firmware);
    }
    // And the keyboard's settings window, on the running agent.
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--settings-open") {
        app::on_hit(hwnd, ui::Hit::Settings);
    }
    // Its content as a PNG once it has read the keyboard, then quit:
    // `--settings-snapshot PATH [--dark|--light]`, for review without a screen.
    #[cfg(debug_assertions)]
    if let Some(i) = std::env::args().position(|a| a == "--settings-snapshot") {
        if let Some(path) = std::env::args().nth(i + 1) {
            let dark = if std::env::args().any(|a| a == "--dark") {
                Some(true)
            } else if std::env::args().any(|a| a == "--light") {
                Some(false)
            } else {
                None
            };
            ak820_agent_app::settings_window::snapshot_when_read(path.into(), dark);
            app::on_hit(hwnd, ui::Hit::Settings);
        }
    }
    ui::run();
}

/// The weekly task: a check bounded to 30 s, a prompt only for an update,
/// and an exit on a decline or nothing new.
fn weekly_check() {
    if !matches!(app::installed_root(), Ok(true)) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(update::check());
    });
    let offer = match rx.recv_timeout(Duration::from_secs(30)) {
        Ok(Ok(Some(o))) => o,
        Ok(Ok(None)) => return,
        Ok(Err(e)) => {
            log::line(&format!("weekly update check: {e}"));
            return;
        }
        Err(_) => {
            log::line("weekly update check: no answer in 30 s");
            return;
        }
    };
    if !dialog::confirm_update(None, &offer.version, &offer.notes) {
        log::line(&format!("weekly update check: {} declined", offer.version));
        return;
    }
    // Never under a keyboard update: the installation waits for it to end
    // (up to ten minutes; the handoff itself refuses one still running).
    let wait_for_keyboard = || {
        let mut waited = 0;
        while !ak820_agent_app::firmware::handoff_clear() && waited < 600 {
            if waited == 0 {
                log::line("weekly update: a keyboard update is running: the installation waits for it to end");
            }
            std::thread::sleep(Duration::from_secs(2));
            waited += 2;
        }
    };
    match update::download(&offer, |_| {}).and_then(|f| {
        wait_for_keyboard();
        update::hand_off(&offer, &f).map(|_| ())
    }) {
        Ok(()) => {}
        Err(e) => {
            log::line(&format!("weekly update: {e}"));
            dialog::info(None, "AK820 Agent couldn't update", &e);
        }
    }
}

/// `--veloapp-install`: the weekly update task. The first normal launch
/// then switches the agent on.
fn hook_install() {
    let me = std::env::current_exe().unwrap_or_default();
    match lifecycle::register_update_task(&me) {
        Ok(()) => log::line("installed: the weekly update check is registered"),
        Err(e) => log::line(&format!("install hook: the update task: {e}")),
    }
}

/// `--veloapp-uninstall`: first the lifecycle lock (a switch under way in
/// the window finishes; codex, the code's review, 5 and 6), then close the
/// other windows and checks of ours, then the tasks, the agent, a running
/// bundled CLI, the copy; exit 0 whatever happens (Velopack goes on
/// regardless). Without the lock nothing is changed; the daemon's own
/// cleanup and `ak820 uninstall --app-leftovers` are the backstops.
fn hook_uninstall() {
    log::line("uninstalling");
    let names = match lifecycle::Names::get() {
        Ok(n) => n,
        Err(e) => {
            log::line(&format!("uninstall: {e}; nothing cleaned up"));
            return;
        }
    };
    // The board lock first, then the lifecycle lock, as the window's switch
    // takes them: no update can be claimed between the last look and the
    // cleanup, and none runs under it (codex, F4's second round, 1). Within
    // Velopack's hook budget (about 60 s, W1): up to 15 s for the board and
    // 20 s for a switch under way, leaving the rest for closing the other
    // windows and stopping the agent. Without both, or with an update unfinished,
    // the agent, its task and its flasher are left: the agent's own cleanup
    // removes them once no update is its to finish.
    let board = ak820_agent::platform::windows::radio_lock::take_board_waiting(Duration::from_secs(15));
    let lock = lifecycle::LifecycleLock::take(&names, Duration::from_secs(20));
    close_other_instances();
    match (&board, &lock) {
        (Ok(Some(_)), Ok(lock)) if !ak820_agent_app::firmware::unfinished_locked() => {
            lifecycle::uninstall_cleanup(lock, &|m| log::line(&format!("uninstall: {m}")));
        }
        (Ok(Some(_)), Ok(_)) => {
            log::line("uninstall: a keyboard update is unfinished: the agent, its task and its flasher are left to finish it")
        }
        (Ok(None), _) => log::line("uninstall: the keyboard stayed busy: the agent, its task and its flasher are left (the agent cleans up after itself)"),
        (Err(e), _) | (_, Err(e)) => log::line(&format!(
            "uninstall: {e}; the agent, its task and its flasher are left (the agent cleans up after itself, or `ak820 uninstall --app-leftovers`)"
        )),
    }
    // the app's own files, only under a root that resolves where it reads
    if let Ok(r) = Roots::get() {
        if Roots::check(&r.app).is_ok() {
            let _ = std::fs::remove_dir_all(r.app.join("manifests"));
            let _ = std::fs::remove_dir_all(r.app.join("verify"));
            let _ = std::fs::remove_dir(&r.app);
        } else {
            log::line("uninstall: the app's folder resolves somewhere else; its files are left");
        }
    }
    app::forget_settings();
    drop(lock);
    log::line("uninstalled");
}

/// Close our other windows and checks: each window's process verified as
/// ours (under Velopack's root) before it is asked (codex, 9), then any
/// process of ours that didn't go, ended by its verified handle.
fn close_other_instances() {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let Ok(roots) = Roots::get() else { return };
    let me = std::process::id();
    if let Ok(h) = unsafe { FindWindowW(ui::CLASS, None) } {
        if !h.is_invalid() {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if pid != me {
                if let Verdict::Ours(_, image) = identity::classify(pid, &roots) {
                    if identity::is_under(&image, &roots.velopack) && identity::named_like(&image, lifecycle::APP_EXE) {
                        unsafe {
                            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
        }
    }
    let Ok(found) = identity::find(&[lifecycle::APP_EXE], &roots) else { return };
    for (_, v) in found {
        if let Verdict::Ours(p, image) = v {
            if identity::is_under(&image, &roots.velopack) && identity::named_like(&image, lifecycle::APP_EXE) && !p.wait(Duration::from_secs(3)) {
                let _ = p.terminate();
                p.wait(Duration::from_secs(2));
            }
        }
    }
}
