//! One update, journaled (`plans/FIRMWARE-UPDATE-PLAN.md`, "Who does it" and
//! "Settled before F2").
//!
//! - **The claim** is an exclusive `mkdir` of `<root>/<id>`: a second claim of
//!   the same ID fails and gets that transaction's recorded result, never a
//!   second run.
//! - **The journal**, `journal.json` in it, is written by write-then-rename and
//!   synced at each phase.
//! - **The decision** between Cancel and the erase is one file, `decision`,
//!   published whole by whichever side gets there first, the app with
//!   `cancel` or the agent with `authorize`: written and synced under a name
//!   of the side's own, then hard-linked into place, which fails if the name
//!   exists. A reader never sees a partial value, a creator that dies leaves
//!   no decision, and both sides read back the one that stands.
//! - **The board lock** is one exclusive file lock every client that talks to
//!   the board takes, held from the claim to the restore's end.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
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
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !RESERVED.contains(&id.to_ascii_lowercase().as_str())
}

/// Names beside the transactions under the root, never a request's ID: the
/// app's request inbox (`firmware/requests/`).
pub const RESERVED: [&str; 1] = ["requests"];

#[derive(Debug)]
pub enum Claim {
    /// This request's transaction, new.
    New(Txn),
    /// Its ID has one already: that transaction's journal, as recorded.
    Existing(Journal),
    /// Its ID was claimed by an agent that stopped before journaling it, and
    /// the next start cancelled it: nothing past the claim ran.
    Unjournaled,
}

/// A claim's directory with no journal, marked by [`recover`].
const RECOVERED: &str = "recovered";

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// A directory's entries made durable (a rename or a link in it). On Windows
/// a directory can't be opened as a file, and NTFS journals its metadata, so
/// there is nothing to do.
pub fn sync_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        File::open(dir).and_then(|d| d.sync_all()).map_err(|e| io(dir, e))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Write `j` as `<dir>/journal.json`: a temporary file, synced, renamed.
pub fn write_journal(dir: &Path, j: &Journal) -> Result<(), String> {
    let tmp = dir.join("journal.json.tmp");
    let text = serde_json::to_string_pretty(j).map_err(|e| e.to_string())? + "\n";
    let mut f = File::create(&tmp).map_err(|e| io(&tmp, e))?;
    f.write_all(text.as_bytes()).map_err(|e| io(&tmp, e))?;
    f.sync_all().map_err(|e| io(&tmp, e))?;
    fs::rename(&tmp, dir.join("journal.json")).map_err(|e| io(dir, e))?;
    sync_dir(dir)
}

/// A transaction directory's journal: read, absent (claimed and never
/// journaled), or there and unreadable (damaged, or no permission), which is
/// evidence and is never taken for absent.
pub enum JournalState {
    Read(Box<Journal>),
    Missing,
    Unreadable(String),
}

pub fn journal_state(dir: &Path) -> Result<JournalState, String> {
    let p = dir.join("journal.json");
    match fs::read_to_string(&p) {
        Ok(text) => Ok(match serde_json::from_str(&text) {
            Ok(j) => JournalState::Read(Box::new(j)),
            Err(e) => JournalState::Unreadable(format!("{}: {e}", p.display())),
        }),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(JournalState::Missing),
        Err(e) => Ok(JournalState::Unreadable(io(&p, e))),
    }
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
            return match journal_state(&dir)? {
                JournalState::Read(j) => Ok(Claim::Existing(*j)),
                JournalState::Missing if dir.join(RECOVERED).exists() => Ok(Claim::Unjournaled),
                JournalState::Missing => Err(format!("request {} is being claimed (no journal yet)", req.id)),
                JournalState::Unreadable(e) => Err(format!("request {}'s journal is unreadable: {e}", req.id)),
            };
        }
        Err(e) => return Err(io(&dir, e)),
    }
    sync_dir(root)?;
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

/// The decision that stands, if any.
pub fn decision(dir: &Path) -> Result<Option<Decision>, String> {
    let p = dir.join("decision");
    match fs::read_to_string(&p) {
        Ok(s) => match s.as_str() {
            "cancel" => Ok(Some(Decision::Cancel)),
            "authorize" => Ok(Some(Decision::Authorize)),
            other => Err(format!("{}: an unreadable decision {other:?}", p.display())),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(&p, e)),
    }
}

/// Try to make `want` the transaction's decision; returns the one that
/// stands, which is `want` only if this call published it.
pub fn decide(dir: &Path, want: Decision) -> Result<Decision, String> {
    let p = dir.join("decision");
    // Under a name of this side's own: two callers never share it.
    let mine = dir.join(format!(".decision-{}-{}-{:?}", want.word(), std::process::id(), std::thread::current().id()));
    let _ = fs::remove_file(&mine);
    {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&mine).map_err(|e| io(&mine, e))?;
        f.write_all(want.word().as_bytes()).map_err(|e| io(&mine, e))?;
        f.sync_all().map_err(|e| io(&mine, e))?;
    }
    let linked = fs::hard_link(&mine, &p);
    let _ = fs::remove_file(&mine);
    match linked {
        Ok(()) => {
            sync_dir(dir)?;
            Ok(want)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            // The winner may not have synced the link yet: make it durable
            // before this side acts on it (codex, F1's verify, M3).
            sync_dir(dir)?;
            decision(dir)?.ok_or_else(|| format!("{}: there and then gone", p.display()))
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

/// What a transaction directory holds, judged against its evidence.
#[derive(Debug)]
pub enum State {
    /// Finished, and nothing on disk says otherwise.
    Finished,
    /// Claimed and never journaled, nothing else in it: already marked, or
    /// not yet (an agent mid-claim, or one that died there).
    Unjournaled { marked: bool },
    /// Before the decision to flash, no `authorize` standing: nothing erased.
    BeforeDecision(Txn),
    /// `authorize` stands and the flasher hasn't started (the journal isn't
    /// at `flashing`, and no attempt directory exists).
    AuthorizedNotStarted(Txn),
    /// At or past `flashing`: F2's reconciliation by the writer's evidence.
    Open(Txn),
    /// Held, unreadable, or contradicted by what's on disk: blocks every new
    /// update until the owner settles it.
    Blocked(String),
}

fn attempts_on_disk(dir: &Path) -> Result<usize, String> {
    Ok(fs::read_dir(dir)
        .map_err(|e| io(dir, e))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("attempt-")))
        .count())
}

/// Judge `dir` by its journal and its evidence: the decision file and the
/// attempt directories. Every combination the agent can't have written in
/// order is a contradiction, and blocks.
pub fn classify(dir: &Path) -> Result<State, String> {
    let j = match journal_state(dir)? {
        JournalState::Missing => {
            // A claim writes its journal before anything else: anything
            // beside the marker means the journal was lost, not never written.
            let others: Vec<String> = fs::read_dir(dir)
                .map_err(|e| io(dir, e))?
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n != RECOVERED)
                .collect();
            if !others.is_empty() {
                return Ok(State::Blocked(format!("no journal, and evidence beside it: {}", others.join(", "))));
            }
            return Ok(State::Unjournaled { marked: dir.join(RECOVERED).exists() });
        }
        JournalState::Unreadable(why) => return Ok(State::Blocked(why)),
        JournalState::Read(j) => *j,
    };
    let decided = match decision(dir) {
        Ok(d) => d,
        Err(why) => return Ok(State::Blocked(why)),
    };
    let attempts = attempts_on_disk(dir)?;
    let contradiction = |what: &str| Ok(State::Blocked(format!("{what} (the journal says {:?})", j.phase)));
    match &j.phase {
        Phase::Held { why } => Ok(State::Blocked(why.clone())),
        Phase::Done => Ok(State::Finished),
        Phase::Cancelled if decided == Some(Decision::Authorize) => contradiction("cancelled, and the erase was decided"),
        Phase::Cancelled | Phase::Failed { .. } if attempts > 0 => contradiction("finished, and a flasher attempt exists"),
        Phase::Cancelled | Phase::Failed { .. } => Ok(State::Finished),
        p if p.before_authorized() && attempts > 0 => contradiction("an attempt before the decision"),
        p if p.before_authorized() && decided == Some(Decision::Authorize) => Ok(State::AuthorizedNotStarted(Txn { dir: dir.to_path_buf(), journal: j })),
        p if p.before_authorized() => Ok(State::BeforeDecision(Txn { dir: dir.to_path_buf(), journal: j })),
        _ if decided != Some(Decision::Authorize) => contradiction("past the decision with no erase decided"),
        Phase::Authorized if attempts > 0 => contradiction("an attempt before flashing was journaled"),
        Phase::Authorized => Ok(State::AuthorizedNotStarted(Txn { dir: dir.to_path_buf(), journal: j })),
        _ => Ok(State::Open(Txn { dir: dir.to_path_buf(), journal: j })),
    }
}

fn transaction_dirs(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let entries = match fs::read_dir(root) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(root, e)),
    };
    let mut out = Vec::new();
    for e in entries {
        let dir = e.map_err(|e| io(root, e))?.path();
        if let Some(id) = dir.file_name().and_then(|n| n.to_str()).filter(|n| valid_id(n)).map(String::from) {
            if dir.is_dir() {
                out.push((id, dir));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// What [`recover`] found.
#[derive(Debug, Default)]
pub struct Recovery {
    /// At or past `flashing`, for F2's reconciliation by the writer's
    /// evidence.
    pub open: Vec<Txn>,
    /// Held, unreadable or contradicted: each blocks every new update until
    /// the owner settles it.
    pub blocked: Vec<(PathBuf, String)>,
}

/// At the agent's start, under the board lock, every transaction under
/// `root` by [`classify`]: a bare unjournaled claim is marked (nothing past
/// the claim ran); before the decision, cancelled (nothing was erased);
/// authorize standing with no flasher started, failed with nothing written
/// (the flasher starts only after `flashing` is synced and its attempt
/// directory made); the rest returned, open or blocked.
pub fn recover(root: &Path) -> Result<Recovery, String> {
    let mut found = Recovery::default();
    for (_, dir) in transaction_dirs(root)? {
        match classify(&dir)? {
            State::Finished | State::Unjournaled { marked: true } => {}
            State::Unjournaled { marked: false } => {
                fs::write(dir.join(RECOVERED), "claimed and never journaled; cancelled at the agent's start\n").map_err(|e| io(&dir, e))?;
                sync_dir(&dir)?;
            }
            State::BeforeDecision(mut t) => {
                t.journal.notes.push("cancelled at the agent's restart, before anything was erased".into());
                t.set(Phase::Cancelled)?;
            }
            State::AuthorizedNotStarted(mut t) => {
                t.journal.notes.push("the agent stopped after deciding to flash and before starting the flasher: nothing was written; the keyboard may be waiting in update mode".into());
                t.fail("authorized", "the agent stopped before the flasher started")?;
            }
            State::Open(t) => found.open.push(t),
            State::Blocked(why) => found.blocked.push((dir, why)),
        }
    }
    Ok(found)
}

/// Every transaction under `root` that blocks a new update: anything but
/// finished, or a claim marked as never journaled. A request's own ID is
/// answered from its record before this is asked.
pub fn blockers(root: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (id, dir) in transaction_dirs(root)? {
        let why = match classify(&dir)? {
            State::Finished | State::Unjournaled { marked: true } => continue,
            State::Unjournaled { marked: false } => "claimed, no journal yet".to_string(),
            State::BeforeDecision(t) | State::AuthorizedNotStarted(t) | State::Open(t) => format!("{:?}", t.journal.phase),
            State::Blocked(why) => why,
        };
        out.push((id, why));
    }
    Ok(out)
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
            other => panic!("claimed twice: {other:?}"),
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
    fn a_creator_that_dies_before_publishing_leaves_no_decision() {
        let root = scratch("dies");
        let Claim::New(t) = claim(&root, request("x1"), 1_000).unwrap() else { panic!() };
        // Its own name written, synced, never linked: the crash's leftovers.
        fs::write(t.dir.join(".decision-authorize-99999-ThreadId(1)"), "authorize").unwrap();
        assert_eq!(decision(&t.dir).unwrap(), None);
        assert_eq!(decide(&t.dir, Decision::Cancel).unwrap(), Decision::Cancel);
        assert_eq!(decision(&t.dir).unwrap(), Some(Decision::Cancel));
        // A damaged decision is an error, never a guess.
        let Claim::New(t) = claim(&root, request("x2"), 1_000).unwrap() else { panic!() };
        fs::write(t.dir.join("decision"), "auth").unwrap();
        assert!(decide(&t.dir, Decision::Cancel).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn evidence_the_journal_contradicts_blocks_and_is_never_cleared() {
        let root = scratch("evidence");
        let mk = |id: &str, phase: Option<Phase>| {
            let Claim::New(mut t) = claim(&root, request(id), 1_000).unwrap() else { panic!() };
            if let Some(p) = phase {
                t.set(p).unwrap();
            }
            t.dir
        };
        // No journal, and a decision or an attempt beside it.
        let d = mk("e1", None);
        decide(&d, Decision::Authorize).unwrap();
        fs::remove_file(d.join("journal.json")).unwrap();
        let d = mk("e2", None);
        fs::create_dir(d.join("attempt-1")).unwrap();
        fs::write(d.join("attempt-1/writer.json"), "{}").unwrap();
        fs::remove_file(d.join("journal.json")).unwrap();
        // Finished, against the evidence.
        let d = mk("e3", Some(Phase::Cancelled));
        decide(&d, Decision::Authorize).unwrap();
        let d = mk("e4", Some(Phase::Failed { at: "x".into(), why: "y".into() }));
        fs::create_dir(d.join("attempt-1")).unwrap();
        // Past the decision with none, or Cancel, standing.
        mk("e5", Some(Phase::Authorized));
        let d = mk("e6", Some(Phase::Flashing));
        decide(&d, Decision::Cancel).unwrap();
        // The app's inbox beside the transactions is none of them.
        fs::create_dir_all(root.join("requests")).unwrap();
        assert!(!valid_id("requests"));

        let found = recover(&root).unwrap();
        assert!(found.open.is_empty());
        let mut blocked: Vec<_> = found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap().to_string()).collect();
        blocked.sort();
        assert_eq!(blocked, ["e1", "e2", "e3", "e4", "e5", "e6"]);
        assert!(!root.join("e1/recovered").exists() && !root.join("e2/recovered").exists(), "never marked as a bare claim");
        assert!(!root.join("requests/recovered").exists());
        assert_eq!(blockers(&root).unwrap().len(), 6, "and each still blocks");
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
            if phase == Phase::Flashing {
                // As the agent writes it: the decision, then the attempt.
                decide(&t.dir, Decision::Authorize).unwrap();
                fs::create_dir(t.dir.join("attempt-1")).unwrap();
            }
            t.set(phase).unwrap();
        }
        fs::create_dir(root.join("p5")).unwrap(); // claimed, never journaled
        // A damaged journal; a held one; authorize decided, the flasher not yet started.
        let Claim::New(_) = claim(&root, request("p6"), 1_000).unwrap() else { panic!() };
        fs::write(root.join("p6/journal.json"), "{ not json").unwrap();
        let Claim::New(mut t) = claim(&root, request("p7"), 1_000).unwrap() else { panic!() };
        t.set(Phase::Held { why: "a mismatch".into() }).unwrap();
        let Claim::New(mut t) = claim(&root, request("p8"), 1_000).unwrap() else { panic!() };
        t.set(Phase::AwaitingBootloader).unwrap();
        assert_eq!(decide(&t.dir, Decision::Authorize).unwrap(), Decision::Authorize);

        let before = blockers(&root).unwrap();
        assert_eq!(before.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["p1", "p2", "p3", "p5", "p6", "p7", "p8"]);

        let found = recover(&root).unwrap();
        assert_eq!(found.open.iter().map(|t| t.journal.request.id.as_str()).collect::<Vec<_>>(), ["p3"]);
        let mut blocked: Vec<_> = found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap().to_string()).collect();
        blocked.sort();
        assert_eq!(blocked, ["p6", "p7"], "damaged and held evidence blocks, never cancelled");
        assert_eq!(read_journal(&root.join("p1")).unwrap().phase, Phase::Cancelled);
        assert_eq!(read_journal(&root.join("p2")).unwrap().phase, Phase::Cancelled);
        assert_eq!(read_journal(&root.join("p4")).unwrap().phase, Phase::Done);
        assert!(matches!(read_journal(&root.join("p8")).unwrap().phase, Phase::Failed { .. }), "authorize stood: not recorded as Cancel");
        assert!(root.join("p5/recovered").exists());
        assert!(matches!(claim(&root, request("p5"), 1_000).unwrap(), Claim::Unjournaled), "never claimed again");
        // What still blocks a new update: the open one, the damaged and the held.
        let after = blockers(&root).unwrap();
        assert_eq!(after.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["p3", "p6", "p7"]);
        let _ = fs::remove_dir_all(&root);
    }
}
