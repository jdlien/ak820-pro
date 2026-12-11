//! AK820 Agent for Windows: the window app's library half, shared with the
//! release tool (the signed update manifest) and testable on its own.
#![cfg(windows)]

pub mod app;
pub mod dialog;
pub mod firmware;
pub mod fw_dialog;
pub mod fw_update;
pub use ak820_agent::settings_model as kb_settings;
pub mod log;
pub mod manifest;
pub mod model;
pub mod settings_window;
pub mod trust;
pub mod ui;
pub mod update;
