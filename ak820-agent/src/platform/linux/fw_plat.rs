//! Linux bindings for the existing signed firmware update and recovery code.
use std::os::unix::fs::MetadataExt;

pub use super::state_dir;
pub use super::device::{listed, open_board, Device};
pub use super::host::SystemHost;
pub use super::fw_hw::{awake_or_asleep, flasher_runs, liveness, reaped, reboot_only,
    spawn_writer, start_time, BOOTLOADER_PID, KEYBOARD_PID, KEYBOARD_VID, SONIX_VID};
pub use super::update_locks::{clear_update, flashed_elsewhere_since, mark_update, marked_update,
    other_account_updating, record_flash, take_board_waiting, BoardLock};

pub type Location = String;
pub const APP_NAME: &str = "AK820 Agent";
pub const FLASHER_EXE: &str = "ak820-sonixflasher";

pub fn no_agent_running(anyway: bool) -> Result<(), String> {
    if super::service::active() && !anyway {
        return Err("Switch the Agent off before updating or restoring keyboard settings.".into());
    }
    Ok(())
}

pub fn usb_devices(vid: i64, pid: i64) -> Result<Vec<(Location, u64)>, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/sys/bus/usb/devices").map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let matches = |name: &str, want: i64| std::fs::read_to_string(path.join(name)).ok()
            .and_then(|s| i64::from_str_radix(s.trim(), 16).ok()) == Some(want);
        if matches("idVendor", vid) && matches("idProduct", pid) {
            let id = std::fs::metadata(&path).map_err(|e| e.to_string())?.ino();
            found.push((entry.file_name().to_string_lossy().into_owned(), id));
        }
    }
    found.sort();
    Ok(found)
}

pub fn usb_locations(vid: i64, pid: i64) -> Result<Vec<Location>, String> {
    Ok(usb_devices(vid, pid)?.into_iter().map(|(location, _)| location).collect())
}
