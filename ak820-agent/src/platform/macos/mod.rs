//! macOS: being built, phase by phase (plans/AK820-AGENT-CROSSPLATFORM-PLAN.md).
//!
//! Phase 0 gave the crate a macOS half that compiles, so every platform-neutral
//! test runs natively on the Mac. Phase 1 adds the transport, from spike S2:
//! registry discovery that opens nothing, and IOKit with one device object per
//! board arrival. Phase 3 adds the media source, from spikes S1 and S1b, and
//! the daemon runs now-playing on it. The clock (Phase 2) comes next.

mod cf;
pub mod cli;
pub mod daemon;
pub mod device;
pub mod discovery;
pub use crate::firmware::agent as fw_agent;
pub mod fw_hw;
pub mod fw_plat;
pub mod host;
pub mod install;
pub mod instance;
pub mod launchd;
pub mod lock_lights;
pub mod media;
pub mod process;
pub mod radio_lock;
pub mod update_nudge;
mod runloop;
pub mod stop;
mod sys;

use std::time::Duration;

pub use cli::main as cli_main;
pub use daemon::main as daemon_main;
pub use host::SystemHost;

use crate::hid;
use crate::logfile::Log;

/// The daemon's view of macOS.
pub struct Native;

impl crate::platform::Platform for Native {
    fn clock_sync_requested() -> bool { crate::studio::sync_requested() }
    type Device = device::Device;
    type Media = media::MediaRemoteSource;
    type Host = SystemHost;

    const MEDIA_API: &'static str = "MediaRemote";

    fn host() -> SystemHost {
        SystemHost
    }

    fn open_board() -> Result<device::Device, hid::Error> {
        device::open_board()
    }

    /// The board's services from the IORegistry, opening nothing.
    fn listed() -> Vec<String> {
        device::listed()
    }

    fn open_radio() -> Result<device::Device, hid::Error> {
        device::open_radio()
    }

    /// SIGTERM (launchd's bootout) or SIGINT taken (`stop.rs`).
    fn stop_requested() -> bool {
        stop::requested()
    }

    /// The lock-LED channel's sender, on a thread of its own: P3 over the
    /// board's BLE keyboard (`lock_lights.rs`).
    fn spawn_lockchan() -> Option<Result<crate::lockchan::sender::Handle, String>> {
        Some(crate::lockchan::sender::spawn(lock_lights::Mac::default()))
    }

    fn input_monitoring() -> Option<&'static str> {
        Some(lock_lights::input_monitoring_word())
    }

    fn nudge_updater(state_dir: &std::path::Path) -> Option<String> {
        update_nudge::maybe(state_dir)
    }

    fn firmware_tick(st: &mut crate::status::Status, log: &crate::logfile::Log, lockchan_quiet: bool) -> crate::platform::FirmwareTick {
        fw_agent::tick(st, log, lockchan_quiet)
    }

    /// Measured on Buzz, 12-07: median 6.2 ms over 200 frames, p10-p90
    /// 2.5 ms, inside the spread rule (`history/radio-clock-latency-mac-20261207/`).
    fn radio_clock_latency_ms() -> Option<(i32, bool)> {
        Some((6, false))
    }

    fn wall_ms_at(at: std::time::Instant) -> Option<i64> {
        lock_lights::wall_ms_at(at)
    }

    fn local_time(unix_s: i64) -> Option<crate::clock::host::LocalTime> {
        use crate::clock::host::Host;
        Some(host::SystemHost.local(unix_s))
    }

    /// `app` when this executable is inside an app bundle (AK820 Agent.app's
    /// job), else `cli`.
    fn managed() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        let bundled = dir.file_name() == Some("MacOS".as_ref())
            && dir.parent().and_then(|c| c.file_name()) == Some("Contents".as_ref());
        Some(if bundled { "app" } else { "cli" }.into())
    }

    fn radio_lock() -> Result<Option<crate::platform::RadioGuard>, String> {
        radio_lock::try_take().map(|held| held.map(|l| Box::new(l) as crate::platform::RadioGuard))
    }

    /// The HID system's `HIDIdleTime`, as the lock-LED sender reads it.
    fn host_input() -> Option<crate::input::Reading> {
        lock_lights::idle().map(crate::input::Reading::Idle)
    }

    fn spawn_media(interval: Duration, log: &Log) -> Result<media::MediaRemoteSource, String> {
        let log = Log::at(log.path());
        media::MediaRemoteSource::spawn(
            media::Options { interval, applescript: true, dylib: media::dylib_path() },
            Box::new(move |line| log.line(&line)),
        )
    }
}
