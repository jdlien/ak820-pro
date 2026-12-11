//! hidraw discovery reads sysfs and opens only a verified AK820 interface.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use crate::hid::exchange::{Outstanding, Sent, Wire};
use crate::hid::{Error, HidTransport, OsError};
use super::locks;
pub const RAW_DESCRIPTOR: &[u8] = &[
    0x06, 0x60, 0xff, 0x09, 0x61, 0xa1, 0x01, 0x09, 0x62, 0x15, 0x00, 0x26, 0xff, 0x00, 0x95, 0x20,
    0x75, 0x08, 0x81, 0x02, 0x09, 0x63, 0x15, 0x00, 0x26, 0xff, 0x00, 0x95, 0x20, 0x75, 0x08, 0x91,
    0x02, 0xc0,
];


#[derive(Clone, Debug, serde::Serialize)]
pub struct Candidate {
    pub path: PathBuf,
    pub physical: PathBuf,
    pub identity: String,
    pub radio: bool,
}

pub fn candidates(radio: bool) -> Result<Vec<Candidate>, Error> {
    let root = fs::read_dir("/sys/class/hidraw").map_err(|e| Error::Discovery(e.to_string()))?;
    let identity = if radio { "HID_ID=0003:00000C45:0000FDFD" }
        else { "HID_ID=0003:00000C45:00008009" };
    let mut found = Vec::new();
    for entry in root {
        let entry = entry.map_err(|e| Error::Discovery(e.to_string()))?;
        let iface = entry.path().join("device");
        let Ok(event) = fs::read_to_string(iface.join("uevent")) else { continue; };
        if !event.lines().any(|line| line == identity) { continue; }
        let Ok(descriptor) = fs::read(iface.join("report_descriptor")) else { continue; };
        if descriptor != RAW_DESCRIPTOR { continue; }
        found.push(Candidate {
            path: PathBuf::from("/dev").join(entry.file_name()),
            physical: fs::canonicalize(&iface).map_err(|e| Error::Discovery(e.to_string()))?,
            identity: identity.to_string(), radio,
        });
    }
    found.sort_by(|a, b| a.physical.cmp(&b.physical));
    Ok(found)
}

pub fn listed() -> Vec<String> {
    candidates(false).unwrap_or_default().iter().map(|c| c.physical.display().to_string()).collect()
}
pub fn open_board() -> Result<Device, Error> { open(false) }
pub fn open_radio() -> Result<Device, Error> { open(true) }

pub struct Device {
    file: File,
    lock: Arc<locks::Lock>,
    share: Arc<super::update_locks::Share>,
    poisoned: AtomicBool,
    outstanding: Outstanding,
    pub candidate: Candidate,
}

fn open(radio: bool) -> Result<Device, Error> {
    let share = match super::update_locks::share_board() {
        super::update_locks::Share::Held(held) => Arc::new(super::update_locks::Share::Held(held)),
        super::update_locks::Share::Own => Arc::new(super::update_locks::Share::Own),
        super::update_locks::Share::Excluded => return Err(Error::Open { path: "AK820".into(), source: OsError::new(libc::EBUSY.into(), "A firmware operation owns the keyboard") }),
        super::update_locks::Share::Untried(why) => return Err(Error::Open { path: "AK820".into(), source: OsError::new(libc::EACCES.into(), why) }),
    };
    let all = candidates(radio)?;
    let chosen = match all.as_slice() {
        [] => return Err(Error::Absent),
        [one] => one.clone(),
        _ => return Err(Error::Ambiguous(all.iter().map(|c| c.path.display().to_string()).collect())),
    };
    let lock = locks::take(if radio { "radio-interface.lock" } else { "board.lock" })
        .map_err(|why| Error::Open { path: chosen.path.display().to_string(), source: OsError::new(libc::EBUSY.into(), why) })?;
    let before = fs::symlink_metadata(&chosen.path).map_err(|e| hid_error("stat", e))?;
    if !before.file_type().is_char_device() {
        return Err(Error::Incompatible { path: chosen.path.display().to_string(), why: "expected a character device".into() });
    }
    let file = OpenOptions::new().read(true).write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&chosen.path).map_err(|e| Error::Open {
            path: chosen.path.display().to_string(),
            source: OsError::new(e.raw_os_error().unwrap_or(0).into(), e.to_string()),
        })?;
    let opened = file.metadata().map_err(|e| hid_error("stat", e))?;
    let current = candidates(radio)?;
    if before.rdev() != opened.rdev() || before.ino() != opened.ino()
        || !current.iter().any(|c| c.path == chosen.path && c.physical == chosen.physical)
    {
        return Err(Error::Incompatible { path: chosen.path.display().to_string(), why: "keyboard changed while opening".into() });
    }
    Ok(Device { file, lock: Arc::new(lock), share, poisoned: AtomicBool::new(false),
        outstanding: Outstanding::new(), candidate: chosen })
}

fn hid_error(op: &'static str, e: io::Error) -> Error {
    Error::Io { op, source: OsError::new(e.raw_os_error().unwrap_or(0).into(), e.to_string()) }
}

impl HidTransport for Device {
    fn outstanding(&self) -> &Outstanding { &self.outstanding }
}
impl Wire for Device {
    fn write_report(&self, data: &[u8], timeout: Duration) -> Result<Sent, Error> {
        if self.poisoned.load(Ordering::Relaxed) { return Err(Error::Stuck); }
        // hidraw's O_NONBLOCK applies to reads. A write may still sleep in
        // the USB/Bluetooth driver. The worker owns its buffer and descriptor,
        // and keeps the device lock until the kernel retires the write.
        let mut file = self.file.try_clone().map_err(|e| hid_error("clone", e))?;
        let lock = self.lock.clone();
        let share = self.share.clone();
        let bytes = data.to_vec();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new().name("hid-write".into()).spawn(move || {
            let _held = lock;
            let _share = share;
            let result = loop {
                match file.write(&bytes) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    result => break result,
                }
            };
            let _ = tx.send((result, bytes.len()));
        }).map_err(|e| hid_error("start write", e))?;
        match rx.recv_timeout(timeout) {
            Ok((Ok(n), expected)) if n == expected => Ok(Sent::Yes),
            Ok((Ok(_), _)) => Err(hid_error("write", io::ErrorKind::WriteZero.into())),
            Ok((Err(e), _)) => Err(hid_error("write", e)),
            Err(_) => {
                self.poisoned.store(true, Ordering::Relaxed);
                Err(Error::Stuck)
            }
        }
    }

    fn read_report(&self, timeout: Duration) -> Result<Option<Vec<u8>>, Error> {
        if self.poisoned.load(Ordering::Relaxed) { return Err(Error::Stuck); }
        let deadline = Instant::now() + timeout;
        let mut data = [0; 64];
        loop {
            match (&self.file).read(&mut data) {
                Ok(0) => return Err(hid_error("read", io::ErrorKind::UnexpectedEof.into())),
                Ok(n) => return Ok(Some(data[..n].to_vec())),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                Err(e) => return Err(hid_error("read", e)),
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
        }
    }
}

impl crate::firmware::pipeline::Board for Device {
    fn location(&self) -> Result<String, String> {
        self.candidate.physical.ancestors().find(|p| p.join("busnum").is_file() && p.join("idVendor").is_file())
            .and_then(|p| p.file_name()).map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| "The keyboard's USB location could not be read".into())
    }
}
