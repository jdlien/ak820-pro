//! Linux's Bluetooth output report feeds the existing lock-light sender.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::lockchan::frame::{LockLights, WriteError};

static DESKTOP: Mutex<Option<(Instant, Option<u64>, bool)>> = Mutex::new(None);

pub fn observe(idle_ms: Option<u64>, active: bool) {
    *DESKTOP.lock().unwrap() = Some((Instant::now(), idle_ms, active));
}

pub fn idle() -> Option<Duration> {
    let (at, millis, _) = (*DESKTOP.lock().unwrap())?;
    (at.elapsed() < Duration::from_secs(6)).then_some(Duration::from_millis(millis?) + at.elapsed())
}

fn active() -> bool {
    DESKTOP.lock().unwrap().as_ref().is_some_and(|(at, _, active)| *active && at.elapsed() < Duration::from_secs(6))
}

/// Validate that report 2 is precisely one byte of keyboard LEDs and padding.
/// The AK820's Bluetooth firmware uses this report for the P3 channel.
fn led_report(descriptor: &[u8]) -> bool {
    let (mut offset, mut id, mut size, mut count, mut page) = (0, 0, 0, 0, 0);
    let (mut bits, mut leds) = (0, false);
    while offset < descriptor.len() {
        let prefix = descriptor[offset];
        let len = [0, 1, 2, 4][(prefix & 3) as usize];
        if prefix == 0xfe || offset + 1 + len > descriptor.len() { return false; }
        let mut bytes = [0u8; 4];
        bytes[..len].copy_from_slice(&descriptor[offset + 1..offset + 1 + len]);
        let value = u32::from_le_bytes(bytes);
        match prefix & 0xfc {
            0x04 => page = value,
            0x74 => size = value,
            0x94 => count = value,
            0x84 => id = value,
            0x90 if id == 2 => {
                bits += size.saturating_mul(count);
                if value & 1 == 0 { leds |= page == 8 && size == 1 && count >= 3; }
            }
            _ => {},
        }
        offset += 1 + len;
    }
    leds && bits == 8
}

pub struct Lights {
    file: std::fs::File,
    physical: PathBuf,
    lock: Arc<super::locks::Lock>,
}

fn open() -> Result<Option<Lights>, String> {
    let mut choices = Vec::new();
    for entry in fs::read_dir("/sys/class/hidraw").map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let physical = entry.path().join("device");
        let Ok(uevent) = fs::read_to_string(physical.join("uevent")) else { continue; };
        if !uevent.lines().any(|l| l == "HID_ID=0005:00000C45:0000FEFE") { continue; }
        let descriptor = fs::read(physical.join("report_descriptor")).map_err(|e| e.to_string())?;
        if !led_report(&descriptor) { continue; }
        choices.push((PathBuf::from("/dev").join(entry.file_name()), fs::canonicalize(physical).map_err(|e| e.to_string())?));
    }
    let (path, physical) = match choices.as_slice() {
        [] => return Ok(None),
        [one] => one,
        _ => return Err("More than one AK820 Bluetooth keyboard is connected".into()),
    };
    let lock = Arc::new(super::locks::take("bluetooth-interface.lock")?);
    let file = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path).map_err(|e| format!("Bluetooth permissions for {}: {e}", path.display()))?;
    Ok(Some(Lights { file, physical: physical.clone(), lock }))
}

impl LockLights for Lights {
    fn profile(&self) -> crate::lockchan::Profile { crate::lockchan::Profile::P3 }
    fn spacing(&self) -> Duration { Duration::from_millis(12) }
    // The kernel completion is our current anchor estimate. Mark every frame
    // STEPPED so unmeasured Bluetooth delay cannot train the board's rate trim.
    fn clock_latency_ms(&self) -> Option<i32> { Some(0) }
    fn clock_latency_estimated(&self) -> bool { true }
    fn user(&mut self) -> Option<u8> {
        if !active() { return None; }
        let mut masks = Vec::new();
        for entry in fs::read_dir(self.physical.join("input")).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let root = PathBuf::from("/sys/class/leds");
            let mut mask = 0;
            for (suffix, bit) in [("numlock", 1), ("capslock", 2), ("scrolllock", 4)] {
                let value = fs::read_to_string(root.join(format!("{name}::{suffix}/brightness"))).ok()?;
                if value.trim() != "0" { mask |= bit; }
            }
            masks.push(mask);
        }
        let first = *masks.first()?;
        masks.iter().all(|v| *v == first).then_some(first)
    }
    fn write(&mut self, leds: u8) -> Result<(), WriteError> {
        let mut file = self.file.try_clone().map_err(|e| WriteError::Failed(e.to_string()))?;
        let lock = self.lock.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let _lock = lock;
            let result = file.write(&[2, leds]);
            let _ = tx.send(result);
        });
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Ok(2)) => Ok(()),
            Ok(other) => Err(WriteError::Failed(format!("Bluetooth write: {other:?}"))),
            Err(_) => Err(WriteError::Stuck),
        }
    }
}

pub struct Linux { start: Instant }
impl Default for Linux { fn default() -> Self { Self { start: Instant::now() } } }
impl crate::lockchan::sender::Platform for Linux {
    type Lights = Lights;
    fn open(&mut self) -> Result<Option<Lights>, String> { open() }
    fn lock(&mut self) -> Result<Option<Box<dyn std::any::Any + Send>>, String> {
        match super::locks::take("lockchan.lock") {
            Ok(held) => Ok(Some(Box::new(held))),
            Err(e) if e.starts_with("Keyboard busy") => Ok(None),
            Err(e) => Err(e),
        }
    }
    fn input(&self) -> Option<(u32, u32)> {
        let now = self.start.elapsed().as_millis() as u32;
        Some((now.wrapping_sub(idle()?.as_millis() as u32), now))
    }
    fn wall_ms_at(&self, at: Instant) -> Option<i64> {
        <super::Native as crate::platform::Platform>::wall_ms_at(at)
    }
    fn local(&self, unix_s: i64) -> Option<crate::clock::host::LocalTime> {
        <super::Native as crate::platform::Platform>::local_time(unix_s)
    }
}
