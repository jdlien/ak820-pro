//! `ak820` on macOS: the read-only commands, over the IOKit transport.
//!
//! Phase 1 of the cross-platform plan. Every command reads the board and
//! **never writes to it**, as on Windows, and the output of each is the
//! Windows CLI's (and so the Python's and `ak820ctl`'s) byte for byte:
//! `ak820 info` against `ak820ctl info` is the phase gate.
//!
//! ⚠️ On macOS hidapi clients (`ak820ctl`, the Python tools, and the retired
//! Python/bash agents) **seize** the interface; while one of them holds it
//! these commands see `kIOReturnExclusiveAccess`, reported as busy. Retry, or
//! stop that client.
//!
//! ```text
//! ak820 --version
//! ak820 list                 the board's HID services, from the IORegistry; opens nothing
//! ak820 info                 FC_INFO, exactly as `ak820ctl info` prints it
//! ak820 health [--crash] [--stalls] [--rows] [--isr] [--sched [--window SECS]] [--json] [--raw]
//! ak820 lighting             the RGB values the board reports
//! ak820 selftest             budget guard, idle drain, and recovery on one open
//! ak820 clock [--raw] [--anyway]
//!                            the RTC, as `ak820ctl clock --read` prints it; refuses beside a clock owner
//! ak820 probe [--seconds N] [--applescript] [--dylib PATH]
//!                            what MediaRemote reports; touches no keyboard at all
//! ak820 install [--in-place] [--clock] [--radio] [--lockchan] [--dylib PATH]
//!                            the daemon as a LaunchAgent; --clock has it sync the clock;
//!                            --radio carries now-playing over the 2.4G dongle off USB;
//!                            a leftover of the retired bash or Python agents goes, whatever the flags
//! ak820 uninstall            remove it, and any leftover of the retired agents
//! ak820 status               the daemon, the daemon's status file, its log
//! ```
//!
//! `install`, `uninstall` and `status` are the exception to "reads the board and
//! never writes it": they touch no board, but they do change LaunchAgents.

use std::process::ExitCode;

use super::device;
use crate::hid::exchange::REQUEST_TIMEOUT;
use crate::hid::{Drained, HidTransport};
use crate::proto::Channel;

pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["--version"] | ["version"] => {
            println!("{}", crate::version_line("ak820"));
            Ok(())
        }
        ["list"] => list(),
        ["info"] => info(),
        ["health", flags @ ..] => health(flags),
        ["lighting"] => lighting(),
        ["selftest"] => selftest(),
        ["clock", flags @ ..] => clock(flags),
        ["probe", flags @ ..] => probe(flags),
        ["install", flags @ ..] => super::install::install(flags),
        ["uninstall", flags @ ..] => super::install::uninstall(flags),
        ["status"] => super::install::status(),
        ["lockchan", "check"] => lockchan_check(),
        ["lockchan", "send", artist, title] => lockchan_send(artist, title, 1),
        ["lockchan", "send", "--repeat", n, artist, title] => match n.parse::<u32>() {
            Ok(n) if (1..=500).contains(&n) => lockchan_send(artist, title, n),
            _ => Err("--repeat takes 1-500".into()),
        },
        ["lockchan", "clear"] => lockchan_send("", "", 1),
        ["lockchan", "anchor", n] => match n.parse::<u32>() {
            Ok(n) if (1..=200).contains(&n) => lockchan_anchor(n),
            _ => Err("lockchan anchor takes 1-200 frames".into()),
        },
        ["firmware", "backup", dir, flags @ ..] => firmware_backup(dir, flags),
        ["firmware", "restore", dir, flags @ ..] => return firmware_restore_main(dir, flags),
        ["firmware", "show", dir] => firmware_show(dir),
        ["firmware", "update", flags @ ..] => firmware_update(flags),
        ["firmware", "status"] => firmware_status(),
        ["firmware", "cancel", id] => firmware_cancel(id),
        ["firmware", "resume", flags @ ..] => firmware_resume(flags),
        ["firmware", "retry", flags @ ..] => firmware_retry(flags),
        ["firmware", "check-feed", feed, sig] => firmware_check_feed(feed, sig, &crate::firmware::feed::UPDATE_KEY),
        #[cfg(debug_assertions)]
        ["firmware", "check-feed", feed, sig, "--test-key"] => firmware_check_feed(feed, sig, &crate::firmware::feed::test_key::public()),
        #[cfg(debug_assertions)]
        ["firmware", "test-sign", file] => {
            match std::fs::read(file) {
                Ok(b) => {
                    println!("{}", crate::firmware::feed::test_key::sign_b64(&b));
                    Ok(())
                }
                Err(e) => Err(format!("{file}: {e}")),
            }
        }
        ["firmware", "import", dir, keymap, lighting, rest @ ..] => match rest {
            [] => firmware_import(dir, keymap, lighting, None),
            [profiles] => firmware_import(dir, keymap, lighting, Some(profiles)),
            _ => Err("firmware import DIR KEYMAP.json LIGHTING.json [PROFILES.json]".into()),
        },
        ["radio", "anchor", n] => match n.parse::<u32>() {
            Ok(n) if (1..=500).contains(&n) => radio_anchor(n),
            _ => Err("radio anchor takes 1-500 samples".into()),
        },
        _ => {
            eprintln!("usage: ak820 --version | list | info | health [--crash] [--stalls] [--rows] [--isr] [--sched [--window SECS]] [--json] [--raw] | lighting | selftest | clock [--raw] [--anyway] | probe [--seconds N] [--applescript] [--dylib PATH] | install [--in-place] [--clock] [--radio] [--lockchan] [--dylib PATH] | uninstall | status | lockchan check | lockchan send [--repeat N] ARTIST TITLE | lockchan clear | lockchan anchor N | radio anchor N | firmware backup DIR [--anyway] | firmware restore DIR [--anyway] [--any-port] | firmware show DIR | firmware import DIR KEYMAP.json LIGHTING.json [PROFILES.json] | firmware update --feed FILE --sig FILE --image FILE [--flavor F] [--confirm-unknown] [--drop-macros] [--flasher PATH] [--anyway] | firmware status | firmware cancel ID | firmware resume [--flasher PATH] [--anyway] | firmware retry ID [--flasher PATH] [--anyway] | firmware check-feed FEED SIG");
            eprintln!("(install, uninstall and status change LaunchAgents and touch no board; lockchan send and clear write the board's LED report over BLE, a development check; firmware restore writes the keymap, the lighting and the settings; firmware update flashes the keyboard; every other command only reads the board)");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn list() -> Result<(), String> {
    let all = device::candidates().map_err(|e| e.to_string())?;
    let chosen = super::discovery::choose(&all);
    println!("{} HID service(s) with VID {:04X} PID {:04X} (nothing opened):", all.len(), crate::hid::VID, crate::hid::PID);
    for c in &all {
        let mark = if chosen == super::discovery::Choice::One(c.registry_id) { "*" } else { " " };
        let sizes = match c.check_sizes() {
            Ok(()) => "ok".to_string(),
            Err(_) => "n/a".to_string(),
        };
        println!(
            "{mark} {}  usage {:#06x}/{:#04x}  reports in {:?} out {:?} ({sizes})  location {}",
            c.name(),
            c.usage_page.unwrap_or(-1),
            c.usage.unwrap_or(-1),
            c.max_input,
            c.max_output,
            c.location_id.map(|l| format!("{l:#010x}")).unwrap_or_else(|| "-".into()),
        );
    }
    Ok(())
}

fn info() -> Result<(), String> {
    let dev = device::open_board().map_err(|e| e.to_string())?;
    let (info, drained) = crate::flash::read_info(&dev).map_err(|e| e.to_string())?;
    println!("flash jedec id : 0x{:06X}", info.jedec);
    println!("writable from  : 0x{:06X} (below this needs unlock, stock assets never)", info.asset_base);
    report_drained(&drained);
    Ok(())
}

/// `ak820health.py`'s pages, as the Windows CLI prints them.
fn health(flags: &[&str]) -> Result<(), String> {
    use crate::health::{self, Page1, Page2, Page3, Page4, Page7};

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
            other => return Err(format!("health: unknown flag {other}; the flags are --crash --stalls --rows --isr --sched --window SECS --json --raw")),
        }
    }
    if window.is_some() && !sched {
        return Err("health: --window goes with --sched".to_string());
    }
    let mut drained = Vec::new();
    // One open per page, as the Python's `_txn` opens and closes per read.
    let mut page = |command: u8, n: u8| -> Result<[u8; 32], String> {
        let dev = device::open_board().map_err(|e| e.to_string())?;
        let reply = dev.request(Channel::Health, command, &[], REQUEST_TIMEOUT).map_err(|e| format!("page {n}: {e}"))?;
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
    let p2 = if stalls || json { Some(Page2::decode(&page(health::GET2, 2)?).map_err(|e| e.to_string())?) } else { None };
    let p3 = if rows || (isr && json) { Some(Page3::decode(&page(health::GET3, 3)?).map_err(|e| e.to_string())?) } else { None };
    let p4 = if isr {
        let a = Page4::decode(&page(health::GET4, 4)?).map_err(|e| e.to_string())?;
        let t_a = std::time::Instant::now();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let b = Page4::decode(&page(health::GET4, 4)?).map_err(|e| e.to_string())?;
        let rates = health::isr_rates(&a, &b, t_a.elapsed().as_secs_f64(), p3.as_ref().map_or(6, |p| p.matrix_rows as u32));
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
        println!("{}", health::render_json_with_vitals(health::render_json_with_crash(health::render_json_with_sched(health::render_json(&p1, p2.as_ref(), p3.as_ref(), p4.as_ref().map(|(b, r)| (b, r))), p7.as_ref().map(|(p, w)| (p, w.as_ref()))), crash.as_ref()), p6.as_ref()));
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

fn lighting() -> Result<(), String> {
    use crate::via;
    let dev = device::open_board().map_err(|e| e.to_string())?;
    let l = via::read_lighting(&dev).map_err(|e| e.to_string())?;
    println!("effect     : {} ({})", l.effect, via::effect_name(l.effect));
    println!("hue        : {}", l.hue);
    println!("sat        : {}", l.sat);
    println!("brightness : {}", l.brightness);
    println!("speed      : {}", l.speed);
    Ok(())
}

/// The Windows `selftest`, over IOKit: a budget too short to transact must be
/// refused without transmitting; draining an idle queue must come back empty
/// promptly; and the same open must then give the same answer.
///
/// On IOKit a read is a wait on reports the run-loop callback has already
/// queued, so there is no pending kernel read to cancel as there is on
/// Windows. The idle step therefore proves the other thing that matters: an
/// empty queue is observed as `Empty` within its budget, rather than a wait
/// that never returns.
fn selftest() -> Result<(), String> {
    use crate::flash;
    use crate::hid::exchange::Queue;
    use crate::hid::Error as HidError;
    use std::time::{Duration, Instant};

    let dev = device::open_board().map_err(|e| e.to_string())?;
    println!("open           : {}", dev.name());

    let at = Instant::now();
    let (info, _) = flash::read_info(&dev).map_err(|e| e.to_string())?;
    println!("baseline       : jedec 0x{:06X} in {:.1} ms", info.jedec, at.elapsed().as_secs_f64() * 1000.0);

    let at = Instant::now();
    let outcome = dev.request(Channel::Flash, flash::INFO, &[], Duration::from_millis(1));
    let took = at.elapsed().as_secs_f64() * 1000.0;
    match outcome {
        Err(HidError::Timeout { .. }) | Err(HidError::Dirty { .. }) => {
            println!("budget guard   : refused in {took:.1} ms without transmitting")
        }
        Ok(_) => println!("budget guard   : answered in {took:.1} ms, inside the budget"),
        Err(e) => return Err(format!("unexpected failure on the short budget: {e}")),
    }

    let at = Instant::now();
    let (leftovers, queue) = dev.drain();
    let took = at.elapsed().as_secs_f64() * 1000.0;
    if took > 1500.0 {
        return Err(format!("draining an idle queue took {took:.1} ms"));
    }
    println!("idle drain     : returned in {took:.1} ms, queue {queue}, {} report(s) discarded", leftovers.len());
    if queue != Queue::Empty {
        return Err(format!("the idle drain never observed an empty queue (saw: {queue})"));
    }

    let at = Instant::now();
    let (again, drained) = flash::read_info(&dev).map_err(|e| format!("the open did not survive: {e}"))?;
    if again != info {
        return Err(format!("the answer changed: {info:?} then {again:?}"));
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

/// The board's clock, read once and printed as `ak820ctl clock --read` prints
/// it: Phase 2's read half on macOS. There is deliberately no set here.
fn clock(flags: &[&str]) -> Result<(), String> {
    use super::host::SystemHost;
    use crate::clock::{self, transaction};

    let mut raw = false;
    let mut anyway = false;
    for flag in flags {
        match *flag {
            "--raw" => raw = true,
            "--anyway" => anyway = true,
            other => return Err(format!("clock: unknown flag {other}; flags are --raw and --anyway")),
        }
    }
    clock_ownership(anyway)?;

    let dev = device::open_board().map_err(|e| e.to_string())?;
    let got = transaction::read_once(&dev, dev.outstanding(), &SystemHost, REQUEST_TIMEOUT).map_err(|e| e.to_string())?;
    if !got.board.understood() {
        return Err(format!(
            "RTC protocol version {} -- this tool speaks only version {} (ak820ctl clock --read would fall back to its legacy read)",
            got.board.proto,
            clock::PROTO_VERSION
        ));
    }
    print!("{}", clock::read_lines(&got.board, got.sample.map(|s| (s.offset_ms, got.rtt_ms))));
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

/// Refuse beside a clock owner (plan, Phase 2; review finding 10).
///
/// ⚠️ Fails CLOSED, as on Windows: a running owner refuses, and so does not
/// being able to tell. The hazard is not our read failing. It is the owner's
/// `ak820ctl` taking this read's reply as one of its own measurement samples:
/// a well-formed `RTC_GET_TIME` reply no header check can tell apart, which
/// becomes a wrong offset with a plausible round trip.
fn clock_ownership(anyway: bool) -> Result<(), String> {
    use super::launchd::{self, AGENT, TIMEKEEPER};
    let mut owners = Vec::new();
    let mut unknown = Vec::new();
    match launchd::print_checked(TIMEKEEPER) {
        // KeepAlive: loaded means syncing every 5 minutes, running or asleep between.
        Ok(Some(_)) => owners.push(format!(
            "{TIMEKEEPER}, a leftover of the retired Python timekeeper, is loaded; its ak820ctl could take \
             this read's reply as a measurement sample. `ak820 install` or `ak820 uninstall` removes it"
        )),
        Ok(None) => {}
        Err(e) => unknown.push(format!("whether {TIMEKEEPER} is loaded ({e})")),
    }
    match launchd::print_checked(AGENT) {
        Ok(Some(_)) => match std::fs::read_to_string(launchd::plist_path(AGENT)) {
            Ok(plist) if plist.contains("<string>--clock</string>") => owners.push(format!(
                "{AGENT} runs with --clock, so this read's reply could become one of its samples; `ak820 status` shows what it sees"
            )),
            Ok(_) => {}
            Err(e) => unknown.push(format!("whether {AGENT} owns the clock ({e})")),
        },
        Ok(None) => {}
        Err(e) => unknown.push(format!("whether {AGENT} is loaded ({e})")),
    }
    // AK820 Agent.app's job always runs with --clock (its packaged plist).
    // Loaded counts, paused or not: a paused agent is the one case where
    // --anyway is the right answer.
    match launchd::print_checked(launchd::APP_AGENT) {
        Ok(Some(_)) => owners.push(format!(
            "AK820 Agent.app's agent ({}) owns the clock, so this read's reply could become one of its samples; \
             switch it off in the app first",
            launchd::APP_AGENT
        )),
        Ok(None) => {}
        Err(e) => unknown.push(format!("whether AK820 Agent.app's agent is loaded ({e})")),
    }
    match super::process::running_named("ak820ctl") {
        Ok(0) => {}
        Ok(n) => owners.push(format!("{n} ak820ctl process(es) are talking to the board right now")),
        Err(e) => unknown.push(format!("whether an ak820ctl is running ({e})")),
    }
    if owners.is_empty() && unknown.is_empty() {
        return Ok(());
    }
    let mut lines = owners;
    lines.extend(unknown.into_iter().map(|u| format!("could not establish {u}")));
    if anyway {
        for line in &lines {
            eprintln!("warning: {line} (--anyway given)");
        }
        return Ok(());
    }
    Err(format!("{}\nor pass --anyway to accept one possibly spoiled sync.", lines.join("\n")))
}

fn report_drained(drained: &[Drained]) {
    if drained.is_empty() {
        return;
    }
    eprintln!("note: discarded {} report(s) that answered another request:", drained.len());
    for d in drained {
        match d {
            Drained::Stale { header: h } => eprintln!("  queued before we asked: {:02X} {:02X} {:02X}", h[0], h[1], h[2]),
            Drained::StaleUnreadable(m) => eprintln!("  queued before we asked: {m:?}"),
            Drained::Foreign(m) => eprintln!("  arrived while waiting: {m:?}"),
        }
    }
}

/// Run the media source for a while and print what the daemon would publish.
///
/// Touches no keyboard. ⚠️ **Sends no Apple event unless `--applescript`**:
/// the canary and the fallback both stay off, because the first Apple event
/// from a new binary raises an Automation prompt on the desktop.
fn probe(flags: &[&str]) -> Result<(), String> {
    use super::media::{self, MediaRemoteSource};
    use crate::media::{MediaSource, Publisher};
    use std::time::{Duration, Instant};

    let mut seconds = 10u64;
    let mut applescript = false;
    let mut dylib = media::dylib_path();
    let mut it = flags.iter();
    while let Some(flag) = it.next() {
        match *flag {
            "--seconds" => {
                seconds = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|s| (1..=86_400).contains(s))
                    .ok_or("--seconds takes 1 to 86400")?
            }
            "--applescript" => applescript = true,
            "--dylib" => dylib = Some(it.next().ok_or("--dylib takes a path")?.into()),
            other => return Err(format!("unknown flag {other:?}")),
        }
    }
    let started = Instant::now();
    let stamp = move || format!("{:7.2}s", started.elapsed().as_secs_f64());
    println!(
        "helper: {}; AppleScript {}",
        dylib.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "(none)".into()),
        if applescript { "ON (canary and fallback)" } else { "off" }
    );
    let source = MediaRemoteSource::spawn(
        media::Options { interval: crate::media::INTERVAL, applescript, dylib },
        Box::new(move |line| println!("{:7.2}s {line}", started.elapsed().as_secs_f64())),
    )?;
    let mut last: Option<(String, bool, Option<String>)> = None;
    while started.elapsed() < Duration::from_secs(seconds) {
        std::thread::sleep(Duration::from_millis(500));
        let (snap, health) = source.latest();
        let shown = if snap.is_idle() { "idle -- the band would be cleared".to_string() } else { Publisher::describe(&snap) };
        let key = (shown.clone(), health.last_poll_ok, health.last_error.clone());
        if last.as_ref() != Some(&key) {
            println!(
                "{} {shown}{}  [route {:?}, polls {}, failures {}{}]",
                stamp(),
                if snap.playing { format!("  ({}s / {}s)", snap.pos_s, snap.dur_s) } else { String::new() },
                source.route(),
                health.polls,
                health.failures,
                health.last_error.map(|e| format!(", error: {e}")).unwrap_or_default()
            );
            last = Some(key);
        }
    }
    if let Some(n) = source.current() {
        let wall = super::media::applescript::wall_now();
        println!(
            "{} raw: bundle {:?}, rate {:?}, playing {}, elapsed {:?} as of {} (duration {:?})",
            stamp(),
            n.bundle.as_deref().unwrap_or(""),
            n.rate,
            n.playing,
            n.elapsed,
            n.elapsed_at.map(|at| format!("{:.2}s ago", wall - at)).unwrap_or_else(|| "never".into()),
            n.duration
        );
    }
    let (snap, health) = source.latest();
    println!(
        "{} end: {}  [polls {}, failures {}, fresh {}]",
        stamp(),
        if snap.is_idle() { "idle".to_string() } else { format!("{} ({}s / {}s)", Publisher::describe(&snap), snap.pos_s, snap.dur_s) },
        health.polls,
        health.failures,
        health.stale_for.map(|d| format!("{}s ago", d.as_secs())).unwrap_or_else(|| "never".into())
    );
    Ok(())
}

/// What the lock-LED channel would use, read only: Input Monitoring, the BLE
/// keyboard's listing (nothing opened), the session, Caps, the idle time.
fn lockchan_check() -> Result<(), String> {
    use super::lock_lights as ll;
    println!("input monitoring   {}", ll::input_monitoring().map(|()| "granted".to_string()).unwrap_or_else(|e| e));
    let listed = super::discovery::list_ble()?;
    for (c, _) in &listed {
        println!(
            "ble service        {:#x}: usage {:?}:{:?}, {:?}, {:?}",
            c.registry_id, c.usage_page, c.usage, c.transport, c.product
        );
    }
    let cands: Vec<_> = listed.iter().map(|(c, _)| c.clone()).collect();
    println!("chosen             {:?}", ll::choose(&cands));
    println!("session active     {}", ll::session_active());
    println!("caps lock          {:?}", ll::caps());
    println!("idle               {:?}", ll::idle());
    Ok(())
}

/// Where a lock-LED frame's anchor lands on the board, in time: the Mac's
/// latency constant for the clock frame (type 4; plans/LOCK-LED-CHANNEL-PLAN.md,
/// "The wireless clock"). scripts/win_lockchan_anchor_jitter.py's method,
/// through the daemon's own writer: for each of `n` short frames (type 9,
/// which the board counts and rejects), the instant its anchor write
/// completed, taken where run_late hands it to a type 4's build, against the
/// board's anchor_ms (devhook op 10, over USB). The board's timer is mapped
/// onto this process's clock through the tightest of 40 op-10 round trips at
/// the start and at the end (the offset and the drift). Needs a dev build,
/// the slider on BT, the cable in for the readback, and the daemon quiet:
/// its raw-HID media pushes drop a frame being assembled (R4-3), so stop it
/// first (`kill -STOP`, then `-CONT`).
fn lockchan_anchor(n: u32) -> Result<(), String> {
    use crate::lockchan::frame::{self, Late, Line};
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    const DEVHOOK: u8 = 0x76;
    const OP_FRAMES: u8 = 10;
    let _owner = super::radio_lock::try_take_lockchan()?
        .ok_or("another sender holds the lock-LED channel (the daemon, or another ak820 lockchan)")?;
    let dev = device::open_board().map_err(|e| e.to_string())?;
    // One op-10 read: the host's midpoint of the exchange, the board's ms in
    // it, the round trip, and the reply.
    let read = || -> Result<(Instant, u32, Duration, [u8; 32]), String> {
        let sent = Cell::new(None);
        let r = dev
            .request_at(Channel::Health, DEVHOOK, &[OP_FRAMES], REQUEST_TIMEOUT, |t| sent.set(Some(t)))
            .map_err(|e| format!("devhook op 10: {e}"))?;
        let recv = Instant::now();
        let rep = r.report;
        if rep[0] == 0xFF || rep[3] != OP_FRAMES {
            return Err(format!("devhook op 10 not answered as itself ({:02X?}): a dev build?", &rep[..4]));
        }
        let rtt = recv - sent.get().unwrap_or(recv);
        Ok((recv - rtt / 2, u32::from_le_bytes([rep[25], rep[26], rep[27], rep[28]]), rtt, rep))
    };
    let best = || -> Result<(Instant, u32, Duration), String> {
        let mut b: Option<(Instant, u32, Duration)> = None;
        for _ in 0..40 {
            let (t, ms, rtt, _) = read()?;
            if b.is_none_or(|x| rtt < x.2) {
                b = Some((t, ms, rtt));
            }
        }
        Ok(b.expect("40 reads"))
    };
    let le32 = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);

    let mut lights = super::lock_lights::BleLights::open()?
        .ok_or("the board's BLE keyboard is not listed (paired, connected, the slider on BT?)")?;
    // Locked, the user's locks are unknown and every frame would come back
    // Unknown without a write (R4-1): say so once instead.
    if !super::lock_lights::session_active() {
        return Err("the screen is locked (or this session is not on the console): no frame can go".into());
    }
    let mut line = Line::default();
    let first = best()?;
    let mut samples: Vec<(Instant, u32)> = Vec::new();
    for i in 0..n {
        let seq = (i & 0xFF) as u8;
        let before = le32(&read()?.3[4..8]);
        let anchor = Cell::new(None);
        let out = frame::run_late(&mut lights, &Wall, &Never, &mut line, || {
            Some(Late {
                kind: 9,
                seq,
                build: Box::new(|at| {
                    anchor.set(Some(at));
                    Some(vec![seq, 1, 2, 3, 4])
                }),
            })
        });
        if out == frame::Outcome::Poisoned {
            std::mem::forget(lights);
            std::mem::forget(_owner);
            return Err("a write did not retire: the channel is poisoned".into());
        }
        std::thread::sleep(Duration::from_millis(600));
        let rep = read()?.3;
        let (frames, anchor_ms) = (le32(&rep[4..8]), le32(&rep[17..21]));
        match anchor.get() {
            Some(at) if out == frame::Outcome::Sent && frames == before.wrapping_add(1) && rep[15] == seq => {
                samples.push((at, anchor_ms));
            }
            _ => println!("{i:3}: {out:?}, not committed (frames {before} -> {frames}, seq {})", rep[15]),
        }
    }
    let last = best()?;

    // Host instants onto board ms, linear between the two tight pairs.
    let rate = last.1.wrapping_sub(first.1) as f64 / last.0.duration_since(first.0).as_secs_f64();
    let lat: Vec<f64> = samples
        .iter()
        .map(|&(at, a)| a.wrapping_sub(first.1) as i32 as f64 - at.duration_since(first.0).as_secs_f64() * rate)
        .collect();
    println!("frames {n}, committed {}, board ms per host s {rate:.3}", lat.len());
    println!("sync rtt ms        {:.2} at the start, {:.2} at the end", first.2.as_secs_f64() * 1e3, last.2.as_secs_f64() * 1e3);
    if lat.is_empty() {
        return Err("no frame committed".into());
    }
    let mean = lat.iter().sum::<f64>() / lat.len() as f64;
    let sd = (lat.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / lat.len() as f64).sqrt();
    let mut sorted = lat.clone();
    sorted.sort_by(f64::total_cmp);
    let pct = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    println!(
        "board anchor minus host completion, ms: mean {mean:.1}, sd {sd:.1}, min {:.1}, p10 {:.1}, median {:.1}, p90 {:.1}, max {:.1}",
        sorted[0],
        pct(0.1),
        pct(0.5),
        pct(0.9),
        sorted[sorted.len() - 1]
    );
    let each: Vec<String> = lat.iter().map(|x| format!("{x:.1}")).collect();
    println!("each               {}", each.join(" "));
    Ok(())
}

/// The dongle path's clock latency (plans/RADIO-CLOCK-PLAN.md, A6;
/// `raw81::anchor`). Needs a dev build with the radio clock, the slider on
/// 2.4G, the cable in for the readback, and the daemon stopped (its raw HID
/// and its radio session would interleave).
fn radio_anchor(n: u32) -> Result<(), String> {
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

/// The wall clock, for the development senders below (the daemon's executor
/// brings its own).
struct Wall;
impl crate::lockchan::frame::Time for Wall {
    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }
    fn sleep_until(&self, t: std::time::Instant) -> bool {
        std::thread::sleep(t.saturating_duration_since(std::time::Instant::now()));
        true
    }
    fn sleep_through(&self, t: std::time::Instant) {
        std::thread::sleep(t.saturating_duration_since(std::time::Instant::now()));
    }
}

/// Nothing aborts a development frame.
struct Never;
impl crate::lockchan::frame::Control for Never {
    fn abort(&self) -> Option<crate::lockchan::frame::Abort> {
        None
    }
}

/// Lock-LED frames over BLE through the daemon's own executor: the
/// development check of the Mac's route. Empty artist and title send CLEAR.
/// Takes the channel's owner lock for the whole run, so it never interleaves
/// with another sender, and a daemon beside it stays off the channel (the
/// interference study, 10-20: `--repeat N` frames, each titled with its
/// number, one line each and a tally).
fn lockchan_send(artist: &str, title: &str, repeat: u32) -> Result<(), String> {
    use crate::lockchan::frame::{self, Line, Payload};
    use std::time::Instant;

    let _owner = super::radio_lock::try_take_lockchan()?
        .ok_or("another sender holds the lock-LED channel (the daemon, or another ak820 lockchan)")?;
    let snapshot = crate::smtc::Snapshot {
        artist: artist.into(),
        title: title.into(),
        icon: if title.is_empty() { crate::text::Icon::None } else { crate::text::Icon::Play },
        ..Default::default()
    };
    let mut lights = super::lock_lights::BleLights::open()?
        .ok_or("the board's BLE keyboard is not listed (paired, connected, the slider on BT?)")?;
    let mut line = Line::default();
    let mut sent = 0;
    for i in 1..repeat {
        let snap = crate::smtc::Snapshot { title: format!("{title} {i}"), ..snapshot.clone() };
        let (kind, bytes) = crate::lockchan::content(&snap);
        lights.slowest = std::time::Duration::ZERO;
        lights.over_100ms = 0;
        let t0 = Instant::now();
        let out = frame::run(&mut lights, &Wall, &Never, &mut line, || Some(Payload { kind, seq: i as u8, bytes: bytes.clone() }));
        println!(
            "{i:3}: {out:?}, {} writes in {:.2} s, slowest {} ms, {} over 100 ms",
            line.writes,
            t0.elapsed().as_secs_f64(),
            lights.slowest.as_millis(),
            lights.over_100ms
        );
        line.writes = 0;
        if out == frame::Outcome::Poisoned {
            std::mem::forget(lights);
            std::mem::forget(_owner);
            return Err("a write did not retire: the channel is poisoned".into());
        }
        sent += (out == frame::Outcome::Sent) as u32;
    }
    if repeat > 1 {
        println!("{sent} of {} sent before the last", repeat - 1);
    }
    let (kind, bytes) = crate::lockchan::content(&snapshot);
    lights.slowest = std::time::Duration::ZERO;
    lights.over_100ms = 0;
    let t0 = Instant::now();
    let out = frame::run(&mut lights, &Wall, &Never, &mut line, || Some(Payload { kind, seq: 0, bytes: bytes.clone() }));
    println!(
        "{}: type {kind}, {} payload bytes: {out:?}, {} writes in {:.2} s, slowest {} ms, {} over 100 ms{}",
        lights.name,
        bytes.len(),
        line.writes,
        t0.elapsed().as_secs_f64(),
        lights.slowest.as_millis(),
        lights.over_100ms,
        if line.restore_pending { " (restore pending)" } else { "" }
    );
    // A stuck write keeps the owner lock and the device for the life of the
    // process, as the sender does (R3-3); the process ends just after.
    if out == frame::Outcome::Poisoned {
        std::mem::forget(lights);
        std::mem::forget(_owner);
        return Err("a write did not retire: the channel is poisoned".into());
    }
    // "Sent" is every write accepted, not the board's commit, which nothing
    // acknowledges; anything else is a failure to a script (codex, P2 3).
    match (out, line.restore_pending) {
        (frame::Outcome::Sent, false) => Ok(()),
        (_, true) => Err("the lights' restore is pending: the user's locks may be wrong on the board".into()),
        (other, false) => Err(format!("the frame did not go: {other:?}")),
    }
}

// ---- Firmware updates' backups (plans/FIRMWARE-UPDATE-PLAN.md, F1) --------

/// Refuse beside a running agent: its traffic would interleave with a
/// backup's or a restore's. `--anyway` for a deliberately paused one.
fn no_agent_running(anyway: bool) -> Result<(), String> {
    use super::launchd::{self, AGENT, APP_AGENT};
    let mut running = Vec::new();
    for label in [AGENT, APP_AGENT] {
        match launchd::print_checked(label) {
            Ok(Some(_)) => running.push(label),
            Ok(None) => {}
            Err(e) => return Err(format!("whether {label} is loaded: {e}")),
        }
    }
    if running.is_empty() || anyway {
        return Ok(());
    }
    Err(format!(
        "{} is loaded, and its traffic would interleave with this; switch it off first (or pause it and pass --anyway)",
        running.join(" and ")
    ))
}

/// `--anyway` and, for a restore, `--any-port`.
fn firmware_flags(flags: &[&str], restore: bool) -> Result<(bool, bool), String> {
    let (mut anyway, mut any_port) = (false, false);
    for f in flags {
        match *f {
            "--anyway" => anyway = true,
            "--any-port" if restore => any_port = true,
            other => return Err(format!("firmware: unknown flag {other}")),
        }
    }
    Ok((anyway, any_port))
}

/// The board lock, held for the command's life: an update in progress, or
/// another backup or restore, refuses this one.
fn board_lock() -> Result<super::radio_lock::BoardLock, String> {
    let lock = super::radio_lock::take_board_waiting(std::time::Duration::from_secs(3))?
        .ok_or_else(|| {
            "the keyboard stayed busy for 3 s (an update, a backup or a restore, or another ak820 command using it): try again when it's done"
                .to_string()
        })?;
    // Another account's update may be between its flash and its restore:
    // checked under the lock, so it can't begin between the look and the use.
    if let Some(why) = super::radio_lock::other_account_updating()? {
        return Err(why);
    }
    // An update that stopped unfinished, held or unreadable owns the board
    // even with nobody holding the lock.
    let root = super::daemon::state_dir().join("firmware");
    let blockers = crate::firmware::txn::blockers(&root)?;
    if let Some((id, why)) = blockers.first() {
        return Err(format!("the firmware update {id} in {} is unfinished ({why}): settle it in AK820 Agent first", root.display()));
    }
    Ok(lock)
}

/// The one keyboard on USB: its handle, the location that handle was opened
/// at, and its build token, all from the same handle.
fn the_keyboard() -> Result<(String, device::Device, u32), String> {
    use crate::firmware::pipeline::Board;
    let n = device::listed().len();
    if n != 1 {
        return Err(format!("exactly one keyboard on USB, please: found {n}"));
    }
    let dev = device::open_board().map_err(|e| e.to_string())?;
    let location = dev.location()?;
    let token = crate::firmware::pipeline::read_token(&dev)?;
    Ok((location, dev, token))
}

fn local_stamp() -> String {
    crate::logfile::stamp(&super::host::SystemHost)
}

fn firmware_backup(dir: &str, flags: &[&str]) -> Result<(), String> {
    use crate::firmware::backup;
    no_agent_running(firmware_flags(flags, false)?.0)?;
    let _lock = board_lock()?;
    let (location, dev, token) = the_keyboard()?;
    let set = backup::take(&dev, &local_stamp(), token, &location)?;
    backup::publish(std::path::Path::new(dir), &set)?;
    println!("backed up build 0x{token:08x} at USB location {location} -> {dir}");
    println!("  keymap: {} layers, {} bytes; knob mapped on {} layers", set.keymap.layers, set.keymap.keymap.len(), set.keymap.encoders.len());
    println!("  lighting: {}", set.lighting);
    println!("  profiles: {}", set.set.profiles);
    Ok(())
}

/// How a restore ended short of whole: exit 3 (the macros didn't fit, as
/// `ak820keymap.py` exits) or 4 (the profiles or live settings weren't
/// restored, as `ak820profiles.py` exits; what's left is said).
enum Partial {
    MacrosSkipped,
    Profiles(String),
}

fn firmware_restore_main(dir: &str, flags: &[&str]) -> ExitCode {
    match firmware_restore(dir, flags) {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(Partial::MacrosSkipped)) => {
            eprintln!("partial: the macros didn't fit this firmware; they stay in {dir}");
            ExitCode::from(3)
        }
        Ok(Some(Partial::Profiles(why))) => {
            eprintln!("partial: {why}");
            ExitCode::from(4)
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn firmware_restore(dir: &str, flags: &[&str]) -> Result<Option<Partial>, String> {
    use crate::firmware::{backup, restore};
    let (anyway, any_port) = firmware_flags(flags, true)?;
    no_agent_running(anyway)?;
    let set = backup::read(std::path::Path::new(dir))?;
    let imported = backup::provenance(&set.set)? == backup::Provenance::Imported;
    let _lock = board_lock()?;
    let (location, dev, token) = the_keyboard()?;
    if location != set.set.location && !imported && !any_port {
        return Err(format!(
            "the set was taken at USB location {}, and the keyboard is at {location}: --any-port if it is the same keyboard on another port",
            set.set.location
        ));
    }
    println!("restoring {dir} (build {}) onto build 0x{token:08x} at USB location {location}", set.set.source_token);
    // Each attempt after the first on a fresh handle, opened after 4 s and
    // checked to be the same keyboard.
    let report = restore::restore_set(dev, &set, dir, |_| {
        std::thread::sleep(std::time::Duration::from_secs(4));
        match the_keyboard() {
            Ok((l, d, t)) if (l.as_str(), t) == (location.as_str(), token) => restore::Reopen::Opened(d),
            Ok((l, _, t)) => restore::Reopen::Abort(format!("the keyboard changed during the restore: now build 0x{t:08x} at {l}")),
            Err(e) => restore::Reopen::Spent(e),
        }
    })?;
    for l in &report.lines {
        println!("{l}");
    }
    Ok(report.partial.map(|p| match p {
        restore::Partial::MacrosSkipped => Partial::MacrosSkipped,
        restore::Partial::Profiles(why) => Partial::Profiles(why),
    }))
}

/// A signed firmware feed, checked as the agent checks it (the pinned update
/// key, the feed's consistency and the bundled table): the release script's
/// gate before it uploads one.
fn firmware_check_feed(feed: &str, sig: &str, key: &[u8; 32]) -> Result<(), String> {
    let bytes = std::fs::read(feed).map_err(|e| format!("{feed}: {e}"))?;
    let sig = std::fs::read_to_string(sig).map_err(|e| format!("{sig}: {e}"))?;
    let r = crate::firmware::feed::open(&bytes, sig.trim(), key)?;
    println!("{}: its signature verifies and it is consistent; {} build(s), {} history row(s)", r.tag, r.builds.len(), r.history.len());
    for b in &r.builds {
        println!("  {} {} {} bytes sha256 {}", b.flavor, b.token, b.length, b.sha256);
    }
    Ok(())
}

/// The owner's Cancel for update `id` (AK820 Agent's button): published
/// through the same exclusive decision as the agent's own, so exactly one of
/// Cancel and the erase wins. Exit 0 when Cancel won, 1 when the erase had.
fn firmware_cancel(id: &str) -> Result<(), String> {
    use crate::firmware::txn::{self, Decision};
    if !txn::valid_id(id) {
        return Err(format!("not an update ID: {id}"));
    }
    let root = super::daemon::state_dir().join("firmware");
    let dir = root.join(id);
    if !dir.is_dir() {
        // Not claimed yet: a request still waiting in the inbox is cancelled
        // by making its directory with the Cancel in it. The claim's
        // exclusive mkdir settles the race: if the agent's claim came first,
        // this is the ordinary Cancel below (F2's second verify, 7).
        // Answered already (busy, refused): that answer stands.
        if let Ok(said) = txn::read_regular(&root.join("requests").join(format!("{id}.refused"))) {
            return Err(format!("already answered: {}", said.trim()));
        }
        if !root.join("requests").join(format!("{id}.json")).is_file() {
            return Err(format!("no update {id}"));
        }
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                // Said by the one who made the directory: the owner's Cancel,
                // not an agent's claim that died before its journal.
                std::fs::write(dir.join(txn::OWNER_CANCEL), "ak820 firmware cancel\n").map_err(|e| format!("{}: {e}", dir.display()))?;
                txn::sync_dir(&dir)?;
                txn::sync_dir(&root)?;
                println!("cancelled before it started: nothing was opened");
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    match txn::decide(&dir, Decision::Cancel)? {
        Decision::Cancel => {
            // A busy answer the agent published meanwhile: the Cancel won
            // the request's claim, so its answer is the one that stands.
            let refused = root.join("requests").join(format!("{id}.refused"));
            if txn::read_journal(&dir).is_err() && refused.exists() {
                let tmp = root.join("requests").join(format!(".{id}.refused.cancel.tmp"));
                std::fs::write(&tmp, "cancelled before it started: nothing was opened\n")
                    .and_then(|_| std::fs::rename(&tmp, &refused))
                    .map_err(|e| format!("{}: {e}", refused.display()))?;
            }
            println!("cancelled: nothing will be erased");
            Ok(())
        }
        other => Err(format!("too late to cancel: the {} decision stands", other.word())),
    }
}

/// The updates on this machine, and how each stands.
fn firmware_status() -> Result<(), String> {
    use crate::firmware::txn;
    let root = super::daemon::state_dir().join("firmware");
    let Ok(entries) = std::fs::read_dir(&root) else {
        println!("no firmware updates in {}", root.display());
        return Ok(());
    };
    let mut ids: Vec<String> =
        entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| txn::valid_id(n)).collect();
    ids.sort();
    for id in ids {
        let dir = root.join(&id);
        match txn::classify(&dir)? {
            txn::State::Blocked(why) => println!("{id}: BLOCKS new updates: {why}"),
            s => println!("{id}: {}", match &s {
                txn::State::Finished(p) => format!("{p:?}"),
                txn::State::Unjournaled { .. } => "claimed, never journaled".into(),
                txn::State::BeforeDecision(t) | txn::State::AuthorizedNotStarted(t) | txn::State::Open(t) | txn::State::StoppedUnrecorded(t) => {
                    format!("{:?} (unfinished)", t.journal.phase)
                }
                txn::State::Blocked(_) => unreachable!(),
            }),
        }
        if let Ok(j) = txn::read_journal(&dir) {
            for n in &j.notes {
                println!("    {n}");
            }
        }
    }
    Ok(())
}

/// The update key, or in a debug build with `--test-key` the tests' own.
fn update_key(test_key: bool) -> Result<[u8; 32], String> {
    if test_key {
        #[cfg(debug_assertions)]
        {
            println!("  (a debug build's test key: not the release's)");
            return Ok(crate::firmware::feed::test_key::public());
        }
        #[cfg(not(debug_assertions))]
        return Err("--test-key is a debug build's only".into());
    }
    Ok(crate::firmware::feed::UPDATE_KEY)
}

/// Common flags: `--flasher PATH`, `--anyway`, `--test-key`; the rest back.
struct FwFlags {
    flasher: std::path::PathBuf,
    anyway: bool,
    key: [u8; 32],
    /// The F2 gate's forced checksum failure on this update's first attempt
    /// (debug builds only).
    test_flip: bool,
    rest: Vec<String>,
}

fn fw_flags(flags: &[&str], takes_value: &[&str]) -> Result<FwFlags, String> {
    let (mut flasher, mut anyway, mut test_key, mut test_flip, mut rest) = (None, false, false, false, Vec::new());
    let mut it = flags.iter();
    while let Some(f) = it.next() {
        match *f {
            "--flasher" => flasher = Some(it.next().ok_or("--flasher needs a path")?.to_string()),
            "--anyway" => anyway = true,
            "--test-key" => test_key = true,
            "--test-flip" if cfg!(debug_assertions) => test_flip = true,
            "--test-flip" => return Err("--test-flip is for debug builds only".into()),
            other => {
                rest.push(other.to_string());
                if takes_value.contains(&other) {
                    rest.push(it.next().ok_or(format!("{other} needs a value"))?.to_string());
                }
            }
        }
    }
    let flasher = match flasher {
        Some(f) => std::path::PathBuf::from(f),
        None => std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("sonixflasher"),
    };
    Ok(FwFlags { flasher, anyway, key: update_key(test_key)?, test_flip, rest })
}

/// Recovery under the held lock: what's unfinished is resumed from its
/// evidence (never reflashed), cleanup a crash cut short is done, and what
/// still stands is returned: (ID, why).
fn recover_cli(
    root: &std::path::Path,
    lock: &crate::firmware::txn::BoardLock,
    flasher: &std::path::Path,
    key: &[u8; 32],
) -> Result<Vec<(String, String)>, String> {
    use crate::firmware::{finish, txn};
    let say = |m: &str| println!("  {m}");
    let recovered = txn::recover(root, lock)?;
    let mut ended_badly = Vec::new();
    for mut t in recovered.open {
        println!("an update not finished: {} at {}", t.dir.display(), txn::phase_name(&t.journal.phase));
        // Another account sees it before its board I/O resumes.
        super::radio_lock::mark_update(&t.dir)?;
        let hw = super::fw_hw::MacHw {
            board: None,
            flasher: flasher.to_path_buf(),
            txn_dir: None,
            say: &say,
            prompt: String::new(),
            left: std::cell::Cell::new(true),
            test_flip: false,
        };
        let p = finish::finish(&mut t, &hw, key, None, true, &finish::Timing::default(), &mut |m| say(m))?;
        super::fw_agent::settle(&t.dir, flasher, &say);
        print_notes(&t.dir);
        println!("  -> {p:?}");
        // A restore that failed here ends the transaction (it's no blocker),
        // but it isn't done: reported with what stands.
        if let txn::Phase::Failed { at, why } = &p {
            ended_badly.push((t.journal.request.id.clone(), at.clone(), format!("failed at {at}: {why}")));
        } else if matches!(p, txn::Phase::Done) {
            if let Err(why) = partial_said(&t.dir) {
                ended_badly.push((t.journal.request.id.clone(), "restoring".into(), why));
            }
        }
    }
    super::fw_agent::settle_all(root, flasher, &say);
    let mut standing = txn::blockers(root)?;
    for (id, why) in &standing {
        // Retry advice only where the owner's retry would take it, by its own
        // checks (the others standing aside: each is advised on its own).
        match txn::read_journal(&root.join(id)) {
            Ok(j) => {
                let phase = txn::phase_name(&j.phase);
                match retry_takes(root, id, lock) {
                    Ok(_) => println!("standing: {id} at {phase} ({why}); `ak820 firmware retry {id}` once it can go on"),
                    Err(no) => println!("standing: {id} at {phase} ({why}); a retry won't take it: {no}"),
                }
            }
            Err(e) => println!("standing: {id}, its journal unreadable ({e}): {why}"),
        }
    }
    for (id, at, why) in &ended_badly {
        if at == "restoring" && retry_takes(root, id, lock).is_ok() {
            println!("ended unfinished: {id}, {why}; `ak820 firmware retry {id}` restores again");
        } else {
            println!("ended unfinished: {id}, {why}");
        }
    }
    standing.extend(ended_badly.into_iter().map(|(id, _, why)| (id, why)));
    Ok(standing)
}

/// The owner's retry as `firmware retry` judges it: recovery's checks, and
/// no other account's flash since (advice says only what a retry will do).
fn retry_takes(root: &std::path::Path, id: &str, lock: &crate::firmware::txn::BoardLock) -> Result<(), String> {
    let t = crate::firmware::txn::owner_retry(root, id, lock)?;
    match super::radio_lock::flashed_elsewhere_since(t.journal.first_run_ns())? {
        Some(uid) => Err(format!("another account (uid {uid}) has flashed the keyboard since")),
        None => Ok(()),
    }
}

/// A done update's exit: done but for the macros (never agreed to), or a
/// journal that can't be read to say, is not plain success.
fn partial_said(dir: &std::path::Path) -> Result<(), String> {
    match crate::firmware::txn::read_journal(dir) {
        Ok(j) if j.macros_partial() => Err("updated, but the macros weren't restored: they're in the update's backup (see the notes)".into()),
        Ok(_) => Ok(()),
        Err(e) => Err(format!("done, but its journal couldn't be read to confirm the restore: {e}")),
    }
}

fn print_notes(dir: &std::path::Path) {
    if let Ok(j) = crate::firmware::txn::read_journal(dir) {
        for n in &j.notes {
            println!("  note: {n}");
        }
    }
}

/// The exclusive guard for an update's commands, and the checks before it:
/// no agent running (or `--anyway`), no other account's unfinished update.
fn update_guard(anyway: bool) -> Result<crate::firmware::txn::BoardLock, String> {
    no_agent_running(anyway)?;
    let guard = super::radio_lock::take_board_waiting(std::time::Duration::from_secs(3))?
        .ok_or("the keyboard stayed busy for 3 s (an update, a backup or a restore, or another ak820 command using it)")?;
    // Under the lock, before any recovery I/O.
    if let Some(why) = super::radio_lock::other_account_updating()? {
        return Err(why);
    }
    Ok(crate::firmware::txn::BoardLock::held(guard))
}

/// Recovery alone, as the agent runs it at its start.
fn firmware_resume(flags: &[&str]) -> Result<(), String> {
    let f = fw_flags(flags, &[])?;
    if let Some(x) = f.rest.first() {
        return Err(format!("firmware resume: unknown flag {x}"));
    }
    let lock = update_guard(f.anyway)?;
    // Its run in the log whenever it ends (the busy rule).
    let _ran = super::fw_agent::RanGuard(format!("cli-{}", std::process::id()));
    let standing = recover_cli(&super::daemon::state_dir().join("firmware"), &lock, &f.flasher, &f.key)?;
    if standing.is_empty() {
        println!("nothing stands");
        Ok(())
    } else {
        Err(format!("{} update(s) still stand", standing.len()))
    }
}

/// The owner's retry of a held update (or Restore Again after a failed
/// restore): finished again from its evidence, never reflashed.
fn firmware_retry(flags: &[&str]) -> Result<(), String> {
    use crate::firmware::{finish, txn};
    let f = fw_flags(flags, &[])?;
    let [id] = f.rest.as_slice() else { return Err("firmware retry ID".into()) };
    if !txn::valid_id(id) {
        return Err(format!("not an update ID: {id}"));
    }
    let lock = update_guard(f.anyway)?;
    // Its run in the log whenever it ends (the busy rule).
    let _ran = super::fw_agent::RanGuard(format!("cli-{}", std::process::id()));
    let root = super::daemon::state_dir().join("firmware");
    let was_done = |r: &std::path::Path| txn::read_journal(&r.join(id)).is_ok_and(|j| matches!(j.phase, txn::Phase::Done));
    let done_before = was_done(&root);
    recover_cli(&root, &lock, &f.flasher, &f.key)?;
    // An interrupted run of this very update, finished by the recovery just
    // above: that is the retry's result, not an error (found on white 12-09,
    // a restore killed mid-way, then retried).
    if !done_before && was_done(&root) {
        println!("{id}: Done (finished by the recovery above; nothing left to retry)");
        drop(lock);
        return partial_said(&root.join(id));
    }
    // Checked under the lock as recovery judges it, marked for every
    // account, and only then reopened (F2's second verify, 6).
    let mut t = txn::owner_retry(&root, id, &lock)?;
    if let Some(uid) = super::radio_lock::flashed_elsewhere_since(t.journal.first_run_ns())? {
        return Err(format!(
            "another account (uid {uid}) has flashed the keyboard since: this update's backup is older than what's on it now, and isn't restored over it (it stays on disk)"
        ));
    }
    let dir = t.dir.clone();
    super::radio_lock::mark_update(&dir)?;
    t.retry_by_owner()?;
    let say = |m: &str| println!("  {m}");
    let hw = super::fw_hw::MacHw {
        board: None,
        flasher: f.flasher.clone(),
        txn_dir: None,
        say: &say,
        prompt: String::new(),
        left: std::cell::Cell::new(true),
        test_flip: false,
    };
    let p = finish::finish(&mut t, &hw, &f.key, None, true, &finish::Timing::default(), &mut |m| say(m))?;
    super::fw_agent::settle(&dir, &f.flasher, &say);
    print_notes(&dir);
    println!("{id}: {p:?}");
    drop(lock);
    if matches!(p, txn::Phase::Done) {
        partial_said(&dir)
    } else {
        Err(format!("the update stands at {p:?}"))
    }
}

/// The update end to end, from the terminal: the same core the agent runs.
fn firmware_update(flags: &[&str]) -> Result<(), String> {
    use crate::firmware::{finish, pipeline, txn};
    // This command's arrival, first of all: anything it does before the
    // lock (the feed, the flasher's version) can span another update's end
    // (F2's eleventh and twelfth verifies, 1).
    let arrived = txn::wall_ns();
    let f = fw_flags(flags, &["--feed", "--sig", "--image", "--flavor"])?;
    let (mut feed, mut sig, mut image, mut flavor, mut confirm) = (None, None, None, "daily".to_string(), false);
    let mut drop_macros = false;
    let mut it = f.rest.iter();
    while let Some(x) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| format!("{x} needs a value"));
        match x.as_str() {
            "--feed" => feed = Some(val()?),
            "--sig" => sig = Some(val()?),
            "--image" => image = Some(val()?),
            "--flavor" => flavor = val()?,
            "--confirm-unknown" => confirm = true,
            "--drop-macros" => drop_macros = true,
            other => return Err(format!("firmware update: unknown flag {other}")),
        }
    }
    let (Some(feed), Some(sig), Some(image)) = (feed, sig, image) else {
        return Err("firmware update needs --feed, --sig and --image".into());
    };
    let feed_bytes = std::fs::read(&feed).map_err(|e| format!("{feed}: {e}"))?;
    let sig_text = std::fs::read_to_string(&sig).map_err(|e| format!("{sig}: {e}"))?;
    let tag = serde_json::from_slice::<serde_json::Value>(&feed_bytes)
        .ok()
        .and_then(|v| v.get("tag")?.as_str().map(String::from))
        .ok_or("the feed names no tag")?;
    if !f.flasher.is_file() {
        return Err(format!("no flasher at {} (--flasher PATH)", f.flasher.display()));
    }
    super::fw_hw::flasher_runs(&f.flasher)?;

    // An update that ran since this command's arrival, even one ended by
    // the time the lock is had, makes it busy, as the agent's inbox does.
    // One exclusive guard from recovery to the restore's end, taken before
    // the board's handle is opened and declared before it, so it outlives it.
    let lock = update_guard(f.anyway)?;
    let root = super::daemon::state_dir().join("firmware");
    let say = |m: &str| println!("  {m}");
    let standing = recover_cli(&root, &lock, &f.flasher, &f.key)?;
    if !standing.is_empty() {
        return Err("earlier updates stand: settle them first".into());
    }
    // This command's own run, in the log whenever it ends: a second command
    // waiting on the lock sees it, journaled or not (F2's seventeenth
    // verify, 1).
    let _ran = super::fw_agent::RanGuard(format!("cli-update-{}", std::process::id()));
    if let Some(other) = txn::arrived_during(&root, "", arrived)?.or(txn::ran_since(&root, "", arrived)?) {
        return Err(format!("busy: update {other} ran while this one waited; nothing was opened (run it again if you still want it)"));
    }

    let (location, dev, token) = the_keyboard()?;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?;
    let now = since.as_secs();
    let id = format!("cli-{now}-{:09}", since.subsec_nanos());
    let image = std::fs::canonicalize(&image).map_err(|e| format!("{image}: {e}"))?;
    let req = txn::Request {
        id: id.clone(),
        source_token: format!("0x{token:08x}"),
        location: location.clone(),
        tag: tag.clone(),
        flavor,
        unknown_confirmed: confirm,
        macros_dropped_ok: drop_macros,
        // Ten minutes from the command's arrival, not from here: a sleep in
        // its preparation uses them up (F2's fifteenth verify, 2).
        expires: arrived / 1_000_000_000 + 600,
        image,
    };
    let stamp = local_stamp();
    let inp = pipeline::Inputs {
        root: &root,
        lock: &root.join("unused.lock"),
        feed: &feed_bytes,
        feed_sig: sig_text.trim(),
        now_unix: &txn::unix_now,
        arrived_ns: Some(arrived),
        saved: &stamp,
    };
    let hw = super::fw_hw::MacHw {
        board: Some(&dev),
        flasher: f.flasher.clone(),
        txn_dir: Some(root.join(&id)),
        say: &say,
        prompt: super::fw_hw::update_mode_prompt(crate::firmware::feed::tag_of(token, &feed_bytes, sig_text.trim(), &f.key).as_deref()),
        left: std::cell::Cell::new(false),
        test_flip: f.test_flip,
    };
    println!("updating build 0x{token:08x} at USB location {location} to {tag} ({id})");
    let dir = root.join(&id);
    super::radio_lock::mark_update(&dir)?;
    let outcome = pipeline::run_locked_keyed_pub(&dev, &hw, req, &inp, &lock, &f.key);
    let result = match outcome {
        Ok(pipeline::Outcome::HandedOff { attempt, authorized }) => {
            println!("  flashing ({})", attempt.display());
            let mut t = txn::Txn { dir: dir.clone(), journal: txn::read_journal(&dir)? };
            finish::finish(&mut t, &hw, &f.key, Some(&authorized), false, &finish::Timing::default(), &mut |m| say(m))
        }
        Ok(other) => Err(format!("not flashed: {other:?}")),
        Err(e) => Err(e),
    };
    if let Some(cancelled) = super::fw_agent::settle_own(&root, &dir, &lock, &f.flasher, &say) {
        return Err(cancelled);
    }
    print_notes(&dir);
    drop(dev);
    drop(lock);
    let p = result?;
    println!("{id}: {p:?}");
    println!("(the agent syncs the keyboard's clock when it next sees it)");
    if matches!(p, txn::Phase::Done) {
        partial_said(&dir)
    } else {
        Err(format!("the update ended {p:?}"))
    }
}

fn firmware_import(dir: &str, keymap: &str, lighting: &str, profiles: Option<&str>) -> Result<(), String> {
    use std::path::Path;
    let set = crate::firmware::backup::import(Path::new(dir), &local_stamp(), Path::new(keymap), Path::new(lighting), profiles.map(Path::new))?;
    println!("imported the Python tools' backups as {dir}: {} layers; lighting {}; profiles {}", set.keymap.layers, set.lighting, set.set.profiles);
    Ok(())
}

fn firmware_show(dir: &str) -> Result<(), String> {
    let set = crate::firmware::backup::read(std::path::Path::new(dir))?;
    println!("saved      : {}", set.set.saved);
    println!("build      : {} at USB location {}", set.set.source_token, set.set.location);
    println!("keymap     : {} layers, {} bytes, protocol 0x{:04X}", set.keymap.layers, set.keymap.keymap.len(), set.keymap.protocol);
    for (l, row) in set.keymap.encoders.iter().enumerate() {
        for (i, [ccw, cw]) in row.iter().enumerate() {
            println!("  layer {l} knob {i}: ccw 0x{ccw:04X}, cw 0x{cw:04X}");
        }
    }
    let used = set.keymap.macros.as_deref().map(|m| crate::firmware::keymap::macros_used(m).len()).unwrap_or(0);
    println!("macros     : {used} bytes used");
    println!("lighting   : {}", set.lighting);
    match &set.profiles {
        Some(p) => println!(
            "profiles   : format {}, {} saved, the switch on {}",
            p.format,
            crate::firmware::profiles::held(&p.block),
            p.switch.map(|s| s.name()).unwrap_or("an unknown side")
        ),
        None => println!("profiles   : {}", set.set.profiles),
    }
    Ok(())
}
