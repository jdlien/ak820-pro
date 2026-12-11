use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

/// A kernel flock releases automatically when its last descriptor closes.
pub struct Lock(#[allow(dead_code)] File);

pub fn directory() -> PathBuf {
    PathBuf::from("/tmp/ak820-agent-locks")
}

pub fn take(name: &str) -> Result<Lock, String> {
    let root = directory();
    match fs::create_dir(&root) {
        Ok(()) => fs::set_permissions(&root, fs::Permissions::from_mode(0o1777)).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {},
        Err(e) => return Err(e.to_string()),
    }
    let dir = fs::symlink_metadata(&root).map_err(|e| e.to_string())?;
    if !dir.is_dir() || dir.permissions().mode() & 0o1777 != 0o1777 {
        return Err(format!("{} must be a shared directory with mode 1777", root.display()));
    }
    let path = root.join(name);
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .mode(0o666).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(format!("{} is not an ordinary lock file", path.display()));
    }
    if metadata.uid() == unsafe { libc::geteuid() } {
        fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).map_err(|e| e.to_string())?;
    }
    file.try_lock().map_err(|e| format!("Keyboard busy ({name}): {e}"))?;
    Ok(Lock(file))
}
