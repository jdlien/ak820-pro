use std::fs;
use std::path::PathBuf;
use std::process::Command;

pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"))
        .join("ak820-agent")
}

fn unit_path() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("systemd/user/ak820-agent.service")
}

pub fn systemctl(args: &[&str]) -> Result<(), String> {
    let result = Command::new("systemctl").arg("--user").args(args).output().map_err(|e| e.to_string())?;
    if !result.status.success() { return Err(String::from_utf8_lossy(&result.stderr).trim().to_string()); }
    Ok(())
}

pub fn active() -> bool {
    Command::new("systemctl").args(["--user", "is-active", "--quiet", "ak820-agent.service"])
        .status().is_ok_and(|s| s.success())
}

pub fn install() -> Result<(), String> {
    let cli = std::env::current_exe().map_err(|e| e.to_string())?;
    let daemon = cli.with_file_name("ak820-agent");
    if !daemon.is_file() { return Err(format!("{} must be installed beside ak820", daemon.display())); }
    // A packaged install already has a durable location. A source build gets
    // a per-user copy so cleaning target/ cannot break the login service.
    let installed = if cli.starts_with("/usr/") { cli.parent().unwrap().to_path_buf() } else {
        let bin = data_dir().join("bin");
        fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
        let flasher = cli.with_file_name(super::fw_plat::FLASHER_EXE);
        let mut files = vec![&cli, &daemon];
        if flasher.is_file() { files.push(&flasher); }
        for path in files {
            let target = bin.join(path.file_name().unwrap());
            if fs::canonicalize(path).ok() != fs::canonicalize(&target).ok() {
                let temporary = target.with_extension("new");
                fs::copy(path, &temporary).map_err(|e| e.to_string())?;
                fs::rename(temporary, target).map_err(|e| e.to_string())?;
            }
        }
        let app = data_dir().join("app");
        fs::create_dir_all(&app).map_err(|e| e.to_string())?;
        let icon = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packaging/windows/AK820Agent-256.png");
        if icon.is_file() { fs::copy(icon, app.join("ak820-agent.png")).map_err(|e| e.to_string())?; }
        bin
    };
    let icon = if installed.starts_with("/usr/") {
        PathBuf::from("/usr/share/icons/hicolor/256x256/apps/ak820-agent.png")
    } else { data_dir().join("app/ak820-agent.png") };
    // Replace a source-install launcher when switching to the system package.
    install_desktop(&installed.join("ak820"), &icon)?;
    let path = unit_path();
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let executable = installed.join("ak820-agent").display().to_string()
        .replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    if executable.contains(['\n', '\r']) { return Err("The installation path contains a newline".into()); }
    fs::write(&path, format!("[Unit]\nDescription=AK820 Agent clock and now playing\nAfter=graphical-session.target\n\n[Service]\nExecStart=\"{executable}\" --clock --radio --lockchan\nRestart=on-failure\nRestartSec=5\nTimeoutStopSec=20\nKillMode=control-group\n\n[Install]\nWantedBy=default.target\n")).map_err(|e| e.to_string())?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "ak820-agent.service"])?;
    systemctl(&["restart", "ak820-agent.service"])?;
    Ok(())
}

fn install_desktop(cli: &std::path::Path, icon: &std::path::Path) -> Result<(), String> {
    let applications = data_dir().parent().unwrap().join("applications");
    fs::create_dir_all(&applications).map_err(|e| e.to_string())?;
    let executable = cli.display().to_string().replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%");
    fs::write(applications.join("ak820-agent.desktop"), format!(
        "[Desktop Entry]\nType=Application\nName=AK820 Agent\nComment=Clock and now playing for the AJAZZ AK820 Pro\nExec=\"{executable}\" gui\nIcon={}\nTerminal=false\nCategories=Settings;HardwareSettings;\nKeywords=AJAZZ;AK820;QMK;Jackrabbit;keyboard;\nStartupWMClass=ak820\n", icon.display())).map_err(|e| e.to_string())
}

pub fn uninstall() -> Result<(), String> {
    systemctl(&["disable", "--now", "ak820-agent.service"])?;
    let path = unit_path();
    if path.exists() { fs::remove_file(&path).map_err(|e| e.to_string())?; }
    systemctl(&["daemon-reload"])
}
