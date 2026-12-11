use std::sync::atomic::Ordering;
use std::time::Duration;

pub fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let dir = super::state_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut options = crate::agent::Options {
        interval: crate::media::INTERVAL,
        log: dir.join("ak820-agent.log"), status: dir.join("ak820-agent.status"),
        once: false, clock: false, radio: false, radio_only: false, lockchan: false,
    };
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--once" => options.once = true,
            "--clock" => options.clock = true,
            "--radio" => options.radio = true,
            "--lockchan" => options.lockchan = true,
            "--radio-only" => { options.radio_only = true; options.radio = true; },
            "--log" => options.log = args.next().ok_or("--log needs a path")?.into(),
            "--status" => options.status = args.next().ok_or("--status needs a path")?.into(),
            "--interval" => {
                let value: f64 = args.next().ok_or("--interval needs seconds")?.parse().map_err(|_| "Invalid interval")?;
                if !value.is_finite() || !(0.5..=3600.0).contains(&value) { return Err("Interval must be 0.5–3600 seconds".into()); }
                options.interval = Duration::from_secs_f64(value);
            }
            other => return Err(format!("Unknown argument {other}")),
        }
    }
    if options.lockchan && options.interval > crate::agent::LOCKCHAN_MAX_INTERVAL {
        return Err("Bluetooth needs a media interval of 5 seconds or less".into());
    }
    let _instance = super::locks::take("daemon.lock")?;
    let _clock = if options.clock { Some(super::locks::take("clock.lock")?) } else { None };
    super::STOP.store(false, Ordering::Relaxed);
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = super::stop as *const () as usize;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut()) != 0
            || libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut()) != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    crate::agent::run::<super::Native>(options)
}
