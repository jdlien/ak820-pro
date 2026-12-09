//! The agent's side of a firmware update on the Mac (F2 and F3 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): the app's request inbox, recovery at
//! the agent's start, and the update itself on a thread of its own, while the
//! agent's loop leaves the board alone and keeps its heartbeat.
//!
//! The app writes `firmware/requests/<id>.json` by write-then-rename: the
//! request (`txn::Request`'s fields) plus the signed feed's exact text and
//! its signature. The claim (`txn::claim`'s exclusive `mkdir`) makes a
//! repeated request answer from its record, before anything is opened. A
//! request refused before its claim, or while another update runs, is
//! answered in `requests/<id>.refused`. The request file is removed when its
//! run ends.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::firmware::{feed, finish, pipeline, txn};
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

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static NEXT_LOOK: Mutex<Option<Instant>> = Mutex::new(None);
/// Recovery at the agent's start is done: set only once it ran to its end
/// (or there was nothing to recover), so a lock that timed out tries again.
static RECOVERED: AtomicBool = AtomicBool::new(false);

/// The requests in the inbox, oldest first: regular `<id>.json` files whose
/// names are valid IDs.
fn requests(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(std::time::SystemTime, String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
            let m = std::fs::symlink_metadata(&p).ok()?;
            (txn::valid_id(&stem) && m.file_type().is_file()).then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), stem, p))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, id, p)| (id, p)).collect()
}

fn next_request(dir: &Path) -> Option<PathBuf> {
    requests(dir).into_iter().next().map(|(_, p)| p)
}

/// A request answered without a transaction: `<id>.refused`, and the
/// request removed.
pub fn refuse_request(dir: &Path, id: &str, why: &str) {
    let tmp = dir.join(format!(".{id}.refused.tmp"));
    if std::fs::write(&tmp, format!("{why}\n")).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(format!("{id}.refused")));
    }
    let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
}

/// After a run: a keyboard this update left alone and unerased in update
/// mode is sent back to its firmware (`--reboot-only`), and the account's
/// marker goes once the update has ended.
pub fn settle(dir: &Path, flasher: &Path, say: &dyn Fn(&str)) {
    let Ok(mut j) = txn::read_journal(dir) else { return };
    if j.left_in_update_mode {
        let here = fw_hw::bootloader_alone_at(&j.request.location).ok().flatten();
        let note = if here.is_some() && here == j.bootloader_id {
            match fw_hw::reboot_only(flasher, &j.request.location, dir) {
                Ok(()) => "the keyboard was sent back to its firmware; nothing was erased".to_string(),
                Err(e) => format!("the keyboard couldn't be sent back ({e}): move its slider to the cable and unplug it for 10 s"),
            }
        } else {
            "the keyboard is no longer alone in update mode where it was: if it is, move its slider to the cable and unplug it for 10 s".to_string()
        };
        say(&note);
        j.notes.push(note);
        j.left_in_update_mode = false;
        let _ = txn::write_journal(dir, &j);
    }
    if j.phase.finished() {
        let _ = radio_lock::clear_update();
    }
}

/// The agent's loop calls this every pass.
pub fn tick(st: &mut Status, log: &Log) -> FirmwareTick {
    let mut w = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(worker) = w.as_ref() {
        let mut shared = worker.shared.lock().unwrap_or_else(|e| e.into_inner());
        for line in shared.log.drain(..) {
            log.line(&format!("firmware: {line}"));
        }
        st.firmware = shared.status.clone();
        drop(shared);
        // Another request while one runs is answered busy (F1's guarantee).
        for (id, _) in requests(&inbox()) {
            if id != worker.id {
                log.line(&format!("firmware: {id}: busy, another update is running"));
                refuse_request(&inbox(), &id, "busy: another keyboard update is running");
            }
        }
        if !worker.handle.is_finished() {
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
    // Looked at once a second: a listing, nothing opened.
    {
        let mut next = NEXT_LOOK.lock().unwrap_or_else(|e| e.into_inner());
        if next.is_some_and(|n| Instant::now() < n) {
            return FirmwareTick::Idle;
        }
        *next = Some(Instant::now() + Duration::from_secs(1));
    }
    let recover = !RECOVERED.load(Ordering::SeqCst) && {
        let needed = txn::needs_recovery(&root());
        if !needed {
            RECOVERED.store(true, Ordering::SeqCst);
        }
        needed
    };
    let request = next_request(&inbox());
    if request.is_none() && !recover {
        return FirmwareTick::Idle;
    }
    let id = request
        .as_deref()
        .and_then(|p| p.file_name()?.to_str()?.strip_suffix(".json").map(String::from))
        .unwrap_or_default();
    // Active at once, before the worker's first word: the app's hands-off
    // rule holds from this heartbeat on (F2's review, 12).
    let status = FirmwareStatus {
        id: if id.is_empty() { "recovery".into() } else { id.clone() },
        phase: if request.is_some() { "claimed".into() } else { "recovering".into() },
        progress: if request.is_some() { "starting".into() } else { "settling an unfinished update".into() },
        active: true,
    };
    st.firmware = Some(status.clone());
    let shared = Arc::new(Mutex::new(Shared { status: Some(status), ..Shared::default() }));
    let s2 = shared.clone();
    let handle = std::thread::Builder::new()
        .name("firmware-update".into())
        .spawn(move || work(request, s2))
        .expect("spawn the firmware thread");
    *w = Some(Worker { id, handle, shared });
    FirmwareTick::Busy
}

fn work(request: Option<PathBuf>, shared: Arc<Mutex<Shared>>) {
    let note = |line: String| shared.lock().unwrap_or_else(|e| e.into_inner()).log.push(line);
    let set_status = |id: &str, phase: &str, progress: &str| {
        shared.lock().unwrap_or_else(|e| e.into_inner()).status =
            Some(FirmwareStatus { id: id.into(), phase: phase.into(), progress: progress.into(), active: true });
    };
    let recovered = || shared.lock().unwrap_or_else(|e| e.into_inner()).recovered = true;
    let id = request
        .as_deref()
        .and_then(|p| p.file_name()?.to_str()?.strip_suffix(".json").map(String::from))
        .unwrap_or_default();
    let result = run(request.as_deref(), &id, &note, &set_status, &recovered);
    match &result {
        Ok(line) => note(line.clone()),
        Err(e) => note(format!("[warn] {}{e}", if id.is_empty() { String::new() } else { format!("{id}: ") })),
    }
    if id.is_empty() {
        return;
    }
    let journal = txn::read_journal(&root().join(&id));
    match (&result, &journal) {
        // Refused before its claim: answered beside the request.
        (Err(e), Err(_)) => {
            refuse_request(&inbox(), &id, e);
            set_status(&id, "refused", e);
        }
        _ => {
            let _ = std::fs::remove_file(inbox().join(format!("{id}.json")));
            let phase = journal.map(|j| txn::phase_name(&j.phase).to_string()).unwrap_or_else(|_| "refused".into());
            let progress = match &result {
                Ok(l) => l.clone(),
                Err(e) => e.clone(),
            };
            set_status(&id, &phase, &progress);
        }
    }
}

fn run(
    request: Option<&Path>,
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
    let root = root();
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
        let hw = MacHw { board: None, flasher: flasher.clone(), txn_dir: None, say: &say, left: std::cell::Cell::new(true) };
        let p = finish::finish(&mut t, &hw, &feed::UPDATE_KEY, true, &finish::Timing::default(), &mut |m| say(m))?;
        settle(&t.dir, &flasher, &say);
        note(format!("{tid}: {}", txn::phase_name(&p)));
    }
    recovered();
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
    if let Some(why) = radio_lock::other_account_updating()? {
        return Err(why);
    }
    set_status(id, "claimed", "opening the keyboard");
    let dev = super::device::open_board().map_err(|e| format!("the keyboard: {e}"))?;
    let say = |m: &str| {
        note(format!("{id}: {m}"));
        let phase = txn::read_journal(&root.join(id)).map(|j| txn::phase_name(&j.phase)).unwrap_or("claimed");
        set_status(id, phase, m);
    };
    let hw = MacHw {
        board: Some(&dev),
        flasher: flasher.clone(),
        txn_dir: Some(root.join(id)),
        say: &say,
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
    radio_lock::mark_update(&root.join(id))?;
    say(&format!("updating to {} ({})", app.request.tag, app.request.flavor));
    let outcome = pipeline::run_locked(&dev, &hw, app.request, &inp, &lock);
    let result = match outcome {
        Ok(pipeline::Outcome::HandedOff { .. }) => {
            let dir = root.join(id);
            let mut t = txn::Txn { journal: txn::read_journal(&dir)?, dir };
            finish::finish(&mut t, &hw, &feed::UPDATE_KEY, false, &finish::Timing::default(), &mut |m| say(m))
                .map(|p| format!("{id}: {}", txn::phase_name(&p)))
        }
        Ok(other) => Ok(format!("{id}: not flashed: {other:?}")),
        Err(e) => Err(e),
    };
    if root.join(id).exists() {
        settle(&root.join(id), &flasher, &say);
    } else {
        let _ = radio_lock::clear_update();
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
        assert_eq!(next_request(&d), Some(d.join("app-2.json")));
        refuse_request(&d, "app-2", "busy");
        assert!(!d.join("app-2.json").exists());
        assert_eq!(std::fs::read_to_string(d.join("app-2.refused")).unwrap(), "busy\n");
        assert_eq!(next_request(&d), Some(d.join("app-3.json")), "a .refused answer isn't a request");
        let _ = std::fs::remove_dir_all(&d);
    }
}
