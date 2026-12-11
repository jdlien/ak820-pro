//! Linux uses the shared clock, media publisher and receiver protocol.
mod cli;
mod receiver_admin;
mod daemon;
pub mod device;
pub mod host;
pub mod locks;
mod media;
#[path = "../../../linux-app/src/mod.rs"]
mod gui;
mod lock_lights;
mod service;
pub mod fw_plat;
pub mod fw_hw;
pub mod update_locks;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use crate::clock::host::Host;

pub use cli::main as cli_main;
pub use daemon::main as daemon_main;
pub use host::SystemHost;

pub fn state_dir() -> PathBuf {
    let root = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from)
        .filter(|p| p.is_absolute()).unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
        });
    root.join("ak820-agent")
}

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) { STOP.store(true, Ordering::Relaxed); }

pub struct Native;

impl crate::platform::Platform for Native {
    type Device = device::Device;
    type Media = media::Mpris;
    type Host = SystemHost;
    const MEDIA_API: &'static str = "MPRIS";
    const POSITION_AS_OF_OBSERVATION: bool = true;

    fn host() -> Self::Host { SystemHost }
    fn open_board() -> Result<Self::Device, crate::hid::Error> { device::open_board() }
    fn listed() -> Vec<String> { device::listed() }
    fn open_radio() -> Result<Self::Device, crate::hid::Error> { device::open_radio() }
    fn radio_lock() -> Result<Option<crate::platform::RadioGuard>, String> {
        match locks::take("radio.lock") {
            Ok(held) => Ok(Some(Box::new(held))),
            Err(e) if e.starts_with("Keyboard busy") => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn spawn_media(interval: Duration, _log: &crate::logfile::Log) -> Result<Self::Media, String> {
        media::Mpris::spawn(interval)
    }
    fn stop_requested() -> bool { STOP.load(Ordering::Relaxed) }
    fn managed() -> Option<String> { Some("systemd".into()) }
    fn radio_clock_latency_ms() -> Option<(i32, bool)> {
        let bytes = std::fs::read(state_dir().join("radio-timing.json")).ok()?;
        let timing: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        let latency = timing.get("latency_ms")?.as_i64()?;
        // The Linux estimate uses half of the median round-trip time.
        // STEPPED prevents this estimate from training the firmware's rate trim.
        (0..=100).contains(&latency).then_some((latency as i32, true))
    }
    fn wall_ms_at(at: std::time::Instant) -> Option<i64> {
        let now = std::time::Instant::now();
        let delta = if at >= now { at.duration_since(now).as_secs_f64() }
            else { -now.duration_since(at).as_secs_f64() };
        Some(((SystemHost.now() + delta) * 1000.0).round() as i64)
    }
    fn local_time(unix_s: i64) -> Option<crate::clock::host::LocalTime> { Some(SystemHost.local(unix_s)) }
    fn host_input() -> Option<crate::input::Reading> {
        lock_lights::idle().map(crate::input::Reading::Idle)
    }
    fn spawn_lockchan() -> Option<Result<crate::lockchan::sender::Handle, String>> {
        Some(crate::lockchan::sender::spawn(lock_lights::Linux::default()))
    }
    fn clock_sync_requested() -> bool {
        std::fs::remove_file(state_dir().join("sync-request")).is_ok()
    }
    fn firmware_tick(st: &mut crate::status::Status, log: &crate::logfile::Log, quiet: bool) -> crate::platform::FirmwareTick {
        crate::firmware::agent::tick(st, log, quiet)
    }
}
