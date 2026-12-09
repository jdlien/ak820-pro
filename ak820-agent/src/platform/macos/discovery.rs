//! Which HID service is the board's raw-HID interface — decided from
//! IORegistry properties, with **nothing opened**.
//!
//! G-A, restated for macOS: the decision of which device to open is made from
//! properties read without opening. On Windows that is
//! `CM_Get_Device_Interface_ListW`. Here it is `IOServiceGetMatchingServices`
//! plus property reads.
//!
//! ⚠️ **Never `IOHIDManagerOpen`.** Apple documents it as opening every device
//! the manager matched, current and future, which is macOS's `hid_enumerate`
//! trap. Nothing in this file creates a manager.

use super::cf::{inherited, property, Cf, Io};
use super::sys::*;

const VID: i64 = crate::hid::VID as i64;
const PID: i64 = crate::hid::PID as i64;
const DONGLE_PID: i64 = crate::hid::DONGLE_PID as i64;
/// The board's Bluetooth keyboard, as macOS lists it (the lock-LED channel).
const BLE_PID: i64 = 0xFEFE;
const RAW_USAGE_PAGE: i64 = crate::hid::USAGE_PAGE as i64;
const RAW_USAGE: i64 = crate::hid::USAGE as i64;


/// One HID service, as read from the registry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Candidate {
    pub registry_id: u64,
    pub vid: Option<i64>,
    pub pid: Option<i64>,
    pub usage_page: Option<i64>,
    pub usage: Option<i64>,
    /// ⚠️ IOKit's sizes **exclude** the report id, unlike `HidP_GetCaps`'
    /// 33 on Windows (`hid/caps.rs:97-104`). Recorded to settle that.
    pub max_input: Option<i64>,
    pub max_output: Option<i64>,
    /// Per-port, for the clock seed's `cid`. The Python reads `locationID` out
    /// of `ioreg -p IOUSB`; this is the same registry, with no spawn.
    pub location_id: Option<i64>,
    pub product: Option<String>,
    pub transport: Option<String>,
}

impl Candidate {
    /// A human name for logs and errors: the registry entry, in hex.
    pub fn name(&self) -> String {
        format!("IOHIDDevice {:#x}", self.registry_id)
    }

    /// The macOS analogue of Windows' `caps::Identity::check`, decided from
    /// properties before opening. ⚠️ IOKit's report sizes **exclude** the
    /// report id, so the right answer here is 32, where `HidP_GetCaps` says 33
    /// (measured in S2).
    pub fn check_sizes(&self) -> Result<(), String> {
        let want = Some(crate::proto::REPORT_LEN as i64);
        if self.max_input != want || self.max_output != want {
            return Err(format!(
                "report sizes in {:?} out {:?}, expected {} each (IOKit excludes the report id)",
                self.max_input,
                self.max_output,
                crate::proto::REPORT_LEN
            ));
        }
        Ok(())
    }

    pub fn is_ours(&self) -> bool {
        self.is_raw_hid_of(PID)
    }

    /// The raw-HID collection (FF60/61) of this product: the board's, or the
    /// 2.4G dongle's, whose radio interface carries the same collection.
    fn is_raw_hid_of(&self, pid: i64) -> bool {
        self.vid == Some(VID)
            && self.pid == Some(pid)
            && self.usage_page == Some(RAW_USAGE_PAGE)
            && self.usage == Some(RAW_USAGE)
    }
}

/// What the choice came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    One(u64),
    Absent,
    /// More than one raw-HID interface of this VID/PID: more than one of these
    /// keyboards. Refuse rather than pick, as Windows does.
    Ambiguous(Vec<u64>),
}

/// Pure: which of these, if exactly one, is ours.
pub fn choose(candidates: &[Candidate]) -> Choice {
    choose_of(candidates, PID)
}

/// Pure: which of these, if exactly one, is the 2.4G dongle's radio
/// interface. More than one is more than one dongle: refused, as on Windows.
pub fn choose_radio(candidates: &[Candidate]) -> Choice {
    choose_of(candidates, DONGLE_PID)
}

fn choose_of(candidates: &[Candidate], pid: i64) -> Choice {
    let ours: Vec<u64> = candidates
        .iter()
        .filter(|c| c.is_raw_hid_of(pid))
        .map(|c| c.registry_id)
        .collect();
    match ours.as_slice() {
        [] => Choice::Absent,
        [one] => Choice::One(*one),
        _ => Choice::Ambiguous(ours),
    }
}

/// Every IOHIDDevice service with our VID/PID, properties read, nothing opened.
///
/// Matching narrows by VID/PID in the registry itself, so services of other
/// devices (the UPS, the Stream Deck) are never even returned to us.
pub fn list() -> Result<Vec<(Candidate, Io)>, String> {
    list_of(PID)
}

/// [`list`] for the 2.4G dongle (0C45:FDFD): its boot keyboard, its other
/// collections and its radio interface, nothing opened.
pub fn list_dongle() -> Result<Vec<(Candidate, Io)>, String> {
    list_of(DONGLE_PID)
}

/// [`list`] for the board's Bluetooth keyboard (0C45:FEFE), nothing opened:
/// the lock-LED channel's route (`lock_lights.rs`).
pub fn list_ble() -> Result<Vec<(Candidate, Io)>, String> {
    list_of(BLE_PID)
}

fn list_of(pid: i64) -> Result<Vec<(Candidate, Io)>, String> {
    unsafe {
        let matching = IOServiceMatching(c"IOHIDDevice".as_ptr());
        if matching.is_null() {
            return Err("IOServiceMatching(IOHIDDevice) returned NULL".into());
        }
        add_number(matching, "VendorID", VID);
        add_number(matching, "ProductID", pid);
        let mut iter: io_iterator_t = 0;
        // Consumes `matching`, success or not.
        let kr = IOServiceGetMatchingServices(0, matching as CFDictionaryRef, &mut iter);
        if kr != 0 {
            return Err(format!(
                "IOServiceGetMatchingServices: {}",
                ioreturn_name(kr)
            ));
        }
        let iter = Io(iter);
        let mut out = Vec::new();
        loop {
            let service = IOIteratorNext(iter.0);
            if service == 0 {
                break;
            }
            let service = Io(service);
            let mut registry_id = 0u64;
            IORegistryEntryGetRegistryEntryID(service.0, &mut registry_id);
            let num = |k: &str| property(service.0, k).and_then(|v| v.to_i64());
            let text = |k: &str| property(service.0, k).and_then(|v| v.to_string());
            let c = Candidate {
                registry_id,
                vid: num("VendorID"),
                pid: num("ProductID"),
                usage_page: num("PrimaryUsagePage"),
                usage: num("PrimaryUsage"),
                max_input: num("MaxInputReportSize"),
                max_output: num("MaxOutputReportSize"),
                location_id: num("LocationID")
                    .or_else(|| inherited(service.0, "locationID").and_then(|v| v.to_i64())),
                product: text("Product"),
                transport: text("Transport"),
            };
            out.push((c, service));
        }
        Ok(out)
    }
}

/// The `locationID` of every USB device with this VID and PID, from the
/// registry's IOUSBHostDevice entries: nothing opened, and no HID service
/// needed (update mode can be in IOUSB with no IOHID service, Tahoe's reason
/// for the flasher's libusb).
pub fn usb_locations(vid: i64, pid: i64) -> Result<Vec<i64>, String> {
    Ok(usb_devices(vid, pid)?.into_iter().map(|(l, _)| l).collect())
}

/// As [`usb_locations`], each with its registry entry's ID: a device that
/// leaves and comes back, even at the same port, gets a new one.
pub fn usb_devices(vid: i64, pid: i64) -> Result<Vec<(i64, u64)>, String> {
    unsafe {
        let matching = IOServiceMatching(c"IOUSBHostDevice".as_ptr());
        if matching.is_null() {
            return Err("IOServiceMatching(IOUSBHostDevice) returned NULL".into());
        }
        add_number(matching, "idVendor", vid);
        add_number(matching, "idProduct", pid);
        let mut iter: io_iterator_t = 0;
        // Consumes `matching`, success or not.
        let kr = IOServiceGetMatchingServices(0, matching as CFDictionaryRef, &mut iter);
        if kr != 0 {
            return Err(format!("IOServiceGetMatchingServices: {}", ioreturn_name(kr)));
        }
        let iter = Io(iter);
        let mut out = Vec::new();
        loop {
            let service = IOIteratorNext(iter.0);
            if service == 0 {
                break;
            }
            let service = Io(service);
            let mut registry_id = 0u64;
            let kr = IORegistryEntryGetRegistryEntryID(service.0, &mut registry_id);
            if kr != 0 || registry_id == 0 {
                return Err(format!("a {vid:04x}:{pid:04x} device's registry ID: {}", ioreturn_name(kr)));
            }
            match property(service.0, "locationID").and_then(|v| v.to_i64()) {
                Some(l) => out.push((l, registry_id)),
                None => return Err(format!("a {vid:04x}:{pid:04x} device with no locationID")),
            }
        }
        out.sort();
        Ok(out)
    }
}

extern "C" {
    fn CFNumberCreate(
        alloc: CFAllocatorRef,
        the_type: CFIndex,
        value_ptr: *const std::os::raw::c_void,
    ) -> CFNumberRef;
    fn CFDictionarySetValue(
        dict: CFMutableDictionaryRef,
        key: *const std::os::raw::c_void,
        value: *const std::os::raw::c_void,
    );
}

unsafe fn add_number(dict: CFMutableDictionaryRef, key: &str, value: i64) {
    let k = Cf::string(key);
    let v = Cf::owned(CFNumberCreate(
        kCFAllocatorDefault,
        kCFNumberSInt64Type,
        &value as *const i64 as *const _,
    ))
    .expect("CFNumberCreate");
    CFDictionarySetValue(dict, k.as_ptr(), v.as_ptr()); // the dictionary retains both
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: u64, page: i64, usage: i64) -> Candidate {
        Candidate {
            registry_id: id,
            vid: Some(VID),
            pid: Some(PID),
            usage_page: Some(page),
            usage: Some(usage),
            max_input: Some(32),
            max_output: Some(32),
            location_id: Some(0x0014_1400),
            product: Some("AK820 PRO".into()),
            transport: Some("USB".into()),
        }
    }

    /// The board's collections: keyboard, mouse, consumer, system, raw HID.
    #[test]
    fn exactly_the_raw_hid_collection_is_chosen() {
        let all = [
            c(1, 0x01, 0x06),
            c(2, 0x01, 0x02),
            c(3, 0x0C, 0x01),
            c(4, 0x01, 0x80),
            c(5, RAW_USAGE_PAGE, RAW_USAGE),
        ];
        assert_eq!(choose(&all), Choice::One(5));
    }

    #[test]
    fn a_second_board_is_refused_not_guessed() {
        let all = [
            c(5, RAW_USAGE_PAGE, RAW_USAGE),
            c(9, RAW_USAGE_PAGE, RAW_USAGE),
        ];
        assert_eq!(choose(&all), Choice::Ambiguous(vec![5, 9]));
    }

    #[test]
    fn report_sizes_are_checked_without_the_report_id() {
        assert!(c(5, RAW_USAGE_PAGE, RAW_USAGE).check_sizes().is_ok());
        let mut windows_sized = c(5, RAW_USAGE_PAGE, RAW_USAGE);
        windows_sized.max_input = Some(33);
        assert!(windows_sized.check_sizes().is_err(), "33 is the Windows figure, not IOKit's");
        let mut none = c(5, RAW_USAGE_PAGE, RAW_USAGE);
        none.max_output = None;
        assert!(none.check_sizes().is_err());
    }

    fn dongle(id: u64, page: i64, usage: i64) -> Candidate {
        Candidate { pid: Some(DONGLE_PID), product: Some("2.4G Wireless Receiver".into()), ..c(id, page, usage) }
    }

    /// The dongle's boot keyboard and its other collections are never the
    /// radio; the board's raw HID is not the dongle's, nor the other way.
    #[test]
    fn the_radio_is_the_dongles_raw_hid_collection_only() {
        let all = [dongle(1, 0x01, 0x06), dongle(2, 0x0C, 0x01), dongle(3, RAW_USAGE_PAGE, RAW_USAGE)];
        assert_eq!(choose_radio(&all), Choice::One(3));
        assert_eq!(choose(&all), Choice::Absent, "the dongle is not the board");
        assert_eq!(choose_radio(&[c(5, RAW_USAGE_PAGE, RAW_USAGE)]), Choice::Absent, "the board is not the dongle");
        assert_eq!(choose_radio(&[dongle(1, 0x01, 0x06)]), Choice::Absent);
    }

    #[test]
    fn a_second_dongle_is_refused_not_guessed() {
        let all = [dongle(3, RAW_USAGE_PAGE, RAW_USAGE), dongle(8, RAW_USAGE_PAGE, RAW_USAGE)];
        assert_eq!(choose_radio(&all), Choice::Ambiguous(vec![3, 8]));
    }

    #[test]
    fn a_right_page_wrong_usage_or_wrong_pid_is_not_ours() {
        let mut bootloader = c(7, RAW_USAGE_PAGE, RAW_USAGE);
        bootloader.pid = Some(0x7140);
        assert_eq!(
            choose(&[c(6, RAW_USAGE_PAGE, 0x62), bootloader]),
            Choice::Absent
        );
    }
}
