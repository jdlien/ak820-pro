//! The agent's side of a firmware update on the Mac (F2 and F3 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): the app's request inbox, recovery at
//! the agent's start, and the update itself on a thread of its own, while the
//! agent's loop leaves the board alone and keeps its heartbeat.
//!
//! The app writes `firmware/requests/<id>.json` by write-then-rename: the
//! request (`txn::Request`'s fields) plus the signed feed's exact text and
//! its signature. The claim (`txn::claim`'s exclusive `mkdir`) makes a
//! repeated request answer from its record; the request file is removed when
//! its run ends, so a crash leaves it to be answered again, never rerun.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::firmware::{finish, pipeline, txn};
use crate::logfile::Log;
use crate::platform::FirmwareTick;
use crate::status::{FirmwareStatus, Status};

use super::fw_hw::MacHw;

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
}

struct Worker {
    handle: JoinHandle<()>,
    shared: Arc<Mutex<Shared>>,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static NEXT_LOOK: Mutex<Option<Instant>> = Mutex::new(None);
static RECOVERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The oldest request in the inbox, if any: a regular `<id>.json` whose name
/// is a valid ID.
fn next_request(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_name()?.to_str()?.strip_suffix(".json")?.to_string();
            let m = std::fs::symlink_metadata(&p).ok()?;
            (txn::valid_id(&stem) && m.file_type().is_file()).then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), p))
        })
        .collect();
    found.sort();
    found.into_iter().next().map(|(_, p)| p)
}

/// Any transaction that recovery must settle: at or past `flashing`, or
/// anything else unfinished.
fn needs_recovery(root: &Path) -> bool {
    txn::blockers(root).map(|b| !b.is_empty()).unwrap_or(false)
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
        if !worker.handle.is_finished() {
            return FirmwareTick::Busy;
        }
        let worker = w.take().expect("present");
        let _ = worker.handle.join();
        let mut shared = worker.shared.lock().unwrap_or_else(|e| e.into_inner());
        for line in shared.log.drain(..) {
            log.line(&format!("firmware: {line}"));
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
    let first = !RECOVERED.swap(true, std::sync::atomic::Ordering::SeqCst);
    let request = next_request(&inbox());
    if request.is_none() && !(first && needs_recovery(&root())) {
        return FirmwareTick::Idle;
    }
    let shared = Arc::new(Mutex::new(Shared::default()));
    let s2 = shared.clone();
    let log_path = log.path().to_path_buf();
    let handle = std::thread::Builder::new()
        .name("firmware-update".into())
        .spawn(move || work(request, first, s2, log_path))
        .expect("spawn the firmware thread");
    *w = Some(Worker { handle, shared });
    FirmwareTick::Busy
}

fn work(request: Option<PathBuf>, first: bool, shared: Arc<Mutex<Shared>>, log_path: PathBuf) {
    let note = |line: String| shared.lock().unwrap_or_else(|e| e.into_inner()).log.push(line);
    let set_status = |id: &str, phase: &str, progress: &str| {
        shared.lock().unwrap_or_else(|e| e.into_inner()).status =
            Some(FirmwareStatus { id: id.into(), phase: phase.into(), progress: progress.into(), active: true });
    };
    let id = request
        .as_deref()
        .and_then(|p| p.file_name()?.to_str()?.strip_suffix(".json").map(String::from))
        .unwrap_or_default();
    let result = run(request.as_deref(), first, &id, &note, &set_status);
    match &result {
        Ok(line) => note(line.clone()),
        Err(e) => note(format!("[warn] {e}")),
    }
    // The run's own record stands; the request is answered.
    if let Some(p) = &request {
        let _ = std::fs::remove_file(p);
    }
    let phase = txn::read_journal(&root().join(&id)).map(|j| txn::phase_name(&j.phase).to_string()).unwrap_or_else(|_| "refused".into());
    if !id.is_empty() {
        let progress = match &result {
            Ok(l) => l.clone(),
            Err(e) => e.clone(),
        };
        set_status(&id, &phase, &progress);
    }
    let _ = log_path;
}

fn run(
    request: Option<&Path>,
    first: bool,
    id: &str,
    note: &dyn Fn(String),
    set_status: &dyn Fn(&str, &str, &str),
) -> Result<String, String> {
    let flasher = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("sonixflasher");
    // One exclusive guard from recovery to the restore's end, taken before
    // the board's handle opens. The loop has stopped its own board traffic.
    let guard = super::radio_lock::take_board_waiting(Duration::from_secs(10))?
        .ok_or("the keyboard stayed busy for 10 s (another program using it)")?;
    let lock = txn::BoardLock::held(guard);
    let root = root();
    let recovered = txn::recover(&root, &lock)?;
    for (dir, why) in &recovered.blocked {
        note(format!("held: {} ({why})", dir.display()));
    }
    for mut t in recovered.open {
        let tid = t.journal.request.id.clone();
        note(format!("{tid}: resuming at {}", txn::phase_name(&t.journal.phase)));
        let say = |m: &str| {
            note(format!("{tid}: {m}"));
            set_status(&tid, "resuming", m);
        };
        let hw = MacHw { board: None, flasher: flasher.clone(), txn_dir: None, say: &say, left: std::cell::Cell::new(true) };
        let p = finish::finish(&mut t, &hw, true, &finish::Timing::default(), &mut |m| say(m))?;
        note(format!("{tid}: {}", txn::phase_name(&p)));
        set_status(&tid, txn::phase_name(&p), &format!("{p:?}"));
    }
    let Some(path) = request else {
        return Ok(if first { "recovery at the agent's start done".into() } else { "nothing to do".into() });
    };
    // Refused before the claim, nothing touched: without the flasher a
    // handoff could only hold.
    if !flasher.is_file() {
        return Err(format!("no flasher beside the agent ({}): firmware updates need AK820 Agent.app", flasher.display()));
    }
    super::fw_hw::flasher_runs(&flasher)?;
    let text = txn::read_regular(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let app: AppRequest = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if app.request.id != id {
        return Err(format!("{}: names the ID {}", path.display(), app.request.id));
    }
    set_status(id, "claimed", "opening the keyboard");
    // The keyboard, opened under the guard (this process's own share).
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
    say(&format!("updating to {} ({})", app.request.tag, app.request.flavor));
    let run = pipeline::run_locked(&dev, &hw, app.request, &inp, lock)?;
    let _held = run.lock;
    match run.outcome {
        pipeline::Outcome::HandedOff { .. } => {
            let mut t = txn::Txn { dir: root.join(id), journal: txn::read_journal(&root.join(id))? };
            let p = finish::finish(&mut t, &hw, false, &finish::Timing::default(), &mut |m| say(m))?;
            Ok(format!("{id}: {}", txn::phase_name(&p)))
        }
        other => Ok(format!("{id}: not flashed: {other:?}")),
    }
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
        let _ = std::fs::remove_dir_all(&d);
    }
}
