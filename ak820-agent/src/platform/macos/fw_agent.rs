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
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::firmware::{evidence, feed, finish, pipeline, txn};
use crate::logfile::Log;
use crate::platform::FirmwareTick;
use crate::status::{FirmwareStatus, Status};

use super::fw_hw::{self, MacHw};
use super::radio_lock;

/// What the app writes.
#[derive(Deserialize, Debug)]
pub struct AppRequest {
    #[serde(flatten)]
    pub request: txn::Request,
    /// The feed's text, exactly as signed.
    pub feed: String,
    pub feed_sig: String,
}

pub fn root() -> PathBuf {
    super::daemon::state_dir().join("firmware")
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
    Retry(String),
    Recovery,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static NEXT_LOOK: Mutex<Option<Instant>> = Mutex::new(None);
/// When the loop was first asked to quiet the lock lights for a job.
static QUIET_SINCE: Mutex<Option<Instant>> = Mutex::new(None);
/// How long a job waits for the lock lights to go quiet before it starts.
const QUIET_WAIT: Duration = Duration::from_secs(5);
/// Recovery at the agent's start is done: set only once it ran to its end
/// (or there was nothing to recover), so a lock that timed out tries again.
static RECOVERED: AtomicBool = AtomicBool::new(false);

/// The inbox's files with this suffix, oldest first: regular files whose
/// names are a valid ID and the suffix.
fn inbox_files(dir: &Path, suffix: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(std::time::SystemTime, String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_name()?.to_str()?.strip_suffix(suffix)?.to_string();
            let m = std::fs::symlink_metadata(&p).ok()?;
            (txn::valid_id(&stem) && m.file_type().is_file()).then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), stem, p))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, id, p)| (id, p)).collect()
}

fn next_request(dir: &Path) -> Option<PathBuf> {
    inbox_files(dir, ".json").into_iter().next().map(|(_, p)| p)
}

/// A request answered without a transaction of its own: `<id>.refused`,
/// written and synced, and only then the request removed. If the answer
/// can't be published, the request stays.
pub fn refuse_request(dir: &Path, id: &str, why: &str) -> bool {
    let tmp = dir.join(format!(".{id}.refused.tmp"));
    let published = std::fs::write(&tmp, format!("{why}\n"))
        .and_then(|_| std::fs::File::open(&tmp).and_then(|f| f.sync_all()))
        .and_then(|_| std::fs::rename(&tmp, dir.join(format!("{id}.refused"))))
        .is_ok()
        && txn::sync_dir(dir).is_ok();
    if published {
        let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
    }
    published
}

/// Whether `dir`'s keyboard may be sent back from update mode, proved from
/// its record: an update that has ended, every attempt (if any) refused or
/// failed with nothing erased or programmed, its update-mode instance seen,
/// and that same instance alone at its location now (F2's first verify, 6).
fn may_send_back(dir: &Path, j: &txn::Journal) -> Option<u64> {
    if !j.phase.finished() || j.phase == txn::Phase::Done {
        return None;
    }
    let untouched = (1..=j.attempts).all(|k| {
        matches!(evidence::result(&dir.join(format!("attempt-{k}"))), Ok(Some(r)) if !r.erase_started && !r.programmed)
    });
    let id = j.bootloader_id?;
    (untouched && fw_hw::bootloader_alone_at(&j.request.location).ok().flatten() == Some(id)).then_some(id)
}

/// After a run, or at recovery: a keyboard an update left in update mode is
/// sent back to its firmware (`--reboot-only`) when its record proves it
/// unerased and the same device is alone there; otherwise the cold exit is
/// said. The account's marker goes once its update has ended.
pub fn settle(dir: &Path, flasher: &Path, say: &dyn Fn(&str)) {
    let Ok(mut j) = txn::read_journal(dir) else { return };
    if j.left_in_update_mode && j.phase.finished() {
        let note = match may_send_back(dir, &j) {
            Some(id) => match fw_hw::reboot_only(flasher, &j.request.location, id, dir) {
                Ok(()) => "the keyboard was sent back to its firmware; nothing was erased".to_string(),
                Err(e) => format!("the keyboard couldn't be sent back ({e}): move its slider to the cable and unplug it for 10 s"),
            },
            None => "if the keyboard still looks off, it's in update mode: move its slider to the cable and unplug it for 10 s".to_string(),
        };
        say(&note);
        j.notes.push(note);
        j.left_in_update_mode = false;
        let _ = txn::write_journal(dir, &j);
    }
    if j.phase.finished() {
        let _ = radio_lock::clear_update(dir);
    }
}

/// Every transaction's cleanup that a crash may have cut short: each ended
/// one still marked as leaving its keyboard in update mode, and this
/// account's marker when the update it names has ended or is gone.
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
    if let Ok(Some(marked)) = radio_lock::marked_update() {
        match txn::read_journal(&marked) {
            Ok(j) if !j.phase.finished() => {}
            _ => {
                let _ = radio_lock::clear_update(&marked);
            }
        }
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
            // Another new request while one runs is answered busy (F1's
            // guarantee); one with a record waits for its replay.
            for (id, _) in inbox_files(&inbox(), ".json") {
                if id != worker.id && !root().join(&id).exists() {
                    log.line(&format!("firmware: {id}: busy, another update is running"));
                    refuse_request(&inbox(), &id, "busy: another keyboard update is running");
                }
            }
            return FirmwareTick::Busy;
        }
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
        if let Some(f) = shared.status.as_mut() {
            f.active = false;
        }
        st.firmware = shared.status.clone();
        return FirmwareTick::Ended;
    }
    let starting = QUIET_SINCE.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if !starting {
        // Looked at once a second: a listing, nothing opened.
        let mut next = NEXT_LOOK.lock().unwrap_or_else(|e| e.into_inner());
        if next.is_some_and(|n| Instant::now() < n) {
            return FirmwareTick::Idle;
        }
        *next = Some(Instant::now() + Duration::from_secs(1));
    }
    let recover = !RECOVERED.load(Ordering::SeqCst) && {
        let needed = txn::needs_recovery(&root())
            || radio_lock::marked_update().ok().flatten().is_some()
            || txn::any_left_in_update_mode(&root());
        if !needed {
            RECOVERED.store(true, Ordering::SeqCst);
        }
        needed
    };
    let job = if let Some(p) = next_request(&inbox()) {
        Job::Request(p)
    } else if let Some((id, _)) = inbox_files(&inbox(), ".retry").into_iter().next() {
        Job::Retry(id)
    } else if recover {
        Job::Recovery
    } else {
        *QUIET_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return FirmwareTick::Idle;
    };
    let id = match &job {
        Job::Request(p) => p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")).unwrap_or_default().to_string(),
        Job::Retry(id) => id.clone(),
        Job::Recovery => String::new(),
    };
    // Active at once, before the worker's first word: the app's hands-off
    // rule holds from this heartbeat on (F2's review, 12).
    let status = FirmwareStatus {
        id: if id.is_empty() { "recovery".into() } else { id.clone() },
        phase: match &job {
            Job::Request(_) => "claimed".into(),
            Job::Retry(_) => "retrying".into(),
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
        Job::Retry(id) => (id.clone(), run(None, Some(id), id, &note, &set_status, &recovered)),
        Job::Recovery => (String::new(), run(None, None, "", &note, &set_status, &recovered)),
    };
    match &result {
        Ok(line) => note(line.clone()),
        Err(e) => note(format!("[warn] {}{e}", if id.is_empty() { String::new() } else { format!("{id}: ") })),
    }
    if id.is_empty() {
        return;
    }
    if let Job::Retry(_) = job {
        let _ = std::fs::remove_file(inbox().join(format!("{id}.retry")));
    }
    let journal = txn::read_journal(&root().join(&id));
    let progress = match &result {
        Ok(l) => l.clone(),
        Err(e) => e.clone(),
    };
    match (&job, &journal) {
        // Answered without a transaction of its own: durably, beside it.
        (Job::Request(_), Err(_)) => {
            refuse_request(&inbox(), &id, &progress);
            set_status(&id, "refused", &progress);
        }
        (Job::Retry(_), Ok(j)) if result.is_err() => {
            refuse_request(&inbox(), &id, &progress);
            set_status(&id, txn::phase_name(&j.phase), &progress);
        }
        _ => {
            let _ = std::fs::remove_file(inbox().join(format!("{id}.json")));
            let phase = journal.map(|j| txn::phase_name(&j.phase).to_string()).unwrap_or_else(|_| "refused".into());
            set_status(&id, &phase, &progress);
        }
    }
}

fn run(
    request: Option<&Path>,
    retry: Option<&str>,
    id: &str,
    note: &dyn Fn(String),
    set_status: &dyn Fn(&str, &str, &str),
    recovered: &dyn Fn(),
) -> Result<String, String> {
    let flasher = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("sonixflasher");
    // Refused before the claim, nothing touched: without the flasher a
    // handoff could only hold.
    if request.is_some() {
        if !flasher.is_file() {
            return Err(format!("no flasher beside the agent ({}): firmware updates need AK820 Agent.app", flasher.display()));
        }
        fw_hw::flasher_runs(&flasher)?;
    }
    // One exclusive guard from recovery to the restore's end, taken before
    // the board's handle opens, declared before every handle so it outlives
    // them. The loop has stopped its own board traffic.
    let guard = radio_lock::take_board_waiting(Duration::from_secs(10))?
        .ok_or("the keyboard stayed busy for 10 s (another program using it)")?;
    let lock = txn::BoardLock::held(guard);
    // Under the lock, before any recovery I/O: another account's update
    // between its flash and its restore owns the keyboard.
    if let Some(why) = radio_lock::other_account_updating()? {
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
        note(format!("{tid}: resuming at {}", txn::phase_name(&t.journal.phase)));
        let say = |m: &str| {
            note(format!("{tid}: {m}"));
            set_status(&tid, "resuming", m);
        };
        let hw = MacHw { board: None, flasher: flasher.clone(), txn_dir: None, say: &say, prompt: String::new(), left: std::cell::Cell::new(true) };
        let p = finish::finish(&mut t, &hw, &feed::UPDATE_KEY, None, true, &finish::Timing::default(), &mut |m| say(m))?;
        settle(&t.dir, &flasher, &say);
        note(format!("{tid}: {}", txn::phase_name(&p)));
    }
    settle_all(&root, &flasher, &say_rec);
    recovered();

    if let Some(rid) = retry {
        // The owner's Try Again: checked as recovery judges it, then finished
        // from the evidence, never reflashed.
        let mut t = txn::owner_retry(&root, rid, &lock)?;
        radio_lock::mark_update(&t.dir)?;
        let say = |m: &str| {
            note(format!("{rid}: {m}"));
            set_status(rid, "retrying", m);
        };
        let hw = MacHw { board: None, flasher: flasher.clone(), txn_dir: None, say: &say, prompt: String::new(), left: std::cell::Cell::new(true) };
        let p = finish::finish(&mut t, &hw, &feed::UPDATE_KEY, None, true, &finish::Timing::default(), &mut |m| say(m));
        settle(&t.dir, &flasher, &say);
        return p.map(|p| format!("{rid}: {}", txn::phase_name(&p)));
    }
    let Some(path) = request else { return Ok("recovery done".into()) };

    let text = txn::read_regular(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let app: AppRequest = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if app.request.id != id {
        return Err(format!("{}: names the ID {}", path.display(), app.request.id));
    }
    // A request that has run is answered from its record, before anything
    // is opened (F2's review, 10).
    if let Some(o) = pipeline::recorded(&root, id) {
        return Ok(format!("{id}: already run: {o:?}"));
    }
    // Earlier updates standing block it before anything is marked or opened.
    let blockers = txn::blockers(&root)?;
    if !blockers.is_empty() {
        return Err(format!("earlier updates aren't finished: {blockers:?}"));
    }
    set_status(id, "claimed", "opening the keyboard");
    let dev = super::device::open_board().map_err(|e| format!("the keyboard: {e}"))?;
    let say = |m: &str| {
        note(format!("{id}: {m}"));
        let phase = txn::read_journal(&root.join(id)).map(|j| txn::phase_name(&j.phase)).unwrap_or("claimed");
        set_status(id, phase, m);
    };
    let source = u32::from_str_radix(app.request.source_token.trim_start_matches("0x"), 16).ok();
    let hw = MacHw {
        board: Some(&dev),
        flasher: flasher.clone(),
        txn_dir: Some(root.join(id)),
        say: &say,
        prompt: fw_hw::update_mode_prompt(source.and_then(feed::bundled_tag).as_deref()),
        left: std::cell::Cell::new(false),
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
    let stamp = crate::logfile::stamp(&super::host::SystemHost);
    let inp = pipeline::Inputs {
        root: &root,
        lock: &root.join("unused.lock"),
        feed: app.feed.as_bytes(),
        feed_sig: app.feed_sig.trim(),
        now_unix: now,
        saved: &stamp,
    };
    let dir = root.join(id);
    radio_lock::mark_update(&dir)?;
    say(&format!("updating to {} ({})", app.request.tag, app.request.flavor));
    let outcome = pipeline::run_locked(&dev, &hw, app.request, &inp, &lock);
    let result = match outcome {
        Ok(pipeline::Outcome::HandedOff { length, sha256, .. }) => {
            let mut t = txn::Txn { journal: txn::read_journal(&dir)?, dir: dir.clone() };
            finish::finish(&mut t, &hw, &feed::UPDATE_KEY, Some((length, &sha256)), false, &finish::Timing::default(), &mut |m| say(m))
                .map(|p| format!("{id}: {}", txn::phase_name(&p)))
        }
        Ok(o @ (pipeline::Outcome::Blocked(_) | pipeline::Outcome::Busy | pipeline::Outcome::InProgress)) => Err(format!("{o:?}")),
        Ok(other) => Ok(format!("{id}: not flashed: {other:?}")),
        Err(e) => Err(e),
    };
    if dir.exists() {
        settle(&dir, &flasher, &say);
    } else {
        let _ = radio_lock::clear_update(&dir);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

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
