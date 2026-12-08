//! One clock owner on the machine (plans/WINDOWS-INSTALLER-PLAN.md, "The
//! clock"): `Global\ak820pro-clock-owner`, taken **without waiting** by every
//! supported participant (a daemon with `--clock` for its life, `ak820 clock`
//! for its read, the revised Python timekeeper for its life) and held until
//! it exits. An existing name, or access denied (another account's holder),
//! means another participant, and the claimant refuses at once.
//!
//! Then, after taking it and before any RTC command, the **clock-entry
//! checks** for what the lock can't see: an `ak820ctl.exe` running, a Python
//! process whose command line names `ak820-timekeeper.py`, another
//! `ak820.exe` doing a `clock` read. Process inspection fails closed: a walk
//! that errors, or a candidate whose command line can't be read, is a
//! finding.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, HANDLE,
};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

use super::identity::{self, OpenError, Proc};

/// The lock's name, in the `Global\` namespace.
pub const CLOCK_OWNER: &str = "ak820pro-clock-owner";

fn global(name: &str) -> Vec<u16> {
    format!("Global\\{name}").encode_utf16().chain(std::iter::once(0)).collect()
}

/// Held for as long as this lives.
#[derive(Debug)]
pub struct ClockLock(HANDLE);

// A kernel handle, held for the process's life or a read's.
unsafe impl Send for ClockLock {}
unsafe impl Sync for ClockLock {}

impl Drop for ClockLock {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0).ok() };
    }
}

/// Take the lock, or say who has it.
pub fn take() -> Result<ClockLock, String> {
    take_named(CLOCK_OWNER)
}

pub(crate) fn take_named(name: &str) -> Result<ClockLock, String> {
    let w = global(name);
    match unsafe { CreateMutexW(None, true, PCWSTR(w.as_ptr())) } {
        Ok(h) => {
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe { CloseHandle(h).ok() };
                Err("another program holds the keyboard's clock (an AK820 agent, an `ak820 clock` read, or the Python timekeeper)".into())
            } else {
                Ok(ClockLock(h))
            }
        }
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => {
            Err("another account's program holds the keyboard's clock".into())
        }
        Err(e) => Err(format!("taking the clock lock: {e}")),
    }
}

/// Does a named `Global\` mutex exist (someone holds it)? Access denied
/// counts as yes: another account's holder.
pub fn mutex_exists(name: &str) -> Result<bool, String> {
    let w = global(name);
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(w.as_ptr())) } {
        Ok(h) => {
            unsafe { CloseHandle(h).ok() };
            Ok(true)
        }
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(false),
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(true),
        Err(e) => Err(format!("whether {name} is held: {e}")),
    }
}

/// Is the clock lock held by someone?
pub fn held() -> Result<bool, String> {
    mutex_exists(CLOCK_OWNER)
}

/// Does a command line run the Python timekeeper?
pub fn is_timekeeper(command_line: &str) -> bool {
    command_line.to_ascii_lowercase().contains("ak820-timekeeper.py")
}

/// Is an `ak820.exe` command line a `clock` read? Its first argument after
/// the program is `clock`.
pub fn is_clock_read(command_line: &str) -> bool {
    args_after_program(command_line).first().is_some_and(|a| a.eq_ignore_ascii_case("clock"))
}

/// The words after the program in a command line, split as the C runtime
/// does for the simple cases (quotes group, no escapes needed here).
pub fn args_after_program(cl: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in cl.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(cur);
    }
    words.into_iter().skip(1).collect()
}

/// The clock-entry checks, run after taking the lock. Each string is a
/// finding: a reason not to touch the clock now. `except` is a process to
/// leave out (the caller itself is always left out).
pub fn entry_checks() -> Vec<String> {
    let me = std::process::id();
    let list = match identity::snapshot() {
        Ok(l) => l,
        Err(e) => return vec![format!("could not list processes ({e})")],
    };
    let my_session = identity::session_of(me);
    let mut findings = Vec::new();
    for e in list.iter().filter(|e| e.pid != me) {
        let exe = e.exe.to_ascii_lowercase();
        if exe == "ak820ctl.exe" {
            findings.push(format!("ak820ctl.exe (pid {}) is talking to the clock", e.pid));
            continue;
        }
        let python = exe == "python.exe" || exe == "pythonw.exe" || exe == "py.exe" || exe == "pyw.exe";
        let cli = exe == "ak820.exe";
        if !python && !cli {
            continue;
        }
        // Another account's process is covered by the lock (revised) or not
        // at all (legacy, documented); but only a process proven to be
        // another account's, by its token or by running in another session,
        // is passed over. An elevated process of this user's that can't be
        // read is a finding (codex, the code's review, 3).
        let other_session = || identity::session_of(e.pid).zip(my_session).is_some_and(|(a, b)| a != b);
        let p = match Proc::try_open(e.pid) {
            Ok(p) => p,
            Err(OpenError::Gone) => continue,
            Err(_) if other_session() => continue,
            Err(err) => {
                findings.push(format!("could not open {} (pid {}) to read its command line ({err})", e.exe, e.pid));
                continue;
            }
        };
        match p.user_is_mine() {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) if p.exited() || other_session() => continue,
            Err(err) => {
                findings.push(format!("could not tell whose {} (pid {}) is ({err})", e.exe, e.pid));
                continue;
            }
        }
        let cl = match p.command_line() {
            Ok(cl) => cl,
            Err(_) if p.exited() => continue,
            Err(err) => {
                findings.push(format!("could not read {} (pid {})'s command line ({err})", e.exe, e.pid));
                continue;
            }
        };
        if python && is_timekeeper(&cl) {
            findings.push(format!("the Python timekeeper is running (pid {})", e.pid));
        } else if cli && is_clock_read(&cl) {
            findings.push(format!("another `ak820 clock` read is running (pid {})", e.pid));
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_is_held_once_and_released_on_drop() {
        let name = format!("ak820pro-test-clock-{}", std::process::id());
        let a = take_named(&name).unwrap();
        assert!(mutex_exists(&name).unwrap());
        assert!(take_named(&name).is_err());
        drop(a);
        assert!(!mutex_exists(&name).unwrap());
        take_named(&name).unwrap();
    }

    #[test]
    fn command_lines_are_recognised() {
        assert!(is_timekeeper("\"C:\\v\\pythonw.exe\" \"C:\\r\\hostagent\\ak820-timekeeper.py\" --log x"));
        assert!(!is_timekeeper("pythonw.exe nowplaying-windows.py"));
        assert!(is_clock_read("\"C:\\x\\ak820.exe\" clock --raw"));
        assert!(is_clock_read("ak820 CLOCK"));
        assert!(!is_clock_read("ak820.exe status"));
        assert!(!is_clock_read("\"C:\\clock dir\\ak820.exe\" status"));
        assert!(!is_clock_read("ak820.exe"));
        assert_eq!(args_after_program("\"C:\\a b\\x.exe\" one \"two three\"  four"), ["one", "two three", "four"]);
    }

    #[test]
    fn the_entry_checks_run() {
        // whatever runs on this machine, the walk itself must succeed
        for f in entry_checks() {
            assert!(!f.starts_with("could not list"), "{f}");
        }
    }
}
