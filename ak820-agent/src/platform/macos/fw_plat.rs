//! What a firmware update needs from the Mac, for the shared code
//! (`crate::firmware::{hw, agent, cli}`), as `crate::platform::fw`. Windows'
//! `windows/fw_plat.rs` has the same names.

pub use super::daemon::state_dir;
pub use super::device::{listed, open_board, Device};
pub use super::discovery::{usb_devices, usb_locations};
pub use super::fw_hw::{
    awake_or_asleep, flasher_runs, liveness, reaped, reboot_only, spawn_writer, start_time, BOOTLOADER_PID, KEYBOARD_PID,
    KEYBOARD_VID, SONIX_VID,
};
pub use super::host::SystemHost;
pub use super::radio_lock::{
    clear_update, flashed_elsewhere_since, mark_update, marked_update, other_account_updating, record_flash,
    take_board_waiting, BoardLock,
};

/// A USB location as the registry gives it (`locationID`).
pub type Location = i64;

/// The app that carries the flasher, for the owner's words.
pub const APP_NAME: &str = "AK820 Agent.app";

/// The flasher, beside the agent and the CLI.
pub const FLASHER_EXE: &str = "sonixflasher";

/// Refuse beside a running agent: its traffic would interleave with a
/// backup's or a restore's. `--anyway` for a deliberately paused one.
pub fn no_agent_running(anyway: bool) -> Result<(), String> {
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
