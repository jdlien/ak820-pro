use std::fs;
use std::process::ExitCode;
use std::time::Duration;

use crate::clock::transaction;
use crate::hid::{HidTransport, exchange::REQUEST_TIMEOUT};
use crate::proto::Channel;
use super::{device, locks, service, SystemHost};

pub fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("{e}"); ExitCode::FAILURE },
    }
}

fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["--version"] | ["version"] => println!("{}", crate::version_line("ak820")),
        ["list"] | ["list", "--json"] => {
            let mut devices = device::candidates(false).map_err(|e| e.to_string())?;
            devices.extend(device::candidates(true).map_err(|e| e.to_string())?);
            println!("{}", serde_json::to_string_pretty(&devices).map_err(|e| e.to_string())?);
        }
        ["receiver-admin", action] => super::receiver_admin::apply(action)?,
        ["gui"] => super::gui::run()?,
        ["install"] => { service::install()?; println!("AK820 Agent enabled at login."); },
        ["uninstall"] => { service::uninstall()?; println!("AK820 Agent disabled."); },
        ["status"] | ["status", "--json"] => {
            let file = super::state_dir().join("ak820-agent.status");
            let fields: std::collections::BTreeMap<_, _> = crate::status::read(&file).unwrap_or_default().into_iter().collect();
            let mut status = serde_json::to_value(fields).map_err(|e| e.to_string())?;
            status["service_active"] = service::active().into();
            status["linux"] = serde_json::json!({"version": crate::version_line("ak820"),
                "state_dir": super::state_dir(), "media_api": "MPRIS"});
            println!("{}", serde_json::to_string_pretty(&status).map_err(|e| e.to_string())?);
        }
        ["clock", "sync"] if service::active() => {
            fs::create_dir_all(super::state_dir()).map_err(|e| e.to_string())?;
            fs::write(super::state_dir().join("sync-request"), []).map_err(|e| e.to_string())?;
            println!("Clock sync requested from the background Agent.");
        }
        ["clock"] | ["clock", "sync"] => {
            let _clock = locks::take("clock.lock")?;
            let dev = board()?;
            let _ = dev.resynchronise(Duration::from_secs(1)).map_err(|e| e.to_string())?;
            if args.len() == 2 {
                let cache = crate::clock::cache::FileCache::at(crate::clock::cache::FileCache::default_path());
                let outcome = transaction::run(&dev, dev.outstanding(), &SystemHost, &cache, REQUEST_TIMEOUT, &mut Vec::new())
                    .map_err(|e| e.to_string())?;
                println!("{}", outcome.report());
            } else {
                let got = transaction::read_once(&dev, dev.outstanding(), &SystemHost, REQUEST_TIMEOUT).map_err(|e| e.to_string())?;
                println!("{}", crate::clock::read_lines(&got.board, got.sample.map(|s| (s.offset_ms, s.rtt_ms))));
            }
        }
        ["info"] => {
            let dev = board()?;
            let (info, _) = crate::flash::read_info(&dev).map_err(|e| e.to_string())?;
            println!("Flash JEDEC {:06x}, assets at {:06x}", info.jedec, info.asset_base);
        }
        ["health"] | ["health", "--json"] => {
            let dev = board()?;
            let reply = dev.request(Channel::Health, crate::health::GET6, &[], REQUEST_TIMEOUT).map_err(|e| e.to_string())?;
            let page = crate::health::Page6::decode(&reply.report).map_err(|e| e.to_string())?;
            println!("{}", crate::health::render_page6(&page));
        }
        ["lighting"] => println!("{}", crate::firmware::lighting::read(&board()?).map_err(|e| e.to_string())?),
        ["lighting", "save", "vivid-ripples"] => {
            crate::firmware::lighting::save_vivid_ripples(&board()?)?;
            println!("Vivid Rainbow Ripples saved to the keyboard.");
        }
        ["lighting", "brightness", value] => {
            let val: u8 = value.parse().map_err(|_| "Brightness must be 0–255")?;
            let dev = board()?;
            let mut lighting = crate::firmware::lighting::read(&dev).map_err(|e| e.to_string())?;
            lighting.val = val;
            println!("{:?}", crate::firmware::lighting::restore(&dev, &lighting).map_err(|e| e.to_string())?);
        }
        ["firmware", "backup", folder, flags @ ..] => crate::firmware::cli::firmware_backup(folder, flags)?,
        ["firmware", "restore", folder, flags @ ..] => {
            if crate::firmware::cli::firmware_restore_main(folder, flags) != ExitCode::SUCCESS {
                return Err("The keyboard settings restore needs attention. See the result above.".into());
            }
        }
        ["firmware", "identify"] => {
            use crate::firmware::pipeline::Board;
            let dev = board()?;
            let token = crate::firmware::pipeline::read_token(&dev)?;
            println!("{}", serde_json::json!({"source_token": format!("0x{token:08x}"), "location": dev.location()?}));
        }
        ["firmware", "check-feed", feed, signature] => crate::firmware::cli::firmware_check_feed(feed, signature, &crate::firmware::feed::UPDATE_KEY)?,
        ["firmware", "status"] => crate::firmware::cli::firmware_status()?,
        ["firmware", "update", flags @ ..] => crate::firmware::cli::firmware_update(flags)?,
        ["firmware", "resume", flags @ ..] => crate::firmware::cli::firmware_resume(flags)?,
        ["firmware", "cancel", id] => crate::firmware::cli::firmware_cancel(id)?,
        ["firmware", "retry", flags @ ..] => crate::firmware::cli::firmware_retry(flags)?,
        ["firmware", "show", folder] => crate::firmware::cli::firmware_show(folder)?,
        ["probe"] => println!("{}", super::media::probe()?),
        ["radio", "check"] | ["radio", "calibrate"] => {
            let _owner = locks::take("radio.lock")?;
            let dev = device::open_radio().map_err(|e| e.to_string())?;
            let now = std::time::Instant::now();
            let mut link = crate::raw81::link::Link::new(now, u64::from(std::process::id()));
            std::thread::sleep(crate::raw81::link::QUIET + Duration::from_millis(100));
            link.probe(&dev, &crate::raw81::link::SystemClock).map_err(|e| e.to_string())?;
            println!("The QMK keyboard answered over the 2.4 GHz receiver (session {:?}).", link.session());
            if args[1] == "calibrate" {
                let mut samples = Vec::new();
                for _ in 0..21 {
                    let start = std::time::Instant::now();
                    link.probe(&dev, &crate::raw81::link::SystemClock).map_err(|e| e.to_string())?;
                    samples.push(start.elapsed().as_secs_f64() * 1000.0);
                    std::thread::sleep(Duration::from_millis(25));
                }
                samples.sort_by(f64::total_cmp);
                if samples[10] > 200.0 { return Err("Receiver response is too slow to estimate its clock timing. Try again with the keyboard awake.".into()); }
                let latency = (samples[10] / 2.0).round() as i32;
                let timing = serde_json::json!({"method": "half of median health-probe round trip",
                    "samples": 21, "median_rtt_ms": samples[10], "min_rtt_ms": samples[0],
                    "max_rtt_ms": samples[20], "latency_ms": latency, "always_stepped": true});
                fs::create_dir_all(super::state_dir()).map_err(|e| e.to_string())?;
                let temporary = super::state_dir().join("radio-timing.json.tmp");
                fs::write(&temporary, serde_json::to_vec_pretty(&timing).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                fs::rename(temporary, super::state_dir().join("radio-timing.json")).map_err(|e| e.to_string())?;
                println!("{}", timing);
                println!("Clock timing estimated. Restart the Agent to enable receiver clock sync.");
            }
        }
        [] | ["help"] | ["--help"] => println!("AK820 Agent\n\nak820 gui\nak820 install | uninstall | status --json\nak820 list | info | health | probe\nak820 clock [sync]\nak820 lighting [save vivid-ripples | brightness 0–255]\nak820 firmware backup DIR"),
        _ => return Err("Unknown command. Run ak820 --help.".into()),
    }
    Ok(())
}

fn board() -> Result<device::Device, String> { device::open_board().map_err(|e| e.to_string()) }
