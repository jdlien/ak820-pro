//! One update, journaled (`plans/FIRMWARE-UPDATE-PLAN.md`, "Who does it" and
//! "Settled before F2").
//!
//! - **The claim** is an exclusive `mkdir` of `<root>/<id>`: a second claim of
//!   the same ID fails and gets that transaction's recorded result, never a
//!   second run.
//! - **The journal**, `journal.json` in it, is written by write-then-rename and
//!   synced at each phase.
//! - **The decision** between Cancel and the erase is one file, `decision`,
//!   created exclusively by whichever side gets there first, the app with
//!   `cancel` or the agent with `authorize`; both read it back, so exactly one
//!   wins and both know which.
//! - **The board lock** is one exclusive file lock every client that talks to
//!   the board takes, held from the claim to the restore's end.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Claimed,
    Verified,
    BackedUp,
    AwaitingBootloader,
    Authorized,
    Flashing,
    Flashed,
    Restoring,
    Done,
    Cancelled,
    /// The phase it failed in, and why.
    Failed { at: String, why: String },
    /// Something didn't match on a resume: the agent touches nothing until
    /// the owner chooses.
    Held { why: String },
}

impl Phase {
    /// Nothing is erased before this.
    pub fn before_authorized(&self) -> bool {
        matches!(self, Phase::Claimed | Phase::Verified | Phase::BackedUp | Phase::AwaitingBootloader)
    }
    pub fn finished(&self) -> bool {
        matches!(self, Phase::Done | Phase::Cancelled | Phase::Failed { .. })
    }
}

/// What the app asked for.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    /// The board as the app saw it: health page 6's token and its USB
    /// location.
    pub source_token: String,
    pub location: String,
    pub tag: String,
    pub flavor: String,
    /// The owner confirmed updating a build the release doesn't name.
    #[serde(default)]
    pub unknown_confirmed: bool,
    /// Unix seconds past which the request is refused.
    pub expires: u64,
    /// The staged image.
    pub image: PathBuf,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Journal {
    pub request: Request,
    pub phase: Phase,
    /// The selected build's length and SHA-256, once verified.
    #[serde(default)]
    pub length: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub target_token: Option<String>,
    /// The published backup set.
    #[serde(default)]
    pub backup: Option<PathBuf>,
    /// The flasher's attempts so far.
    #[serde(default)]
    pub attempts: u32,
    /// Notes for the window, in order.
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub struct Txn {
    pub dir: PathBuf,
    pub journal: Journal,
}

/// A request's ID, as a directory name: letters, digits and `-` only, so no
/// request can name a path outside the root.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[derive(Debug)]
pub enum Claim {
    /// This request's transaction, new.
    New(Txn),
    /// Its ID has one already: that transaction's journal, as recorded.
    Existing(Journal),
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

/// Write `j` as `<dir>/journal.json`: a temporary file, synced, renamed.
pub fn write_journal(dir: &Path, j: &Journal) -> Result<(), String> {
    let tmp = dir.join("journal.json.tmp");
    let text = serde_json::to_string_pretty(j).map_err(|e| e.to_string())? + "\n";
    let mut f = File::create(&tmp).map_err(|e| io(&tmp, e))?;
    f.write_all(text.as_bytes()).map_err(|e| io(&tmp, e))?;
    f.sync_all().map_err(|e| io(&tmp, e))?;
    fs::rename(&tmp, dir.join("journal.json")).map_err(|e| io(dir, e))?;
    sync_dir(dir);
    Ok(())
}

pub fn read_journal(dir: &Path) -> Result<Journal, String> {
    let p = dir.join("journal.json");
    let text = fs::read_to_string(&p).map_err(|e| io(&p, e))?;
    serde_json::from_str(&text).map_err(|e| io(&p, std::io::Error::new(ErrorKind::InvalidData, e)))
}

/// Claim `req` under `root`. A directory with no journal yet (an agent that
/// died mid-claim) is that ID's: recovered by [`recover`], never claimed again.
pub fn claim(root: &Path, req: Request, now_unix: u64) -> Result<Claim, String> {
    if !valid_id(&req.id) {
        return Err(format!("{:?} isn't a request ID", req.id));
    }
    fs::create_dir_all(root).map_err(|e| io(root, e))?;
    let dir = root.join(&req.id);
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            return match read_journal(&dir) {
                Ok(j) => Ok(Claim::Existing(j)),
                Err(_) => Err(format!("request {} was claimed and never journaled: it's recovered at the agent's start", req.id)),
            };
        }
        Err(e) => return Err(io(&dir, e)),
    }
    sync_dir(root);
    let expired = req.expires <= now_unix;
    let mut j = Journal {
        request: req,
        phase: Phase::Claimed,
        length: None,
        sha256: None,
        target_token: None,
        backup: None,
        attempts: 0,
        notes: Vec::new(),
    };
    if expired {
        j.phase = Phase::Failed { at: "claimed".into(), why: "the request expired before the agent took it".into() };
    }
    write_journal(&dir, &j)?;
    Ok(Claim::New(Txn { dir, journal: j }))
}

impl Txn {
    pub fn set(&mut self, phase: Phase) -> Result<(), String> {
        self.journal.phase = phase;
        write_journal(&self.dir, &self.journal)
    }

    pub fn fail(&mut self, at: &str, why: impl Into<String>) -> Result<(), String> {
        self.set(Phase::Failed { at: at.into(), why: why.into() })
    }
}

/// Who gets to decide between Cancel and the erase.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Cancel,
    Authorize,
}

impl Decision {
    fn word(self) -> &'static str {
        match self {
            Decision::Cancel => "cancel",
            Decision::Authorize => "authorize",
        }
    }
}

/// Try to make `want` the transaction's decision; returns the one that
/// stands, which is `want` only if this call created the file.
pub fn decide(dir: &Path, want: Decision) -> Result<Decision, String> {
    let p = dir.join("decision");
    match OpenOptions::new().write(true).create_new(true).open(&p) {
        Ok(mut f) => {
            f.write_all(want.word().as_bytes()).map_err(|e| io(&p, e))?;
            f.sync_all().map_err(|e| io(&p, e))?;
            sync_dir(dir);
            Ok(want)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let mut s = String::new();
            // A creator between its create and its write: read again briefly.
            for _ in 0..50 {
                s.clear();
                File::open(&p).and_then(|mut f| f.read_to_string(&mut s)).map_err(|e| io(&p, e))?;
                if !s.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            match s.trim() {
                "cancel" => Ok(Decision::Cancel),
                "authorize" => Ok(Decision::Authorize),
                other => Err(format!("{}: an unreadable decision {other:?}", p.display())),
            }
        }
        Err(e) => Err(io(&p, e)),
    }
}

/// The board lock: held while this lives.
#[derive(Debug)]
pub struct BoardLock(#[allow(dead_code)] File);

/// Take it without waiting: `Ok(None)` when another client holds it.
pub fn try_lock_board(path: &Path) -> Result<Option<BoardLock>, String> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| io(d, e))?;
    }
    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path).map_err(|e| io(path, e))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(BoardLock(f))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(io(path, e)),
    }
}

/// At the agent's start: every unfinished transaction under `root`. One
/// claimed and never journaled, or still before `authorized`, is cancelled
/// (nothing was erased); the rest are returned for the agent to reconcile
/// (F2).
pub fn recover(root: &Path) -> Result<Vec<Txn>, String> {
    let mut open = Vec::new();
    let Ok(entries) = fs::read_dir(root) else { return Ok(open) };
    for e in entries.flatten() {
        let dir = e.path();
        if !dir.is_dir() || !dir.file_name().and_then(|n| n.to_str()).is_some_and(valid_id) {
            continue;
        }
        match read_journal(&dir) {
            Err(_) => {
                // Claimed, never journaled: nothing past the claim ran.
                let _ = fs::write(dir.join("recovered"), "claimed and never journaled; cancelled at the agent's start\n");
            }
            Ok(j) if j.phase.finished() || matches!(j.phase, Phase::Held { .. }) => {}
            Ok(j) if j.phase.before_authorized() => {
                let mut t = Txn { dir, journal: j };
                t.journal.notes.push("cancelled at the agent's restart, before anything was erased".into());
                t.set(Phase::Cancelled)?;
            }
            Ok(j) => open.push(Txn { dir, journal: j }),
        }
    }
    Ok(open)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ak820-txn-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    pub fn request(id: &str) -> Request {
        Request {
            id: id.into(),
            source_token: "0xd9f6c353".into(),
            location: "0x01120000".into(),
            tag: "v0.6.1".into(),
            flavor: "daily".into(),
            unknown_confirmed: false,
            expires: 2_000,
            image: PathBuf::from("/nonexistent"),
        }
    }

    #[test]
    fn an_id_is_claimed_once_and_its_result_given_again() {
        let root = scratch("once");
        let Claim::New(mut t) = claim(&root, request("a1"), 1_000).unwrap() else { panic!() };
        t.set(Phase::Done).unwrap();
        match claim(&root, request("a1"), 1_000).unwrap() {
            Claim::Existing(j) => assert_eq!(j.phase, Phase::Done),
            Claim::New(_) => panic!("claimed twice"),
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_id_cant_name_a_path() {
        let root = scratch("ids");
        for bad in ["", "../x", "a/b", "a b", "x.json"] {
            assert!(claim(&root, request(bad), 1_000).is_err(), "{bad:?}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_expired_request_fails_at_its_claim() {
        let root = scratch("expired");
        let Claim::New(t) = claim(&root, request("old"), 3_000).unwrap() else { panic!() };
        assert!(matches!(t.journal.phase, Phase::Failed { .. }));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_and_authorize_one_wins_and_both_know_which() {
        let root = scratch("decide");
        let Claim::New(t) = claim(&root, request("d1"), 1_000).unwrap() else { panic!() };
        assert_eq!(decide(&t.dir, Decision::Cancel).unwrap(), Decision::Cancel);
        assert_eq!(decide(&t.dir, Decision::Authorize).unwrap(), Decision::Cancel, "the agent learns Cancel won");
        // Raced from two threads, many times: exactly one creator each time.
        for i in 0..200 {
            let Claim::New(t) = claim(&root, request(&format!("r{i}")), 1_000).unwrap() else { panic!() };
            let a = t.dir.clone();
            let b = t.dir.clone();
            let h1 = std::thread::spawn(move || decide(&a, Decision::Cancel).unwrap());
            let h2 = std::thread::spawn(move || decide(&b, Decision::Authorize).unwrap());
            let (x, y) = (h1.join().unwrap(), h2.join().unwrap());
            assert_eq!(x, y, "both sides read the same decision");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_board_lock_is_exclusive() {
        let root = scratch("lock");
        let p = root.join("board.lock");
        let held = try_lock_board(&p).unwrap();
        assert!(held.is_some());
        assert!(try_lock_board(&p).unwrap().is_none(), "a second client is refused");
        drop(held);
        assert!(try_lock_board(&p).unwrap().is_some(), "and gets it once released");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_restart_cancels_what_erased_nothing_and_keeps_the_rest() {
        let root = scratch("recover");
        for (id, phase) in [
            ("p1", Phase::BackedUp),
            ("p2", Phase::AwaitingBootloader),
            ("p3", Phase::Flashing),
            ("p4", Phase::Done),
        ] {
            let Claim::New(mut t) = claim(&root, request(id), 1_000).unwrap() else { panic!() };
            t.set(phase).unwrap();
        }
        fs::create_dir(root.join("p5")).unwrap(); // claimed, never journaled
        let open = recover(&root).unwrap();
        assert_eq!(open.iter().map(|t| t.journal.request.id.as_str()).collect::<Vec<_>>(), ["p3"]);
        assert_eq!(read_journal(&root.join("p1")).unwrap().phase, Phase::Cancelled);
        assert_eq!(read_journal(&root.join("p2")).unwrap().phase, Phase::Cancelled);
        assert_eq!(read_journal(&root.join("p4")).unwrap().phase, Phase::Done);
        assert!(root.join("p5/recovered").exists());
        assert!(claim(&root, request("p5"), 1_000).is_err(), "never claimed again");
        let _ = fs::remove_dir_all(&root);
    }
}
