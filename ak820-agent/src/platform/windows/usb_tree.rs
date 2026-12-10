//! USB devices through the device tree, for firmware updates (F4 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): the keyboard (`0C45:8009`) and its
//! update mode (`0C45:7140`) by USB location, each with an ID that changes at
//! every appearance. The Mac's registry look's twin. Every call reads the
//! Configuration Manager's records; none opens a device (CLAUDE.md: never
//! enumerate HID).
//!
//! - **The location** is the USB device node's first location path
//!   (`DEVPKEY_Device_LocationPaths`, `PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(3)`):
//!   the port, the same for the keyboard and its update mode.
//! - **The ID** is the node's last arrival time
//!   (`DEVPKEY_Device_LastArrivalDate`, a FILETIME): a device that leaves and
//!   comes back has a new one, as the Mac's registry entry ID is new.
//!
//! Our flasher fork finds the update-mode device the same way
//! (`win_devtree.c`), so both name it alike.

use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_Get_Device_Interface_PropertyW,
    CM_Get_Parent, CM_Locate_DevNodeW, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT,
    CM_LOCATE_DEVNODE_NORMAL, CR_BUFFER_SMALL, CR_NO_SUCH_DEVNODE, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_InstanceId, DEVPKEY_Device_LastArrivalDate, DEVPKEY_Device_LocationPaths, DEVPROPTYPE,
    DEVPROP_TYPE_FILETIME, DEVPROP_TYPE_STRING, DEVPROP_TYPE_STRING_LIST,
};
use windows::Win32::Foundation::DEVPROPKEY;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A NUL-separated list's strings.
fn split(buf: &[u16]) -> Vec<String> {
    buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// The USB enumerator's present device IDs.
fn usb_ids() -> Result<Vec<String>, String> {
    let filter = wide("USB");
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    // Sized and fetched again while it grows in between.
    for _ in 0..4 {
        let mut len = 0u32;
        let cr = unsafe { CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR(filter.as_ptr()), flags) };
        if cr != CR_SUCCESS {
            return Err(format!("the USB device list couldn't be sized (CONFIGRET {})", cr.0));
        }
        let mut buf = vec![0u16; len as usize + 2];
        let cr = unsafe { CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buf, flags) };
        if cr == CR_BUFFER_SMALL {
            continue;
        }
        if cr != CR_SUCCESS {
            return Err(format!("the USB device list couldn't be read (CONFIGRET {})", cr.0));
        }
        return Ok(split(&buf));
    }
    Err("the USB device list kept changing while it was read".into())
}

/// A device node by its instance ID: `None` only when it's gone (no such
/// node, the tree's own answer); a lookup that fails otherwise is an error,
/// never taken for a device that left, which could make an incomplete list
/// look like exactly one (codex, F4's first round).
fn locate(id: &str) -> Result<Option<u32>, String> {
    let w = wide(id);
    let mut inst = 0u32;
    match unsafe { CM_Locate_DevNodeW(&mut inst, PCWSTR(w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) } {
        CR_SUCCESS => Ok(Some(inst)),
        CR_NO_SUCH_DEVNODE => Ok(None),
        cr => Err(format!("{id}: its device node can't be looked up (CONFIGRET {})", cr.0)),
    }
}

/// A node's property, of type `want`, as raw bytes.
fn node_property(inst: u32, key: &DEVPROPKEY, want: DEVPROPTYPE) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let mut ty = DEVPROPTYPE::default();
    let _ = unsafe { CM_Get_DevNode_PropertyW(inst, key, &mut ty, None, &mut size, 0) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    let cr = unsafe { CM_Get_DevNode_PropertyW(inst, key, &mut ty, Some(buf.as_mut_ptr()), &mut size, 0) };
    (cr == CR_SUCCESS && ty == want).then(|| {
        buf.truncate(size as usize);
        buf
    })
}

fn utf16(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

/// A node's first location path.
fn first_location(inst: u32) -> Option<String> {
    node_property(inst, &DEVPKEY_Device_LocationPaths, DEVPROP_TYPE_STRING_LIST).and_then(|b| split(&utf16(&b)).into_iter().next())
}

/// A node's last arrival time (a FILETIME).
fn arrival(inst: u32) -> Option<u64> {
    let b = node_property(inst, &DEVPKEY_Device_LastArrivalDate, DEVPROP_TYPE_FILETIME)?;
    let b: [u8; 8] = b.get(..8)?.try_into().ok()?;
    Some(u64::from_le_bytes(b)).filter(|&t| t != 0)
}

/// `USB\VID_xxxx&PID_yyyy\`: the USB device itself. A composite device's
/// functions (`&MI_..`) don't match.
fn prefix(vid: u16, pid: u16) -> String {
    format!("USB\\VID_{vid:04X}&PID_{pid:04X}\\")
}

fn is_device(id: &str, vid: u16, pid: u16) -> bool {
    let p = prefix(vid, pid);
    id.len() > p.len() && id[..p.len()].eq_ignore_ascii_case(&p)
}

/// The present USB devices with this VID and PID: each one's location and
/// arrival time. A device whose location or arrival can't be read is an
/// error, never left out: it's still a device with that VID and PID.
pub fn usb_devices(vid: u16, pid: u16) -> Result<Vec<(String, u64)>, String> {
    let mut found = Vec::new();
    for id in usb_ids()? {
        if !is_device(&id, vid, pid) {
            continue;
        }
        // Gone between the list and now: not present.
        let Some(inst) = locate(&id)? else { continue };
        let loc = first_location(inst).ok_or_else(|| format!("{id}: its location can't be read"))?;
        let at = arrival(inst).ok_or_else(|| format!("{id}: its arrival time can't be read"))?;
        found.push((loc, at));
    }
    Ok(found)
}

/// The USB device behind a HID interface path (the board's open handle's):
/// its location, through the interface's node and its parents, up to the
/// node that is the USB device with this VID and PID.
pub fn location_of_interface(path: &str, vid: u16, pid: u16) -> Result<String, String> {
    device_of_interface(path, vid, pid).map(|(location, _)| location)
}

/// [`location_of_interface`], with that USB device's arrival time (its
/// registry entry, as [`usb_devices`] gives it): the identity of the very
/// device behind an open handle (codex, F4's third round, 1).
pub fn device_of_interface(path: &str, vid: u16, pid: u16) -> Result<(String, u64), String> {
    let w = wide(path);
    let mut size = 0u32;
    let mut ty = DEVPROPTYPE::default();
    let _ = unsafe { CM_Get_Device_Interface_PropertyW(PCWSTR(w.as_ptr()), &DEVPKEY_Device_InstanceId, &mut ty, None, &mut size, 0) };
    let mut buf = vec![0u8; size.max(2) as usize];
    let cr = unsafe { CM_Get_Device_Interface_PropertyW(PCWSTR(w.as_ptr()), &DEVPKEY_Device_InstanceId, &mut ty, Some(buf.as_mut_ptr()), &mut size, 0) };
    if cr != CR_SUCCESS || ty != DEVPROP_TYPE_STRING {
        return Err(format!("{path}: its device can't be found (CONFIGRET {})", cr.0));
    }
    let id = split(&utf16(&buf)).into_iter().next().ok_or_else(|| format!("{path}: no instance ID"))?;
    let mut node = locate(&id)?.ok_or_else(|| format!("{id}: not present"))?;
    for _ in 0..4 {
        let mut parent = 0u32;
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            break;
        }
        if instance_id(parent).is_some_and(|pid_| is_device(&pid_, vid, pid)) {
            let location = first_location(parent).ok_or_else(|| format!("{path}: its USB device's location can't be read"))?;
            let at = arrival(parent).ok_or_else(|| format!("{path}: its USB device's arrival time can't be read"))?;
            return Ok((location, at));
        }
        node = parent;
    }
    Err(format!("{path}: no USB device {vid:04X}:{pid:04X} above it"))
}

/// A node's instance ID.
fn instance_id(inst: u32) -> Option<String> {
    use windows::Win32::Devices::DeviceAndDriverInstallation::CM_Get_Device_IDW;
    let mut buf = vec![0u16; 512];
    let n = buf.len() - 1;
    let cr = unsafe { CM_Get_Device_IDW(inst, &mut buf[..n], 0) };
    (cr == CR_SUCCESS).then(|| split(&buf).into_iter().next()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_usb_device_itself_matches_never_its_functions() {
        assert!(is_device(r"USB\VID_0C45&PID_7140\5&2A3B&0&2", 0x0c45, 0x7140));
        assert!(is_device(r"usb\vid_0c45&pid_7140\x", 0x0c45, 0x7140), "IDs compare without case");
        assert!(!is_device(r"USB\VID_0C45&PID_8009&MI_01\6&1", 0x0c45, 0x8009), "a composite device's function");
        assert!(!is_device(r"USB\VID_0C45&PID_71400\x", 0x0c45, 0x7140));
        assert!(!is_device(r"USB\VID_0C45&PID_7140\", 0x0c45, 0x7140), "no instance part");
    }

    /// Reading the tree opens nothing and never fails for lack of a device.
    #[test]
    fn listing_a_vid_and_pid_that_isnt_there_is_empty() {
        assert_eq!(usb_devices(0x0c45, 0x7141).unwrap(), Vec::new());
    }

    /// Where the keyboard is on USB: the walk up from each of its HID
    /// interfaces reaches the very device the tree lists, its location and
    /// its arrival both (the identity a request names). Nothing opened.
    #[test]
    fn the_keyboards_interfaces_lead_to_its_location_and_arrival() {
        let (vid, pid) = (crate::hid::VID, crate::hid::PID);
        let devices = usb_devices(vid, pid).unwrap();
        let [listed] = devices.as_slice() else { return };
        let ifs = super::super::device::interfaces(vid, pid).unwrap();
        assert!(!ifs.is_empty());
        for i in &ifs {
            assert_eq!(&device_of_interface(i.path(), vid, pid).unwrap(), listed, "{}", i.path());
        }
    }

    /// Where a 2.4G dongle (a composite USB device) is plugged in: it's
    /// listed once, with a location and an arrival, and the walk up from
    /// any of its HID interfaces reaches the same location. Nothing opened.
    #[test]
    fn a_composite_devices_interfaces_lead_to_its_usb_location() {
        let (vid, pid) = (crate::hid::VID, super::super::path::DONGLE_PID);
        let devices = usb_devices(vid, pid).unwrap();
        let [(loc, at)] = devices.as_slice() else { return };
        assert!(loc.starts_with("PCIROOT(") || loc.starts_with("ACPI("), "{loc}");
        assert!(*at > 116_444_736_000_000_000, "a FILETIME after 1970");
        let ifs = super::super::device::interfaces(vid, pid).unwrap();
        assert!(!ifs.is_empty());
        for i in &ifs {
            assert_eq!(&location_of_interface(i.path(), vid, pid).unwrap(), loc, "{}", i.path());
        }
        assert!(location_of_interface(ifs[0].path(), vid, 0x7140).is_err(), "not another VID and PID's");
    }
}
