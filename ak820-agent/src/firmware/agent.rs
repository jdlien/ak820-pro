//! The agent's side of a firmware update on the Mac (F2 and F3 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): the app's request inbox, recovery at
//! the agent's start, and the update itself on a thread of its own, while the
//! agent's loop leaves the board alone and keeps its heartbeat.
//!
//! The app writes `firmware/requests/<id>.json` by write-then-rename: the
//! request (`txn::Request`'s fields) plus the signed feed's exact text and
//! its signature; or `requests/<id>.retry`, the owner's Try Again for a held
//! update (or Restore Again). The claim (`txn::claim`'s exclusive `mkdir`)
//! makes a repeated request answer from its record, before anything is
//! opened. A request answered without a transaction of its own (refused
//! before its claim, blocked, or busy) gets `requests/<id>.refused`, published
//! before the request is removed.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::firmware::{evidence, feed, finish, pipeline, txn};
use crate::logfile::Log;
use crate::platform::FirmwareTick;
use crate::status::{FirmwareStatus, Status};

use super::hw::{self, Hw};
use crate::platform::fw as plat;

/// What the app writes.
#[derive(Deserialize, Debug)]
pub struct AppRequest {
    #[serde(flatten)]
    pub request: txn::Request,
    /// The feed's text, exactly as signed.
    pub feed: String,
    pub feed_sig: String,
}

/// Exactly one keyboard at `location`, and it's the one with registry entry
/// `want`.
fn source_still_there(snap: &hw::UsbSnapshot, location: &str, want: u64) -> bool {
    let here: Vec<u64> = snap.keyboards.iter().filter(|(l, _)| l == location).map(|(_, id)| *id).collect();
    here == [want]
}

pub fn root() -> PathBuf {
    plat::state_dir().join("firmware")
}

pub fn inbox() -> PathBuf {
    root().join("requests")
}

#[derive(Default)]
struct Shared {
    status: Option<FirmwareStatus>,
    log: Vec<String>,
    /// Recovery ran to its end under the lock.
    recovered: bool,
}

struct Worker {
    id: String,
    handle: JoinHandle<()>,
    shared: Arc<Mutex<Shared>>,
}

/// What the next worker is for.
enum Job {
    Request(PathBuf),
    /// The owner's Try Again: its ID, and what its file said (or why it
    /// couldn't be read), taken from the inbox when it was chosen.
    Retry(String, Result<String, String>),
    Recovery,
}

/// A job chosen and not yet started (it waits for the lock lights): kept, so
/// a Try Again taken from the inbox at its choosing isn't lost.
static PENDING: Mutex<Option<Job>> = Mutex::new(None);

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static NEXT_LOOK: Mutex<Option<Instant>> = Mutex::new(None);
/// When the loop was first asked to quiet the lock lights for a job.
static QUIET_SINCE: Mutex<Option<Instant>> = Mutex::new(None);
/// How long a job waits for the lock lights to go quiet before it starts.
const QUIET_WAIT: Duration = Duration::from_secs(5);
/// Recovery at the agent's start is done: set only once it ran to its end
/// (or there was nothing to recover), so a lock that timed out tries again.
static RECOVERED: AtomicBool = AtomicBool::new(false);
/// An update's recovery is owed (a run ended with it still open, or its
/// send-back pending): the board stays the update's, the agent's own traffic
/// paused, through the wait before it's tried again (F2's tenth verify, 4).
static OWED: AtomicBool = AtomicBool::new(false);
/// Requests answered here whose answer couldn't be saved yet (a full disk):
/// never run again by this agent, never reported answered until the answer
/// is on disk, and saved again each look (F2's thirteenth verify, 1).
static UNANSWERED: LazyLock<Mutex<std::collections::BTreeMap<String, String>>> = LazyLock::new(|| Mutex::new(std::collections::BTreeMap::new()));

/// The inbox's files with this suffix, oldest first: regular files whose
/// names are a valid ID and the suffix.
fn inbox_files(dir: &Path, suffix: &str) -> Vec<(String, PathBuf)> {
    inbox_scan(dir, suffix).unwrap_or_default()
}

/// [`inbox_files`], with a listing that fails (other than an absent inbox)
/// an error, not an empty inbox: the busy answers can't skip a request it
/// couldn't see (F2's sixth verify, 5).
fn inbox_scan(dir: &Path, suffix: &str) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut found: Vec<(std::time::SystemTime, String, PathBuf)> = Vec::new();
    for e in entries {
        let p = e.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let Some(stem) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(suffix)).map(String::from) else { continue };
        let m = std::fs::symlink_metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        if txn::valid_id(&stem) && m.file_type().is_file() {
            found.push((m.modified().unwrap_or(std::time::UNIX_EPOCH), stem, p));
        }
    }
    found.sort();
    Ok(found.into_iter().map(|(_, id, p)| (id, p)).collect())
}

/// A request answered busy, unless its owner's Cancel won its claim (then
/// the Cancel's answer): checked before and after the busy answer is
/// published (F2's sixth verify, should-fix 2).
fn answer_busy(root: &Path, id: &str, why: &str) -> bool {
    let cancelled = |id: &str| {
        let d = root.join(id);
        txn::read_journal(&d).is_err() && txn::decision(&d) == Ok(Some(txn::Decision::Cancel))
    };
    let said = if cancelled(id) { "cancelled before it started: nothing was opened" } else { why };
    let ok = refuse_request(&inbox(), id, said);
    if ok && said == why && cancelled(id) {
        let tmp = inbox().join(format!(".{id}.refused.tmp"));
        let _ = std::fs::write(&tmp, "cancelled before it started: nothing was opened\n")
            .and_then(|_| std::fs::rename(&tmp, inbox().join(format!("{id}.refused"))));
    }
    ok
}

static RECHECK: Mutex<Option<Instant>> = Mutex::new(None);



/// Recovery owed: an update open or stopped unrecorded, a send-back pending,
/// or this account's marker still naming an ended (or vanished) update, its
/// removal failed; a look that fails counts as owed.
/// A run recorded in the log when dropped (F2's seventeenth verify, 1). A
/// record that fails is said in the agent's log; the journals still stand.
pub struct RanGuard(pub String);

impl Drop for RanGuard {
    fn drop(&mut self) {
        let _ = txn::record_run(&root(), &self.0, txn::wall_ns());
    }
}

fn owed_now() -> bool {
    let stale_marker = match plat::marked_update() {
        Ok(Some(m)) => txn::settled(&m) || matches!(std::fs::symlink_metadata(&m), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
        Ok(None) => false,
        Err(_) => true,
    };
    txn::needs_recovery(&root()) || txn::any_left_in_update_mode(&root()) || stale_marker
}

/// The oldest request not yet answered. One whose answer was published (a
/// crash between the answer and the request's removal) is answered: it's
/// removed now, never run (F2's second verify, 7).
fn next_request(dir: &Path) -> Option<PathBuf> {
    let waiting = UNANSWERED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let absent = |p: &Path| match std::fs::symlink_metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(true),
        Ok(_) => Some(false),
        Err(_) => None,
    };
    for (id, p) in inbox_files(dir, ".json") {
        if waiting.contains_key(&id) {
            continue;
        }
        // Run only on a definite absence of its answer: a look that fails
        // leaves it waiting, never run (F2's twelfth verify, 3).
        match absent(&dir.join(format!("{id}.refused"))) {
            Some(true) => {}
            Some(false) => {
                remove_request(dir, &id);
                continue;
            }
            None => continue,
        }
        // Taken by an agent before, and never answered (it stopped before its
        // answer could be saved): answered now, never run. One that reached
        // its claim is answered from its record by the run (F2's fourteenth
        // verify, 1).
        match (absent(&dir.join(format!("{id}.taken"))), absent(&root().join(&id))) {
            (Some(true), _) | (Some(false), Some(false)) => return Some(p),
            (Some(false), Some(true)) => {
                let why = "the agent stopped before answering this update: nothing was opened; start it again";
                if !answer_busy(&root(), &id, why) {
                    UNANSWERED.lock().unwrap_or_else(|e| e.into_inner()).insert(id, why.into());
                }
            }
            _ => {}
        }
    }
    None
}

/// A request reserved before anything is done for it, on disk: one an agent
/// took and never answered is never run by the next (F2's fourteenth
/// verify, 1).
fn reserve(id: &str) -> Result<(), String> {
    let p = inbox().join(format!("{id}.taken"));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
        Ok(f) => f.sync_all().map_err(|e| format!("{}: {e}", p.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("{}: {e}", p.display())),
    }
    txn::sync_dir(&inbox())
}

/// A request and its reservation gone from the inbox, once answered.
fn remove_request(dir: &Path, id: &str) {
    let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
    let _ = std::fs::remove_file(dir.join(format!("{id}.taken")));
}

/// Every new request but `running`'s, answered busy: arrived while an update
/// ran (F1's guarantee). One with a record waits for its replay.
fn busy_sweep(running: &str, log: &Log) {
    let waiting = UNANSWERED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (id, _) in inbox_files(&inbox(), ".json") {
        if id != running && !waiting.contains_key(&id) && !root().join(&id).exists() && !inbox().join(format!("{id}.refused")).exists() {
            log.line(&format!("firmware: {id}: busy, another update is running"));
            // Reserved and answered as a selected request is: one whose answer
            // can't be saved is never run, by this agent or the next (F2's
            // fifteenth verify, 3).
            let why = "busy: another keyboard update is running";
            let reserved = reserve(&id).is_ok();
            if !answer_busy(&root(), &id, why) {
                if !reserved {
                    log.line(&format!("firmware: {id}: neither reserved nor answered (the inbox can't be written)"));
                }
                UNANSWERED.lock().unwrap_or_else(|e| e.into_inner()).insert(id, why.into());
            }
        }
    }
}

/// A request answered without a transaction of its own: `<id>.refused`,
/// written and synced, and only then the request removed. If the answer
/// can't be published, the request stays.
pub fn refuse_request(dir: &Path, id: &str, why: &str) -> bool {
    let tmp = dir.join(format!(".{id}.refused.tmp"));
    // Written and synced through one writable handle: Windows refuses a sync
    // through a read-only one (FlushFileBuffers needs write access).
    let published = std::fs::File::create(&tmp)
        .and_then(|mut f| {
            std::io::Write::write_all(&mut f, format!("{why}\n").as_bytes())?;
            f.sync_all()
        })
        .and_then(|_| std::fs::rename(&tmp, dir.join(format!("{id}.refused"))))
        .is_ok()
        && txn::sync_dir(dir).is_ok();
    if published {
        remove_request(dir, id);
    }
    published
}

/// Whether `dir`'s keyboard may be sent back from update mode, proved from
/// its record as recovery judges it: an ended update (cancelled or failed,
/// never blocked), every attempt untouched, its update-mode instance
/// identified, and that same instance alone at its location now (F2's
/// verifies, 6 and 4).
enum SendBack {
    /// The recorded device, alone at its location now.
    Send(u64),
    /// Proved not to be sent (touched, unidentified, or not that device).
    No(String),
    /// The registry couldn't be read: still pending, for a later look.
    Unknown(String),
}

fn may_send_back(dir: &Path) -> SendBack {
    let j = match txn::ended_untouched(dir) {
        Ok(j) => j,
        Err(txn::NotUntouched::No(e)) => return SendBack::No(e),
        Err(txn::NotUntouched::Unknown(e)) => return SendBack::Unknown(e),
    };
    let Some(id) = j.bootloader_id else { return SendBack::No("its update-mode device wasn't identified".into()) };
    match hw::bootloader_alone_at(&j.request.location) {
        Ok(Some(now)) if now == id => SendBack::Send(id),
        Ok(_) => SendBack::No("that update-mode device isn't alone at its location now".into()),
        Err(e) => SendBack::Unknown(e),
    }
}

/// After a run, or at recovery: a keyboard an ended update left in update
/// mode is sent back to its firmware (`--reboot-only`) when its record proves
/// it unerased and the same device is alone there; otherwise the cold exit
/// is said. A transaction recovery blocks is the owner's, and left as it is.
/// The account's marker goes once its update has ended as recovery judges it.
pub fn settle(dir: &Path, flasher: &Path, say: &dyn Fn(&str)) {
    match txn::classify(dir) {
        Ok(txn::State::Finished(_)) => {}
        // A claim that never ran: nothing to send back, its marker goes.
        Ok(txn::State::Unjournaled { marked: true }) => {
            let _ = plat::clear_update(dir);
            return;
        }
        _ => return,
    }
    let Ok(mut j) = txn::read_journal(dir) else { return };
    if j.left_in_update_mode {
        let note = match may_send_back(dir) {
            SendBack::Send(id) => match plat::reboot_only(flasher, &j.request.location, id, dir) {
                Ok(()) => "the keyboard was sent back to its firmware; nothing was erased".to_string(),
                Err(e) => format!("the keyboard couldn't be sent back ({e}): move its slider to the cable and unplug it for 10 s"),
            },
            // Pending: the next settling looks again (the agent's start,
            // the next run).
            SendBack::Unknown(why) => {
                say(&format!("the update-mode device couldn't be looked up ({why}): tried again later"));
                return;
            }
            SendBack::No(why) => format!("not sent back ({why}): if the keyboard still looks off, it's in update mode: move its slider to the cable and unplug it for 10 s"),
        };
        say(&note);
        j.notes.push(note);
        j.left_in_update_mode = false;
        // The send-back held the keyboard: the run ends with it, for the
        // busy rule (F2's sixteenth verify, 2).
        j.ended_ns = Some(txn::wall_ns());
        let _ = txn::write_journal(dir, &j);
    }
    let _ = plat::clear_update(dir);
}

/// Every transaction's cleanup that a crash may have cut short: each ended
/// one still marked as leaving its keyboard in update mode, and this
/// account's marker when the update it names has ended as recovery judges
/// it, or is gone. An unreadable or contradicted one keeps its marker (F2's
/// second verify, 6).
pub fn settle_all(root: &Path, flasher: &Path, say: &dyn Fn(&str)) {
    if let Ok(entries) = std::fs::read_dir(root) {
        for e in entries.flatten() {
            let dir = e.path();
            let named = dir.file_name().and_then(|n| n.to_str()).is_some_and(txn::valid_id);
            if named && txn::read_journal(&dir).is_ok_and(|j| j.left_in_update_mode && j.phase.finished()) {
                settle(&dir, flasher, say);
            }
        }
    }
    if let Ok(Some(marked)) = plat::marked_update() {
        let gone = matches!(std::fs::symlink_metadata(&marked), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        if gone || txn::settled(&marked) {
            let _ = plat::clear_update(&marked);
        }
    }
}

/// A writer test's length, from its request file: empty or whitespace only,
/// 60 s; otherwise digits only (surrounding whitespace aside), 1 to 600.
/// Anything else refuses the test, never a silent 60.
fn writer_test_secs(text: &str) -> Result<u32, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(60);
    }
    match t.parse::<u32>() {
        Ok(n) if t.bytes().all(|b| b.is_ascii_digit()) && (1..=600).contains(&n) => Ok(n),
        _ => Err(format!("its length isn't 1 to 600 seconds: {t:?}")),
    }
}

/// The installed-app teardown test (S1 part two): `requests/<id>.writer-test`
/// starts our fork's harmless `--test-writer` exactly as a flash's writer is
/// started, into `writer-tests/<id>/`; honoured only while the developer's
/// `allow-writer-test` file is there. It isn't an update: nothing is marked
/// busy, so the app's switch and a restart still work, which is the test.
/// Each test's evidence is reconciled once its result is there.
fn writer_tests(log: &Log) {
    let base = root().join("writer-tests");
    for (id, p) in inbox_files(&inbox(), ".writer-test") {
        // Its length, read before the request goes: the file may name it.
        let secs = txn::read_regular(&p).map_err(|e| e.to_string()).and_then(|t| writer_test_secs(&t));
        let _ = std::fs::remove_file(&p);
        if !base.join("allow").is_file() {
            log.line(&format!("firmware: writer test {id}: refused (no allow-writer-test)"));
            continue;
        }
        let secs = match secs {
            Ok(s) => s,
            Err(e) => {
                log.line(&format!("firmware: writer test {id}: refused ({e})"));
                continue;
            }
        };
        let dir = base.join(&id);
        if let Err(e) = std::fs::create_dir_all(&base).and_then(|_| std::fs::create_dir(&dir)) {
            log.line(&format!("firmware: writer test {id}: {e}"));
            continue;
        }
        let flasher = match std::env::current_exe() {
            Ok(exe) => exe.with_file_name(plat::FLASHER_EXE),
            Err(e) => {
                log.line(&format!("firmware: writer test {id}: {e}"));
                continue;
            }
        };
        // Who launched it: this agent's PID and start time.
        let me = std::process::id() as i32;
        let launcher = plat::start_time(me).map(|(s, u)| format!("{me} {s} {u}\n")).unwrap_or_default();
        if launcher.is_empty() || std::fs::write(dir.join("launcher"), &launcher).is_err() {
            log.line(&format!("firmware: writer test {id}: this agent's identity can't be recorded"));
            continue;
        }
        match hw::start_test_writer(&flasher, &dir, secs) {
            Ok(pid) => log.line(&format!("firmware: writer test {id}: started PID {pid} ({secs} s, opening nothing) by agent PID {me}")),
            Err(e) => log.line(&format!("firmware: writer test {id}: {e}")),
        }
    }
    let Ok(entries) = std::fs::read_dir(&base) else { return };
    for e in entries.flatten() {
        let dir = e.path();
        let id = dir.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
        if dir.join("reconciled").exists() {
            continue;
        }
        use crate::firmware::finish::Liveness;
        let Ok(Some(w)) = evidence::writer(&dir) else { continue };
        // The launcher, and whether it's this agent.
        let launch: Vec<i64> = txn::read_regular(&dir.join("launcher"))
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        let [lpid, ls, lu] = launch[..] else { continue };
        let me = std::process::id() as i64;
        let ours = lpid == me && plat::start_time(me as i32) == Some((ls, lu));
        let launcher = plat::liveness(lpid as i32, (ls, lu));
        let r = match evidence::result(&dir) {
            Ok(Some(r)) => r,
            _ => {
                // Still running: survival is observed, not inferred. Another
                // agent sees the launcher gone (dead, not unknown) and the
                // same writer (its PID and start time) alive, once.
                let writer = plat::liveness(w.pid, (w.start_sec, w.start_usec));
                if !ours && launcher == Liveness::Dead && writer == Liveness::Alive && !dir.join("survived").exists() {
                    let line = format!(
                        "writer test {id}: its launcher (agent PID {lpid}) is gone and the writer (PID {}, started {}.{:06}) runs on, seen by agent PID {me}",
                        w.pid, w.start_sec, w.start_usec
                    );
                    log.line(&format!("firmware: {line}"));
                    let _ = std::fs::write(dir.join("survived"), format!("{line}\n"));
                }
                continue;
            }
        };
        let same = w.pid == r.pid && (w.start_sec, w.start_usec) == (r.start_sec, r.start_usec) && w.mode == "test" && r.mode == "test";
        let survived = dir.join("survived").exists();
        let reaped = match txn::read_regular(&dir.join(evidence::EXIT)) {
            Ok(code) => format!("reaped by its launcher (exit {})", code.trim()),
            // The launcher's reaper writes in a moment: wait for it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && (ours || launcher == Liveness::Alive) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && survived => {
                format!("no exit record; it was seen running after its launcher (agent PID {lpid}) was gone: it outlived it")
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                "no exit record, and it was never seen running after its launcher was gone: survival not shown".into()
            }
            Err(e) => format!("its exit record is unreadable ({e}): survival not shown"),
        };
        let line = format!(
            "writer test {id}: launched by agent PID {lpid}, reconciled by agent PID {me}; writer.json PID {} started {}.{:06}; result exit {} at {} ({}), {}; {reaped}",
            w.pid,
            w.start_sec,
            w.start_usec,
            r.exit,
            r.stage,
            if same { "the same process" } else { "NOT the same process" },
            if r.exit == 0 && r.stage == "done" { "complete" } else { "incomplete" },
        );
        log.line(&format!("firmware: {line}"));
        let _ = std::fs::write(dir.join("reconciled"), format!("{line}\n"));
    }
}

/// The agent's loop calls this every pass. `quiet`: the lock lights are
/// revoked with nothing in flight or pending; a job waits up to
/// [`QUIET_WAIT`] for it before its worker takes the board.
pub fn tick(st: &mut Status, log: &Log, quiet: bool) -> FirmwareTick {
    let mut w = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(worker) = w.as_ref() {
        let mut shared = worker.shared.lock().unwrap_or_else(|e| e.into_inner());
        for line in shared.log.drain(..) {
            log.line(&format!("firmware: {line}"));
        }
        st.firmware = shared.status.clone();
        drop(shared);
        if !worker.handle.is_finished() {
            busy_sweep(&worker.id, log);
            return FirmwareTick::Busy;
        }
        // Once more at its end: a request that came in its last moments
        // arrived while it ran (F2's second verify, 7).
        busy_sweep(&worker.id, log);
        let worker = w.take().expect("present");
        let _ = worker.handle.join();
        let mut shared = worker.shared.lock().unwrap_or_else(|e| e.into_inner());
        for line in shared.log.drain(..) {
            log.line(&format!("firmware: {line}"));
        }
        if shared.recovered {
            RECOVERED.store(true, Ordering::SeqCst);
        } else {
            // The lock wasn't had: try again in a while, not every second.
            *NEXT_LOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + Duration::from_secs(30));
        }
        // A run that ended with its own update still open (a journal write
        // that failed): recovery takes it up again, in a while, and the board
        // stays the update's meanwhile (F2's ninth and tenth verifies, 2 and 4).
        if owed_now() {
            RECOVERED.store(false, Ordering::SeqCst);
            OWED.store(true, Ordering::SeqCst);
            *NEXT_LOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + Duration::from_secs(30));
            if let Some(f) = shared.status.as_mut() {
                // The run's own last word stays (a way out it gave the owner).
                f.progress = format!("{}; an update's recovery is owed: tried again in 30 s", f.progress);
            }
            st.firmware = shared.status.clone();
            return FirmwareTick::Busy;
        }
        OWED.store(false, Ordering::SeqCst);
        if let Some(f) = shared.status.as_mut() {
            f.active = false;
        }
        st.firmware = shared.status.clone();
        return FirmwareTick::Ended;
    }
    let starting = QUIET_SINCE.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if !starting {
        // Answers not yet saved: tried again, and only once saved reported.
        let waiting = UNANSWERED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (id, why) in waiting {
            if answer_busy(&root(), &id, &why) {
                UNANSWERED.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                let said = txn::read_regular(&inbox().join(format!("{id}.refused"))).map(|t| t.trim().to_string()).unwrap_or(why);
                let phase = if said.starts_with("cancelled") { "cancelled" } else { "refused" };
                // Never over an owed recovery's own status: the app's
                // hands-off rule holds through it (F2's fourteenth verify, 5);
                // the window reads the saved answer itself.
                if !OWED.load(Ordering::SeqCst) {
                    st.firmware = Some(FirmwareStatus { id, phase: phase.into(), progress: said, active: false });
                }
            }
        }
        // Looked at once a second: a listing, nothing opened.
        let mut next = NEXT_LOOK.lock().unwrap_or_else(|e| e.into_inner());
        if next.is_some_and(|n| Instant::now() < n) {
            // Waiting to try an owed recovery again: still the update's.
            return if OWED.load(Ordering::SeqCst) { FirmwareTick::Busy } else { FirmwareTick::Idle };
        }
        *next = Some(Instant::now() + Duration::from_secs(1));
        drop(next);
        writer_tests(log);
        // Every 30 s, what's owed looked at again even when nothing was: a
        // CLI update run beside a paused agent leaves its recovery to this
        // one (F2's thirteenth verify, 6).
        let mut at = RECHECK.lock().unwrap_or_else(|e| e.into_inner());
        if RECOVERED.load(Ordering::SeqCst) && at.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
            *at = Some(Instant::now());
            if owed_now() {
                RECOVERED.store(false, Ordering::SeqCst);
            }
        }
    }
    let recover = !RECOVERED.load(Ordering::SeqCst) && {
        // What's owed, and any account marker (one a crash left, or one that
        // can't be read): the same evidence as a run's end, and more.
        let needed = owed_now() || !matches!(plat::marked_update(), Ok(None));
        if !needed {
            RECOVERED.store(true, Ordering::SeqCst);
        }
        needed
    };
    // Owed no longer (looked at again and nothing stands): the board is the
    // agent's again, whatever else the inbox holds (F2's twelfth and
    // thirteenth verifies).
    if !recover && OWED.swap(false, Ordering::SeqCst) {
        *QUIET_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(f) = st.firmware.as_mut() {
            f.active = false;
            f.progress = "nothing owed".into();
        }
        return FirmwareTick::Ended;
    }
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if pending.is_none() {
        *pending = if let Some(p) = next_request(&inbox()) {
            let id = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")).unwrap_or_default().to_string();
            // Reserved first; a reservation that can't be saved leaves the
            // request waiting, untouched.
            match reserve(&id) {
                Ok(()) => Some(Job::Request(p)),
                Err(e) => {
                    log.line(&format!("firmware: {id}: couldn't be reserved ({e}): waits"));
                    // Never ahead of an owed recovery (F2's fifteenth verify, 6).
                    if recover {
                        Some(Job::Recovery)
                    } else if OWED.load(Ordering::SeqCst) {
                        return FirmwareTick::Busy;
                    } else {
                        return FirmwareTick::Idle;
                    }
                }
            }
        } else if let Some((id, p)) = inbox_files(&inbox(), ".retry").into_iter().next() {
            // Taken from the inbox once, here: whatever happens next (a
            // refusal, a crash), it's never acted on again (F2's fifth
            // verify, 5).
            let content = txn::read_regular(&p).map_err(|e| e.to_string());
            if std::fs::remove_file(&p).is_err() || txn::sync_dir(&inbox()).is_err() {
                log.line(&format!("firmware: {id}: the Try Again couldn't be taken from the inbox"));
                // Never a reason to drop an owed recovery, or the board's
                // hands-off rule while it's owed (F2's twelfth verify, 6).
                if recover {
                    Some(Job::Recovery)
                } else if OWED.load(Ordering::SeqCst) {
                    return FirmwareTick::Busy;
                } else {
                    return FirmwareTick::Idle;
                }
            } else {
                Some(Job::Retry(id, content))
            }
        } else if recover {
            Some(Job::Recovery)
        } else {
            *QUIET_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
            // An owed recovery no longer owed (a read that failed now
            // succeeds, and nothing stands): the board is the agent's again,
            // and the app's hands-off rule ends with it (F2's eleventh
            // verify, 6).
            if OWED.swap(false, Ordering::SeqCst) {
                if let Some(f) = st.firmware.as_mut() {
                    f.active = false;
                    f.progress = "nothing owed".into();
                }
                return FirmwareTick::Ended;
            }
            return FirmwareTick::Idle;
        };
    }
    let job = pending.as_ref().expect("chosen");
    let id = match job {
        Job::Request(p) => p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")).unwrap_or_default().to_string(),
        Job::Retry(id, _) => id.clone(),
        Job::Recovery => String::new(),
    };
    // Active at once, before the worker's first word: the app's hands-off
    // rule holds from this heartbeat on (F2's review, 12).
    let status = FirmwareStatus {
        id: if id.is_empty() { "recovery".into() } else { id.clone() },
        phase: match job {
            Job::Request(_) => "claimed".into(),
            Job::Retry(..) => "retrying".into(),
            Job::Recovery => "recovering".into(),
        },
        progress: "starting".into(),
        active: true,
    };
    st.firmware = Some(status.clone());
    // The lock lights first: revoked by the loop on Busy, and waited for.
    {
        let mut since = QUIET_SINCE.lock().unwrap_or_else(|e| e.into_inner());
        let first = *since.get_or_insert_with(Instant::now);
        if !quiet && first.elapsed() < QUIET_WAIT {
            return FirmwareTick::Busy;
        }
        if !quiet {
            log.line("firmware: the lock lights didn't go quiet in 5 s; the update goes on (they write over Bluetooth, not the USB interface the update uses)");
        }
        *since = None;
    }
    let job = pending.take().expect("chosen");
    drop(pending);
    let shared = Arc::new(Mutex::new(Shared { status: Some(status), ..Shared::default() }));
    let s2 = shared.clone();
    let handle = std::thread::Builder::new()
        .name("firmware-update".into())
        .spawn(move || work(job, s2))
        .expect("spawn the firmware thread");
    *w = Some(Worker { id, handle, shared });
    FirmwareTick::Busy
}

fn work(job: Job, shared: Arc<Mutex<Shared>>) {
    let job_id = match &job {
        Job::Request(p) => p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")).unwrap_or_default().to_string(),
        Job::Retry(id, _) => id.clone(),
        Job::Recovery => "recovery".to_string(),
    };
    // Its run in the log at the end, however it ends: recovery's too.
    let _ran = RanGuard(job_id);
    let note = |line: String| shared.lock().unwrap_or_else(|e| e.into_inner()).log.push(line);
    let set_status = |id: &str, phase: &str, progress: &str| {
        shared.lock().unwrap_or_else(|e| e.into_inner()).status =
            Some(FirmwareStatus { id: id.into(), phase: phase.into(), progress: progress.into(), active: true });
    };
    let recovered = || shared.lock().unwrap_or_else(|e| e.into_inner()).recovered = true;
    let (id, result) = match &job {
        Job::Request(p) => {
            let id = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")).unwrap_or_default().to_string();
            (id.clone(), run(Some(p), None, &id, &note, &set_status, &recovered))
        }
        Job::Retry(id, content) => (id.clone(), run(None, Some((id.as_str(), content)), id, &note, &set_status, &recovered)),
        Job::Recovery => (String::new(), run(None, None, "", &note, &set_status, &recovered)),
    };
    match &result {
        Ok(line) => note(line.clone()),
        Err(e) => note(format!("[warn] {}{e}", if id.is_empty() { String::new() } else { format!("{id}: ") })),
    }
    if id.is_empty() {
        return;
    }
    let journal = txn::read_journal(&root().join(&id));
    let mut progress = match &result {
        Ok(l) => l.clone(),
        Err(e) => e.clone(),
    };
    // The owner's Cancel won its claim, whatever stopped the run first (a
    // lock that stayed busy, another account): the answer is the Cancel's.
    let dir = root().join(&id);
    if matches!(job, Job::Request(_)) && journal.is_err() && txn::decision(&dir) == Ok(Some(txn::Decision::Cancel)) {
        progress = "cancelled before it started: nothing was opened".into();
    }
    match (&job, &journal) {
        // Answered without a transaction of its own: durably, beside it.
        (Job::Request(_), Err(_)) => {
            if refuse_request(&inbox(), &id, &progress) {
                set_status(&id, "refused", &progress);
            } else {
                // Not answered until the answer is on disk: the window keeps
                // following it (Cancel still open), and it's never run again.
                UNANSWERED.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), progress.clone());
                set_status(&id, "answering", &format!("{progress} (this answer couldn't be saved yet: tried again)"));
            }
        }
        (Job::Retry(..), j) if result.is_err() => {
            refuse_request(&inbox(), &id, &progress);
            let phase = j.as_ref().map(|j| txn::phase_name(&j.phase)).unwrap_or("refused");
            set_status(&id, phase, &progress);
        }
        _ => {
            remove_request(&inbox(), &id);
            let phase = journal.map(|j| txn::phase_name(&j.phase).to_string()).unwrap_or_else(|_| "refused".into());
            set_status(&id, &phase, &progress);
        }
    }
}

fn run(
    request: Option<&Path>,
    retry: Option<(&str, &Result<String, String>)>,
    id: &str,
    note: &dyn Fn(String),
    set_status: &dyn Fn(&str, &str, &str),
    recovered: &dyn Fn(),
) -> Result<String, String> {
    let flasher = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(plat::FLASHER_EXE);
    // Refused before the claim, nothing touched: without the flasher a
    // handoff could only hold.
    if request.is_some() {
        if !flasher.is_file() {
            return Err(format!("no flasher beside the agent ({}): firmware updates need {}", flasher.display(), plat::APP_NAME));
        }
        plat::flasher_runs(&flasher)?;
    }
    // One exclusive guard from recovery to the restore's end, taken before
    // the board's handle opens, declared before every handle so it outlives
    // them. The loop has stopped its own board traffic.
    let guard = plat::take_board_waiting(Duration::from_secs(10))?
        .ok_or("the keyboard stayed busy for 10 s (another program using it)")?;
    let lock = txn::BoardLock::held(guard);
    // Under the lock, before any recovery I/O: another account's update
    // between its flash and its restore owns the keyboard.
    if let Some(why) = plat::other_account_updating()? {
        return Err(why);
    }
    let root = root();
    let say_rec = |m: &str| note(m.to_string());
    let recovery = txn::recover(&root, &lock)?;
    for (dir, why) in &recovery.blocked {
        note(format!("held: {} ({why})", dir.display()));
    }
    for mut t in recovery.open {
        let tid = t.journal.request.id.clone();
        // Another account sees it before its board I/O resumes.
        plat::mark_update(&t.dir)?;
        note(format!("{tid}: resuming at {}", txn::phase_name(&t.journal.phase)));
        let say = |m: &str| {
            note(format!("{tid}: {m}"));
            set_status(&tid, "resuming", m);
        };
        let hw = Hw { board: None, flasher: flasher.clone(), txn_dir: None, say: &say, source_tag: None, fn_esc: Default::default(), left: std::cell::Cell::new(true), test_flip: false, source_id: None };
        let p = finish::finish(&mut t, &hw, &feed::UPDATE_KEY, None, true, &finish::Timing::default(), &mut |m| say(m))?;
        settle(&t.dir, &flasher, &say);
        note(format!("{tid}: {}", txn::phase_name(&p)));
    }
    settle_all(&root, &flasher, &say_rec);
    recovered();

    if let Some((rid, seen)) = retry {
        // The owner's choice is used once: taken from the inbox before
        // anything is reopened, so a restart never repeats it; and it holds
        // only for the journal the owner saw (its phase and its notes'
        // count), never for a later end (F2's third verify, 9).
        // Taken from the inbox when it was chosen. Unreadable, or bound to no
        // journal: not the owner's choice of this one (F2's fourth verify, 4).
        let seen = seen.as_ref().map_err(|e| format!("the Try Again couldn't be read ({e}): choose again"))?;
        let want: serde_json::Value =
            serde_json::from_str(seen.trim()).map_err(|_| "the Try Again names no state of the update: choose again".to_string())?;
        let j = txn::read_journal(&root.join(rid))?;
        let now = serde_json::json!({ "phase": txn::phase_name(&j.phase), "notes": j.notes.len() });
        if want != now {
            return Err("the update changed since Try Again was pressed: look again, then choose".into());
        }
        // The owner's Try Again: checked as recovery judges it, then finished
        // from the evidence, never reflashed.
        // Checked, then marked for every account, then reopened (F2's
        // second verify, 6).
        let mut t = txn::owner_retry(&root, rid, &lock)?;
        // Another account's flash since: this backup is older than the
        // keyboard's settings now (F2's fifteenth verify, 4).
        if let Some(uid) = plat::flashed_elsewhere_since(t.journal.first_run_ns())? {
            return Err(format!(
                "another account ({uid}) has flashed the keyboard since: this update's backup is older than what's on it now, and isn't restored over it (it stays on disk)"
            ));
        }
        plat::mark_update(&t.dir)?;
        t.retry_by_owner()?;
        let say = |m: &str| {
            note(format!("{rid}: {m}"));
            set_status(rid, "retrying", m);
        };
        let hw = Hw { board: None, flasher: flasher.clone(), txn_dir: None, say: &say, source_tag: None, fn_esc: Default::default(), left: std::cell::Cell::new(true), test_flip: false, source_id: None };
        let p = finish::finish(&mut t, &hw, &feed::UPDATE_KEY, None, true, &finish::Timing::default(), &mut |m| say(m));
        settle(&t.dir, &flasher, &say);
        return p.map(|p| format!("{rid}: {}", txn::phase_name(&p)));
    }
    let Some(path) = request else { return Ok("recovery done".into()) };
    let dir = root.join(id);
    let result = run_request(path, id, &root, &lock, &flasher, note, set_status);
    // Whatever the path out: its own record settled, and a Cancel that won
    // its claim answered (F2's fourth verify, 6).
    if let Some(cancelled) = settle_own(&root, &dir, &lock, &flasher, &|m: &str| note(format!("{id}: {m}"))) {
        return Err(cancelled);
    }
    result
}

/// A request from the inbox, under the lock: answered from its record, or
/// refused, or run.
fn run_request(
    path: &Path,
    id: &str,
    root: &Path,
    lock: &txn::BoardLock,
    flasher: &Path,
    note: &dyn Fn(String),
    set_status: &dyn Fn(&str, &str, &str),
) -> Result<String, String> {
    let root = root.to_path_buf();
    let flasher = flasher.to_path_buf();
    let text = txn::read_regular(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let app: AppRequest = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if app.request.id != id {
        return Err(format!("{}: names the ID {}", path.display(), app.request.id));
    }
    // Cancelled before the agent claimed it (`ak820 firmware cancel` made its
    // directory with the Cancel in it): answered, nothing opened.
    let dir = root.join(id);
    if txn::decision(&dir) == Ok(Some(txn::Decision::Cancel)) && txn::read_journal(&dir).is_err() {
        return Err("cancelled before it started: nothing was opened".into());
    }
    // A request that has run is answered from its record, before anything
    // is opened (F2's review, 10).
    if let Some(o) = pipeline::recorded(&root, id) {
        return Ok(format!("{id}: already run: {o:?}"));
    }
    // It arrived while another update ran: busy, as the running agent would
    // have answered it, whatever restarts came between.
    // Its arrival: the later of its file's modification and status change
    // (a rename into the inbox moves the second, not the first).
    let arrived = txn::changed_ns(path).ok_or_else(|| format!("{}: its time can't be read", path.display()))?;
    if let Some(other) = txn::arrived_during(&root, id, arrived)?.or(txn::ran_since(&root, id, arrived)?) {
        return Err(format!("busy: another keyboard update ({other}) was running when this one was asked for"));
    }
    // Earlier updates standing block it before anything is marked or opened.
    let blockers = txn::blockers(&root)?;
    if !blockers.is_empty() {
        return Err(format!("earlier updates aren't finished: {blockers:?}"));
    }
    // The very keyboard the window showed, by its registry entry, alone at
    // its port: one replaced since (unplugged and another put in) isn't it,
    // whatever its build (codex, F4's second round). Checked under the board
    // lock, before anything is claimed or opened.
    if let Some(want) = app.request.source_id {
        if !source_still_there(&hw::UsbSnapshot::now()?, &app.request.location, want) {
            return Err(
                "the keyboard at that USB port isn't the one the window showed (it was unplugged or replaced since): nothing was opened; start the update again"
                    .into(),
            );
        }
    }
    set_status(id, "claimed", "opening the keyboard");
    let dev = plat::open_board().map_err(|e| format!("the keyboard: {e}"))?;
    // The board opened is the keyboard the window showed: the USB device
    // behind this very handle, at the request's port with its registry
    // entry, checked before any backup (codex, F4's third round, 1). The
    // wait for update mode takes only it as its source (Hw::source_id).
    #[cfg(windows)]
    if let Some(want) = app.request.source_id {
        match dev.usb_identity() {
            Ok((at, id)) if at == app.request.location && id == want => {}
            Ok(_) => {
                return Err(
                    "the keyboard opened isn't the one the window showed (it was replaced since): nothing was changed; start the update again"
                        .into(),
                )
            }
            Err(e) => return Err(format!("the keyboard's identity: {e}")),
        }
    }
    let say = |m: &str| {
        note(format!("{id}: {m}"));
        let phase = txn::read_journal(&root.join(id)).map(|j| txn::phase_name(&j.phase)).unwrap_or("claimed");
        set_status(id, phase, m);
    };
    let source = u32::from_str_radix(app.request.source_token.trim_start_matches("0x"), 16).ok();
    let hw = Hw {
        board: Some(&dev),
        flasher: flasher.clone(),
        txn_dir: Some(root.join(id)),
        say: &say,
        source_tag: source.and_then(|tok| feed::tag_of(tok, app.feed.as_bytes(), app.feed_sig.trim(), &feed::UPDATE_KEY)),
        fn_esc: Default::default(),
        left: std::cell::Cell::new(false),
        test_flip: false,
        source_id: app.request.source_id,
    };
    let stamp = crate::logfile::stamp(&plat::SystemHost);
    let inp = pipeline::Inputs {
        root: &root,
        lock: &root.join("unused.lock"),
        feed: app.feed.as_bytes(),
        feed_sig: app.feed_sig.trim(),
        now_unix: &txn::unix_now,
        arrived_ns: Some(arrived),
        saved: &stamp,
    };
    let dir = root.join(id);
    plat::mark_update(&dir)?;
    say(&format!("updating to {} ({})", app.request.tag, app.request.flavor));
    let outcome = pipeline::run_locked(&dev, &hw, app.request, &inp, lock);
    let result = match outcome {
        Ok(pipeline::Outcome::HandedOff { authorized, .. }) => {
            let mut t = txn::Txn { journal: txn::read_journal(&dir)?, dir: dir.clone() };
            finish::finish(&mut t, &hw, &feed::UPDATE_KEY, Some(&authorized), false, &finish::Timing::default(), &mut |m| say(m))
                .map(|p| format!("{id}: {}", txn::phase_name(&p)))
        }
        Ok(o @ (pipeline::Outcome::Blocked(_) | pipeline::Outcome::Busy | pipeline::Outcome::InProgress)) => Err(format!("{o:?}")),
        Ok(other) => Ok(format!("{id}: not flashed: {other:?}")),
        Err(e) => Err(e),
    };
    result
}

/// The end of a request's own run, under its lock: its record settled; its
/// marker gone if its directory is (by an explicit NotFound, never a failed
/// look); and a Cancel that won the claim (the owner's, before the agent's
/// mkdir) settled as recovery settles it and answered cancelled (F2's third
/// verify, 6).
pub fn settle_own(root: &Path, dir: &Path, lock: &txn::BoardLock, flasher: &Path, say: &dyn Fn(&str)) -> Option<String> {
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = plat::clear_update(dir);
            None
        }
        Err(_) => None,
        Ok(_) if txn::read_journal(dir).is_err() && txn::decision(dir) == Ok(Some(txn::Decision::Cancel)) => {
            let _ = txn::recover(root, lock);
            if txn::settled(dir) {
                let _ = plat::clear_update(dir);
            }
            Some("cancelled before it started: nothing was opened".into())
        }
        Ok(_) => {
            settle(dir, flasher, say);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_keyboard_is_the_one_alone_at_its_port_by_its_registry_entry() {
        let snap = |k: &[(&str, u64)]| hw::UsbSnapshot { keyboards: k.iter().map(|(l, i)| (l.to_string(), *i)).collect(), bootloaders: vec![] };
        assert!(source_still_there(&snap(&[("A", 7), ("B", 9)]), "A", 7));
        assert!(!source_still_there(&snap(&[("A", 8)]), "A", 7), "another plugged in at the port since");
        assert!(!source_still_there(&snap(&[("B", 7)]), "A", 7), "not at the port");
        assert!(!source_still_there(&snap(&[]), "A", 7), "gone");
        assert!(!source_still_there(&snap(&[("A", 7), ("A", 7)]), "A", 7), "not alone there");
        // A request without one is unchanged: no field written, none read.
        let r = txn::tests::request("app-1");
        assert!(!serde_json::to_string(&r).unwrap().contains("source_id"));
        let with: txn::Request = serde_json::from_str(&serde_json::to_string(&r).unwrap().replacen('{', "{\"source_id\": 5,", 1)).unwrap();
        assert_eq!(with.source_id, Some(5));
    }

    #[test]
    fn a_writer_tests_length_is_60_s_or_what_its_file_says_and_nothing_else() {
        assert_eq!(writer_test_secs(""), Ok(60), "empty");
        assert_eq!(writer_test_secs(" \r\n\t"), Ok(60), "whitespace only");
        assert_eq!(writer_test_secs("120"), Ok(120));
        assert_eq!(writer_test_secs("120\r\n"), Ok(120), "echo's line end");
        assert_eq!(writer_test_secs("1"), Ok(1), "the least");
        assert_eq!(writer_test_secs("600"), Ok(600), "the most");
        for bad in ["0", "601", "-5", "+5", "12 0", "1e2", "0x10", "abc", "120s", "99999999999999999999", "١٢٠"] {
            assert!(writer_test_secs(bad).is_err(), "{bad:?} refused, not a silent 60");
        }
    }

    #[test]
    fn the_apps_request_parses_with_the_feed_text_kept_exactly() {
        let feed = "{\"schema\": 1,\n \"tag\": \"v0.6.1\"}";
        let text = serde_json::json!({
            "id": "app-1", "source_token": "0x6536cbc3", "location": "51589632", "tag": "v0.6.1",
            "flavor": "daily", "unknown_confirmed": true, "expires": 1796785600u64, "image": "/x/fw.bin",
            "feed": feed, "feed_sig": "c2ln"
        })
        .to_string();
        let r: AppRequest = serde_json::from_str(&text).unwrap();
        assert_eq!(r.feed, feed, "the signed bytes, unchanged");
        assert_eq!((r.request.id.as_str(), r.request.unknown_confirmed, r.request.expires), ("app-1", true, 1796785600));
    }

    #[test]
    fn only_a_regular_json_named_as_an_id_is_a_request_and_the_oldest_first() {
        let d = crate::firmware::txn::tests::scratch("inbox");
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(next_request(&d), None);
        std::fs::write(d.join(".app-0.json.tmp"), "x").unwrap();
        std::fs::write(d.join("bad name.json"), "x").unwrap();
        std::fs::create_dir(d.join("dir-1.json")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hosts", d.join("link-1.json")).unwrap();
        assert_eq!(next_request(&d), None, "temporaries, bad names, directories and links aren't requests");
        std::fs::write(d.join("app-2.json"), "{}").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(d.join("app-3.json"), "{}").unwrap();
        std::fs::write(d.join("app-9.retry"), "").unwrap();
        assert_eq!(next_request(&d), Some(d.join("app-2.json")));
        assert!(refuse_request(&d, "app-2", "busy"));
        assert!(!d.join("app-2.json").exists());
        assert_eq!(std::fs::read_to_string(d.join("app-2.refused")).unwrap(), "busy\n");
        assert_eq!(next_request(&d), Some(d.join("app-3.json")), "neither a .refused nor a .retry is a request");
        assert_eq!(inbox_files(&d, ".retry").into_iter().map(|(i, _)| i).collect::<Vec<_>>(), vec!["app-9"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_request_whose_answer_was_published_is_never_run() {
        let d = crate::firmware::txn::tests::scratch("inbox-answered");
        std::fs::create_dir_all(&d).unwrap();
        // A crash between the answer and the request's removal.
        std::fs::write(d.join("app-1.json"), "{}").unwrap();
        std::fs::write(d.join("app-1.refused"), "busy\n").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(d.join("app-2.json"), "{}").unwrap();
        assert_eq!(next_request(&d), Some(d.join("app-2.json")));
        assert!(!d.join("app-1.json").exists(), "answered: removed, not run");
        assert!(d.join("app-1.refused").exists(), "its answer kept for the app");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_answer_that_cant_be_published_leaves_the_request() {
        let d = crate::firmware::txn::tests::scratch("inbox-ro");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("app-1.json"), "{}").unwrap();
        // The answer's place is taken by a directory: the rename fails.
        std::fs::create_dir(d.join("app-1.refused")).unwrap();
        std::fs::write(d.join("app-1.refused").join("x"), "").unwrap();
        assert!(!refuse_request(&d, "app-1", "busy"));
        assert!(d.join("app-1.json").exists(), "kept until its answer stands");
        let _ = std::fs::remove_dir_all(&d);
    }
}
