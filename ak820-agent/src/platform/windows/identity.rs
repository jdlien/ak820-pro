//! Who is ours (plans/WINDOWS-INSTALLER-PLAN.md, "Identity"): final paths,
//! the two install roots, the current user, and processes verified by what
//! they run rather than by a name another install could share.
//!
//! - **Final paths, one form:** opened and resolved by the file system
//!   (`GetFinalPathNameByHandleW`, normalised, DOS volume), the `\\?\`
//!   prefix stripped, a network path refused, compared component by
//!   component ignoring case (`CompareStringOrdinal`).
//! - **The roots:** `%LOCALAPPDATA%` from `SHGetKnownFolderPath`, plus
//!   `ak820pro\app` (the managed daemon's own copy) and `AK820Agent`
//!   (Velopack's install). A root that resolves somewhere else than it
//!   reads (a junction or symlink on the way) is refused.
//! - **A process is ours** when it opens with query, synchronise and
//!   terminate rights, its token's user is ours, and its image's final path
//!   is under one of the roots. The handle it was verified through is the
//!   one waited on and terminated, so a reused pid is never touched. A
//!   process of one of our names that can't be opened or identified is
//!   **unknown**, and callers refuse on unknown: nothing is killed on a
//!   guess.
//!
//! Opens no device: files, tokens and the process list only.

use std::ffi::OsStr;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_ACCESS_DENIED, ERROR_NO_MORE_FILES, HANDLE, HLOCAL,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{EqualSid, GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFinalPathNameByHandleW, FILE_FLAG_BACKUP_SEMANTICS, GETFINALPATHNAMEBYHANDLE_FLAGS, FILE_NAME_NORMALIZED,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, VOLUME_NAME_DOS,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};

pub(crate) fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

/// The final path of an existing file or directory, as the file system
/// resolves it: links followed, case and short names normalised, `\\?\`
/// stripped. A network path is refused: nothing of ours lives on one.
pub fn final_path(p: &Path) -> Result<PathBuf, String> {
    let w = wide(p.as_os_str());
    let h = unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            // directories open only with backup semantics
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
    }
    .map_err(|e| format!("{}: {e}", p.display()))?;
    let r = final_path_of(h).map_err(|e| format!("{}: {e}", p.display()));
    unsafe { CloseHandle(h).ok() };
    r
}

fn final_path_of(h: HANDLE) -> Result<PathBuf, String> {
    let mut buf = vec![0u16; 300];
    loop {
        let n = unsafe { GetFinalPathNameByHandleW(h, &mut buf, GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0)) } as usize;
        if n == 0 {
            return Err(format!("resolving its final path: {}", windows::core::Error::from_thread()));
        }
        if n < buf.len() {
            buf.truncate(n);
            break;
        }
        // too small: n is the size needed, terminator included
        buf.resize(n + 1, 0);
    }
    let s = String::from_utf16(&buf).map_err(|_| "its final path is not valid UTF-16".to_string())?;
    strip_verbatim(&s).map(PathBuf::from)
}

/// `\\?\C:\x` is `C:\x`; `\\?\UNC\server\share` is refused.
pub fn strip_verbatim(s: &str) -> Result<String, String> {
    if s.len() >= 8 && s[..8].eq_ignore_ascii_case("\\\\?\\UNC\\") {
        return Err(format!("{s} is on a network share"));
    }
    Ok(s.strip_prefix("\\\\?\\").unwrap_or(s).to_string())
}

/// Two path components equal, ignoring case as NTFS does (ordinal, not by
/// locale: `CompareStringOrdinal`).
fn same_component(a: &OsStr, b: &OsStr) -> bool {
    let a: Vec<u16> = a.encode_wide().collect();
    let b: Vec<u16> = b.encode_wide().collect();
    unsafe { CompareStringOrdinal(&a, &b, true) == CSTR_EQUAL }
}

fn parts(p: &Path) -> Vec<&OsStr> {
    p.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str())
        .collect()
}

/// Is `path` strictly inside `root`? Both should be final paths; compared
/// component by component, ignoring case.
pub fn is_under(path: &Path, root: &Path) -> bool {
    let (p, r) = (parts(path), parts(root));
    p.len() > r.len() && r.iter().zip(&p).all(|(a, b)| same_component(a, b))
}

/// Is this image the program `exe`, by its file name (or a copy of it kept
/// beside under a suffix, `ak820-agent.exe.old`)? A process found by its
/// name in a snapshot is opened by PID afterwards, and the PID may by then
/// be another program's under the same root (the flasher beside the agent,
/// Velopack's `Update.exe` beside the app): what's ended must be named so
/// itself (codex, F4's first round, 5).
pub fn named_like(image: &Path, exe: &str) -> bool {
    let Some(name) = image.file_name().and_then(|n| n.to_str()) else { return false };
    let (name, exe) = (name.to_ascii_lowercase(), exe.to_ascii_lowercase());
    name == exe || name.strip_prefix(&exe).is_some_and(|rest| rest.starts_with('.'))
}

/// Do two final paths name the same place?
pub fn same_path(a: &Path, b: &Path) -> bool {
    let (x, y) = (parts(a), parts(b));
    x.len() == y.len() && x.iter().zip(&y).all(|(a, b)| same_component(a, b))
}

/// `%LOCALAPPDATA%`, from the shell's known folder rather than the
/// environment (which any parent process may have set), resolved.
pub fn local_appdata() -> Result<PathBuf, String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let p: PWSTR = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }
        .map_err(|e| format!("the Local AppData folder: {e}"))?;
    let s = unsafe { p.to_string() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    let lexical = PathBuf::from(s.map_err(|_| "the Local AppData folder's name is not valid UTF-16".to_string())?);
    let resolved = final_path(&lexical)?;
    if !same_path(&lexical, &resolved) {
        return Err(format!(
            "{} resolves to {}: a link in the profile, which this refuses",
            lexical.display(),
            resolved.display()
        ));
    }
    Ok(resolved)
}

/// The managed daemon's own copy lives here.
pub const APP_DIR: &[&str] = &["ak820pro", "app"];
/// Velopack's install: `Update.exe`, `current\`, `packages\`.
pub const VELOPACK_DIR: &str = "AK820Agent";

/// The install roots, lexically under the resolved `%LOCALAPPDATA%`.
#[derive(Clone, Debug)]
pub struct Roots {
    pub local_appdata: PathBuf,
    /// `%LOCALAPPDATA%\ak820pro\app`
    pub app: PathBuf,
    /// `%LOCALAPPDATA%\AK820Agent`
    pub velopack: PathBuf,
}

impl Roots {
    pub fn get() -> Result<Roots, String> {
        let base = local_appdata()?;
        Ok(Roots::under(base))
    }

    pub fn under(base: PathBuf) -> Roots {
        let mut app = base.clone();
        for c in APP_DIR {
            app.push(c);
        }
        Roots { velopack: base.join(VELOPACK_DIR), app, local_appdata: base }
    }

    /// Refuse a root (or the part of it that exists) that resolves somewhere
    /// other than where it reads: a reparse point in a component.
    pub fn check(root: &Path) -> Result<(), String> {
        let mut p = root.to_path_buf();
        loop {
            if p.exists() {
                let f = final_path(&p)?;
                if !same_path(&p, &f) {
                    return Err(format!("{} resolves to {}: a link, which this refuses", p.display(), f.display()));
                }
                return Ok(());
            }
            if !p.pop() {
                return Ok(());
            }
        }
    }

    /// Is a resolved image path under one of the roots?
    pub fn holds(&self, image: &Path) -> bool {
        is_under(image, &self.app) || is_under(image, &self.velopack)
    }
}

// ---------------------------------------------------------------------------
// The current user
// ---------------------------------------------------------------------------

/// A token's user SID, copied out of the token's buffer.
struct TokenUserSid {
    buf: Vec<u64>, // u64 for the SID's alignment
}

impl TokenUserSid {
    fn of_token(token: HANDLE) -> Result<TokenUserSid, String> {
        let mut need = 0u32;
        let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut need) };
        if need == 0 {
            return Err(format!("the token's user: {}", windows::core::Error::from_thread()));
        }
        let mut buf = vec![0u64; (need as usize).div_ceil(8)];
        unsafe { GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), need, &mut need) }
            .map_err(|e| format!("the token's user: {e}"))?;
        Ok(TokenUserSid { buf })
    }

    fn sid(&self) -> PSID {
        let tu = self.buf.as_ptr() as *const TOKEN_USER;
        unsafe { (*tu).User.Sid }
    }
}

fn sid_string(sid: PSID) -> Result<String, String> {
    let mut s = PWSTR::null();
    unsafe { ConvertSidToStringSidW(sid, &mut s) }.map_err(|e| format!("the SID as text: {e}"))?;
    let out = unsafe { s.to_string() }.map_err(|_| "the SID is not valid UTF-16".to_string());
    unsafe { LocalFree(Some(HLOCAL(s.0 as *mut _))) };
    out
}

fn current_user_sid() -> Result<TokenUserSid, String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|e| format!("this process's token: {e}"))?;
    let r = TokenUserSid::of_token(token);
    unsafe { CloseHandle(token).ok() };
    r
}

/// The current user's SID as text (`S-1-5-21-...`): the per-user names
/// (tasks, the lifecycle mutex, the stop events) carry it.
pub fn user_sid() -> Result<String, String> {
    sid_string(current_user_sid()?.sid())
}

/// Is the kernel object behind `h` owned by the current user? The handle
/// needs `READ_CONTROL`. A named pipe's client asks before it writes: only
/// this user's own processes (or an administrator's) can make a pipe this
/// user owns, so a name another account made first is never told anything
/// (the settings pipe).
pub fn owned_by_current_user(h: HANDLE) -> Result<bool, String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows::Win32::Security::{OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
    let me = current_user_sid()?;
    let mut owner = PSID::default();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let r = unsafe {
        GetSecurityInfo(h, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut owner), None, None, None, Some(&mut sd))
    };
    if r != ERROR_SUCCESS {
        return Err(format!("its owner: {}", windows::core::Error::from_hresult(r.to_hresult())));
    }
    let same = !owner.is_invalid() && unsafe { EqualSid(owner, me.sid()) }.is_ok();
    unsafe { LocalFree(Some(HLOCAL(sd.0))) };
    Ok(same)
}

/// The kernel object's integrity: its mandatory label's level (0x1000 low,
/// 0x2000 medium, 0x3000 high), an object without a label being medium. A
/// process confined to low integrity still has this user's SID, so the owner
/// alone doesn't tell its named pipe from the agent's: its label does, since
/// what it makes is labelled low (codex, the settings window's Windows
/// review, 3). The handle needs `READ_CONTROL`.
pub fn integrity_of(h: HANDLE) -> Result<u32, String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows::Win32::Security::{
        GetAce, GetSidSubAuthority, GetSidSubAuthorityCount, ACE_HEADER, ACL, LABEL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, SYSTEM_MANDATORY_LABEL_ACE,
    };
    const MEDIUM: u32 = 0x2000;
    const LABEL_ACE: u8 = 0x11; // SYSTEM_MANDATORY_LABEL_ACE_TYPE
    let mut sacl: *mut ACL = std::ptr::null_mut();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    let r = unsafe { GetSecurityInfo(h, SE_KERNEL_OBJECT, LABEL_SECURITY_INFORMATION, None, None, None, Some(&mut sacl), Some(&mut sd)) };
    if r != ERROR_SUCCESS {
        return Err(format!("its integrity: {}", windows::core::Error::from_hresult(r.to_hresult())));
    }
    let mut level = MEDIUM;
    if !sacl.is_null() {
        for i in 0..u32::from(unsafe { (*sacl).AceCount }) {
            let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
            if unsafe { GetAce(sacl, i, &mut ace) }.is_err() || ace.is_null() {
                continue;
            }
            if unsafe { (*(ace as *const ACE_HEADER)).AceType } != LABEL_ACE {
                continue;
            }
            let label = ace as *const SYSTEM_MANDATORY_LABEL_ACE;
            let sid = PSID(unsafe { std::ptr::addr_of!((*label).SidStart) } as *mut _);
            let n = unsafe { *GetSidSubAuthorityCount(sid) };
            if n > 0 {
                level = unsafe { *GetSidSubAuthority(sid, u32::from(n) - 1) };
            }
            break;
        }
    }
    unsafe { LocalFree(Some(HLOCAL(sd.0))) };
    Ok(level)
}

/// Security attributes for a per-user named object: a protected DACL
/// granting this user and SYSTEM, no one else (the plan's "Identity": the
/// lifecycle mutex and the managed daemon's stop event).
pub struct UserOnly {
    sd: windows::Win32::Security::PSECURITY_DESCRIPTOR,
    pub sa: windows::Win32::Security::SECURITY_ATTRIBUTES,
}

impl UserOnly {
    pub fn new() -> Result<UserOnly, String> {
        use windows::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{})(A;;GA;;;SY)", user_sid()?).encode_utf16().chain(Some(0)).collect();
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None) }
            .map_err(|e| format!("a security descriptor: {e}"))?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        Ok(UserOnly { sd, sa })
    }
}

impl Drop for UserOnly {
    fn drop(&mut self) {
        unsafe { LocalFree(Some(HLOCAL(self.sd.0))) };
    }
}

// ---------------------------------------------------------------------------
// Processes
// ---------------------------------------------------------------------------

/// One entry of the process list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

/// The process list, failing closed: an error in the walk is an error, not
/// the end of the list (`ERROR_NO_MORE_FILES` alone ends it).
pub fn snapshot() -> Result<Vec<Entry>, String> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|e| format!("process snapshot: {e}"))?;
    let mut out = Vec::new();
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut r = unsafe { Process32FirstW(snap, &mut entry) };
    let result = loop {
        match r {
            Ok(()) => {
                let n = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                out.push(Entry {
                    pid: entry.th32ProcessID,
                    parent: entry.th32ParentProcessID,
                    exe: String::from_utf16_lossy(&entry.szExeFile[..n]),
                });
                r = unsafe { Process32NextW(snap, &mut entry) };
            }
            Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => break Ok(out),
            Err(e) => break Err(format!("walking the process list: {e}")),
        }
    };
    unsafe { CloseHandle(snap).ok() };
    result
}

/// A process opened to identify and wait on it: query and synchronise only
/// (codex, the code's review, 3: asking for termination up front made an
/// elevated process of the user's look like another account's). The handle
/// keeps the pid from being reused while it is held, so [`Proc::terminate`]
/// can ask for the termination right by pid and still reach this process.
pub struct Proc {
    pub pid: u32,
    handle: HANDLE,
}

// A kernel handle; used from one thread at a time.
unsafe impl Send for Proc {}

impl Drop for Proc {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle).ok() };
    }
}

/// Why a process couldn't be opened, typed (codex, 3: no matching on text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// It exited between the list and the open.
    Gone,
    /// Access denied: another account's, or protected.
    Denied,
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            OpenError::Gone => write!(f, "it exited"),
            OpenError::Denied => write!(f, "access denied"),
            OpenError::Other(e) => write!(f, "{e}"),
        }
    }
}

impl Proc {
    pub fn open(pid: u32) -> Result<Proc, String> {
        Proc::try_open(pid).map_err(|e| format!("opening process {pid}: {e}"))
    }

    pub fn try_open(pid: u32) -> Result<Proc, OpenError> {
        match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid) } {
            Ok(handle) => Ok(Proc { pid, handle }),
            Err(e) if e.code() == windows::Win32::Foundation::ERROR_INVALID_PARAMETER.to_hresult() => Err(OpenError::Gone),
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Err(OpenError::Denied),
            Err(e) => Err(OpenError::Other(e.to_string())),
        }
    }

    /// The session the process runs in (another account's process in
    /// another session is that account's).
    pub fn session(&self) -> Option<u32> {
        session_of(self.pid)
    }

    /// The image's path as the system reports it (not yet resolved).
    pub fn image(&self) -> Result<PathBuf, String> {
        let mut buf = vec![0u16; 1024];
        let mut n = buf.len() as u32;
        unsafe { QueryFullProcessImageNameW(self.handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n) }
            .map_err(|e| format!("process {}'s image: {e}", self.pid))?;
        buf.truncate(n as usize);
        Ok(PathBuf::from(std::ffi::OsString::from_wide(&buf)))
    }

    /// Is its token's user this process's user?
    pub fn user_is_mine(&self) -> Result<bool, String> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(self.handle, TOKEN_QUERY, &mut token) }
            .map_err(|e| format!("process {}'s token: {e}", self.pid))?;
        let theirs = TokenUserSid::of_token(token);
        unsafe { CloseHandle(token).ok() };
        let mine = current_user_sid()?;
        Ok(unsafe { EqualSid(theirs?.sid(), mine.sid()) }.is_ok())
    }

    /// Exited within `timeout`?
    pub fn wait(&self, timeout: Duration) -> bool {
        let ms = timeout.as_millis().min(u32::MAX as u128 - 1) as u32;
        unsafe { WaitForSingleObject(self.handle, ms) == WAIT_OBJECT_0 }
    }

    pub fn exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.handle, 0) != WAIT_TIMEOUT }
    }

    /// End it. The termination right is asked for now, by pid: safe, since
    /// this handle keeps the pid from being reused; and the new handle's
    /// process is checked to be this one by its creation time.
    pub fn terminate(&self) -> Result<(), String> {
        if self.exited() {
            return Ok(());
        }
        let h = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, self.pid) }
            .map_err(|e| format!("ending process {} (it may be elevated): {e}", self.pid))?;
        let same = created(h).is_some() && created(h) == created(self.handle);
        let r = if same {
            unsafe { TerminateProcess(h, 1) }.map_err(|e| format!("ending process {}: {e}", self.pid))
        } else {
            Err(format!("process {} isn't the one that was verified", self.pid))
        };
        unsafe { CloseHandle(h).ok() };
        r
    }

    /// When it started (100 ns ticks): a generation's identity.
    pub fn created(&self) -> Option<u64> {
        created(self.handle)
    }

    /// Its command line (`ProcessCommandLineInformation`, Windows 8.1 on,
    /// with the limited query right this handle has).
    pub fn command_line(&self) -> Result<String, String> {
        command_line(self.handle).map_err(|e| format!("process {}'s command line: {e}", self.pid))
    }
}

fn created(h: HANDLE) -> Option<u64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) }.ok()?;
    Some(((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64)
}

/// This process's creation time, in the units of [`Proc::created`]; the
/// pseudo-handle needs no closing.
pub fn own_created() -> Option<u64> {
    created(unsafe { windows::Win32::System::Threading::GetCurrentProcess() })
}

/// The system time now, in the units of [`Proc::created`].
pub fn now_filetime() -> u64 {
    let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

/// A process's session, or `None` when it can't be told.
pub fn session_of(pid: u32) -> Option<u32> {
    let mut s = 0u32;
    unsafe { windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut s) }.ok()?;
    Some(s)
}

fn command_line(h: HANDLE) -> Result<String, String> {
    use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
    use windows::Win32::Foundation::{STATUS_BUFFER_OVERFLOW, STATUS_BUFFER_TOO_SMALL, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};
    const PROCESS_COMMAND_LINE_INFORMATION: PROCESSINFOCLASS = PROCESSINFOCLASS(60);
    let mut buf = vec![0u64; 128];
    loop {
        let len = (buf.len() * 8) as u32;
        let mut ret = 0u32;
        let st = unsafe {
            NtQueryInformationProcess(h, PROCESS_COMMAND_LINE_INFORMATION, buf.as_mut_ptr() as *mut _, len, &mut ret)
        };
        if st == STATUS_INFO_LENGTH_MISMATCH || st == STATUS_BUFFER_TOO_SMALL || st == STATUS_BUFFER_OVERFLOW {
            if ret as usize <= buf.len() * 8 || buf.len() > 1 << 16 {
                return Err(format!("NTSTATUS 0x{:08X}", st.0));
            }
            buf.resize((ret as usize).div_ceil(8), 0);
            continue;
        }
        if st.is_err() {
            return Err(format!("NTSTATUS 0x{:08X}", st.0));
        }
        let us = unsafe { &*(buf.as_ptr() as *const UNICODE_STRING) };
        if us.Buffer.is_null() || us.Length == 0 {
            return Ok(String::new());
        }
        let chars = unsafe { std::slice::from_raw_parts(us.Buffer.0, us.Length as usize / 2) };
        return Ok(String::from_utf16_lossy(chars));
    }
}

/// What a process with one of our names turned out to be.
pub enum Verdict {
    /// Ours: the current user's, its image under a root. Its handle.
    Ours(Proc, PathBuf),
    /// Provably not ours: another image, or another user's.
    NotOurs,
    /// It couldn't be opened or identified. Callers refuse on this.
    Unknown(String),
}

/// Open and verify one process. A process that exited meanwhile is
/// `NotOurs` (it can't be acted on, and nothing of it remains to refuse).
pub fn classify(pid: u32, roots: &Roots) -> Verdict {
    let p = match Proc::try_open(pid) {
        Ok(p) => p,
        // gone between the snapshot and the open: nothing to act on
        Err(OpenError::Gone) => return Verdict::NotOurs,
        // nothing proves what it runs or whose it is: unknown, and callers
        // refuse (codex, 3)
        Err(e) => return Verdict::Unknown(format!("process {pid}: {e}")),
    };
    match p.user_is_mine() {
        Ok(true) => {}
        Ok(false) => return Verdict::NotOurs,
        Err(_) if p.exited() => return Verdict::NotOurs,
        Err(e) => return Verdict::Unknown(e),
    }
    let image = match p.image().and_then(|i| final_path(&i)) {
        Ok(i) => i,
        Err(e) => {
            if p.exited() {
                return Verdict::NotOurs;
            }
            return Verdict::Unknown(e);
        }
    };
    if roots.holds(&image) {
        Verdict::Ours(p, image)
    } else {
        Verdict::NotOurs
    }
}

/// Every running process with one of these image names, classified. The
/// current process is left out.
pub fn find(names: &[&str], roots: &Roots) -> Result<Vec<(Entry, Verdict)>, String> {
    let me = std::process::id();
    Ok(snapshot()?
        .into_iter()
        .filter(|e| e.pid != me && names.iter().any(|n| e.exe.eq_ignore_ascii_case(n)))
        .map(|e| {
            let v = classify(e.pid, roots);
            (e, v)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_prefixes_are_stripped_and_unc_refused() {
        assert_eq!(strip_verbatim("\\\\?\\C:\\Users\\x").unwrap(), "C:\\Users\\x");
        assert_eq!(strip_verbatim("C:\\Users\\x").unwrap(), "C:\\Users\\x");
        assert!(strip_verbatim("\\\\?\\UNC\\server\\share\\x").is_err());
        assert!(strip_verbatim("\\\\?\\unc\\server\\share\\x").is_err());
    }

    #[test]
    fn an_image_is_named_like_its_program_or_a_kept_copy_of_it() {
        let app = Path::new("C:\\Users\\jd\\AppData\\Local\\ak820pro\\app");
        assert!(named_like(&app.join("ak820-agent.exe"), "ak820-agent.exe"));
        assert!(named_like(&app.join("AK820-Agent.EXE"), "ak820-agent.exe"));
        assert!(named_like(&app.join("ak820-agent.exe.old"), "ak820-agent.exe"));
        assert!(!named_like(&app.join("sonixflasher.exe"), "ak820-agent.exe"), "the flasher beside it");
        assert!(!named_like(&app.join("ak820-agent.exex"), "ak820-agent.exe"));
        assert!(!named_like(Path::new("C:\\x\\Update.exe"), "AK820 Agent.exe"));
    }

    #[test]
    fn under_is_by_component_ignoring_case() {
        let root = Path::new("C:\\Users\\jd\\AppData\\Local\\AK820Agent");
        assert!(is_under(Path::new("C:\\users\\JD\\appdata\\local\\ak820agent\\current\\x.exe"), root));
        assert!(!is_under(root, root), "the root itself is not under it");
        assert!(!is_under(Path::new("C:\\Users\\jd\\AppData\\Local\\AK820AgentX\\x.exe"), root));
        assert!(!is_under(Path::new("C:\\Users\\jd\\AppData\\Local\\AK820"), root));
        assert!(!is_under(Path::new("D:\\Users\\jd\\AppData\\Local\\AK820Agent\\x.exe"), root));
    }

    #[test]
    fn the_roots_are_under_local_appdata() {
        let r = Roots::get().unwrap();
        assert!(r.app.ends_with("ak820pro\\app"), "{}", r.app.display());
        assert!(r.velopack.ends_with("AK820Agent"), "{}", r.velopack.display());
        Roots::check(&r.app).unwrap();
        Roots::check(&r.velopack).unwrap();
    }

    #[test]
    fn the_final_path_of_this_test_is_itself() {
        let me = std::env::current_exe().unwrap();
        let f = final_path(&me).unwrap();
        assert!(f.is_absolute());
        assert!(same_path(&final_path(&f).unwrap(), &f));
        assert!(!f.to_string_lossy().starts_with("\\\\?\\"));
        assert!(final_path(Path::new("C:\\ak820-no-such-file-4f2a")).is_err());
    }

    #[test]
    fn the_user_sid_is_text() {
        let s = user_sid().unwrap();
        assert!(s.starts_with("S-1-5-"), "{s}");
    }

    #[test]
    fn the_snapshot_has_this_process_and_its_command_line_reads() {
        let all = snapshot().unwrap();
        let me = std::process::id();
        assert!(all.iter().any(|e| e.pid == me));
        let p = Proc::open(me).unwrap();
        assert!(p.user_is_mine().unwrap());
        assert!(!p.exited());
        let cl = p.command_line().unwrap();
        let exe = std::env::current_exe().unwrap();
        let stem = exe.file_stem().unwrap().to_string_lossy().to_string();
        assert!(cl.contains(&stem), "{cl}");
        assert!(same_path(&final_path(&p.image().unwrap()).unwrap(), &final_path(&exe).unwrap()));
    }

    /// The test binary isn't under either root, so it is never ours.
    #[test]
    fn a_process_outside_the_roots_is_not_ours() {
        let roots = Roots::get().unwrap();
        assert!(matches!(classify(std::process::id(), &roots), Verdict::NotOurs));
    }
}
