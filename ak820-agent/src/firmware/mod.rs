//! Firmware updates from the agent (`plans/FIRMWARE-UPDATE-PLAN.md`).
//!
//! F1, the core: the backups and restores `flash.sh` makes with the Python
//! tools, ported with their formats unchanged, and (to come) the feed, the
//! journal, the writer lock and the handoff to the flasher. Nothing here
//! flashes yet.
//!
//! ⚠️ **This module writes to the board.** [`crate::via`] is read-only by
//! design (it can't express a set), and stays so: VIA's keymap, encoder and
//! macro writes live here, behind [`via_rw`], so a reader of `via.rs` can
//! still trust what it says about itself.

pub mod backup;
pub mod evidence;
pub mod feed;
pub mod finish;
pub mod keymap;
pub mod lighting;
pub mod pipeline;
pub mod profiles;
pub mod restore;
pub mod txn;
pub mod via_rw;

// The update itself, on a platform's own calls (`crate::platform::fw`).
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub mod agent;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub mod cli;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub mod hw;
