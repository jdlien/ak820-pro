//! The app's own log, `%LOCALAPPDATA%\ak820pro\ak820-app.log`, beside the
//! daemon's: what the switch, Repair, the hooks and the updater did.

pub fn path() -> std::path::PathBuf {
    ak820_agent::platform::windows::default_dir().join("ak820-app.log")
}

pub fn line(msg: &str) {
    let dir = ak820_agent::platform::windows::default_dir();
    let _ = std::fs::create_dir_all(&dir);
    ak820_agent::logfile::Log::at(&path()).line(msg);
}
