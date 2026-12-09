//! The radio's owner lock: one owner of the dongle per machine
//! (`plans/RAWHID-24G-DAEMON-PLAN.md`, R3-2).
//!
//! A byte-range lock on byte 0 of `%ProgramData%\ak820pro\raw81.lock`, a file
//! kept empty, taken without blocking. It is the lock `scripts/win_raw81_s2.py`
//! takes (`msvcrt.locking(.., LK_NBLCK, 1)` is `LockFile` on byte 0, and the
//! two conflict), so the daemon and a test run, or two users' daemons, cannot
//! interleave sessions. The kernel releases it when the handle closes,
//! including when the process dies: nothing is left behind to go stale.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_LOCK_VIOLATION, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFileInformationByHandle, LockFileEx, MoveFileExW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
    LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, OPEN_ALWAYS,
};
use windows::Win32::System::IO::OVERLAPPED;

/// Held until dropped.
pub struct RadioLock(HANDLE);

// A file handle may be closed from any thread; the lock-LED sender holds its
// own on its thread.
unsafe impl Send for RadioLock {}

impl Drop for RadioLock {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0).ok() };
    }
}

/// The lock file's path.
pub fn path() -> std::path::PathBuf {
    path_named("raw81.lock")
}

fn path_named(name: &str) -> std::path::PathBuf {
    std::env::var_os("ProgramData")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| r"C:\ProgramData".into())
        .join("ak820pro")
        .join(name)
}

/// Take it without blocking: `Ok(Some)` held, `Ok(None)` another owner holds
/// it, `Err` it could not be tried (the directory or file).
pub fn try_take() -> Result<Option<RadioLock>, String> {
    try_take_named("raw81.lock")
}

/// The same mechanism on another file: the lock-LED channel's owner lock,
/// `lockchan.lock` (plans/LOCK-LED-CHANNEL-PLAN.md, R3-3).
pub fn try_take_named(name: &str) -> Result<Option<RadioLock>, String> {
    let p = path_named(name);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let wide: Vec<u16> = p.as_os_str().encode_wide_nul();
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            // Read access is all LockFileEx needs, and all a second user is
            // given on a file another user created under ProgramData's
            // inherited ACL; the lock conflicts whatever each handle's
            // access (codex, daemon review, 7). Ours never writes it.
            GENERIC_READ.0,
            // Read and write sharing, for the Python, which opens it for
            // writing (and truncates it: harmless, the lock is on byte 0
            // whatever the length). No delete sharing: a held file must not
            // be renamable, which would let a second `raw81.lock` be locked
            // beside it (codex, 7).
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|e| format!("{}: {e}", p.display()))?;
    let lock = RadioLock(handle);
    let mut ov = OVERLAPPED::default();
    match unsafe { LockFileEx(handle, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, None, 1, 0, &mut ov) } {
        Ok(()) => Ok(Some(lock)),
        Err(e) if e.code() == ERROR_LOCK_VIOLATION.to_hresult() => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

// ---- The board lock (plans/FIRMWARE-UPDATE-PLAN.md, F4), the Mac's twin ----
//
// `board.lock` beside the radio's: an update, `ak820 firmware backup` and
// `restore` hold it exclusively; every other open of the board's USB handle
// holds a share for the handle's life (`device::open_board`). `board.wait`
// is a waiting writer's reservation: while it's held no new share is given,
// so the shares in progress drain and can't starve it. Byte-range locks on
// byte 0 (LockFileEx: shared, or exclusive), released by the kernel when the
// handle closes or the process dies.

/// The board lock's file.
pub fn board_path() -> PathBuf {
    path_named("board.lock")
}

/// The waiting writer's reservation, beside it.
pub fn board_wait_path() -> PathBuf {
    path_named("board.wait")
}

/// The board lock, held: while it lives, this process's own board opens go
/// ahead ([`Share::Own`]).
pub struct BoardLock {
    _lock: RadioLock,
}

static HOLDS_BOARD: AtomicBool = AtomicBool::new(false);

impl Drop for BoardLock {
    fn drop(&mut self) {
        HOLDS_BOARD.store(false, Ordering::SeqCst);
    }
}

/// The board lock, exclusively: refused while any other handle holds it,
/// exclusively or shared (an ordinary interaction in progress).
pub fn try_take_board() -> Result<Option<BoardLock>, String> {
    let taken = lock_file(&board_path(), true)?.map(|l| BoardLock { _lock: l });
    if taken.is_some() {
        HOLDS_BOARD.store(true, Ordering::SeqCst);
    }
    Ok(taken)
}

/// [`try_take_board`], reserving it first and waiting out the ordinary
/// interactions already in progress for up to `patience`. `Ok(None)` names
/// no culprit: an update, a backup, a restore, or an `ak820` command holding
/// the keyboard for longer.
pub fn take_board_waiting(patience: Duration) -> Result<Option<BoardLock>, String> {
    let until = Instant::now() + patience;
    let pause = || std::thread::sleep(Duration::from_millis(50));
    let _reserved = loop {
        if let Some(r) = lock_file(&board_wait_path(), true)? {
            break r;
        }
        if Instant::now() >= until {
            return Ok(None);
        }
        pause();
    };
    loop {
        if let Some(l) = try_take_board()? {
            return Ok(Some(l));
        }
        if Instant::now() >= until {
            return Ok(None);
        }
        pause();
    }
}

/// An ordinary interaction's share of the board lock, held for the life of
/// its handle.
pub struct BoardShare(#[allow(dead_code)] RadioLock);

pub enum Share {
    /// Held: keep it as long as the handle.
    Held(BoardShare),
    /// This process holds the board lock itself (a backup, a restore, an
    /// update): its own opens go ahead.
    Own,
    /// Another holds it exclusively, or waits to: stay off the board.
    Excluded,
    /// The lock can't be tried: stay off the board too, since another
    /// account's exclusive holder may see a lock this one can't.
    Untried(String),
}

pub fn share_board() -> Share {
    if HOLDS_BOARD.load(Ordering::SeqCst) {
        return Share::Own;
    }
    // A writer waiting: no new share. The reservation's share is held until
    // the board's is taken, so a writer reserving meanwhile waits for this
    // share rather than missing it.
    let _reservation = match lock_file(&board_wait_path(), false) {
        Ok(Some(r)) => r,
        Ok(None) => return Share::Excluded,
        Err(e) => return Share::Untried(e),
    };
    match lock_file(&board_path(), false) {
        Ok(Some(l)) => Share::Held(BoardShare(l)),
        Ok(None) => Share::Excluded,
        Err(e) => Share::Untried(e),
    }
}

/// The shared directory, only if it's a real directory: a link or a junction
/// in its place is refused, never followed.
fn shared_dir() -> Result<PathBuf, String> {
    let p = path_named("x");
    let dir = p.parent().expect("under ProgramData").to_path_buf();
    real_dir(&dir)?;
    Ok(dir)
}

/// `dir`, made if absent, only if it's a real directory.
fn real_dir(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let m = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if !m.is_dir() || m.file_type().is_symlink() {
        return Err(format!("{}: not a directory (a link or a file in its place): refused", dir.display()));
    }
    Ok(())
}

/// Lock byte 0 of `p` without waiting, shared or exclusive. The file is
/// opened (created if absent) for reading only, never through a reparse
/// point, and must be a regular file in a real directory. `Ok(None)`: held
/// by another handle.
fn lock_file(p: &std::path::Path, exclusive: bool) -> Result<Option<RadioLock>, String> {
    real_dir(p.parent().ok_or_else(|| format!("{}: no directory", p.display()))?)?;
    let wide: Vec<u16> = p.as_os_str().encode_wide_nul();
    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(|e| format!("{}: {e}", p.display()))?;
    let lock = RadioLock(handle);
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(handle, &mut info) }.map_err(|e| format!("{}: {e}", p.display()))?;
    if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return Err(format!("{}: not a regular file: refused", p.display()));
    }
    let mut flags = LOCKFILE_FAIL_IMMEDIATELY;
    if exclusive {
        flags |= LOCKFILE_EXCLUSIVE_LOCK;
    }
    let mut ov = OVERLAPPED::default();
    match unsafe { LockFileEx(handle, flags, None, 1, 0, &mut ov) } {
        Ok(()) => Ok(Some(lock)),
        Err(e) if e.code() == ERROR_LOCK_VIOLATION.to_hresult() => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

// ---- An update in progress, by account (the Mac's F2 review, 7) ----
//
// The board lock is machine-wide, but each account keeps its updates in its
// own %LOCALAPPDATA%. So an update marks itself beside the board lock, from
// its claim until it ends, and every account's update, backup and restore
// refuses while another account's marker stands. Named by the account's SID.

fn marker_dir() -> Result<PathBuf, String> {
    shared_dir()
}

fn sid() -> Result<String, String> {
    super::identity::user_sid()
}

/// `tmp` moved over `dst` with the move written through to the disk.
fn move_through(tmp: &std::path::Path, dst: &std::path::Path) -> Result<(), String> {
    let (t, d) = (tmp.as_os_str().encode_wide_nul(), dst.as_os_str().encode_wide_nul());
    unsafe { MoveFileExW(PCWSTR(t.as_ptr()), PCWSTR(d.as_ptr()), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| format!("{}: {e}", dst.display()))
}

/// `text` published at `dst` in the shared directory: a temporary created
/// only where nothing is (a leftover removed first, never written through),
/// flushed, moved into place written through.
fn publish(dir: &std::path::Path, dst: &std::path::Path, tmp_name: &str, text: &str) -> Result<(), String> {
    use std::io::Write;
    let tmp = dir.join(tmp_name);
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let written = f.write_all(text.as_bytes()).and_then(|_| f.sync_all());
    drop(f);
    if let Err(e) = written.map_err(|e| format!("{}: {e}", tmp.display())).and_then(|_| move_through(&tmp, dst)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// This account's last flash, machine-wide: `flashed-<SID>`, holding the
/// wall-clock ns its flasher started. Another account's Restore Again won't
/// put an older backup over it. Durable before the writer starts.
pub fn record_flash() -> Result<(), String> {
    let dir = marker_dir()?;
    let sid = sid()?;
    let p = dir.join(format!("flashed-{sid}"));
    publish(&dir, &p, &format!(".flashed-{sid}.tmp"), &format!("{}\n", crate::firmware::txn::wall_ns()))
}

/// Another account's flash since `since_ns`, by its record: its SID. A
/// record that can't be read is no proof otherwise.
pub fn flashed_elsewhere_since(since_ns: u64) -> Result<Option<String>, String> {
    let dir = marker_dir()?;
    let mine = sid()?;
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = e.file_name();
        let Some(who) = name.to_str().and_then(|n| n.strip_prefix("flashed-")) else { continue };
        if who.eq_ignore_ascii_case(&mine) {
            continue;
        }
        let text = crate::firmware::txn::read_regular(&e.path()).map_err(|err| format!("{}: {err}", e.path().display()))?;
        let at: u64 = text.trim().parse().map_err(|_| format!("{}: not a time", e.path().display()))?;
        if at > since_ns {
            return Ok(Some(who.to_string()));
        }
    }
    Ok(None)
}

fn own_marker() -> Result<PathBuf, String> {
    Ok(marker_dir()?.join(format!("firmware-{}.active", sid()?)))
}

/// This account's update `txn` is running: named in the marker. An existing
/// marker naming another transaction is kept, and refuses: that one hasn't
/// ended.
pub fn mark_update(txn: &std::path::Path) -> Result<(), String> {
    let dir = marker_dir()?;
    let p = own_marker()?;
    if let Some(other) = marked_update()? {
        if other != txn {
            return Err(format!("this account's update {} hasn't ended", other.display()));
        }
    }
    let nanos = crate::firmware::txn::wall_ns();
    publish(&dir, &p, &format!(".firmware-{}-{}-{nanos}.tmp", sid()?, std::process::id()), &format!("{}\n", txn.display()))
}

/// The transaction this account's marker names, if any.
pub fn marked_update() -> Result<Option<PathBuf>, String> {
    let p = own_marker()?;
    match crate::firmware::txn::read_regular(&p) {
        Ok(text) => Ok(Some(PathBuf::from(text.trim()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// This account's update `txn` has ended: its marker goes, and only its.
pub fn clear_update(txn: &std::path::Path) -> Result<(), String> {
    if marked_update()?.as_deref() != Some(txn) {
        return Ok(());
    }
    let p = own_marker()?;
    match std::fs::remove_file(&p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

/// Another account's unfinished update, if one is marked: why to refuse.
pub fn other_account_updating() -> Result<Option<String>, String> {
    let dir = marker_dir()?;
    let mine = own_marker()?;
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    for e in entries {
        let p = e.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with("firmware-") && name.ends_with(".active") && !p.as_os_str().eq_ignore_ascii_case(mine.as_os_str()) {
            return Ok(Some(format!(
                "another account on this PC has an unfinished keyboard update ({name}): finish it in that account's AK820 Agent first"
            )));
        }
    }
    Ok(None)
}

trait WideNul {
    fn encode_wide_nul(&self) -> Vec<u16>;
}

impl WideNul for std::ffi::OsStr {
    fn encode_wide_nul(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two takes in one process: the second is refused while the first is
    /// held, and succeeds once it is dropped. (Byte-range locks are per
    /// handle, so this is the cross-process behaviour too.)
    #[test]
    fn the_lock_excludes_a_second_owner_until_dropped() {
        let first = match try_take() {
            Ok(Some(l)) => l,
            // Another owner (a test script, the daemon) holds it on this
            // machine right now: nothing to test without disturbing it.
            Ok(None) => return,
            Err(e) => panic!("the lock could not even be tried: {e}"),
        };
        assert!(matches!(try_take(), Ok(None)));
        drop(first);
        assert!(matches!(try_take(), Ok(Some(_))));
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ak820-board-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Shares coexist; an exclusive lock waits for every share to go, and
    /// no share is given under it (on a scratch file: the real one is the
    /// machine's).
    #[test]
    fn a_share_and_the_exclusive_lock_exclude_each_other() {
        let d = scratch("share");
        let p = d.join("board.lock");
        let a = lock_file(&p, false).unwrap().expect("a share");
        let b = lock_file(&p, false).unwrap().expect("shares coexist");
        assert!(lock_file(&p, true).unwrap().is_none(), "no exclusive under a share");
        drop(a);
        assert!(lock_file(&p, true).unwrap().is_none(), "nor under the last one");
        drop(b);
        let x = lock_file(&p, true).unwrap().expect("exclusive once the shares are gone");
        assert!(lock_file(&p, false).unwrap().is_none(), "no share under the exclusive");
        assert!(lock_file(&p, true).unwrap().is_none(), "nor a second exclusive");
        drop(x);
        assert!(lock_file(&p, false).unwrap().is_some(), "released on drop");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Something that isn't a regular file in the lock's place is refused,
    /// and so is a file where its directory belongs.
    #[test]
    fn a_directory_where_the_lock_belongs_is_refused() {
        let d = scratch("notfile");
        std::fs::create_dir(d.join("board.lock")).unwrap();
        assert!(lock_file(&d.join("board.lock"), false).is_err());
        std::fs::write(d.join("notadir"), b"").unwrap();
        assert!(lock_file(&d.join("notadir").join("board.lock"), false).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A symbolic link in the file's place, or the directory's, is refused
    /// and not followed (where this account may make links at all).
    #[test]
    fn a_link_where_the_lock_or_its_directory_belongs_is_refused() {
        let d = scratch("link");
        let target = d.join("private.txt");
        std::fs::write(&target, b"mine").unwrap();
        if std::os::windows::fs::symlink_file(&target, d.join("board.lock")).is_ok() {
            assert!(lock_file(&d.join("board.lock"), false).is_err(), "a file link");
            assert_eq!(std::fs::read(&target).unwrap(), b"mine");
        }
        let real = d.join("real");
        std::fs::create_dir(&real).unwrap();
        if std::os::windows::fs::symlink_dir(&real, d.join("shared")).is_ok() {
            assert!(lock_file(&d.join("shared").join("board.lock"), false).is_err(), "a directory link");
            assert!(!real.join("board.lock").exists(), "nothing made through it");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The account markers: this account's own marker is never another's,
    /// a second transaction is refused while the first stands, and only the
    /// named one clears it. Run against the machine's directory, so only
    /// when this account has no marker of its own there (no update of its
    /// own running).
    #[test]
    fn this_accounts_marker_names_one_update_at_a_time() {
        if !matches!(marked_update(), Ok(None)) {
            return;
        }
        let a = std::env::temp_dir().join(format!("ak820-marker-a-{}", std::process::id()));
        let b = std::env::temp_dir().join(format!("ak820-marker-b-{}", std::process::id()));
        mark_update(&a).unwrap();
        assert_eq!(marked_update().unwrap().as_deref(), Some(a.as_path()));
        assert!(other_account_updating().unwrap().is_none(), "this account's own marker isn't another's");
        assert!(mark_update(&b).is_err(), "a second update while the first stands");
        mark_update(&a).unwrap(); // the same one again: fine
        clear_update(&b).unwrap();
        assert_eq!(marked_update().unwrap().as_deref(), Some(a.as_path()), "only the named update clears it");
        clear_update(&a).unwrap();
        assert_eq!(marked_update().unwrap(), None);
    }
}
