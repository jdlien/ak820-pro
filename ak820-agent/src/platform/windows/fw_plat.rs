//! What a firmware update needs from Windows, for the shared code
//! (`crate::firmware::{hw, agent, cli}`), as `crate::platform::fw`. The Mac's
//! `macos/fw_plat.rs` has the same names.

use std::path::PathBuf;

pub use super::device::{open_board, Device};
pub use super::fw_hw::{
    awake_or_asleep, flasher_runs, liveness, reaped, reboot_only, spawn_writer, start_time, usb_devices, usb_locations,
    BOOTLOADER_PID, FLASHER_EXE, KEYBOARD_PID, KEYBOARD_VID, SONIX_VID,
};
pub use super::host::SystemHost;
pub use super::radio_lock::{
    clear_update, flashed_elsewhere_since, mark_update, marked_update, other_account_updating, record_flash,
    take_board_waiting, BoardLock,
};

/// The app that carries the flasher, for the owner's words.
pub const APP_NAME: &str = "AK820 Agent";

/// A USB location as the device tree gives it (the first location path).
pub type Location = String;

/// `%LOCALAPPDATA%\ak820pro`: the agent's status file, its log, and its
/// `firmware\` beside them.
pub fn state_dir() -> PathBuf {
    super::default_dir()
}

/// The keyboards on USB, one per keyboard (its location), from the device
/// tree: nothing opened. Empty when the tree can't be read.
pub fn listed() -> Vec<String> {
    usb_locations(KEYBOARD_VID, KEYBOARD_PID).unwrap_or_default()
}

/// Refuse beside a running agent: its traffic would interleave with a
/// backup's, a restore's or an update's. Any `ak820-agent.exe` of this
/// account's counts, the app's or `ak820 install`'s; one whose owner can't
/// be read refuses too. `--anyway` for a deliberately paused one.
pub fn no_agent_running(anyway: bool) -> Result<(), String> {
    use super::identity::{snapshot, OpenError, Proc};
    let me = std::process::id();
    let mut running = Vec::new();
    for e in snapshot()? {
        if e.pid == me || !e.exe.eq_ignore_ascii_case(super::lifecycle::DAEMON_EXE) {
            continue;
        }
        match Proc::try_open(e.pid) {
            Ok(p) => match p.user_is_mine() {
                Ok(true) if !p.exited() => running.push(e.pid),
                Ok(_) => {}
                Err(why) if !p.exited() => return Err(format!("whether agent process {} is this account's: {why}", e.pid)),
                Err(_) => {}
            },
            Err(OpenError::Gone) => {}
            Err(why) => return Err(format!("whether agent process {} is this account's: {why}", e.pid)),
        }
    }
    if running.is_empty() || anyway {
        return Ok(());
    }
    Err(format!(
        "the agent is running (PID {}), and its traffic would interleave with this; switch it off in AK820 Agent first (or pause it and pass --anyway)",
        running.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
    ))
}
