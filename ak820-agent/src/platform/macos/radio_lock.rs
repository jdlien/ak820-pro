//! The radio's owner lock: one owner of the dongle per machine
//! (`plans/RAWHID-24G-DAEMON-PLAN.md`, R3-2).
//!
//! An exclusive `flock` on `/Users/Shared/ak820pro/raw81.lock`, a file kept
//! empty, taken without blocking. It is the lock `scripts/mac_raw81_s2.py`
//! takes (`fcntl.flock(.., LOCK_EX | LOCK_NB)`), so the daemon and a test run,
//! or two users' daemons, cannot interleave sessions. `flock`, not a POSIX
//! record lock: it belongs to the open file, so nothing else in this process
//! closing that file can drop it. The kernel releases it when the file closes,
//! including when the process dies: nothing is left behind to go stale.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;

/// Held until dropped.
pub struct RadioLock(#[allow(dead_code)] File);

/// The lock file's path: under `/Users/Shared`, which every user can reach.
pub fn path() -> PathBuf {
    PathBuf::from("/Users/Shared/ak820pro/raw81.lock")
}

/// Take it without blocking: `Ok(Some)` held, `Ok(None)` another owner holds
/// it, `Err` it could not be tried (the directory or file).
pub fn try_take() -> Result<Option<RadioLock>, String> {
    take(path())
}

/// The lock-LED channel's owner lock, the same kind beside it: one sender of
/// frames per machine, the daemon or `ak820 lockchan` (the sender design, R3).
pub fn lockchan_path() -> PathBuf {
    PathBuf::from("/Users/Shared/ak820pro/lockchan.lock")
}

pub fn try_take_lockchan() -> Result<Option<RadioLock>, String> {
    take(lockchan_path())
}

/// The clock's owner lock (`plans/MAC-APP-PLAN.md`, the review's P0 2): one
/// process sets the keyboard's clock per Mac, whichever user runs it. The
/// daemon takes it with `--clock` and holds it for its life; the Python
/// timekeeper waits on the same flock before its first sync.
pub fn clock_path() -> PathBuf {
    PathBuf::from("/Users/Shared/ak820pro/clock.lock")
}

pub fn try_take_clock() -> Result<Option<RadioLock>, String> {
    take(clock_path())
}

/// The board lock (`plans/FIRMWARE-UPDATE-PLAN.md`): held by an update from
/// its claim to its restore's end, and by `ak820 firmware backup|restore`, so
/// no two of them talk to the board at once.
pub fn board_path() -> PathBuf {
    PathBuf::from("/Users/Shared/ak820pro/board.lock")
}

/// The board lock, held: while it lives, this process's own board opens
/// pass [`board_held_elsewhere`].
pub struct BoardLock {
    _lock: RadioLock,
}

static HOLDS_BOARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Drop for BoardLock {
    fn drop(&mut self) {
        HOLDS_BOARD.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The board lock, exclusively: refused while any other process holds it,
/// exclusively or shared (an ordinary interaction in progress).
pub fn try_take_board() -> Result<Option<BoardLock>, String> {
    let taken = take(board_path())?.map(|l| BoardLock { _lock: l });
    if taken.is_some() {
        HOLDS_BOARD.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    Ok(taken)
}

/// The waiting writer's reservation, beside the board lock: while an
/// exclusive taker holds it, no new share is given, so the ones in progress
/// drain and can't starve it.
pub fn board_wait_path() -> PathBuf {
    PathBuf::from("/Users/Shared/ak820pro/board.wait")
}

/// [`try_take_board`], reserving it first and waiting out the ordinary
/// interactions already in progress (each holds its share for milliseconds)
/// for up to `patience`. `Ok(None)` names no culprit: an update, a backup, a
/// restore, or an `ak820` command holding the keyboard for longer.
pub fn take_board_waiting(patience: std::time::Duration) -> Result<Option<BoardLock>, String> {
    let until = std::time::Instant::now() + patience;
    let pause = || std::thread::sleep(std::time::Duration::from_millis(50));
    let _reserved = loop {
        if let Some(r) = take(board_wait_path())? {
            break r;
        }
        if std::time::Instant::now() >= until {
            return Ok(None);
        }
        pause();
    };
    loop {
        if let Some(l) = try_take_board()? {
            return Ok(Some(l));
        }
        if std::time::Instant::now() >= until {
            return Ok(None);
        }
        pause();
    }
}

/// An ordinary interaction's share of the board lock, held for the life of
/// its handle, so an update, a backup or a restore can't begin under it, and
/// it can't begin under one of them.
pub struct BoardShare(#[allow(dead_code)] File);

pub enum Share {
    /// Held: keep it as long as the handle.
    Held(BoardShare),
    /// This process holds the board lock itself (a backup, a restore, an
    /// update): its own opens go ahead.
    Own,
    /// Another process holds it exclusively, or waits to: stay off the board.
    Excluded,
    /// The lock can't be tried (its directory or file): stay off the board
    /// too, since another account's exclusive holder may see a lock this one
    /// can't.
    Untried(String),
}

pub fn share_board() -> Share {
    if HOLDS_BOARD.load(std::sync::atomic::Ordering::SeqCst) {
        return Share::Own;
    }
    let p = board_path();
    if let Some(dir) = p.parent() {
        if let Err(e) = shared_dir(dir) {
            return Share::Untried(format!("{}: {e}", dir.display()));
        }
    }
    // A writer waiting: no new share. Its share of the reservation is held
    // until the board's share is taken, so a writer reserving meanwhile
    // waits for this share rather than missing it.
    let w = board_wait_path();
    let _reservation = match open_or_create(&w) {
        Ok(f) => match f.try_lock_shared() {
            Ok(()) => f,
            Err(TryLockError::WouldBlock) => return Share::Excluded,
            Err(TryLockError::Error(e)) => return Share::Untried(format!("{}: {e}", w.display())),
        },
        Err(e) => return Share::Untried(format!("{}: {e}", w.display())),
    };
    let file = match open_or_create(&p) {
        Ok(f) => f,
        Err(e) => return Share::Untried(format!("{}: {e}", p.display())),
    };
    match file.try_lock_shared() {
        Ok(()) => Share::Held(BoardShare(file)),
        Err(TryLockError::WouldBlock) => Share::Excluded,
        Err(TryLockError::Error(e)) => Share::Untried(format!("{}: {e}", p.display())),
    }
}

/// `O_NOFOLLOW` (`<sys/fcntl.h>` on Darwin): an open of a symlink fails
/// (`ELOOP`) instead of following it. `O_NONBLOCK`: an open of a FIFO put
/// where a lock file belongs returns at once (and is refused as not
/// regular) instead of waiting for a writer.
const O_NOFOLLOW: i32 = 0x0000_0100;
const O_NONBLOCK: i32 = 0x0000_0004;

fn take(p: PathBuf) -> Result<Option<RadioLock>, String> {
    if let Some(dir) = p.parent() {
        shared_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = open_or_create(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(RadioLock(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(format!("{}: {e}", p.display())),
    }
}

/// The shared directory, made every user's (sticky, 1777) only when this
/// process creates it. Sticky, so no other user can delete or replace the
/// file, whose inode IS the lock (flock does not stop a rename, as Windows'
/// sharing does); its owner, the directory's owner and root still can, and
/// the Rust and the Python never do. One that exists is used as it is, and
/// only if it is a real directory: a symlink in its place is refused, never
/// followed, so nothing here can change the permissions of a directory
/// someone else pointed it at (Astra, the Mac app plan's review, P0 5).
fn shared_dir(dir: &std::path::Path) -> std::io::Result<()> {
    match std::fs::create_dir(dir) {
        Ok(()) => {
            // Ours, just made: open it without following and set the mode on
            // what was opened, not on the name.
            let d = OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(dir)?;
            d.set_permissions(std::fs::Permissions::from_mode(0o1777))
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let m = std::fs::symlink_metadata(dir)?;
            if m.file_type().is_dir() {
                Ok(())
            } else {
                Err(std::io::Error::other("not a directory (a symlink or a file in its place): refused"))
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // The parent is missing (/Users/Shared always exists on macOS;
            // a test's temporary root may not): make it, then this.
            if let Some(up) = dir.parent() {
                std::fs::create_dir_all(up)?;
            }
            shared_dir(dir)
        }
        Err(e) => Err(e),
    }
}

/// Read-only when it is there: all flock needs, and all a second user has
/// on another's file. Created exclusively when it is not, so two openers
/// racing at its creation both end on the one file: the loser finds it
/// existing and opens it read-only (codex, the macOS radio review, 3).
/// Never through a symlink (`O_NOFOLLOW`), only a regular file, and the
/// mode is set only on a file this process created: an existing one, which
/// may be anyone's, is used as it is (Astra, P0 5).
fn open_or_create(p: &std::path::Path) -> std::io::Result<File> {
    for _ in 0..3 {
        match OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(p) {
            Ok(f) => return regular(f),
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            Err(_) => {}
        }
        match OpenOptions::new().read(true).write(true).create_new(true).mode(0o666).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(p) {
            Ok(f) => {
                // Readable by every user whatever the umask: ours, just made.
                f.set_permissions(std::fs::Permissions::from_mode(0o666))?;
                return regular(f);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    regular(OpenOptions::new().read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).open(p)?)
}

/// What was opened must be a regular file (not a FIFO, a device, a directory).
fn regular(f: File) -> std::io::Result<File> {
    if f.metadata()?.file_type().is_file() {
        Ok(f)
    } else {
        Err(std::io::Error::other("not a regular file: refused"))
    }
}

// ---- An update in progress, by account (F2's review, 7) ----
//
// The board lock is machine-wide, but each account keeps its updates in its
// own home. An account whose agent died with its flasher still running would
// leave the keyboard to another account's update or backup. So an update
// marks itself here, beside the board lock, from its claim until it ends
// (done, failed or cancelled; a hold keeps it), and every account's update,
// backup and restore refuses while another account's marker stands.

extern "C" {
    fn getuid() -> u32;
}

fn marker_dir() -> std::path::PathBuf {
    board_path().parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| "/Users/Shared/ak820pro".into())
}

/// This account's last flash, machine-wide: `flashed-<uid>` beside the
/// markers, holding the wall-clock ns its flasher started. Another account's
/// Restore Again won't put an older backup over it (F2's fifteenth verify, 4).
pub fn record_flash() -> Result<(), String> {
    let dir = marker_dir();
    shared_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let uid = unsafe { getuid() };
    let tmp = dir.join(format!(".flashed-{uid}.tmp"));
    let p = dir.join(format!("flashed-{uid}"));
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).custom_flags(O_NOFOLLOW).open(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    // Readable by every account whatever the umask (F2's sixteenth verify, 5).
    f.set_permissions(std::fs::Permissions::from_mode(0o644)).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::io::Write::write_all(&mut f, format!("{}\n", crate::firmware::txn::wall_ns()).as_bytes()).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))?;
    // Durable before the writer starts, through a machine crash too (F2's
    // seventeenth verify, 3).
    crate::firmware::txn::sync_dir(&dir)
}

/// Another account's flash since `since_ns`, by its record: its uid. A record
/// that can't be read is no proof otherwise.
pub fn flashed_elsewhere_since(since_ns: u64) -> Result<Option<String>, String> {
    let dir = marker_dir();
    let mine = unsafe { getuid() };
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = e.file_name();
        let Some(uid) = name.to_str().and_then(|n| n.strip_prefix("flashed-")).and_then(|u| u.parse::<u32>().ok()) else { continue };
        if uid == mine {
            continue;
        }
        let text = crate::firmware::txn::read_regular(&e.path()).map_err(|err| format!("{}: {err}", e.path().display()))?;
        let at: u64 = text.trim().parse().map_err(|_| format!("{}: not a time", e.path().display()))?;
        if at > since_ns {
            return Ok(Some(format!("uid {uid}")));
        }
    }
    Ok(None)
}

fn own_marker() -> std::path::PathBuf {
    marker_dir().join(format!("firmware-{}.active", unsafe { getuid() }))
}

/// This account's update `txn` is running: named in the marker, synced. The
/// temporary is created exclusively and never through a link (the directory
/// is shared). An existing marker naming another transaction is kept, and
/// refuses: that one hasn't ended (F2's first verify, 7).
pub fn mark_update(txn: &std::path::Path) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let dir = marker_dir();
    shared_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = own_marker();
    if let Some(other) = marked_update()? {
        if other != txn {
            return Err(format!("this account's update {} hasn't ended", other.display()));
        }
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = dir.join(format!(".firmware-{}-{}-{nanos}.tmp", unsafe { getuid() }, std::process::id()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(O_NOFOLLOW)
        .mode(0o644)
        .open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    let written = f.write_all(format!("{}\n", txn.display()).as_bytes()).and_then(|_| f.sync_all());
    drop(f);
    if let Err(e) = written.and_then(|_| std::fs::rename(&tmp, &p)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", p.display()));
    }
    crate::firmware::txn::sync_dir(&dir)
}

/// The transaction this account's marker names, if any.
pub fn marked_update() -> Result<Option<std::path::PathBuf>, String> {
    match crate::firmware::txn::read_regular(&own_marker()) {
        Ok(text) => Ok(Some(std::path::PathBuf::from(text.trim()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", own_marker().display())),
    }
}

/// This account's update `txn` has ended: its marker goes, and only its.
pub fn clear_update(txn: &std::path::Path) -> Result<(), String> {
    if marked_update()?.as_deref() != Some(txn) {
        return Ok(());
    }
    match std::fs::remove_file(own_marker()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", own_marker().display())),
    }
}

/// Another account's unfinished update, if one is marked: why to refuse.
pub fn other_account_updating() -> Result<Option<String>, String> {
    let dir = marker_dir();
    let mine = own_marker();
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    for e in entries {
        let p = e.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with("firmware-") && name.ends_with(".active") && p != mine {
            return Ok(Some(format!(
                "another account on this Mac has an unfinished keyboard update ({name}): finish it in that account's AK820 Agent first"
            )));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fifo_where_a_lock_belongs_is_refused_without_waiting() {
        let dir = std::env::temp_dir().join(format!("ak820-fifo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("board.wait");
        let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).unwrap();
        extern "C" {
            fn mkfifo(path: *const std::ffi::c_char, mode: u16) -> i32;
        }
        assert_eq!(unsafe { mkfifo(c.as_ptr(), 0o644) }, 0);
        let t = std::time::Instant::now();
        assert!(open_or_create(&p).is_err());
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_share_and_the_exclusive_lock_exclude_each_other() {
        // Against a scratch path: the real one is the machine's.
        let dir = std::env::temp_dir().join(format!("ak820-share-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("board.lock");
        std::fs::write(&p, "").unwrap();
        let open = || OpenOptions::new().read(true).open(&p).unwrap();
        let a = open();
        let b = open();
        a.try_lock_shared().unwrap();
        b.try_lock_shared().unwrap(); // shares coexist
        let x = open();
        assert!(matches!(x.try_lock(), Err(TryLockError::WouldBlock)), "no exclusive under a share");
        drop(a);
        drop(b);
        x.try_lock().unwrap();
        assert!(matches!(open().try_lock_shared(), Err(TryLockError::WouldBlock)), "no share under the exclusive");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two takes in one process conflict, as two processes' do: flock is per
    /// open file, so the second open's lock is refused while the first holds.
    #[test]
    fn a_second_owner_is_refused_until_the_first_drops() {
        let first = match try_take() {
            Ok(Some(held)) => held,
            Ok(None) => return, // another owner holds it on this machine (a test run, the daemon): nothing to show
            Err(e) => panic!("the lock could not be tried: {e}"),
        };
        assert!(matches!(try_take(), Ok(None)), "held by the first");
        drop(first);
        let again = try_take();
        assert!(matches!(again, Ok(Some(_))), "released on drop: {:?}", again.as_ref().map(|o| o.is_some()));
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ak820-radio-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn mode(p: &std::path::Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o7777
    }

    /// A fresh directory and file: the directory sticky and every user's, the
    /// file 0666 whatever the umask, the lock held.
    #[test]
    fn a_fresh_lock_is_made_shared() {
        let d = scratch("fresh");
        let p = d.join("shared").join("x.lock");
        let held = take(p.clone()).unwrap();
        assert!(held.is_some());
        assert_eq!(mode(&d.join("shared")), 0o1777);
        assert_eq!(mode(&p), 0o666);
        drop(held);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A symlink in the file's place is refused, and its target's mode is
    /// untouched (the old code opened through it and set 0666 on the target).
    #[test]
    fn a_symlinked_file_is_refused_and_its_target_untouched() {
        let d = scratch("filelink");
        std::fs::create_dir(d.join("shared")).unwrap();
        let target = d.join("private.txt");
        std::fs::write(&target, b"mine").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&target, d.join("shared").join("x.lock")).unwrap();
        assert!(take(d.join("shared").join("x.lock")).is_err());
        assert_eq!(mode(&target), 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A symlink in the directory's place is refused, and its target's mode
    /// is untouched (the old code set 1777 on whatever the name led to).
    #[test]
    fn a_symlinked_directory_is_refused_and_its_target_untouched() {
        let d = scratch("dirlink");
        let target = d.join("private");
        std::fs::create_dir(&target).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink(&target, d.join("shared")).unwrap();
        assert!(take(d.join("shared").join("x.lock")).is_err());
        assert_eq!(mode(&target), 0o700);
        assert!(!target.join("x.lock").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// An existing lock file, perhaps another user's, is used as it is: its
    /// mode is not changed, and the lock is still taken.
    #[test]
    fn an_existing_file_keeps_its_mode() {
        let d = scratch("existing");
        std::fs::create_dir(d.join("shared")).unwrap();
        let p = d.join("shared").join("x.lock");
        std::fs::write(&p, b"").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        let held = take(p.clone()).unwrap();
        assert!(held.is_some());
        assert_eq!(mode(&p), 0o644);
        drop(held);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Something that isn't a regular file in the lock's place is refused.
    #[test]
    fn a_directory_in_the_files_place_is_refused() {
        let d = scratch("notfile");
        std::fs::create_dir_all(d.join("shared").join("x.lock")).unwrap();
        assert!(take(d.join("shared").join("x.lock")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
