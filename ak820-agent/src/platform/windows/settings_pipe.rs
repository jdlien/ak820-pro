//! The settings window's named pipe (plans/SETTINGS-WINDOW-PLAN.md): Windows'
//! stand-in for the Mac's socket beside the status file, with the same trust.
//!
//! - **One per user and status folder:** `\\.\pipe\ak820pro-settings-<SID>-<h>`,
//!   `h` a hash of the socket's path under the folder's final path, so the
//!   agent and the app, each resolving the same folder, meet at one name, and
//!   two agents with two status folders don't share one, as two sockets
//!   don't.
//! - **This user only:** the pipe's owner is the user and its DACL grants the
//!   user alone (a 0600 socket's trust); remote clients are refused; a
//!   low-integrity process can't write to it (the default label).
//! - **The name never lapses while the agent runs:** the first instance is
//!   made with `FILE_FLAG_FIRST_PIPE_INSTANCE`, so a name already taken (an
//!   agent running, or another account first) refuses the start; and the next
//!   instance is made before a connected one is handed off, so no moment
//!   leaves the name free for another account to take.
//! - **The client checks before it writes:** the pipe's owner must be its own
//!   user, and it connects at identification level, so a pipe someone else
//!   made is never told a request and can't act as the client.
//!
//! Opens no device: the pipe, a token and the status folder's path only.

use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, READ_CONTROL, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED};

use super::identity;

/// The pipe that stands for the socket at `path` (`<status folder>\settings.sock`).
pub fn name(path: &Path) -> Result<String, String> {
    let dir = path.parent().ok_or_else(|| format!("{}: no folder", path.display()))?;
    let leaf = path.file_name().ok_or_else(|| format!("{}: no name", path.display()))?;
    let full = identity::final_path(dir)?.join(leaf);
    // FNV-1a over the path as the file system spells it, case folded as NTFS
    // compares: stable across runs and builds, which std's hasher isn't.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in full.to_string_lossy().to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Ok(format!(r"\\.\pipe\ak820pro-settings-{}-{h:016x}", identity::user_sid()?))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The pipe's security: owned by this user, and only this user let in.
struct Security {
    sd: PSECURITY_DESCRIPTOR,
    sa: SECURITY_ATTRIBUTES,
}

// The descriptor is LocalAlloc'd memory, read only, freed once at drop.
unsafe impl Send for Security {}

impl Security {
    /// `label`: an SDDL SACL part, empty but for the tests' low-integrity impostor.
    fn new(label: &str) -> Result<Security, String> {
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        let sid = identity::user_sid()?;
        let sddl = wide(&format!("O:{sid}D:P(A;;GA;;;{sid}){label}"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None) }
            .map_err(|e| format!("the pipe's security descriptor: {e}"))?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        Ok(Security { sd, sa })
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        unsafe { LocalFree(Some(HLOCAL(self.sd.0))) };
    }
}

/// One server instance, closed when dropped unless handed on as a `File`.
struct Instance(HANDLE);

unsafe impl Send for Instance {}

impl Instance {
    fn create(name: &[u16], sec: &Security, first: bool) -> Result<Instance, String> {
        let mode = if first { PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE } else { PIPE_ACCESS_DUPLEX };
        let h = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                Some(&sec.sa),
            )
        };
        if h.is_invalid() {
            let e = windows::core::Error::from_thread();
            return Err(if first {
                format!("the settings pipe: {e} (is another agent running for this account?)")
            } else {
                format!("the settings pipe's next instance: {e}")
            });
        }
        Ok(Instance(h))
    }

    /// Wait for a client. One that connected before the wait counts; one
    /// that came and went is an error, and the instance is reset for the next.
    fn accept(&self) -> Result<(), String> {
        match unsafe { ConnectNamedPipe(self.0, None) } {
            Ok(()) => Ok(()),
            Err(e) if e.code() == HRESULT::from_win32(ERROR_PIPE_CONNECTED.0) => Ok(()),
            Err(e) => {
                unsafe { DisconnectNamedPipe(self.0).ok() };
                Err(e.to_string())
            }
        }
    }

    /// Handed on: the `File` closes it.
    fn into_file(self) -> std::fs::File {
        let h = self.0;
        std::mem::forget(self);
        unsafe { std::fs::File::from_raw_handle(h.0) }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0).ok() };
    }
}

/// Serve the pipe for `path` on a thread of its own: each client on a thread
/// of its own too, given to `conn` as a synchronous `File` (a window that
/// stops reading never holds the listener). Fails at once if the name is
/// taken.
pub fn listen(path: &Path, conn: Arc<dyn Fn(std::fs::File) + Send + Sync>) -> Result<(), String> {
    listen_labelled(path, conn, "")
}

fn listen_labelled(path: &Path, conn: Arc<dyn Fn(std::fs::File) + Send + Sync>, label: &str) -> Result<(), String> {
    let name = wide(&name(path)?);
    let sec = Security::new(label)?;
    let first = Instance::create(&name, &sec, true)?;
    std::thread::Builder::new()
        .name("settings".into())
        .spawn(move || {
            let mut next = first;
            loop {
                if next.accept().is_err() {
                    // A client that closed before it was accepted: the
                    // instance is reset; a moment's pause so a persistent
                    // fault can't spin.
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                let ready = next;
                // The next instance first, while this one still holds the
                // name.
                let made = Instance::create(&name, &sec, false);
                let c = conn.clone();
                let file = ready.into_file();
                let _ = std::thread::Builder::new().name("settings-conn".into()).spawn(move || c(file));
                match made {
                    Ok(n) => next = n,
                    // Without an instance the name could lapse once this
                    // client is done, and a later one might be another
                    // account's: stop listening rather than make it again.
                    Err(_) => return,
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// A client's end, overlapped, so every read and write has a deadline.
pub struct Client {
    h: HANDLE,
    event: HANDLE,
    /// A cancel that never landed: the handle and its transfer are left to
    /// the kernel (see `device.rs`, `transfer`).
    stuck: bool,
}

impl Drop for Client {
    fn drop(&mut self) {
        if !self.stuck {
            unsafe {
                CloseHandle(self.h).ok();
                CloseHandle(self.event).ok();
            }
        }
    }
}

/// The agent's pipe for `path`, connected and checked: its owner is this
/// user. Waits up to `within` for a free instance.
pub fn connect(path: &Path, within: Duration) -> Result<Client, String> {
    const NOT_RUNNING: &str = "AK820 Agent's background agent isn't answering. Is it switched on?";
    let name = match name(path) {
        Ok(n) => wide(&n),
        // No status folder: the agent has never run for this account.
        Err(_) if !path.parent().is_some_and(Path::exists) => return Err(NOT_RUNNING.into()),
        Err(e) => return Err(e),
    };
    let deadline = Instant::now() + within;
    let h = loop {
        let r = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0 | READ_CONTROL.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | FILE_FLAGS_AND_ATTRIBUTES(SECURITY_SQOS_PRESENT.0 | SECURITY_IDENTIFICATION.0),
                None,
            )
        };
        match r {
            Ok(h) => break h,
            Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => return Err(NOT_RUNNING.into()),
            Err(e) if e.code() == HRESULT::from_win32(ERROR_PIPE_BUSY.0) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err("the agent's settings pipe is busy".into());
                }
                unsafe {
                    let _ = WaitNamedPipeW(PCWSTR(name.as_ptr()), left.as_millis().clamp(1, 60_000) as u32);
                }
            }
            Err(e) => return Err(format!("the agent's settings pipe: {e}")),
        }
    };
    let close = |why: String| {
        unsafe { CloseHandle(h).ok() };
        Err(why)
    };
    match identity::owned_by_current_user(h) {
        Ok(true) => {}
        Ok(false) => return close("the settings pipe isn't this account's agent's: not used".into()),
        Err(e) => return close(format!("the settings pipe's owner: {e}")),
    }
    // And made at medium integrity or above: a process confined to low has
    // this user's SID too, and could take the name while the agent is off.
    match identity::integrity_of(h) {
        Ok(level) if level >= 0x2000 => {}
        Ok(_) => return close("the settings pipe was made by a lower-integrity process, not the agent: not used".into()),
        Err(e) => return close(format!("the settings pipe's integrity: {e}")),
    }
    let event = match unsafe { CreateEventW(None, true, false, PCWSTR::null()) } {
        Ok(e) => e,
        Err(e) => return close(format!("an event: {e}")),
    };
    Ok(Client { h, event, stuck: false })
}

/// A transfer's buffer and `OVERLAPPED`, on the heap so a cancel that never
/// lands can be left to the kernel.
struct Transfer {
    ov: OVERLAPPED,
    buf: Vec<u8>,
}

impl Client {
    fn transfer(&mut self, write: Option<&[u8]>, deadline: Instant) -> Result<Vec<u8>, String> {
        if self.stuck {
            return Err("the settings pipe is stuck".into());
        }
        let mut t = Box::new(Transfer {
            ov: OVERLAPPED { hEvent: self.event, ..Default::default() },
            buf: write.map_or_else(|| vec![0u8; 4096], <[u8]>::to_vec),
        });
        unsafe { ResetEvent(self.event) }.map_err(|e| format!("an event: {e}"))?;
        let (ptr, len) = (t.buf.as_mut_ptr(), t.buf.len());
        let started = unsafe {
            if write.is_some() {
                WriteFile(self.h, Some(std::slice::from_raw_parts(ptr, len)), None, Some(&mut t.ov))
            } else {
                ReadFile(self.h, Some(std::slice::from_raw_parts_mut(ptr, len)), None, Some(&mut t.ov))
            }
        };
        if let Err(e) = started {
            if e.code() != HRESULT::from_win32(ERROR_IO_PENDING.0) {
                return Err(format!("the settings pipe: {e}"));
            }
        }
        let wait = deadline.saturating_duration_since(Instant::now()).as_millis().min(u128::from(u32::MAX - 1)) as u32;
        let mut moved = 0u32;
        unsafe {
            if WaitForSingleObject(self.event, wait) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(self.h, Some(&t.ov));
                return match GetOverlappedResultEx(self.h, &t.ov, &mut moved, 1000, false) {
                    Ok(()) => {
                        t.buf.truncate(moved as usize);
                        Ok(t.buf)
                    }
                    Err(e) if e.code() == HRESULT::from_win32(ERROR_OPERATION_ABORTED.0) => {
                        Err("the agent didn't answer in time".into())
                    }
                    Err(e) if e.code() == HRESULT::from_win32(WAIT_TIMEOUT.0) => {
                        self.stuck = true;
                        Box::leak(t);
                        Err("the agent didn't answer in time".into())
                    }
                    Err(e) => Err(format!("the settings pipe: {e}")),
                };
            }
            GetOverlappedResult(self.h, &t.ov, &mut moved, true).map_err(|e| format!("the settings pipe: {e}"))?;
        }
        t.buf.truncate(moved as usize);
        Ok(t.buf)
    }

    /// One line out and one line back (without its newline), by `deadline`.
    pub fn exchange(&mut self, line: &str, deadline: Instant) -> Result<String, String> {
        let out = format!("{line}\n");
        let mut sent = 0;
        while sent < out.len() {
            let n = self.transfer(Some(&out.as_bytes()[sent..]), deadline)?.len();
            if n == 0 {
                return Err("the request couldn't be sent".into());
            }
            sent += n;
        }
        let mut answer = Vec::new();
        loop {
            let got = self.transfer(None, deadline)?;
            if got.is_empty() {
                return Err("the agent closed the pipe without answering".into());
            }
            answer.extend_from_slice(&got);
            if let Some(end) = answer.iter().position(|&b| b == b'\n') {
                answer.truncate(end);
                return String::from_utf8(answer).map_err(|_| "the agent's answer isn't text".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pipe labelled low, as a process confined to low integrity makes it,
    /// under the agent's name and owned by this user: the client refuses it
    /// before writing anything (codex, the settings window's Windows review,
    /// 3). The agent's own, unlabelled, passes.
    #[test]
    fn a_low_integrity_pipe_under_the_name_is_refused() {
        let dir = std::env::temp_dir().join(format!("ak820-pipe-low-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let low = dir.join("low.sock");
        let wrote = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = wrote.clone();
        listen_labelled(
            &low,
            Arc::new(move |f: std::fs::File| {
                use std::io::Read;
                let mut b = [0u8; 1];
                if (&f).read(&mut b).unwrap_or(0) > 0 {
                    seen.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }),
            "S:(ML;;NW;;;LW)",
        )
        .unwrap();
        let e = connect(&low, Duration::from_secs(2)).err().expect("refused");
        assert!(e.contains("lower-integrity"), "{e}");
        std::thread::sleep(Duration::from_millis(200));
        assert!(!wrote.load(std::sync::atomic::Ordering::SeqCst), "nothing written to it");
        // The agent's kind: accepted.
        let ok = dir.join("ok.sock");
        listen(&ok, Arc::new(|_f: std::fs::File| {})).unwrap();
        assert!(connect(&ok, Duration::from_secs(2)).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
