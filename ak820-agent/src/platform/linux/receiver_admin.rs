//! Invoked by the system receiver unit after systemd authorizes the request.
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

const RULE: &str = "70-ak820-dongle-keepalive.rules";
const CHECK: &str = "/usr/libexec/ak820-dongle-fix/ak820-dongle-keepalive";

fn run(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{cmd:?}: {} {}", out.status, String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

fn receiver_nodes() -> Result<Vec<PathBuf>, String> {
    let mut nodes = Vec::new();
    for entry in fs::read_dir("/sys/class/hidraw").map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Ok(hid) = path.join("device").canonicalize() else { continue };
        let Some(usb) = hid.parent().and_then(Path::parent) else { continue };
        if fs::read_to_string(usb.join("idProduct")).is_ok_and(|id| id.trim() == "fdfd")
            && Command::new(CHECK).arg("check").arg(usb).output()
                .map_err(|e| e.to_string())?.status.success() {
            nodes.push(path);
        }
    }
    Ok(nodes)
}

pub fn apply(action: &str) -> Result<(), String> {
    let enable = match action {
        "enable" => true,
        "disable" => false,
        _ => return Err("Expected enable or disable".into()),
    };
    if !Path::new("/usr/lib/udev/rules.d").join(RULE).is_file() || !Path::new(CHECK).is_file() {
        return Err("Install the companion ak820-dongle-fix package first.".into());
    }
    let mask = Path::new("/etc/udev/rules.d").join(RULE);
    match fs::read_link(&mask) {
        Ok(target) if target == Path::new("/dev/null") => {
            if enable { fs::remove_file(&mask).map_err(|e| e.to_string())?; }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !enable { symlink("/dev/null", &mask).map_err(|e| e.to_string())?; }
        }
        _ => return Err(format!("Custom rule at {}. Inspect it before changing the receiver setting.", mask.display())),
    }
    run(Command::new("/usr/bin/udevadm").args(["control", "--reload-rules"]))?;
    for node in receiver_nodes()? {
        let unit = format!("ak820-dongle-keepalive@{}.service", node.file_name().unwrap().to_string_lossy());
        // On enable, restore the systemd device tag even if a previous udev
        // change event or a masked rule left this already-attached node untagged.
        if enable {
            run(Command::new("/usr/bin/udevadm").args(["trigger", "--action=add", "--settle"]).arg(&node))?;
        }
        // SYSTEMD_WANTS alone does not start a stopped service on an
        // already-active device. The companion checks the descriptors again.
        run(Command::new("/usr/bin/systemctl").arg(if enable { "start" } else { "stop" }).arg(&unit))?;
        if enable {
            run(Command::new("/usr/bin/systemctl").args(["is-active", "--quiet", &unit]))?;
        }
    }
    Ok(())
}
