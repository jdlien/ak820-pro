//! `ak820-agent` on macOS: now-playing, and with `--clock` the clock too
//! (Phase 4b).
//!
//! ```text
//! ak820-agent [--log PATH] [--status PATH] [--interval SECS] [--once] [--clock] [--radio] [--lockchan]
//! ```
//!
//! `--radio` carries now-playing over the 2.4G dongle while the board is not
//! on USB (`crate::radio`); `--radio-only`, for development, does so even
//! with the cable in. `--lockchan` carries it over Bluetooth through the
//! keyboard's lock lights while neither the cable nor the radio can
//! (`crate::lockchan`, `lock_lights.rs`); it needs Input Monitoring, and an
//! `--interval` of 5 s or less.
//!
//! ⚠️ **`--clock` is checked, not trusted**, as on Windows (the phase-3a/4a
//! audit's finding 1): exactly one process may run clock transactions, or two
//! learners corrupt each other silently. It refuses while the Python
//! timekeeper's LaunchAgent is loaded, while its plist is present and **not
//! disabled** (launchd would load it at the next login, beside this), while any
//! `ak820ctl` process runs, and when any of that cannot be established.
//! `ak820 install --clock` arranges all of it.
//!
//! The log is `~/Library/Logs/ak820pro/ak820-agent.log`, where Console.app
//! looks; the status file is `~/Library/Application Support/ak820pro/`.
//! A LaunchAgent (Phase 4a) sends stdout nowhere, so everything worth saying,
//! including a refusal to start, goes to the log.

use std::path::PathBuf;
use std::time::Duration;

use super::instance::{self, Lock};
use crate::logfile::Log;
use crate::{agent, media};

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

pub fn log_dir() -> PathBuf {
    home().join("Library/Logs/ak820pro")
}

pub fn state_dir() -> PathBuf {
    home().join("Library/Application Support/ak820pro")
}

pub fn main() {
    let mut opts = agent::Options {
        interval: media::INTERVAL,
        log: log_dir().join("ak820-agent.log"),
        status: state_dir().join("ak820-agent.status"),
        once: false,
        clock: false,
        radio: false,
        radio_only: false,
        lockchan: false,
    };

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let value = args.get(i + 1);
        match (args[i].as_str(), value) {
            ("--log", Some(v)) => {
                opts.log = v.into();
                i += 2;
            }
            ("--status", Some(v)) => {
                opts.status = v.into();
                i += 2;
            }
            ("--interval", Some(v)) => {
                match v.parse::<f64>() {
                    Ok(secs) if secs.is_finite() && (0.5..=3600.0).contains(&secs) => {
                        opts.interval = Duration::from_secs_f64(secs)
                    }
                    _ => bail(&opts.log, &format!("bad --interval {v} (0.5 to 3600 seconds)")),
                }
                i += 2;
            }
            ("--once", _) => {
                opts.once = true;
                i += 1;
            }
            ("--clock", _) => {
                opts.clock = true;
                i += 1;
            }
            ("--radio", _) => {
                opts.radio = true;
                i += 1;
            }
            ("--radio-only", _) => {
                opts.radio_only = true;
                i += 1;
            }
            ("--lockchan", _) => {
                opts.lockchan = true;
                i += 1;
            }
            (other, _) => bail(&opts.log, &format!("unknown argument {other:?}")),
        }
    }

    // After parsing, so a refusal lands in the log `--log` named, whatever the
    // argument order.
    if opts.lockchan && opts.interval > agent::LOCKCHAN_MAX_INTERVAL {
        bail(&opts.log, "--lockchan needs --interval of 5 s or less (the board's raw-HID lease is 10 s)");
    }
    if opts.clock {
        if let Err(why) = clock_is_ours() {
            bail(&opts.log, &format!("not starting with --clock: {why}"));
        }
    }

    // Without it there is no orderly stop, and --lockchan's promise to put
    // the user's lights back on a stop could not be kept (codex, verify 2).
    match super::stop::install() {
        Ok(()) => {}
        Err(e) if opts.lockchan => bail(&opts.log, &format!("not starting with --lockchan: {e}")),
        Err(e) => Log::at(&opts.log).line(&format!("[warn] {e}: a bootout will end the daemon outright")),
    }

    let _held: Lock = match Lock::claim_all(&instance::default_path(), &instance::all_paths()) {
        Ok(held) => held,
        Err(e) => bail(&opts.log, &format!("not starting: {e}")),
    };

    // One clock owner per Mac, whoever runs it: another user's daemon, or a
    // Python timekeeper started after this one's checks, can't become a
    // second (the Mac app plan's review, P0 2). Held until the process ends.
    let _clock_held = if opts.clock {
        match super::radio_lock::try_take_clock() {
            Ok(Some(held)) => Some(held),
            Ok(None) => bail(
                &opts.log,
                &format!(
                    "not starting with --clock: another clock owner on this Mac holds {}",
                    super::radio_lock::clock_path().display()
                ),
            ),
            Err(e) => bail(&opts.log, &format!("not starting with --clock: the clock lock {e}")),
        }
    } else {
        None
    };

    let log = opts.log.clone();
    if let Err(e) = agent::run::<super::Native>(opts) {
        Log::at(&log).line(&format!("stopped: {e}"));
        std::process::exit(1);
    }
}

/// May this process own the clock? Fails closed.
pub fn clock_is_ours() -> Result<(), String> {
    use super::launchd::{self, TIMEKEEPER};
    match launchd::print_checked(TIMEKEEPER) {
        Ok(None) => {}
        Ok(Some(_)) => {
            return Err(format!(
                "{TIMEKEEPER}, a leftover of the retired Python timekeeper, is loaded. Remove it with \
                 `ak820 install --clock`, or beside AK820 Agent with its own copy: \
                 /Applications/AK820\\ Agent.app/Contents/MacOS/ak820 uninstall"
            ))
        }
        Err(e) => return Err(format!("cannot establish whether {TIMEKEEPER} is loaded ({e})")),
    }
    if launchd::plist_path(TIMEKEEPER).is_file() {
        match launchd::is_disabled(TIMEKEEPER) {
            Ok(true) => {}
            Ok(false) => {
                return Err(format!(
                    "{TIMEKEEPER}, a leftover of the retired Python timekeeper, is not disabled, so launchd \
                     starts it at the next login beside this. Remove it with `ak820 install --clock`, or \
                     beside AK820 Agent with its own copy: /Applications/AK820\\ Agent.app/Contents/MacOS/ak820 uninstall"
                ))
            }
            Err(e) => return Err(format!("cannot establish whether {TIMEKEEPER} is disabled ({e})")),
        }
    }
    match super::process::running_named("ak820ctl")? {
        0 => Ok(()),
        n => Err(format!("{n} ak820ctl process(es) are talking to the clock")),
    }
}

fn bail(log: &std::path::Path, message: &str) -> ! {
    Log::at(log).line(message);
    eprintln!("{message}");
    std::process::exit(2)
}
