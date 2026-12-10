//! `ak820-agent` -- the daemon.
//!
//! ⚠️ The attribute below is the whole reason this is a separate binary from
//! `ak820.exe`: a PE has exactly one subsystem, and a windows-subsystem image
//! **cannot** flash a console window, whatever spawns it and whether or not
//! anyone remembered `CREATE_NO_WINDOW`. That makes the bug impossible by
//! construction rather than by discipline, which is the only version of that
//! guarantee worth having in something a Scheduled Task starts.
//!
//! It also means stdout is gone. Everything this binary has to say goes to
//! the log, including why it refused to start; `ak820 status` reads it back.
//!
//! Phase 4a: now-playing only. The clock loop is not here yet — see "Staged
//! switch-over" in plans/AK820-AGENT-PLAN.md — and the Python timekeeper owns
//! the clock until it is.
//!
//! ```text
//! ak820-agent [--log PATH] [--status PATH] [--interval SECS] [--once] [--clock] [--radio] [--lockchan]
//! ```
//!
//! `--radio` carries now-playing over the 2.4G dongle while the board is not
//! on USB (`crate::radio`); `--radio-only`, for development, does so even
//! with the cable in.
//!
//! `--lockchan` carries it over Bluetooth through the keyboard's lock lights
//! while neither the cable nor the radio can (`crate::lockchan`); it needs
//! `--interval` at most 5 s, the board's lease on raw HID being 10 s.
//!
//! `--clock` runs the clock loop as well. `ak820 install --clock` is the only
//! thing that should pass it, because it also removes the Python timekeeper's
//! task: two clock writers silently corrupt each other's learners.
//!
//! The windows-subsystem attribute itself sits on `src/bin/ak820-agent.rs`,
//! the one declared `#[cfg]` in a shared file: an inner attribute belongs to
//! the crate root, and this body is a module.

use std::time::Duration;

use super::instance::{self, Instance};
use super::{clock_lock, identity, lifecycle, task};
use crate::logfile::Log;
use crate::{agent, media};

pub fn main() {
    let dir = super::default_dir();
    let mut opts = agent::Options {
        interval: media::INTERVAL,
        log: dir.join("ak820-agent.log"),
        status: dir.join("ak820-agent.status"),
        once: false,
        clock: false,
        radio: false,
        radio_only: false,
        lockchan: false,
    };

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let value = |i: usize| -> Option<&String> { args.get(i + 1) };
        match args[i].as_str() {
            "--log" if value(i).is_some() => {
                opts.log = value(i).unwrap().into();
                i += 2;
            }
            "--status" if value(i).is_some() => {
                opts.status = value(i).unwrap().into();
                i += 2;
            }
            "--interval" if value(i).is_some() => {
                // Bounded and finite: `inf` or 1e300 would panic inside
                // Duration and a tiny value would poll continuously — either
                // way with no console to say so.
                match value(i).unwrap().parse::<f64>() {
                    Ok(secs) if secs.is_finite() && (0.5..=3600.0).contains(&secs) => {
                        opts.interval = Duration::from_secs_f64(secs)
                    }
                    _ => bail(
                        &opts.log,
                        &format!("bad --interval {} (0.5 to 3600 seconds)", value(i).unwrap()),
                        2,
                    ),
                }
                i += 2;
            }
            "--once" => {
                opts.once = true;
                i += 1;
            }
            "--clock" => {
                opts.clock = true;
                i += 1;
            }
            "--radio" => {
                opts.radio = true;
                i += 1;
            }
            "--radio-only" => {
                opts.radio_only = true;
                i += 1;
            }
            "--lockchan" => {
                opts.lockchan = true;
                i += 1;
            }
            other => bail(&opts.log, &format!("unknown argument {other:?}"), 2),
        }
    }

    if opts.lockchan && opts.interval > agent::LOCKCHAN_MAX_INTERVAL {
        bail(&opts.log, "--lockchan needs --interval of 5 s or less (the board's raw-HID lease is 10 s)", 2);
    }

    // Who runs this daemon (plans/WINDOWS-INSTALLER-PLAN.md, "Identity"):
    // `app` from the app's own copy, `cli` from anywhere provably else, and
    // no start at all when it can't tell.
    let whose = match whose() {
        Ok(w) => w,
        Err(e) => bail(&opts.log, &format!("not starting: cannot tell which install this agent belongs to ({e})"), 2),
    };
    let names = match whose {
        Whose::App(_) => match lifecycle::Names::get() {
            Ok(n) => Some(n),
            Err(e) => bail(&opts.log, &format!("not starting: {e}"), 2),
        },
        Whose::Cli => lifecycle::Names::get().ok(),
        Whose::Bundled => bail(
            &opts.log,
            "not starting: this copy came with AK820 Agent and runs only from the app's own copy; \
             switch the agent on in the AK820 Agent window",
            2,
        ),
    };
    let _ = super::MANAGED.set(if matches!(whose, Whose::App(_)) { "app" } else { "cli" });

    // A CLI daemon keeps the shared stop event every CLI signals. Without it
    // there is no orderly stop, and --lockchan's promise to put the user's
    // lights back on a stop could not be kept (codex, verify 2).
    if matches!(whose, Whose::Cli) {
        match instance::StopEvent::create() {
            Ok(e) => {
                let _ = super::STOP.set(e);
            }
            Err(e) if opts.lockchan => bail(&opts.log, &format!("not starting with --lockchan: {e}"), 2),
            Err(e) => Log::at(&opts.log).line(&format!("[warn] {e}: install and uninstall will end the task outright")),
        }
    }

    // Ownership is enforced, not intended: one of us, and not the Python
    // now-playing agent either, whose mutex name this also takes.
    let _held: Instance = match Instance::claim(&[instance::AGENT, instance::NOWPLAYING]) {
        Ok(held) => held,
        Err(e) => bail(&opts.log, &format!("not starting: {e}"), 2),
    };

    // The managed daemon's stop event is its generation's own, made after
    // the instance mutexes; an existing name is refused.
    if let (Whose::App(_), Some(n)) = (&whose, &names) {
        match instance::StopEvent::create_new(&n.stop_event(std::process::id())) {
            Ok(e) => {
                let _ = super::STOP.set(e);
            }
            Err(e) => bail(&opts.log, &format!("not starting: {e}"), 2),
        }
    }

    // One clock owner on the machine: the lock, taken without waiting, held
    // for this process's life. Refused, this exits 2 and the task's restart
    // policy tries again a minute later.
    let _clock_lock = if opts.clock {
        match clock_lock::take() {
            Ok(l) => Some(l),
            Err(e) => bail(&opts.log, &format!("waiting for the clock: {e}"), 2),
        }
    } else {
        None
    };

    // ⚠️ The clock's ownership is not the flag's word alone (the phase-3a/4a
    // audit's finding 1). `ak820 install --clock` removes the Python
    // timekeeper's task before registering this one with `--clock`; if that
    // task is nonetheless registered — the PowerShell installer was re-run —
    // it will write the clock at the next logon if it is not doing so now,
    // and two writers corrupt each other's learners. Refusing to start is
    // the safe failure; not being able to ask is treated the same way.
    if opts.clock {
        match task::info(task::FOLDER, task::TIMEKEEPER) {
            Ok(None) => {}
            Ok(Some(_)) => bail(
                &opts.log,
                &format!(
                    "not starting: --clock was given but the Python task {} is still registered; \
                     `ak820 install --clock` removes it, or run without --clock",
                    task::TIMEKEEPER
                ),
                2,
            ),
            Err(e) => bail(&opts.log, &format!("not starting: cannot establish who owns the clock ({e})"), 2),
        }
        // What the lock can't see: ak820ctl, an unrevised timekeeper, an
        // older CLI's clock read. Fails closed.
        let found = clock_lock::entry_checks();
        if !found.is_empty() {
            bail(&opts.log, &format!("waiting for the clock: {}", found.join("; ")), 2);
        }
    }

    // The preflight by install (the plan's table): each refuses beside the
    // other's registered agent.
    match (&whose, &names) {
        (Whose::App(image), Some(n)) => {
            match task::info(task::FOLDER, task::AGENT) {
                Ok(None) => {}
                Ok(Some(_)) => bail(
                    &opts.log,
                    &format!(
                        "not starting: an agent installed with `ak820 install` is registered ({}\\{}); \
                         remove it with ak820 uninstall",
                        task::FOLDER,
                        task::AGENT
                    ),
                    2,
                ),
                Err(e) => bail(&opts.log, &format!("not starting: the Task Scheduler ({e})"), 2),
            }
            let roots = identity::Roots::get().unwrap_or_else(|e| bail(&opts.log, &format!("not starting: {e}"), 2));
            match lifecycle::check_app_task(n, &roots) {
                // its own copy must be the task's; a disabled (fenced) task means a
                // switch is under way: a start already dispatched stands down
                // (codex, the code's review, Off's contract)
                Ok(lifecycle::TaskCheck::Ours { enabled: true, .. }) if identity::same_path(image, &lifecycle::copy_path(&roots)) => {}
                Ok(lifecycle::TaskCheck::Ours { enabled: false, .. }) => bail(&opts.log, "not starting: the app's task is disabled (a switch is under way, or Repair needed)", 2),
                Ok(lifecycle::TaskCheck::Ours { .. }) => bail(&opts.log, "not starting: this isn't the app's copy of the agent", 2),
                Ok(lifecycle::TaskCheck::Foreign(_)) => bail(&opts.log, "not starting: the app's task runs something else; Repair it in the window", 2),
                Ok(lifecycle::TaskCheck::Absent) => bail(&opts.log, "not starting: the app's task isn't registered (switch the agent on in the window)", 2),
                Err(e) => bail(&opts.log, &format!("not starting: the Task Scheduler ({e})"), 2),
            }
        }
        (Whose::Cli, Some(n)) => match task::info(task::ROOT, &n.app_task) {
            Ok(None) => {}
            Ok(Some(_)) => bail(
                &opts.log,
                "not starting: the AK820 Agent app's agent is registered for this user; it runs the keyboard now \
                 (switch it off in its window to use this one)",
                2,
            ),
            Err(e) => bail(&opts.log, &format!("not starting: the Task Scheduler ({e})"), 2),
        },
        (Whose::Cli, None) => bail(&opts.log, "not starting: cannot tell this user's SID", 2),
        _ => {}
    }

    if let (Whose::App(image), Some(n)) = (&whose, names) {
        watch_installation(opts.log.clone(), n, image.clone());
    }

    if let Err(e) = agent::run::<super::Native>(opts) {
        std::process::exit(bail_code(&e));
    }
}

enum Whose {
    /// The app's own copy, at this final path.
    App(std::path::PathBuf),
    /// Anywhere else: `ak820 install`'s, or a development build.
    Cli,
    /// Velopack's `current\` copy, which only feeds the app's copy.
    Bundled,
}

fn whose() -> Result<Whose, String> {
    let exe = std::env::current_exe().map_err(|e| format!("this executable's path: {e}"))?;
    let image = identity::final_path(&exe)?;
    let roots = identity::Roots::get()?;
    if identity::is_under(&image, &roots.app) {
        identity::Roots::check(&roots.app)?;
        return Ok(Whose::App(image));
    }
    if identity::is_under(&image, &roots.velopack) {
        return Ok(Whose::Bundled);
    }
    Ok(Whose::Cli)
}

/// The managed daemon's own cleanup (the plan's "Cleanup without the app"):
/// at start and hourly, the installation-presence fact. If AK820 Agent is
/// gone (its uninstall entry missing twice, a minute apart, and again under
/// the lifecycle lock), the uninstall hook was cut short: delete this
/// user's two app tasks and stop. An error reading the registry counts as
/// installed.
fn watch_installation(log: std::path::PathBuf, names: lifecycle::Names, image: std::path::PathBuf) {
    let _ = std::thread::Builder::new().name("installation".into()).spawn(move || {
        let absent = || matches!(lifecycle::installed(), Ok(false));
        // Never while a keyboard update is this agent's to finish: its marker
        // (kept from its claim to its end; one that can't be read counts),
        // or one its recovery would act on. Looked at again in a minute
        // (codex, F4's first round, 2).
        let updating = || {
            !matches!(super::radio_lock::marked_update(), Ok(None))
                || crate::firmware::txn::needs_recovery(&crate::firmware::agent::root())
        };
        let mut said = false;
        loop {
            if absent() && updating() {
                if !said {
                    Log::at(&log).line("AK820 Agent is no longer installed, but a keyboard update is unfinished: the agent stays until it ends");
                    said = true;
                }
                std::thread::sleep(Duration::from_secs(60));
                continue;
            }
            if absent() {
                std::thread::sleep(Duration::from_secs(60));
                if absent() {
                    // The board lock first (refused while this agent's own
                    // update holds it), then the lifecycle lock, then the
                    // last look: nothing can claim an update between that
                    // look and the tasks' removal (codex, F4's second round, 1).
                    let board = super::radio_lock::take_board_waiting(Duration::from_secs(2));
                    let lifecycle_lock = lifecycle::LifecycleLock::take(&names, Duration::from_secs(2));
                    if let (Ok(Some(_board)), Ok(_lock)) = (board, lifecycle_lock) {
                        if absent() && !updating() {
                            let l = Log::at(&log);
                            l.line("AK820 Agent is no longer installed (its uninstall entry is gone): removing this agent's tasks and stopping");
                            // only what is verified as ours (codex, the code's review, 1)
                            if let Ok(roots) = identity::Roots::get() {
                                let _ = &image;
                                if let Ok(lifecycle::TaskCheck::Ours { .. }) = lifecycle::check_app_task(&names, &roots) {
                                    if let Err(e) = task::delete(task::ROOT, &names.app_task) {
                                        l.line(&format!("[warn] removing {}: {e}", names.app_task));
                                    }
                                }
                                if let Ok(lifecycle::TaskCheck::Ours { .. }) = lifecycle::check_update_task(&names, &roots) {
                                    if let Err(e) = task::delete(task::ROOT, &names.update_task) {
                                        l.line(&format!("[warn] removing {}: {e}", names.update_task));
                                    }
                                }
                            }
                            if let Some(stop) = super::STOP.get() {
                                stop.set();
                            }
                            return;
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(3600));
        }
    });
}

fn bail(log: &std::path::Path, message: &str, code: i32) -> ! {
    Log::at(log).line(message);
    std::process::exit(code)
}

fn bail_code(e: &str) -> i32 {
    let _ = e;
    1
}
