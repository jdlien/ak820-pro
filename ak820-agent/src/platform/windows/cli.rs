//! `ak820` -- the console-subsystem CLI.
//!
//! A console app on purpose, so exit codes and stdout survive the shell that
//! called it. Its sibling `ak820-agent.exe` is windows-subsystem for the
//! opposite reason: a daemon that cannot have a console cannot flash one.
//!
//! ⚠️ **Every command here is read-only.** Nothing writes to the board, and
//! nothing touches flash at all — provisioning stays in `ak820ctl`, which is
//! the only thing that erases.
//!
//! Their job is to make the layers underneath provable: `list` says what
//! discovery found without opening anything, `list --caps` says what those
//! interfaces are, `info` puts one correlated request/reply on the wire and
//! prints an answer that must equal `ak820ctl info`, `selftest` exercises the
//! budget guard and the cancellation path and then checks the handle still
//! works, `watch` narrates presence across an unplug, and `probe` reports what
//! SMTC sees without involving the keyboard at all.

use std::process::ExitCode;

use super::device::{self, Device, Queue};
use super::path;
use crate::firmware::cli as fw;
use crate::flash;
use crate::hid::{Drained, HidTransport};

pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();

    let result = match argv.as_slice() {
        ["list"] => list(false),
        ["list", "--caps"] => list(true),
        ["info"] => info(),
        ["selftest"] => selftest(),
        ["probe"] => probe(),
        ["lighting"] => lighting(),
        ["lighting", "save", "vivid-ripples"] => crate::firmware::cli::save_vivid_ripples(),
        ["health", flags @ ..] => health_cmd(flags),
        ["sleep", flags @ ..] => sleep_cmd(flags),
        ["rowisr", flags @ ..] => rowisr_cmd(flags),
        ["clock", flags @ ..] => clock(flags),
        ["install", flags @ ..] => install(flags),
        ["uninstall", flags @ ..] => uninstall(flags),
        // Development: one lock-LED frame to the board over BLE (the one
        // command that writes, and only the keyboard's LED report).
        ["lockchan", "send", artist, title] => lockchan_send(artist, title),
        ["lockchan", "clear"] => lockchan_send("", ""),
        // Development: one clock frame (type 4), the daemon's way, while no
        // clock owner runs.
        ["lockchan", "clock"] => lockchan_clock(),
        // Development: the dongle's clock latency (RADIO-CLOCK-PLAN, G1), with
        // the daemon stopped, the slider on 2.4G and the cable in.
        ["radio", "anchor", n] => match n.parse::<u32>() {
            Ok(n) if (1..=500).contains(&n) => radio_anchor(n),
            _ => Err("radio anchor takes 1-500 samples".into()),
        },
        // Firmware updates (plans/FIRMWARE-UPDATE-PLAN.md, F4): the Mac's commands,
        // on the same core (crate::firmware::cli).
        ["firmware", "backup", dir, flags @ ..] => fw::firmware_backup(dir, flags),
        // What changes the keyboard never runs from the bundled ak820.exe: Velopack force-stops
        // processes under its folder when it applies an app update (codex, F4's second round, 2).
        ["firmware", "restore", dir, flags @ ..] => match refuse_firmware_if_bundled("firmware restore") {
            Ok(()) => return fw::firmware_restore_main(dir, flags),
            Err(e) => Err(e),
        },
        ["firmware", "show", dir] => fw::firmware_show(dir),
        ["firmware", "update", flags @ ..] => refuse_firmware_if_bundled("firmware update").and_then(|_| fw::firmware_update(flags)),
        ["firmware", "status"] => fw::firmware_status(),
        ["firmware", "cancel", id] => fw::firmware_cancel(id),
        ["firmware", "resume", flags @ ..] => refuse_firmware_if_bundled("firmware resume").and_then(|_| fw::firmware_resume(flags)),
        ["firmware", "retry", flags @ ..] => refuse_firmware_if_bundled("firmware retry").and_then(|_| fw::firmware_retry(flags)),
        ["firmware", "check-feed", feed, sig] => fw::firmware_check_feed(feed, sig, &crate::firmware::feed::UPDATE_KEY),
        #[cfg(debug_assertions)]
        ["firmware", "check-feed", feed, sig, "--test-key"] => fw::firmware_check_feed(feed, sig, &crate::firmware::feed::test_key::public()),
        #[cfg(debug_assertions)]
        ["firmware", "test-sign", file] => match std::fs::read(file) {
            Ok(b) => {
                println!("{}", crate::firmware::feed::test_key::sign_b64(&b));
                Ok(())
            }
            Err(e) => Err(format!("{file}: {e}")),
        },
        ["firmware", "import", dir, keymap, lighting, rest @ ..] => match rest {
            [] => fw::firmware_import(dir, keymap, lighting, None),
            [profiles] => fw::firmware_import(dir, keymap, lighting, Some(profiles)),
            _ => Err("firmware import DIR KEYMAP.json LIGHTING.json [PROFILES.json]".into()),
        },
        ["settings", "get"] => settings_ask(r#"{"op":"describe"}"#, false),
        ["settings", "get", "--json"] => settings_ask(r#"{"op":"describe"}"#, true),
        ["settings", "set", key, value] => settings_set(key, value),
        ["settings", "flush"] => settings_ask(r#"{"op":"flush"}"#, false),
        ["settings", "load", slot] => settings_load(slot),
        ["settings", "profile", op, rest @ ..] => settings_profile(op, rest),
        ["usb"] => usb(),
        ["status"] => status(),
        ["--version"] | ["version"] => {
            println!("{}", crate::version_line("ak820"));
            return ExitCode::SUCCESS;
        }
        ["watch"] => watch(20),
        ["watch", secs] => secs
            .parse()
            .map_err(|_| format!("not a number of seconds: {secs}"))
            .and_then(watch),
        ["--help"] | ["help"] | [] => {
            usage();
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("ak820: unknown command {other:?}\n");
            usage();
            return ExitCode::FAILURE;
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("ak820: {message}");
            ExitCode::FAILURE
        }
    }
}

fn usage() {
    println!(
        "ak820 -- AJAZZ AK820 Pro host tool -- reads the board, never writes it\n\
         \n\
         \x20 ak820 install --clock        register the daemon as a per-user task and start it: the\n\
         \x20   [--in-place] [--radio]     track on the LCD, and with --clock the clock too (leave --clock\n\
         \x20                              off only to keep the repo's Python timekeeper; it replaces the\n\
         \x20                              Python now-playing task either way); --radio carries the track\n\
         \x20                              over the 2.4G dongle while the cable is out (stage-2 dev builds)\n\
         \x20 ak820 uninstall              stop and remove the daemon's task\n\
         \x20 ak820 uninstall --app-leftovers   remove AK820 Agent's tasks left without their program\n\
         \x20 ak820 status                 the tasks, and what the daemon last did\n\
         \x20 ak820 --version\n\
         \n\
         \x20 ak820 list           interfaces this board owns; opens nothing\n\
         \x20 ak820 list --caps    ... and what each one says once opened\n\
         \x20 ak820 usb            the keyboard and its update mode by USB location and arrival; opens nothing\n\
         \x20 ak820 info           flash id + writable base\n\
         \x20 ak820 selftest       exercise the cancellation path and recover\n\
         \x20 ak820 watch [secs]   narrate presence; unplug the cable to see it\n\
         \x20 ak820 probe          what SMTC sees; needs no keyboard\n\
         \x20 ak820 lighting       RGB values read back off the board\n\
         \x20 ak820 health         the firmware's health counters, as ak820health.py prints them\n\
         \x20   [--crash] [--stalls] [--rows] [--isr] [--sched [--window SECS]] [--json] [--raw]\n\
         \x20 ak820 sleep [--raw]  the deep sleep's dev records (dev builds): the last sleep, the wake\n\
         \x20                      ring, the last stray, the sleep kept through a reset, the wake's census\n\
         \x20 ak820 rowisr         the row ISR's dev records (dev builds): what held its handler off;\n\
         \x20   [--mon on|off] [--zero]  switch the gap monitor, or zero it and the longest handlers (RAM only)\n\
         \x20 ak820 clock [--raw]  the RTC, as `ak820ctl clock --read` prints it;\n\
         \x20                      refuses while anything else holds the clock (an agent with --clock,\n\
         \x20                      the Python timekeeper, ak820ctl, another read)\n\
         \x20 ak820 radio anchor N the 2.4G dongle's clock latency over N samples (dev builds; the daemon\n\
         \x20                      stopped, the slider on 2.4G, the cable in for the readback)\n\
         \n\
         \n\
         Firmware updates (these write the board: the keymap, the lighting, the settings, and\n\
         an update flashes it; each refuses beside a running agent unless --anyway):\n\
         \x20 ak820 firmware backup DIR [--anyway]           the keymap, lighting and settings, as a set\n\
         \x20 ak820 firmware restore DIR [--anyway] [--any-port]\n\
         \x20 ak820 firmware show DIR | import DIR KEYMAP.json LIGHTING.json [PROFILES.json]\n\
         \x20 ak820 firmware update --feed FILE --sig FILE --image FILE [--flavor F] [--confirm-unknown]\n\
         \x20   [--drop-macros] [--flasher PATH] [--anyway]  the update end to end, as the agent runs it\n\
         \x20 ak820 firmware status | cancel ID | resume [--flasher PATH] [--anyway]\n\
         \x20 ak820 firmware retry ID [--flasher PATH] [--anyway] | check-feed FEED SIG\n\
         \n\
         The keyboard's settings, through the running agent as AK820 Agent's settings window\n\
         changes them (set and load write the board; firmware from 12-10 on):\n\
         \x20 ak820 settings get [--json]      each setting as the keyboard's menu shows it\n\
         \x20 ak820 settings set KEY VALUE     one setting, VALUE its raw byte (get --json shows both)\n\
         \x20 ak820 settings load SLOT         a saved profile, 1-7 as the menu numbers them\n\
         \x20 ak820 settings profile save|rename|delete|reset [SLOT] [NAME]\n\
         \x20                                  a profile saved (no SLOT: a new one), renamed or deleted,\n\
         \x20                                  or Reset settings\n\
         \x20 ak820 settings flush             the keyboard's deferred saves, now\n\
         \n\
         Provisioning stays in ak820ctl: it is the only thing that erases flash.\n\
         Setting the clock stays in the daemon: one owner, or the learner is wrong."
    );
}

/// The keyboard (`0C45:8009`) and its update mode (`0C45:7140`) on USB, from
/// the device tree: each one's location path and arrival time, the flasher
/// fork's `--location` and `--registry-id` (exact: PowerShell's dates drop the
/// last digit). Opens nothing.
fn usb() -> Result<(), String> {
    for (name, pid) in [("keyboard", path::PID), ("update-mode", 0x7140)] {
        for (loc, at) in super::usb_tree::usb_devices(path::VID, pid)? {
            println!("{name}\t{loc}\t{at}");
        }
    }
    Ok(())
}

/// What discovery found.
///
/// ⚠️ Without `--caps` this opens **nothing at all** -- it is the Configuration
/// Manager's own record of present interfaces, filtered by path. That is the
/// whole point: `hidapi`'s enumeration opens every HID device on the machine to
/// ask what it is, and doing that twice wedged this machine's UPS.
///
/// `--caps` opens the listed paths, and only those: they have already been
/// narrowed to this keyboard's own collections.
fn list(caps: bool) -> Result<(), String> {
    let present = device::present_count().map_err(|e| e.to_string())?;
    let found = device::interfaces(path::VID, path::PID).map_err(|e| e.to_string())?;
    println!(
        "{present} HID interfaces present, {} of them this board's{}",
        found.len(),
        if caps { "; opening only those" } else { "; opening none" }
    );
    if found.is_empty() {
        println!(
            "no interfaces for {:04X}:{:04X}",
            path::VID,
            path::PID
        );
        return Ok(());
    }
    for iface in &found {
        println!("{}", iface.path());
        if caps {
            match iface.identify() {
                Ok(id) => {
                    let verdict = match id.check(path::VID, path::PID) {
                        Ok(()) => "raw HID -- this is the one".to_string(),
                        Err(why) => why.to_string(),
                    };
                    println!(
                        "    {:04X}:{:04X} usage {:#06X}/{:#04X}  reports {}/{} in/out\n    {}",
                        id.vid, id.pid, id.usage_page, id.usage, id.input_len, id.output_len,
                        verdict
                    );
                }
                Err(e) => println!("    could not identify: {e}"),
            }
        }
    }
    Ok(())
}

/// One request, one correlated reply.
///
/// The output is byte-for-byte `ak820ctl info`, so the phase-0 gate is a diff
/// rather than a reading exercise.
fn info() -> Result<(), String> {
    contention_notice();
    let dev: Device = device::open_board().map_err(|e| e.to_string())?;
    let (info, drained) = flash::read_info(&dev).map_err(|e| e.to_string())?;
    println!("flash jedec id : 0x{:06X}", info.jedec);
    println!(
        "writable from  : 0x{:06X} (below this needs unlock, stock assets never)",
        info.asset_base
    );
    report_drained(&drained);
    Ok(())
}

/// One `RTC_GET_TIME`, decoded and printed exactly as `ak820ctl clock --read`
/// prints it, so the two can be compared on a live board.
///
/// **Read-only, and deliberately so.** The SET half of the transaction is
/// implemented in `clock::transaction` and proven against the fake wire; it is
/// not reachable from this CLI. Every command here is read-only, and a
/// one-shot SET from outside the daemon would also invalidate the daemon's
/// lead baseline — the plan routes such requests *through* the daemon, which
/// does not exist yet.
///
/// ⚠️ **The interference runs both ways, and the other way is the one that
/// matters.** Correlation cannot tell another process's GET reply from ours,
/// so with the Python timekeeper running, our reply can land in *its* read —
/// `ak820ctl`'s `xfer()` takes the first report that arrives — and become one
/// of its five measurement samples, paired with its timestamps, able to win its
/// min-RTT selection. That feeds its SET and both learners. A wrong number on
/// *our* screen is the lesser half; the first version of this comment said
/// only that, and the phase-2 audit's P1 corrected it. So this command refuses
/// while the `AK820Pro-timekeeper` task is `Running` (asked of the Task
/// Scheduler, which opens nothing), unless `--anyway` accepts one possibly
/// spoiled sync. Phase 4 replaces this with routing through the daemon.
///
/// `--raw` adds the 32 reply bytes, the host seconds-of-day at the transaction
/// midpoint and the round trip, which is what `scripts/clock_oracle.c decode`
/// takes to produce the C's rendering of the same reply — the phase-2 gate.
fn clock(flags: &[&str]) -> Result<(), String> {
    use super::host::SystemHost;
    use crate::clock::{self, transaction};
    use crate::hid::exchange::REQUEST_TIMEOUT;

    let mut raw = false;
    for flag in flags {
        match *flag {
            "--raw" => raw = true,
            // gone on Windows with the clock lock (plans/WINDOWS-INSTALLER-PLAN.md, "The clock")
            "--anyway" => return Err("clock: --anyway is gone: one clock owner at a time, or the read is refused".into()),
            other => return Err(format!("clock: unknown flag {other}; the flag is --raw")),
        }
    }
    // One clock participant at a time, machine-wide, for the whole read.
    let _lock = super::clock_lock::take().map_err(|e| format!("not reading the clock: {e}"))?;
    let found = super::clock_lock::entry_checks();
    if !found.is_empty() {
        return Err(format!("not reading the clock: {}", found.join("; ")));
    }
    clock_ownership()?;

    let dev = device::open_board().map_err(|e| e.to_string())?;
    // A clean start: a late reply to the lock's previous holder reaches only
    // the handles open when it arrives, and this one may have been.
    let (_, first) = dev.drain();
    std::thread::sleep(crate::hid::exchange::RESYNC_SETTLE);
    let (_, second) = dev.drain();
    if first != Queue::Empty || second != Queue::Empty {
        return Err("the keyboard's reply queue would not empty before the read; try again".into());
    }
    let got = transaction::read_once(&dev, dev.outstanding(), &SystemHost, REQUEST_TIMEOUT)
        .map_err(|e| e.to_string())?;
    if !got.board.understood() {
        return Err(format!(
            "RTC protocol version {} -- this tool speaks only version {} (ak820ctl clock --read would fall back to its legacy read)",
            got.board.proto,
            clock::PROTO_VERSION
        ));
    }
    print!(
        "{}",
        clock::read_lines(&got.board, got.sample.map(|s| (s.offset_ms, got.rtt_ms)))
    );
    if raw {
        let hex: Vec<String> = got.report.iter().map(|b| format!("{b:02X}")).collect();
        println!("raw {}", hex.join(" "));
        println!("host_mid_sod {:.17}", got.host_mid_sod);
        println!("rtt_ms {:.17}", got.rtt_ms);
    }
    report_drained(&got.drained);
    if got.sample.is_none() {
        return Err("the board's clock is not set (ak820ctl clock --read exits 1 here too)".into());
    }
    Ok(())
}

/// `ak820health.py`, over the correlated transport: the health pages, printed
/// as the Python prints them (phase 5's gate is the byte-for-byte parity of
/// that rendering in `tests/health_parity.rs`).
///
/// Read-only — there is no `--reset`; `Fn`+`D` held resets the counters on
/// the board itself, and a reset from the host would be one more thing the
/// takeover comparison could not trust. `--raw` prints each page's 32 bytes
/// as `pageN <hex>`, the form `scripts/health_oracle.py` consumes.
fn health_cmd(flags: &[&str]) -> Result<(), String> {
    use crate::health::{self, Page1, Page2, Page3, Page4, Page7};
    use crate::hid::exchange::REQUEST_TIMEOUT;
    use crate::proto::Channel;

    let mut crash_requested = false;
    let (mut stalls, mut rows, mut isr, mut json, mut raw) = (false, false, false, false, false);
    let (mut sched, mut window) = (false, None::<f64>);
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        match *flag {
            "--crash" => crash_requested = true,
            "--stalls" => stalls = true,
            "--rows" => rows = true,
            "--isr" => isr = true,
            "--sched" => sched = true,
            "--window" => window = Some(health::window_secs(it.next().copied())?),
            w if w.starts_with("--window=") => window = Some(health::window_secs(Some(&w["--window=".len()..]))?),
            "--json" => json = true,
            "--raw" => raw = true,
            other => {
                return Err(format!(
                    "health: unknown flag {other}; the flags are --crash --stalls --rows --isr --sched --window SECS --json --raw"
                ))
            }
        }
    }
    if window.is_some() && !sched {
        return Err("health: --window goes with --sched".to_string());
    }
    contention_notice();

    let mut drained = Vec::new();
    // One open per page, as the Python's `_txn` opens and closes per read:
    // the agents need the interface too, and the `--isr` pair is two seconds
    // apart by design.
    let mut page = |command: u8, n: u8| -> Result<[u8; 32], String> {
        let dev = device::open_board().map_err(|e| e.to_string())?;
        let reply = dev
            .request(Channel::Health, command, &[], REQUEST_TIMEOUT)
            .map_err(|e| format!("page {n}: {e}"))?;
        drained.extend(reply.drained);
        if raw {
            let hex: Vec<String> = reply.report.iter().map(|b| format!("{b:02X}")).collect();
            println!("page{n} {}", hex.join(" "));
        }
        Ok(reply.report)
    };

    let p1 = Page1::decode(&page(health::GET, 1)?).map_err(|e| e.to_string())?;
    let crash = if p1.version >= health::CrashRecord::NEEDS {
        match health::CrashRecord::decode(&page(health::GET5, 5)?) {
            Ok(c) => Some(c),
            // A newer record format: say so and keep the counters, unless the
            // record is what was asked for (crash-hunt review, finding 6).
            Err(health::Error::RecordFormat(f)) if !crash_requested => {
                eprintln!("note: watchdog record format {f} is newer than this ak820 -- update it");
                None
            }
            Err(e) => return Err(e.to_string()),
        }
    } else if crash_requested {
        return Err(format!("watchdog breadcrumbs need firmware health v6; board has v{}", p1.version));
    } else { None };
    // Page 6 on v7 boards, unasked, as page 5 is on v6: its build token is
    // what symbolizes a fault PC in the record above.
    let p6 = if p1.version >= health::Page6::NEEDS {
        Some(health::Page6::decode(&page(health::GET6, 6)?).map_err(|e| e.to_string())?)
    } else { None };
    let p2 = if stalls || json {
        Some(Page2::decode(&page(health::GET2, 2)?).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let p3 = if rows || (isr && json) {
        Some(Page3::decode(&page(health::GET3, 3)?).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let p4 = if isr {
        let a = Page4::decode(&page(health::GET4, 4)?).map_err(|e| e.to_string())?;
        let t_a = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let b = Page4::decode(&page(health::GET4, 4)?).map_err(|e| e.to_string())?;
        let wall = t_a.elapsed().as_secs_f64();
        let matrix_rows = p3.as_ref().map_or(6, |p| p.matrix_rows as u32);
        let rates = health::isr_rates(&a, &b, wall, matrix_rows);
        Some((b, rates))
    } else {
        None
    };
    // Page 7 after page 4, as the Python reads it: once, or with `--window` a
    // pair that far apart, the window's figures from the deltas.
    let p7 = if sched {
        let a = Page7::decode(&page(health::GET7, 7)?).map_err(|e| e.to_string())?;
        match window {
            Some(secs) => {
                let t_a = std::time::Instant::now();
                std::thread::sleep(std::time::Duration::from_secs_f64(secs));
                let b = Page7::decode(&page(health::GET7, 7)?).map_err(|e| e.to_string())?;
                let w = health::sched_window(&a, &b, t_a.elapsed().as_secs_f64());
                Some((b, Some(w)))
            }
            None => Some((a, None)),
        }
    } else {
        None
    };

    if json {
        println!(
            "{}",
            health::render_json_with_vitals(health::render_json_with_crash(health::render_json_with_sched(health::render_json(&p1, p2.as_ref(), p3.as_ref(), p4.as_ref().map(|(b, r)| (b, r))), p7.as_ref().map(|(p, w)| (p, w.as_ref()))), crash.as_ref()), p6.as_ref())
        );
    } else {
        print!("{}", health::render_page1(&p1));
        if let Some(p) = &crash { print!("{}", health::render_crash(p)); }
        if let Some(p) = &p6 { print!("{}", health::render_page6(p)); }
        if let Some(p2) = &p2 {
            print!("{}", health::render_page2(p2));
        }
        if let Some(p3) = &p3 {
            print!("{}", health::render_page3(p3, p2.as_ref().map(|p| p.key_presses)));
        }
        if let Some((p, rates)) = &p4 {
            print!("{}", health::render_isr(rates));
            print!("{}", health::render_spi0_poll(p));
        }
        if let Some((p, w)) = &p7 {
            print!("{}", health::render_sched(p, w.as_ref()));
        }
    }
    report_drained(&drained);
    Ok(())
}

/// The row ISR's dev records (`rowdiag`): what held the row handler off. Reads, but
/// for `--mon` (the gap monitor, off until asked, adds a little to every 20 kHz tick;
/// `--mon off` when done) and `--zero` (the monitor's counts and the longest
/// handlers, whose maxima otherwise run from the boot's enumeration). RAM only.
fn rowisr_cmd(flags: &[&str]) -> Result<(), String> {
    use crate::hid::exchange::REQUEST_TIMEOUT;
    use crate::proto::Channel;
    use crate::rowdiag as rd;

    let (mon_sub, zero) = match flags {
        [] => (0, false),
        ["--mon", "on"] => (rd::MON_ON, false),
        ["--mon", "off"] => (rd::MON_OFF, false),
        ["--zero"] => (rd::MON_ZERO, true),
        other => return Err(format!("rowisr: unknown flags {other:?}; the flags are --mon on|off, --zero")),
    };
    contention_notice();
    let dev = device::open_board().map_err(|e| e.to_string())?;
    let ask_cmd = |cmd: u8, body: &[u8]| -> Result<Option<[u8; 32]>, String> {
        let r = dev
            .request(Channel::Health, cmd, body, REQUEST_TIMEOUT)
            .map_err(|e| format!("command {cmd:#x} {}: {e}", body[0]))?
            .report;
        if r[0] == 0xFF {
            return Ok(None); // unhandled: not a dev build, or past the ring
        }
        if r[3] != body[0] {
            return Err(format!("command {cmd:#x} {} answered as {}", body[0], r[3]));
        }
        Ok(Some(r))
    };
    let ask = |body: &[u8]| ask_cmd(rd::DEVHOOK, body);
    const NOT_DEV: &str = "the board does not answer: not a dev build";

    if zero {
        ask(&[rd::OP_SUMMARY, rd::SUMMARY_ZERO])?.ok_or(NOT_DEV)?;
    }
    let m = rd::mon(&ask(&[rd::OP_MON, mon_sub])?.ok_or(NOT_DEV)?);
    let rec = rd::record(&ask(&[rd::OP_ROW, rd::SUB_RECORD])?.ok_or(NOT_DEV)?);
    println!(
        "the handler: longest run of omissions {}, spurious invocations {}, omissions by the arm deadline {}, \
         epoch losses {}, invalid services {}, shortest handler {} us, samples dropped for a boundary inside the handler {}",
        rec.omit_run_max, rec.spurious, rec.late_omit, rec.epoch_losses, rec.invalid_services, rec.elapsed_min_us,
        rec.elapsed_crossed
    );
    println!("omissions per mux row (R, B, G per key row; 255 = saturated):");
    for k in 0..6 {
        println!(
            "  key row {k}: R {:3}  B {:3}  G {:3}",
            rec.omit_row[3 * k],
            rec.omit_row[3 * k + 1],
            rec.omit_row[3 * k + 2]
        );
    }
    let s = rd::summary(&ask(&[rd::OP_SUMMARY, 0])?.ok_or(NOT_DEV)?);
    let uart = rd::uart_max_ms(&ask(&[rd::OP_KIND, 0xFF])?.ok_or(NOT_DEV)?);
    println!(
        "longest handlers: USB {} ms, system timer {} ms, UART2 {} ms; UART2 at priority {}",
        s.usb_max_ms, s.st_max_ms, uart, s.uart_prio
    );
    println!(
        "overruns {} (+{} in the drain's re-reads), bytes refused {}; seen with a PCF transaction {}, a flash write {}, neither {}",
        s.oe_obs, s.oe_drain, s.rx_drop, s.ctx_pcf, s.ctx_flash, s.ctx_none
    );
    println!(
        "gap monitor {}: {} ticks, gaps >= 128 us {}, >= 197 us {}, >= 347 us {}; longest {} ms{}",
        if m.on { "on" } else { "off" },
        m.ticks,
        m.n_128us,
        m.n_197us,
        m.n_347us,
        m.max_ms,
        if m.n_128us > 0 { format!(" in {} (activity {:#x})", m.max_scope, m.max_act) } else { String::new() }
    );
    const NO_FLASH_PAGE: &str = "the board does not answer the flash pages";
    let flash = |page: u8| ask_cmd(rd::HC_FLASHW, &[page])?.ok_or(NO_FLASH_PAGE.to_string());
    let erases = rd::erases(&flash(rd::FLASH_PAGE_ERASES)?);
    let (last_ms, store) = rd::last_erase(&flash(rd::FLASH_PAGE_LAST)?);
    let t = rd::tidy(&flash(rd::FLASH_PAGE_TIDY)?);
    println!(
        "flash: erases {erases} since boot, each the whole store of {store} B, the last at uptime {} s; \
         tidies {} (last {}, failures {}); log {} of {} B, a tidy from {}",
        last_ms as f64 / 1000.0,
        t.tidies,
        t.kind,
        t.failures,
        t.log_used,
        t.log_bytes,
        t.tidy_bytes
    );
    let mut ring = Vec::new();
    for page in 0..rd::MON_RING_PAGES {
        match ask(&[rd::OP_MON_RING, page])? {
            Some(r) => ring.extend(rd::gaps(&r)),
            None => break,
        }
    }
    ring.sort_by_key(|g| g.seq);
    for g in ring {
        println!("  gap #{} {} ms at board second {}, in {} (activity {:#x})", g.seq, g.gap_ms, g.secs, g.scope, g.act);
    }
    Ok(())
}

/// The deep sleep's dev records (`sleepdiag`): op 14 sub 4 with arg 0, which
/// only reads, then op 24's slots in order. Read-only, as the rest: what the
/// bench's Python reads on the Mac, without hidapi's enumeration here. A
/// firmware without a slot answers it unhandled, and the reading stops there.
fn sleep_cmd(flags: &[&str]) -> Result<(), String> {
    use crate::hid::exchange::REQUEST_TIMEOUT;
    use crate::proto::Channel;
    use crate::sleepdiag::{self as sd, Record, Slot};

    // Development: the unfed armed sleep (deep_sleep.py --no-feed --no-press
    // --cap 120), the one test of whether this unit's watchdog counts in
    // Deep-sleep. --unfed writes, as the bench does: the stage forced dark
    // (sub 2; the arm ignores the lit blockers, and a forced stage keeps the
    // ladder's own fed sleep from taking the pull first), then the arm (sub 4:
    // 120 s delay, 120 counted s, unfed). Op 14 sub 5's 10 min sleep time is
    // belt and braces. The cable pulled within 3 min, it sleeps unfed and
    // wakes itself ~140 s later, or resets ~12 s in if the watchdog counts.
    // Until --done it stays awake and dark (black, 10-31: 44 min on battery).
    // --done undoes all three and reads.
    let (raw, unfed, done) = match flags {
        [] => (false, false, false),
        ["--raw"] => (true, false, false),
        ["--unfed"] => (false, true, false),
        ["--done"] => (false, false, true),
        other => return Err(format!("sleep: unknown flags {other:?}; the flags are --raw, --unfed, --done")),
    };
    contention_notice();
    let dev = device::open_board().map_err(|e| e.to_string())?;
    if unfed || done {
        let set = |body: &[u8], sub_echo: Option<u8>| -> Result<[u8; 32], String> {
            let r = dev
                .request(Channel::Health, sd::DEVHOOK, body, REQUEST_TIMEOUT)
                .map_err(|e| format!("devhook op 14 sub {}: {e}", body[1]))?
                .report;
            if r[0] == 0xFF || r[3] != sd::OP_SLEEP || sub_echo.is_some_and(|s| r[4] != s) {
                return Err(format!("op 14 sub {} not answered as itself ({:02X?}): a dev build?", body[1], &r[..6]));
            }
            Ok(r)
        };
        const SCREEN_OFF: u8 = 3; // POWER_STAGE_SCREEN_OFF
        if unfed {
            let ms = 600_000u32.to_le_bytes();
            set(&[sd::OP_SLEEP, 5, 0, ms[0], ms[1], ms[2], ms[3]], Some(5))?;
            let r = set(&[sd::OP_SLEEP, 2, SCREEN_OFF], None)?;
            if r[7] != SCREEN_OFF {
                return Err(format!("the stage was not forced dark (forced {})", r[7]));
            }
            let cap = 120u32.to_le_bytes();
            set(&[sd::OP_SLEEP, 4, 1, 120, cap[0], cap[1], cap[2], cap[3], 1, 0, 0, 0, 0], Some(4))?;
            println!(
                "armed: unfed, 120 counted s, from 120 s after now; the stage forced dark.\n\
                 Pull the cable within 3 minutes. It sleeps once the delay is up and wakes itself ~140 s later\n\
                 (a reset ~12 s in if the watchdog counts asleep). Then it stays awake and dark, with no sleep\n\
                 of its own, until it is plugged in and `ak820 sleep --done` releases the stage."
            );
            return Ok(());
        }
        set(&[sd::OP_SLEEP, 4, 2], Some(4))?;
        set(&[sd::OP_SLEEP, 2, 0xFF], None)?;
        set(&[sd::OP_SLEEP, 5, 0, 0, 0, 0, 0], Some(5))?;
        println!("disarmed; the stage released; the ladder's own sleep time back");
    }
    let mut drained = Vec::new();
    let mut ask = |body: &[u8]| -> Result<Option<[u8; 32]>, String> {
        let reply = dev
            .request(Channel::Health, sd::DEVHOOK, body, REQUEST_TIMEOUT)
            .map_err(|e| format!("devhook op {}: {e}", body[0]))?;
        drained.extend(reply.drained);
        let r = reply.report;
        if raw {
            let hex: Vec<String> = r.iter().map(|b| format!("{b:02X}")).collect();
            println!("op {:>2} {:>2}: {}", body[0], body[1], hex.join(" "));
        }
        if r[0] == 0xFF {
            return Ok(None); // unhandled: not a dev build, or no such slot
        }
        if r[3] != body[0] {
            return Err(format!("devhook op {} answered as op {}", body[0], r[3]));
        }
        Ok(Some(r))
    };

    let mut read = [0u8; 28];
    read[..3].copy_from_slice(&[sd::OP_SLEEP, 4, 0]);
    let rec = ask(&read)?.ok_or("the board does not answer op 14: not a dev build")?;
    print!("{}", Record::decode(&rec)?.render());
    for slot in 0..sd::SLOTS {
        match ask(&[sd::OP_SLOT, slot])? {
            Some(r) => print!("{}", Slot::decode(slot, &r[4..32])?.render()),
            None => {
                println!("(no slot {slot} on this firmware)");
                break;
            }
        }
    }
    // The link trace, where the firmware has one: op 15 with arg 0 only
    // reads (an arm is 1, a disarm 2). The pages are read only when the ring
    // is the trace's; the trace stops filling at 52 events, so a read between
    // pages cannot tear it, except by a new wake, which the caller sees as
    // a later wake in the next read.
    let mut status = [0u8; 28];
    status[..2].copy_from_slice(&[sd::OP_RXTAP, 0]);
    if let Some(st) = ask(&status)? {
        if st[4] == sd::RXTAP_TRACE {
            let mut ring = Vec::with_capacity(208);
            for page in 0..sd::RXTAP_PAGES {
                let mut body = [0u8; 28];
                body[..2].copy_from_slice(&[sd::OP_RXTAP_PAGE, page]);
                let r = ask(&body)?.ok_or(format!("op 16 page {page} unhandled"))?;
                if r[4] != page {
                    return Err(format!("op 16 page {page} answered as page {}", r[4]));
                }
                ring.extend_from_slice(&r[6..32]);
            }
            match sd::LinkTrace::decode(&st[4..32], &ring)? {
                Some(t) => print!("{}", t.render()),
                None => println!("link     no trace"),
            }
        } else {
            println!("link     no trace yet (no wake since the boot, or the bench's tap holds the ring)");
        }
    }
    report_drained(&drained);
    Ok(())
}

/// Refuse a clock read beside the Python timekeeper's task (registered: an
/// unrevised timekeeper doesn't take the clock lock) or a daemon task that
/// owns the clock. See [`clock`].
fn clock_ownership() -> Result<(), String> {
    use super::task;
    // ⚠️ Fails CLOSED: a clock owner that is running refuses, and so does not
    // being able to tell. The phase-3a/4a audit's finding 2 found the daemon
    // check failing open on a Task Scheduler error — the one situation in
    // which "I could not check" and "nobody owns it" must not be confused,
    // because the cost of being wrong is a silently corrupted sync.
    let mut owners = Vec::new();
    let mut unknown = Vec::new();
    match task::info(task::FOLDER, task::TIMEKEEPER) {
        Ok(Some(_)) => owners.push(format!(
            "a task of the retired Python timekeeper ({}) is still registered; it can start a sync \
             at any moment. `ak820 install` removes it",
            task::TIMEKEEPER
        )),
        Ok(None) => {}
        Err(e) => unknown.push(format!("whether the {} task is registered ({e})", task::TIMEKEEPER)),
    }
    // The daemon, when it owns the clock, is the same hazard as the Python
    // timekeeper: its transaction would take this read's reply as its own.
    match task::state(task::FOLDER, task::AGENT) {
        Ok(Some(task::State::Running)) => match task::agent_owns_clock() {
            Ok(true) => owners.push(format!(
                "{} is running with --clock, so this read's reply could be taken as one of its own \
                 measurement samples. Use `ak820 status` for what it sees, or stop it first \
                 (Stop-ScheduledTask -TaskPath '{}\\' -TaskName {})",
                task::AGENT,
                task::FOLDER,
                task::AGENT
            )),
            Ok(false) => {}
            Err(e) => unknown.push(format!("whether {} owns the clock ({e})", task::AGENT)),
        },
        Ok(_) => {}
        Err(e) => unknown.push(format!("whether {} is running ({e})", task::AGENT)),
    }
    if owners.is_empty() && unknown.is_empty() {
        return Ok(());
    }
    let mut lines = owners;
    lines.extend(unknown.into_iter().map(|u| format!("could not establish {u}")));
    Err(lines.join("\n"))
}

/// One line on stderr when the Python timekeeper is running, for the commands
/// that talk to the board on other channels.
///
/// Milder than [`clock_ownership`] on purpose. A flash or lighting reply of
/// ours taken by `ak820ctl` as a clock reply fails its protocol-version check
/// — or, for `FC_INFO`, reads as protocol 0 and provokes one legacy
/// whole-second set. One spoiled sync, self-correcting five minutes later,
/// and the phase-0 measurements were deliberately taken under exactly this
/// contention. Worth saying; not worth refusing.
fn contention_notice() {
    use super::task;
    if let Ok(Some(true)) = task::timekeeper_running() {
        eprintln!(
            "note: the {} task is running; a reply of ours landing in its read can spoil one of \
             its syncs",
            task::TIMEKEEPER
        );
    }
}

/// Install the daemon as a per-user Scheduled Task and start it — the "just
/// run it" path of the Releases zip.
///
/// Copies both binaries to `%LOCALAPPDATA%\ak820pro\bin\` so the zip can be
/// deleted afterwards (`--in-place` registers the running location instead,
/// for development), stops and unregisters the Python now-playing task —
/// which the daemon replaces — and leaves the Python timekeeper alone: the
/// clock stays with it until the Rust port passes phase 3's gates. Then it
/// registers `AK820Pro-agent` from the same task definition the PowerShell
/// installer used (`task::task_xml`) and starts it, so nobody has to log out
/// and back in.
///
/// Writes to the Task Scheduler and the profile directory; never to the board.
fn install(flags: &[&str]) -> Result<(), String> {
    use super::{instance, task};
    use std::time::Duration;

    let mut in_place = false;
    let mut clock = false;
    let mut radio = false;
    let mut lockchan = false;
    for flag in flags {
        match *flag {
            "--in-place" => in_place = true,
            "--clock" => clock = true,
            "--radio" => radio = true,
            "--lockchan" => lockchan = true,
            other => {
                return Err(format!(
                    "install: unknown flag {other}; the flags are --in-place, --clock, --radio and --lockchan"
                ))
            }
        }
    }

    // The app's fences (plans/WINDOWS-INSTALLER-PLAN.md, "The installers"):
    // the bundled copy is a diagnostic, and no CLI install beside the app's.
    refuse_if_bundled("install")?;
    let names = super::lifecycle::Names::get()?;
    let _lifecycle = super::lifecycle::LifecycleLock::take(&names, std::time::Duration::from_secs(2))?;
    if task::info(task::ROOT, &names.app_task)?.is_some() {
        return Err(
            "the AK820 Agent app's agent is registered for this user; switch it off in the AK820 Agent window \
             (or uninstall the app) before installing this one"
                .into(),
        );
    }
    let roots = super::identity::Roots::get()?;
    if !super::lifecycle::managed_daemons(&roots)?.is_empty() {
        return Err("the AK820 Agent app's agent is running; switch it off in its window first".into());
    }

    let here = std::env::current_exe().map_err(|e| format!("locating ak820.exe: {e}"))?;
    let here_dir = here
        .parent()
        .ok_or("ak820.exe has no parent directory")?
        .to_path_buf();
    let daemon_src = here_dir.join("ak820-agent.exe");
    if !daemon_src.is_file() {
        return Err(format!(
            "{} must sit beside ak820.exe (both come in the same zip)",
            daemon_src.display()
        ));
    }
    let dir = super::default_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    // Everything that can fail without consequence happens BEFORE any owner
    // is stopped: the copies are staged beside their destinations, so a full
    // disk or a locked file leaves the running daemon exactly as it was (the
    // phase-3a/4a audit's finding 3). A reinstall from the installed copy —
    // `%LOCALAPPDATA%\ak820pro\bin\ak820 install` — stages nothing.
    let (bin_dir, daemon, staged) = if in_place {
        (here_dir.clone(), daemon_src.clone(), Vec::new())
    } else {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
        let mut staged = Vec::new();
        for (src, name) in [(&daemon_src, "ak820-agent.exe"), (&here, "ak820.exe")] {
            let dst = bin.join(name);
            if same_file(src, &dst) {
                continue;
            }
            let tmp = bin.join(format!("{name}.new"));
            std::fs::copy(src, &tmp).map_err(|e| format!("copying to {}: {e}", tmp.display()))?;
            staged.push((tmp, dst));
        }
        (bin.clone(), bin.join("ak820-agent.exe"), staged)
    };

    // From here on an owner may be stopped, so every failure must put one
    // back: the previous registration is restarted, and said so.
    let previous = task::info(task::FOLDER, task::AGENT)?;
    let restore = |why: String| -> String {
        if previous.is_none() {
            return why;
        }
        match task::start(task::FOLDER, task::AGENT) {
            Ok(()) => format!("{why}; the previous daemon was started again"),
            Err(e) => format!("{why}; and starting the previous daemon again failed too: {e}"),
        }
    };

    // A running daemon holds its exe open; stop it before replacing it — and
    // wait until it has actually gone, which the scheduler and its mutex
    // both tell us.
    if previous.is_some() {
        stop_agent()?;
        task::wait_stopped(task::FOLDER, task::AGENT, Duration::from_secs(10))?;
        wait_released(instance::AGENT, Duration::from_secs(10))?;
    }
    for (tmp, dst) in &staged {
        if let Err(e) = std::fs::rename(tmp, dst) {
            return Err(restore(format!("replacing {}: {e}", dst.display())));
        }
    }
    if !staged.is_empty() {
        println!("copied ak820-agent.exe and ak820.exe to {}", bin_dir.display());
    }
    if !in_place {
        // Not on PATH, and `%LOCALAPPDATA%` is cmd's spelling: PowerShell
        // reads it as a module name. Say the form that works there.
        println!(
            "the installed CLI is {}\\ak820.exe; from PowerShell: & \"$env:LOCALAPPDATA\\ak820pro\\bin\\ak820.exe\" status",
            bin_dir.display()
        );
    }

    // The retired Python agents (JD, 12-08): any leftover task of either goes.
    if let Err(e) = retire_python(clock, &dir) {
        return Err(restore(e));
    }

    let user = format!("{}\\{}", env_var("USERDOMAIN")?, env_var("USERNAME")?);
    let log = dir.join("ak820-agent.log");
    let arguments = task_arguments(&log.display().to_string(), clock, radio, lockchan);
    let xml = task::task_xml(&task::Definition {
        description: task::AGENT_DESCRIPTION,
        user: &user,
        command: &daemon.display().to_string(),
        arguments: &arguments,
        working_directory: &bin_dir.display().to_string(),
    });
    if let Err(e) = task::register(task::AGENT, &xml) {
        return Err(restore(e));
    }
    println!(
        "registered {}\\{} to run {} at logon, as {user}",
        task::FOLDER,
        task::AGENT,
        daemon.display()
    );
    // The status file is the daemon's own account of itself, and the previous
    // daemon's file stays there until the new one writes — after its first
    // pass, which with --clock includes a sync a few seconds in. So wait for
    // a `started` stamp that is not the old one; what prints below is then
    // this daemon's, not its predecessor's (JD's first `--clock` run
    // printed the old daemon's file, "clock python timekeeper" and all).
    let status_path = dir.join("ak820-agent.status");
    let previous = started_stamp(&status_path);
    task::start(task::FOLDER, task::AGENT)
        .map_err(|e| format!("{e}; it is registered and will start at the next logon"))?;
    println!("started it now; log: {}", log.display());
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while started_stamp(&status_path) == previous && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250));
    }
    println!();
    if started_stamp(&status_path) == previous {
        println!(
            "(the daemon has not written its status file yet; what follows is the previous one's -- \
             `ak820 status` in a moment)\n"
        );
    }
    status()
}

/// The `started` stamp in a status file, if there is one.
fn started_stamp(path: &std::path::Path) -> Option<String> {
    crate::status::read(path)?
        .into_iter()
        .find(|(k, _)| k == "started")
        .map(|(_, v)| v)
}

/// Stop and remove the Python tasks the daemon replaces, and not until each
/// has actually gone.
///
/// ⚠️ Stopping a task ends its process asynchronously. The first live install
/// started the daemon while the Python agent still held the now-playing
/// mutex, and the daemon refused to start exactly as designed. And the
/// timekeeper is worse: its `ak820ctl` child is a separate process that
/// finishes on its own — by **setting the clock** — after `pythonw.exe` is
/// gone. So the scheduler is asked, the mutex is claimed, and for the
/// timekeeper the process list is watched for `ak820ctl.exe` (the phase-3a/4a
/// audit's finding 1). Nothing is deleted until its process is gone: a
/// failure here leaves the task registered and stopped, and says so.
fn retire_python(clock: bool, dir: &std::path::Path) -> Result<(), String> {
    use super::{instance, process, task};
    use std::time::Duration;

    // Each leftover is judged from the scheduler's own objects first (this
    // user's, one action, a Python running the script), then disabled so no
    // trigger starts it again, stopped, confirmed gone, and only then
    // deleted (codex, the Windows app's second verify, 4). Anything else
    // under the name is left alone.
    if fence_python_task(task::NOWPLAYING, "nowplaying-windows.py")? {
        task::stop(task::FOLDER, task::NOWPLAYING)?;
        task::wait_stopped(task::FOLDER, task::NOWPLAYING, Duration::from_secs(10))
            .map_err(|e| format!("{e}; it is still registered, disabled"))?;
        wait_released(instance::NOWPLAYING, Duration::from_secs(10))?;
        task::delete(task::FOLDER, task::NOWPLAYING)?;
        println!(
            "stopped and removed the Python task {}: the daemon replaces it (its log stays in {})",
            task::NOWPLAYING,
            dir.display()
        );
    } else {
        // not registered, but a hand-started copy would hold the name
        wait_released(instance::NOWPLAYING, Duration::from_secs(10))?;
    }

    // ⚠️ The clock. Exactly one process may run clock transactions; two
    // silently corrupt each other's learners. The Python timekeeper is
    // retired on Windows (JD, 12-08; it now refuses to start there), so a
    // leftover task of it is removed whatever the flags, once its process and
    // its `ak820ctl` child are gone.
    if fence_python_task(task::TIMEKEEPER, "ak820-timekeeper.py")? {
        task::stop(task::FOLDER, task::TIMEKEEPER)?;
        task::wait_stopped(task::FOLDER, task::TIMEKEEPER, Duration::from_secs(10))
            .map_err(|e| format!("{e}; it is still registered, disabled"))?;
        process::wait_gone("ak820ctl.exe", Duration::from_secs(15))
            .map_err(|e| format!("{e}; the {} task is stopped but still registered, disabled", task::TIMEKEEPER))?;
        // the timekeeper's process and its ak820ctl child, confirmed gone:
        // a late child would still be talking to the clock
        let left = super::clock_lock::entry_checks();
        if !left.is_empty() {
            return Err(format!(
                "the {} task is stopped and disabled, but something still talks to the clock: {}",
                task::TIMEKEEPER,
                left.join("; ")
            ));
        }
        task::delete(task::FOLDER, task::TIMEKEEPER)?;
        println!("stopped and removed the retired Python task {}", task::TIMEKEEPER);
    } else if clock && process::running("ak820ctl.exe")? > 0 {
        return Err("an ak820ctl.exe is running: something else is talking to the clock right now".into());
    }
    if clock {
        println!("the daemon syncs the clock (--clock); `ak820 status` shows each sync");
    } else {
        println!("⚠️  --clock was not given: nothing will sync the keyboard's clock. Pass --clock.");
    }
    Ok(())
}

/// A retired Python agent's leftover task under `name`, judged and fenced:
/// `Ok(false)` when nothing is registered; `Ok(true)` once a task that is
/// this user's, with exactly one action running a Python on `script`, has
/// been disabled; an error (and nothing touched) for anything else there.
fn fence_python_task(name: &str, script: &str) -> Result<bool, String> {
    use super::{identity, task};
    let Some(facts) = task::facts(task::FOLDER, name)? else { return Ok(false) };
    let me = identity::user_sid()?;
    if !is_python_task(&facts, &me, script) {
        return Err(format!(
            "the task {}\\{name} isn't the retired Python agent's (another program, or another account's); \
             it is left alone. If it is yours, remove it in Task Scheduler, then run install again",
            task::FOLDER
        ));
    }
    task::set_enabled(task::FOLDER, name, false)?;
    Ok(true)
}

/// Is this the retired Python agent's task: this user's, one action, a
/// Python interpreter running `script`?
fn is_python_task(f: &super::task::Facts, me: &str, script: &str) -> bool {
    use super::task::Action;
    let user_ok = f.user_sid.as_deref().is_some_and(|u| u.eq_ignore_ascii_case(me));
    match f.actions.as_slice() {
        [Action::Exec { path, arguments }] => {
            let exe = std::path::Path::new(path.trim().trim_matches('"'))
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let python = matches!(exe.as_str(), "python.exe" | "pythonw.exe" | "py.exe" | "pyw.exe");
            user_ok && python && runs_script(arguments, script)
        }
        _ => false,
    }
}

/// Does a Python argument line run `script` itself? Only the form the
/// retired installer wrote: the script's absolute path as the first
/// argument, then its own options. A line that merely mentions the name
/// (another script's option, `-c`, `-m`) is not it (codex, the third
/// verify, 4).
fn runs_script(arguments: &str, script: &str) -> bool {
    let Some(first) = first_argument(arguments) else { return false };
    let first = first.as_str();
    let p = std::path::Path::new(first);
    !first.starts_with('-')
        && p.is_absolute()
        && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(script))
}

/// The first argument of an argument line as the C runtime splits it, for the
/// one form judged here: leading spaces and tabs, then either a quoted word
/// (to its closing quote, which must end the word) or a bare word to the next
/// space or tab. Only space and tab separate, as in the CRT (a no-break space
/// is part of a word; codex, the fourth verify). Anything the CRT would read
/// differently is `None`, an unsupported form never judged as the script: a
/// quoted word ending in a backslash (the CRT reads `\"` as a quote), a
/// closing quote not followed by a separator (the word would go on), a quote
/// inside a bare word.
fn first_argument(line: &str) -> Option<String> {
    let s = line.trim_start_matches([' ', '\t']);
    let word = match s.strip_prefix('"') {
        Some(rest) => {
            let end = rest.find('"')?;
            let (word, after) = (&rest[..end], &rest[end + 1..]);
            if word.ends_with('\\') || !(after.is_empty() || after.starts_with([' ', '\t'])) {
                return None;
            }
            word
        }
        None => {
            let word = s.split([' ', '\t']).next().unwrap_or("");
            if word.contains('"') {
                return None;
            }
            word
        }
    };
    (!word.is_empty()).then(|| word.to_string())
}

/// Do two paths name one existing file? `false` when either does not exist.
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

fn env_var(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set in the environment"))
}

/// Wait until nobody holds a named mutex — i.e. until the process that did
/// has exited — by claiming it and letting it go. A stopped Scheduled Task's
/// process takes a moment to die; a copy over its exe, or a daemon start that
/// needs its name, has to wait for that moment.
fn wait_released(name: &str, timeout: std::time::Duration) -> Result<(), String> {
    use super::instance::Instance;
    let until = std::time::Instant::now() + timeout;
    loop {
        match Instance::claim(&[name]) {
            Ok(held) => {
                drop(held);
                return Ok(());
            }
            Err(_) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Err(e) => {
                return Err(format!(
                    "{e}; it did not exit within {} s of being stopped",
                    timeout.as_secs()
                ))
            }
        }
    }
}

/// Stop and unregister the daemon's task. Binaries and logs stay.
/// Ask the daemon to stop and give it 5 s (its lock-LED sender restores the
/// user's lights, 3 s at most), then end the task regardless.
fn stop_agent() -> Result<(), String> {
    use super::{instance, task};
    if instance::signal_stop()
        && task::wait_stopped(task::FOLDER, task::AGENT, std::time::Duration::from_secs(5)).is_ok()
    {
        return Ok(());
    }
    task::stop(task::FOLDER, task::AGENT)
}

/// The bundled `ak820.exe` (under Velopack's `%LOCALAPPDATA%\AK820Agent\`)
/// is a diagnostic: it never owns a task change, so it can be ended at any
/// moment, and the window is what switches the app's agent.
fn refuse_if_bundled(what: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("locating ak820.exe: {e}"))?;
    let image = super::identity::final_path(&exe)?;
    let roots = super::identity::Roots::get()?;
    if super::identity::is_under(&image, &roots.velopack) {
        return Err(format!(
            "this ak820.exe came with AK820 Agent and is for diagnostics: `{what}` is the AK820 Agent window's job \
             (its switch), or Settings > Apps to remove the app"
        ));
    }
    Ok(())
}

/// The bundled `ak820.exe` never changes the keyboard's firmware or
/// settings: Velopack force-stops every process under its folder when it
/// applies an app update, which would cut a flash or a restore short (codex,
/// F4's second round, 2). The app's agent, outside that folder, runs updates.
fn refuse_firmware_if_bundled(what: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("locating ak820.exe: {e}"))?;
    let image = super::identity::final_path(&exe)?;
    let roots = super::identity::Roots::get()?;
    if super::identity::is_under(&image, &roots.velopack) {
        return Err(format!(
            "this ak820.exe came with AK820 Agent and is for diagnostics: `{what}` runs from AK820 Agent's window \
             (the Firmware row), which hands it to the agent"
        ));
    }
    Ok(())
}

/// `ak820 uninstall --app-leftovers`: the app's tasks a cut-short uninstall
/// left behind (this user's, their program gone). Nothing else.
fn remove_app_leftovers() -> Result<(), String> {
    use super::{lifecycle, task};
    let names = lifecycle::Names::get()?;
    let _lifecycle = lifecycle::LifecycleLock::take(&names, std::time::Duration::from_secs(2))?;
    let left = lifecycle::leftovers(&names)?;
    if left.is_empty() {
        println!("no AK820 Agent leftovers: nothing of the app's is registered without its program");
    }
    for name in left {
        task::delete(task::ROOT, &name)?;
        println!("removed the leftover task \\{name}");
    }
    Ok(())
}

fn uninstall(flags: &[&str]) -> Result<(), String> {
    use super::task;
    // the bundled copy is a diagnostic for every variant (codex, the code's review)
    refuse_if_bundled("uninstall")?;
    match flags {
        [] => {}
        ["--app-leftovers"] => return remove_app_leftovers(),
        _ => return Err("uninstall: the one flag is --app-leftovers".into()),
    }
    let names = super::lifecycle::Names::get()?;
    let _lifecycle = super::lifecycle::LifecycleLock::take(&names, std::time::Duration::from_secs(2))?;
    if task::info(task::FOLDER, task::AGENT)?.is_none() {
        println!("{}\\{} is not registered", task::FOLDER, task::AGENT);
    } else {
        let owned_clock = task::agent_owns_clock()?;
        stop_agent()?;
        task::delete(task::FOLDER, task::AGENT)?;
        println!("stopped and removed {}\\{}", task::FOLDER, task::AGENT);
        if owned_clock {
            println!(
                "⚠️  it owned the clock; nothing syncs it now: `ak820 install --clock` again, or AK820 Agent."
            );
        }
    }
    println!("binaries and logs left in {}", super::default_dir().display());
    Ok(())
}

/// The three tasks' states, then what the daemon last did, then its log's
/// tail. "Running" alone is liveness, not health — the status file is what
/// says whether anything has happened lately.
fn status() -> Result<(), String> {
    use super::task;
    use crate::status;

    let show = |folder: &str, name: &str, label: &str| -> Result<(), String> {
        match task::info(folder, name)? {
            None => println!("{label:<22} not registered"),
            Some(i) => {
                let state = match i.state {
                    task::State::Running => "Running".to_string(),
                    task::State::Idle(1) => "Disabled".to_string(),
                    task::State::Idle(2) => "Queued".to_string(),
                    task::State::Idle(3) => "Ready".to_string(),
                    task::State::Idle(s) => format!("state {s}"),
                };
                println!(
                    "{label:<22} {state:<9} last run {}  result 0x{:x}",
                    i.last_run.as_deref().unwrap_or("never"),
                    i.last_result
                );
            }
        }
        Ok(())
    };
    for name in [task::AGENT, task::TIMEKEEPER, task::NOWPLAYING] {
        show(task::FOLDER, name, name)?;
    }
    // The AK820 Agent app's two tasks, in the root folder, and what a
    // cut-short uninstall left.
    if let Ok(names) = super::lifecycle::Names::get() {
        show(task::ROOT, &names.app_task, "app: agent")?;
        show(task::ROOT, &names.update_task, "app: update check")?;
        if let Ok(left) = super::lifecycle::leftovers(&names) {
            if !left.is_empty() {
                println!(
                    "app leftovers: {} (their program is gone; `ak820 uninstall --app-leftovers` removes them)",
                    left.join(", ")
                );
            }
        }
    }

    let dir = super::default_dir();
    let status_path = dir.join("ak820-agent.status");
    println!();
    match status::read(&status_path) {
        None => println!("no status file yet at {}", status_path.display()),
        Some(pairs) => {
            for (k, v) in pairs {
                println!("{k:<18} {v}");
            }
        }
    }

    let log = dir.join("ak820-agent.log");
    if let Ok(text) = std::fs::read_to_string(&log) {
        println!("\nlast lines of {}:", log.display());
        let lines: Vec<&str> = text.lines().collect();
        for line in lines.iter().rev().take(6).rev() {
            println!("  {line}");
        }
    }
    Ok(())
}

/// Ask the board the same question twice a second and narrate what happens.
///
/// A diagnostic, **not** the presence state machine the plan calls for -- it
/// reopens on any failure rather than distinguishing absent from busy from
/// unresponsive. What it is for is watching a transition happen: unplug the
/// cable while this runs and the sequence of outcomes is the evidence for how
/// a vanishing device actually presents itself, which is the one thing about
/// the transport that cannot be established by reasoning about it.
///
/// It deliberately holds the handle across requests, which the daemon will not
/// do. That is the point: it is the only way to see what an open handle does
/// when the device underneath it goes away.
fn watch(seconds: u64) -> Result<(), String> {
    use std::time::{Duration, Instant};

    contention_notice();
    let until = Instant::now() + Duration::from_secs(seconds);
    let mut held: Option<Device> = None;
    let mut last = String::new();
    let mut repeats = 0usize;

    while Instant::now() < until {
        let line = match held.as_ref() {
            None => match device::open_board() {
                Ok(dev) => {
                    let line = format!("open   {}", dev.path());
                    held = Some(dev);
                    line
                }
                Err(e) => format!("closed {e}"),
            },
            Some(dev) => match flash::read_info(dev) {
                Ok((info, drained)) => {
                    let note = if drained.is_empty() {
                        String::new()
                    } else {
                        format!("  (+{} drained: {drained:?})", drained.len())
                    };
                    format!("ok     jedec 0x{:06X}{note}", info.jedec)
                }
                Err(e) => {
                    held = None; // whatever happened, this handle is finished
                    format!("lost   {e}")
                }
            },
        };

        // Collapse repeats so a transition is legible instead of buried in a
        // hundred identical lines.
        if line == last {
            repeats += 1;
        } else {
            if repeats > 0 {
                println!("       ... x{}", repeats + 1);
            }
            println!("{line}");
            last = line;
            repeats = 0;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if repeats > 0 {
        println!("       ... x{}", repeats + 1);
    }
    Ok(())
}

/// Every media session Windows can see, and what we would make of them.
///
/// **Touches no keyboard at all** — it is the answer to "why doesn't <app> show
/// up on the LCD?", and the answer is usually that the app registers no SMTC
/// session, which is an app-side plug-in question rather than anything this
/// program can fix.
///
/// It also prints the chosen session and the exact bytes that would go on the
/// wire, so the ranking rules and the ASCII folding can be checked against a
/// real desktop rather than only against fixtures.
fn probe() -> Result<(), String> {
    use crate::smtc;

    let sessions = super::smtc::poll_once().map_err(|e| format!("SMTC unavailable: {e}"))?;
    if sessions.is_empty() {
        println!("No SMTC sessions at all. Start playback in an app and re-run.");
        println!("An app that never appears here registers no session, which is an");
        println!("app-side question rather than something this agent can reach.");
        return Ok(());
    }

    println!("{} SMTC session(s):\n", sessions.len());
    for s in &sessions {
        let rank = match smtc::rank(s) {
            Some((0, _)) => "candidate (playing)",
            Some(_) => "candidate (paused)",
            None => "not a candidate",
        };
        println!("  app      : {}{}", s.app_id, if s.is_current { "   <- current session" } else { "" });
        println!("  status   : {:?}  -- {rank}", s.status);
        println!("  title    : {:?}", s.title);
        println!("  artist   : {:?}", s.artist);
        match &s.timeline {
            Some(t) => println!(
                "  timeline : {}s / {}s, updated {}",
                (t.position_ticks - t.start_ticks) / smtc::TICKS_PER_SEC,
                (t.end_ticks - t.start_ticks) / smtc::TICKS_PER_SEC,
                match t.age_s {
                    Some(a) => format!("{a:.1}s ago"),
                    None => "never".into(),
                }
            ),
            None => println!("  timeline : (none reported)"),
        }
        println!();
    }

    let snap = smtc::snapshot(&sessions);
    if snap.is_idle() {
        println!("chosen   : none -- the band would be cleared");
        return Ok(());
    }
    println!("chosen   : {:?} {:?}", snap.icon, snap.title);
    println!("           {} / {} s", snap.pos_s, snap.dur_s);
    println!("\nwhat would go on the wire:");
    for (command, body) in smtc::reports(&snap) {
        let frame = crate::proto::frame(crate::proto::Channel::Text, command, &body);
        let hex: Vec<String> = frame[..12].iter().map(|b| format!("{b:02X}")).collect();
        let text: String = body
            .iter()
            .skip(2)
            .map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '.' })
            .collect();
        println!("  {} ...   {text:?}", hex.join(" "));
    }
    Ok(())
}

/// What the board says its lighting actually is.
///
/// ⚠️ Read-only, and worth having because VIA's display cannot be trusted after
/// a desync -- see `plans/BACKLOG.md`. The board executes the commands it is
/// sent; VIA only loses the confirmations, so its UI can disagree with reality.
///
/// The comparison against `keyboard.json` is the actionable part: `flash.sh`
/// does **not** restore RGB state, so every flash reverts the LEDs to
/// `rgb_matrix.default`. If the board differs from that default, the next flash
/// silently changes the lighting.
fn lighting() -> Result<(), String> {
    use crate::via;

    contention_notice();
    let dev = device::open_board().map_err(|e| e.to_string())?;
    let l = via::read_lighting(&dev).map_err(|e| e.to_string())?;

    println!("effect     : {} ({})", l.effect, via::effect_name(l.effect));
    println!("hue        : {}", l.hue);
    println!("sat        : {}", l.sat);
    println!("brightness : {}", l.brightness);
    println!("speed      : {}", l.speed);

    // keyboard.json's rgb_matrix.default, as of 2026-09-06.
    const DEFAULT: (u8, &str, u8, u8, u8, u8) = (2, "alphas_mods", 240, 215, 86, 127);
    let (d_effect, d_name, d_hue, d_sat, d_val, d_speed) = DEFAULT;
    let same = l.effect == d_effect
        && l.hue == d_hue
        && l.sat == d_sat
        && l.brightness == d_val
        && l.speed == d_speed;
    println!();
    if same {
        println!("matches keyboard.json's rgb_matrix.default -- a flash would not change it.");
    } else {
        println!(
            "⚠️  keyboard.json's default is effect {d_effect} ({d_name}), hue {d_hue}, sat {d_sat}, val {d_val}, speed {d_speed}."
        );
        println!("   They differ, so the next flash would revert the lighting to that default.");
        println!("   Either set the default to match, or note these values before flashing.");
    }
    Ok(())
}

/// Prove the timeout path cancels cleanly and leaves the handle usable.
///
/// The board answers everything it is asked -- `raw_hid_receive` replies on
/// every branch, including the one for a command it does not understand -- so a
/// natural no-reply needs an unplugged cable or wireless mode, neither of which
/// a program can arrange for itself. What it *can* arrange is a budget shorter
/// than the round trip, and that reaches the same code: a `ReadFile` genuinely
/// pending when `CancelIoEx` fires.
///
/// ⚠️ The third step is the one that matters. A botched cancellation does not
/// announce itself at the timeout; it announces itself later, as a handle that
/// no longer works or a buffer the kernel wrote into after we dropped it. So
/// the test is not "did it time out" but "does the **next** request still get
/// the right answer".
fn selftest() -> Result<(), String> {
    use crate::hid::exchange::REQUEST_TIMEOUT;
    use crate::hid::Error as HidError;
    use crate::proto::Channel;
    use std::time::{Duration, Instant};

    contention_notice();
    let dev = device::open_board().map_err(|e| e.to_string())?;
    println!("open           : {}", dev.path());

    let at = Instant::now();
    let (info, _) = flash::read_info(&dev).map_err(|e| e.to_string())?;
    println!(
        "baseline       : jedec 0x{:06X} in {:.1} ms",
        info.jedec,
        at.elapsed().as_secs_f64() * 1000.0
    );

    // ⚠️ Finding 7 of the phase-0 audit: an operation whose budget has expired
    // must not still change the board. A millisecond cannot cover even the
    // pre-drain, so this must come back as a refusal — and crucially it must
    // refuse *before* transmitting, not after.
    let at = Instant::now();
    let outcome = dev.request(Channel::Flash, flash::INFO, &[], Duration::from_millis(1));
    let took = at.elapsed().as_secs_f64() * 1000.0;
    match outcome {
        Err(HidError::Timeout { .. }) | Err(HidError::Dirty { .. }) => {
            println!("budget guard   : refused in {took:.1} ms without transmitting")
        }
        // Not a failure of the guard — the board simply answered inside the
        // millisecond, which is the "completed before the cancel landed" branch
        // and must be reported as the answer it is rather than as a timeout.
        Ok(_) => println!("budget guard   : answered in {took:.1} ms, inside the budget"),
        Err(e) => return Err(format!("unexpected failure on the short budget: {e}")),
    }

    // The other half of the three-way outcome, and the one that would hurt if
    // it were wrong. Nothing is queued here, so nothing but the cancellation
    // can complete the read -- if `CancelIoEx` were a no-op against a pending
    // HID read, this would never return, and a daemon would hang on shutdown
    // with a silent board rather than time out.
    let at = Instant::now();
    let (leftovers, queue) = dev.drain();
    let took = at.elapsed().as_secs_f64() * 1000.0;
    if took > 1500.0 {
        return Err(format!(
            "a cancelled read on an idle queue took {took:.1} ms -- cancellation is not landing"
        ));
    }
    // ⚠️ The queue state is the point, not the timing. `Empty` is the only
    // value that proves a read was genuinely aborted rather than satisfied by
    // a report that happened to be waiting -- finding 9 of the phase-0 audit
    // said the old version of this step could not tell those apart.
    println!(
        "idle cancel    : returned in {took:.1} ms, queue {queue}, {} report(s) discarded",
        leftovers.len()
    );
    if queue != Queue::Empty {
        return Err(format!(
            "the idle-cancel step never observed an empty queue (saw: {queue}), so it did not              exercise the abort branch it claims to"
        ));
    }

    let at = Instant::now();
    let (again, drained) = flash::read_info(&dev).map_err(|e| {
        format!("the handle did not survive cancellation: {e}")
    })?;
    if again != info {
        return Err(format!(
            "the answer changed after a cancelled transfer: {info:?} then {again:?}"
        ));
    }
    println!(
        "recovered      : same answer in {:.1} ms (budget {} ms)",
        at.elapsed().as_secs_f64() * 1000.0,
        REQUEST_TIMEOUT.as_millis()
    );
    report_drained(&drained);
    println!("ok");
    Ok(())
}

/// Say so when reports had to be discarded to reach the answer.
///
/// On stderr and unconditional rather than behind a flag, because this is the
/// measured hazard becoming visible: reports arriving on our handle that
/// answered somebody else. Silence is the normal case and the interesting
/// signal is any noise at all, so there is nothing to opt into.
fn report_drained(drained: &[Drained]) {
    if drained.is_empty() {
        return;
    }
    eprintln!(
        "note: discarded {} report(s) that answered another request:",
        drained.len()
    );
    for d in drained {
        match d {
            Drained::Stale { header: h } => eprintln!(
                "  queued before we asked: {:02X} {:02X} {:02X}",
                h[0], h[1], h[2]
            ),
            Drained::StaleUnreadable(m) => eprintln!("  queued before we asked: {m:?}"),
            Drained::Foreign(m) => eprintln!("  arrived while waiting: {m:?}"),
        }
    }
}

/// The daemon's arguments in its task: each install flag persisted, so the
/// task runs what the install asked for (`task::agent_owns_clock` reads
/// `--clock` back out of them).
fn task_arguments(log: &str, clock: bool, radio: bool, lockchan: bool) -> String {
    format!(
        "--log \"{log}\"{}{}{}",
        if clock { " --clock" } else { "" },
        if radio { " --radio" } else { "" },
        if lockchan { " --lockchan" } else { "" }
    )
}

#[cfg(test)]
mod retire_tests {
    use super::super::task::{Action, Facts};
    use super::is_python_task;

    fn facts(user: &str, actions: Vec<Action>) -> Facts {
        Facts { user_sid: Some(user.into()), actions, enabled: true }
    }
    fn exec(path: &str, arguments: &str) -> Action {
        Action::Exec { path: path.into(), arguments: arguments.into() }
    }

    #[test]
    fn only_the_python_agents_own_task_is_retired() {
        let me = "S-1-5-21-1-2-3-1001";
        let tk = "ak820-timekeeper.py";
        let real = exec(r"C:\Python312\pythonw.exe", r#""C:\code\ak820-pro\hostagent\ak820-timekeeper.py" --log x"#);
        assert!(is_python_task(&facts(me, vec![real.clone()]), me, tk));
        // another account's
        assert!(!is_python_task(&facts("S-1-5-18", vec![real.clone()]), me, tk));
        // a second action
        assert!(!is_python_task(&facts(me, vec![real.clone(), exec(r"C:\x\other.exe", "")]), me, tk));
        assert!(!is_python_task(&facts(me, vec![real.clone(), Action::Other]), me, tk));
        // another program under the name
        assert!(!is_python_task(&facts(me, vec![exec(r"C:\x\other.exe", tk)]), me, tk));
        // the other agent's script
        assert!(!is_python_task(&facts(me, vec![real]), me, "nowplaying-windows.py"));
        // the name only mentioned: another script's option, -c, -m, a relative path
        let mention = |args: &str| facts(me, vec![exec(r"C:\Python312\pythonw.exe", args)]);
        assert!(!is_python_task(&mention(r#""C:\scripts\backup.py" --output "C:\logs\ak820-timekeeper.py.log""#), me, tk));
        assert!(!is_python_task(&mention(r#"-c "print('ak820-timekeeper.py')""#), me, tk));
        assert!(!is_python_task(&mention("-m ak820-timekeeper.py"), me, tk));
        assert!(!is_python_task(&mention("ak820-timekeeper.py"), me, tk));
        assert!(!is_python_task(&mention(r#""C:\x\not-ak820-timekeeper.py""#), me, tk));
        // the retired installer's exact form, unquoted too
        assert!(is_python_task(&mention(r"C:\code\ak820-pro\hostagent\ak820-timekeeper.py"), me, tk));
        assert!(is_python_task(&mention(r#"  "C:\my code\hostagent\ak820-timekeeper.py"	--log x"#), me, tk));
        // codex's fourth verify: a no-break space is part of the CRT's word
        assert!(!is_python_task(&mention("C:\\scripts\\ak820-timekeeper.py\u{a0}backup.py"), me, tk));
        // forms the CRT reads differently: not judged
        assert!(!is_python_task(&mention(r#""C:\x\ak820-timekeeper.py\" --log"#), me, tk));
        assert!(!is_python_task(&mention(r#""C:\x\ak820-timekeeper.py"extra"#), me, tk));
        assert!(!is_python_task(&mention(r#"C:\x\ak820"-timekeeper.py""#), me, tk));
        assert!(!is_python_task(&mention(""), me, tk));
        assert!(!is_python_task(&Facts { user_sid: None, actions: vec![], enabled: true }, me, tk));
    }
}

#[cfg(test)]
mod install_tests {
    use super::task_arguments;

    #[test]
    fn every_flag_combination_persists() {
        let log = "L.log";
        assert_eq!(task_arguments(log, false, false, false), "--log \"L.log\"");
        assert_eq!(task_arguments(log, true, false, false), "--log \"L.log\" --clock");
        assert_eq!(task_arguments(log, false, true, false), "--log \"L.log\" --radio");
        assert_eq!(task_arguments(log, true, true, false), "--log \"L.log\" --clock --radio");
        assert_eq!(task_arguments(log, true, true, true), "--log \"L.log\" --clock --radio --lockchan");
    }
}

struct CliWall;
impl crate::lockchan::frame::Time for CliWall {
    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }
    fn sleep_until(&self, t: std::time::Instant) -> bool {
        std::thread::sleep(t.saturating_duration_since(std::time::Instant::now()));
        true
    }
    fn sleep_through(&self, t: std::time::Instant) {
        self.sleep_until(t);
    }
}

struct CliNever;
impl crate::lockchan::frame::Control for CliNever {
    fn abort(&self) -> Option<crate::lockchan::frame::Abort> {
        None
    }
}

/// One clock frame (type 4) over BLE, built as the daemon builds it: the
/// wall clock at the anchor's completion plus the lights' latency, in the
/// USB clock's local time. A clock set, so it refuses while the daemon (with
/// --clock) or the Python timekeeper runs, as `ak820 clock` does: one clock
/// owner. The board refuses it within ten minutes of a raw-HID clock set;
/// `HC_DEVHOOK` op 17 sub 8 says what it did.
/// The dongle's clock latency, as macOS's `radio_anchor()` measures it: the
/// shared `raw81::anchor::measure` sends clock frames the board rejects
/// (month 0) through the dongle, and reads the board's own arrival stamp back
/// over USB (devhook op 17 sub 9). It holds the radio lock, so the daemon must
/// be stopped first.
fn radio_anchor(n: u32) -> Result<(), String> {
    use crate::hid::exchange::REQUEST_TIMEOUT;
    use crate::proto::Channel;
    use crate::raw81::anchor::{self, Page9};
    use std::cell::Cell;
    use std::time::Instant;

    const DEVHOOK: u8 = 0x76;
    let _owner = super::radio_lock::try_take()?.ok_or("another radio owner holds the dongle (the daemon?): stop it first")?;
    let dev = device::open_board().map_err(|e| format!("the board over USB (the cable in for the readback): {e}"))?;
    let radio = device::open_radio().map_err(|e| format!("the 2.4G dongle: {e}"))?;
    let mut read9 = || -> Result<Page9, String> {
        let sent = Cell::new(None);
        let r = dev
            .request_at(Channel::Health, DEVHOOK, &anchor::OP, REQUEST_TIMEOUT, |t| sent.set(Some(t)))
            .map_err(|e| format!("devhook op 17 sub 9: {e}"))?;
        let recv = Instant::now();
        let rtt = recv - sent.get().unwrap_or(recv);
        anchor::parse9(&r.report, recv - rtt / 2, rtt)
    };
    let local = |s: i64| {
        use crate::clock::host::Host;
        Some(super::host::SystemHost.local(s))
    };
    anchor::measure(n, &mut read9, &radio, &super::lock_lights::wall_ms_at, &local, &mut |l| println!("{l}"))
}

fn lockchan_clock() -> Result<(), String> {
    use crate::lockchan::frame::{self, Late, Line, LockLights};
    use crate::lockchan::sender::Platform;
    use std::time::Instant;

    let _lock = super::clock_lock::take().map_err(|e| format!("not sending a clock frame: {e}"))?;
    clock_ownership()?;
    let guard = super::radio_lock::try_take_named("lockchan.lock")?
        .ok_or("another process (the daemon with --lockchan?) holds the lock-LED lock")?;
    let mut lights = match super::lock_lights::BleLights::open() {
        Ok(Some(l)) => l,
        Ok(None) => return Err("the board's BLE keyboard is not listed (paired and connected?)".into()),
        Err((e, stuck)) => {
            if stuck {
                std::mem::forget(guard);
            }
            return Err(e);
        }
    };
    let latency = lights.clock_latency_ms().ok_or("these lights have no measured latency")?;
    let plat = super::lock_lights::WinPlat::default();
    let described = std::cell::RefCell::new(String::new());
    let mut line = Line::default();
    let t0 = Instant::now();
    let out = frame::run_late(&mut lights, &CliWall, &CliNever, &mut line, || {
        let (plat, described) = (&plat, &described);
        Some(Late {
            kind: crate::lockchan::TYPE_CLOCK,
            seq: 0,
            build: Box::new(move |anchor: Instant| {
                let w = plat.wall_ms_at(anchor)? + latency as i64;
                let l = plat.local(w.div_euclid(1000))?;
                let ms = w.rem_euclid(1000) as u32;
                *described.borrow_mut() = format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} local at the anchor (latency {:+} ms)",
                    l.year, l.month, l.day, l.hour, l.minute, l.second, ms, latency
                );
                crate::lockchan::clock_payload(&l, ms, false)
            }),
        })
    });
    println!(
        "type 4: {out:?}, {} writes in {:.2} s{}; {}",
        line.writes,
        t0.elapsed().as_secs_f64(),
        if line.restore_pending { " (restore pending)" } else { "" },
        described.borrow()
    );
    if out == frame::Outcome::Poisoned {
        std::mem::forget(lights);
        std::mem::forget(guard);
        return Err("a write is stuck; the lock is held until this process exits".into());
    }
    if out != frame::Outcome::Sent || line.restore_pending {
        return Err(format!("not sent cleanly: {out:?}"));
    }
    drop(guard);
    Ok(())
}

/// One lock-LED frame over BLE, through the daemon's own executor: the
/// development check of the Windows route before the sender thread exists.
/// Empty artist and title send CLEAR.
fn lockchan_send(artist: &str, title: &str) -> Result<(), String> {
    use crate::lockchan::frame::{self, Line, Payload};
    use std::time::Instant;

    let snapshot = crate::smtc::Snapshot {
        artist: artist.into(),
        title: title.into(),
        icon: if title.is_empty() { crate::text::Icon::None } else { crate::text::Icon::Play },
        ..Default::default()
    };
    let (kind, bytes) = crate::lockchan::content(&snapshot);
    // The daemon's owner lock, held through the frame and its restore, and
    // kept for the process if a write sticks (codex, implementation review, 7).
    let guard = super::radio_lock::try_take_named("lockchan.lock")?
        .ok_or("another process (the daemon with --lockchan?) holds the lock-LED lock")?;
    let mut lights = match super::lock_lights::BleLights::open() {
        Ok(Some(l)) => l,
        Ok(None) => return Err("the board's BLE keyboard is not listed (paired and connected?)".into()),
        Err((e, stuck)) => {
            if stuck {
                std::mem::forget(guard);
            }
            return Err(e);
        }
    };
    let mut line = Line::default();
    let t0 = Instant::now();
    let out = frame::run(&mut lights, &CliWall, &CliNever, &mut line, || Some(Payload { kind, seq: 0, bytes: bytes.clone() }));
    println!(
        "type {kind}, {} payload bytes: {out:?}, {} writes in {:.2} s{}",
        bytes.len(),
        line.writes,
        t0.elapsed().as_secs_f64(),
        if line.restore_pending { " (restore pending)" } else { "" }
    );
    if out == frame::Outcome::Poisoned {
        std::mem::forget(lights);
        std::mem::forget(guard);
        return Err("a write is stuck; the lock is held until this process exits".into());
    }
    // Success is a whole frame with the user's lights confirmed (review, 13).
    if out != frame::Outcome::Sent || line.restore_pending {
        return Err(format!("not sent cleanly: {out:?}"));
    }
    drop(guard);
    Ok(())
}

/// `ak820 settings set KEY VALUE`: one setting changed through the running
/// agent, as the window changes it (VALUE the field's raw byte, as `get
/// --json` shows it), then the settings as read back.
fn settings_set(key: &str, value: &str) -> Result<(), String> {
    let v: u8 = value.parse().map_err(|_| format!("{value:?} isn't a byte, 0-255"))?;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    settings_ask(&serde_json::json!({ "op": "set", "key": key, "value": v, "at": at }).to_string(), false)
}

/// `ak820 settings load SLOT`: a saved profile (1-7, as the menu numbers them)
/// loaded through the running agent, as the window's Load.
fn settings_load(slot: &str) -> Result<(), String> {
    let n: u8 = slot.parse().ok().filter(|n| (1..=7).contains(n)).ok_or_else(|| format!("{slot:?} isn't a profile, 1-7"))?;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    settings_ask(&serde_json::json!({ "op": "load", "slot": n - 1, "at": at }).to_string(), false)
}

/// One request to the running agent's settings pipe (beside its status file,
/// as the Mac's socket), printed as `ak820 settings` prints it on the Mac.
fn settings_ask(request: &str, json: bool) -> Result<(), String> {
    let d = crate::settings::ask(&super::fw_plat::state_dir().join("settings.sock"), request)?;
    if d["ok"] == true && d.get("sections").is_none() {
        println!("done");
        return Ok(());
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&d).map_err(|e| e.to_string())?);
    } else {
        for l in crate::settings::lines(&d) {
            println!("{l}");
        }
    }
    if d["ok"] == true { Ok(()) } else { Err("not done".into()) }
}

/// `ak820 settings profile OP [SLOT] [NAME]`: a profile saved (no slot: a new
/// one), renamed, deleted, or Reset settings, through the running agent as
/// the window does it; SLOT 1-7 as the menu numbers them. The side the
/// switch is on is read first and sent, as the window sends the side it saw.
fn settings_profile(op: &str, rest: &[&str]) -> Result<(), String> {
    let pipe = super::fw_plat::state_dir().join("settings.sock");
    let side = crate::settings::ask(&pipe, r#"{"op":"describe","look":true}"#)?["side"].as_u64().unwrap_or(0);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let mut v = serde_json::json!({ "op": op, "at": at, "side": side });
    if let Some(slot) = rest.first() {
        let n: u64 = slot.parse().ok().filter(|n| (1..=7).contains(n)).ok_or_else(|| format!("{slot:?} isn't a profile, 1-7"))?;
        v["slot"] = serde_json::json!(n - 1);
    }
    if let Some(name) = rest.get(1) {
        v["name"] = serde_json::json!(name);
    }
    settings_ask(&v.to_string(), false)
}
