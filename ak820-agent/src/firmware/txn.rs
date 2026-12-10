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

use std::fs::{self, OpenOptions, TryLockError};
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
    /// The keyboard the window showed, by its registry entry (on Windows its
    /// arrival time): checked before the claim, so another keyboard of the
    /// same build plugged in at that port since isn't updated in its place
    /// (codex, F4's second round). Absent from a request that doesn't carry
    /// it (the Mac's app, for now), which is checked by build and port alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<u64>,
    pub tag: String,
    pub flavor: String,
    /// The owner confirmed updating a build the release doesn't name.
    #[serde(default)]
    pub unknown_confirmed: bool,
    /// The owner agreed to update though the macros won't fit the target
    /// (they stay in the update's backup). Without it, such an update stops
    /// before anything changes.
    #[serde(default)]
    pub macros_dropped_ok: bool,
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
    /// The registry's entry for the update mode seen at the handoff: a retry
    /// flashes only that same device instance (F2's review, 3).
    #[serde(default)]
    pub bootloader_id: Option<u64>,
    /// Stopped before the erase with this transaction's own keyboard alone in
    /// update mode: it may be sent back with `--reboot-only`.
    #[serde(default)]
    pub left_in_update_mode: bool,
    /// The phase a hold was taken in, for the owner's retry from it.
    #[serde(default)]
    pub held_from: Option<String>,
    /// Each attempt's flasher exit as the process that started it reaped it
    /// (its code, or "signal"), kept here as well as beside the evidence: a
    /// contradiction one coordinator saw binds every later one (F2's fourth
    /// verify, 3).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub exits: std::collections::BTreeMap<u32, String>,
    /// When it was claimed and when it ended (wall clock, nanoseconds since
    /// the epoch): a request that arrived between them arrived while it ran,
    /// and is answered busy whenever it's picked up (F2's seventh verify, 5).
    #[serde(default)]
    pub claimed_ns: Option<u64>,
    #[serde(default)]
    pub ended_ns: Option<u64>,
    /// Each earlier run's (claimed, ended), when Restore Again reopened it:
    /// the idle time between runs isn't a run (F2's eighth verify, 3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_runs: Vec<(u64, u64)>,
    /// Done, but the macros weren't restored and the owner never agreed to
    /// that: a partial result, said as one (F2's fourteenth verify).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub macros_skipped: bool,
}

impl Journal {
    /// When its first run began (a reopening keeps the earlier ones).
    pub fn first_run_ns(&self) -> u64 {
        self.earlier_runs.first().map(|&(c, _)| c).or(self.claimed_ns).unwrap_or(0)
    }

    /// Done, but the macros weren't restored without the owner's say: the
    /// flag, or a journal from before it, its note.
    pub fn macros_partial(&self) -> bool {
        self.macros_skipped || self.notes.iter().any(|n| n.starts_with("the macros weren't restored"))
    }
}

/// Every run that held the keyboard, journaled or not (an agent's worker,
/// recovery's included; a CLI command): `runs.log` under the root, one line
/// each, "ID END_NS", appended and synced when the run ends. A run that ended
/// before any claim leaves no journal; this keeps it for the busy rule,
/// across restarts and for the CLI (F2's sixteenth and seventeenth
/// verifies). Kept to the last hour's.
const RUNS: &str = "runs.log";

pub fn record_run(root: &Path, id: &str, end_ns: u64) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| io(root, e))?;
    let p = root.join(RUNS);
    let hour = 3_600_000_000_000u64;
    // Pruned now and then: rewritten with the last hour's lines.
    if fs::metadata(&p).is_ok_and(|m| m.len() > 64 * 1024) {
        let kept: String = fs::read_to_string(&p)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.split_whitespace().nth(1).and_then(|e| e.parse::<u64>().ok()).is_some_and(|e| end_ns.saturating_sub(e) < hour))
            .map(|l| format!("{l}\n"))
            .collect();
        let tmp = root.join(format!("{RUNS}.tmp"));
        fs::write(&tmp, kept).and_then(|_| fs::rename(&tmp, &p)).map_err(|e| io(&p, e))?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(&p).map_err(|e| io(&p, e))?;
    std::io::Write::write_all(&mut f, format!("{id} {end_ns}\n").as_bytes()).map_err(|e| io(&p, e))?;
    f.sync_all().map_err(|e| io(&p, e))?;
    sync_dir(root)
}

/// A run other than `id` that ended at or after `arrived_ns`, by the log. A
/// log that can't be read is no proof otherwise; none at all is no run.
pub fn ran_since(root: &Path, id: &str, arrived_ns: u64) -> Result<Option<String>, String> {
    let p = root.join(RUNS);
    let text = match fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(&p, e)),
    };
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(who), Some(end)) = (parts.next(), parts.next().and_then(|e| e.parse::<u64>().ok())) else { continue };
        if who != id && end >= arrived_ns {
            return Ok(Some(who.to_string()));
        }
    }
    Ok(None)
}

/// Now on the wall clock, in Unix seconds.
pub fn unix_now() -> u64 {
    wall_ns() / 1_000_000_000
}

/// When `p` last changed, in wall-clock nanoseconds: its status-change time
/// on Unix (a rename into place moves it), its modification time elsewhere.
pub fn changed_ns(p: &Path) -> Option<u64> {
    let m = fs::symlink_metadata(p).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let at = |s: i64, n: i64| (s.max(0) as u64).saturating_mul(1_000_000_000).saturating_add(n.max(0) as u64);
        Some(at(m.ctime(), m.ctime_nsec()).max(at(m.mtime(), m.mtime_nsec())))
    }
    #[cfg(not(unix))]
    {
        m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_nanos() as u64)
    }
}

/// Now on the wall clock, in nanoseconds since the epoch (a file's mtime is
/// on the same clock).
pub fn wall_ns() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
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
/// app's request inbox (`firmware/requests/`), and `staged`, where an app
/// before 0.6.1's release candidates staged images (codex, F2's review, 9).
pub const RESERVED: [&str; 3] = ["requests", "staged", "writer-tests"];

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
/// Beside a Cancel the owner made before any claim (`ak820 firmware cancel`
/// made the directory): not a run of the agent's.
pub const OWNER_CANCEL: &str = "owner-cancel";

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// A directory's entries made durable (a rename or a link in it). On Windows
/// a directory can't be opened as a file, and NTFS journals its metadata, so
/// there is nothing to do.
pub fn sync_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        fs::File::open(dir).and_then(|d| d.sync_all()).map_err(|e| io(dir, e))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// A rename that is durable when it returns. On Windows, where a directory
/// can't be synced, the move itself is written through
/// (`MOVEFILE_WRITE_THROUGH`: it "does not return until the file is actually
/// moved on the disk"; codex, F4's first round, 7); `replace` says whether an
/// existing file may be replaced (a directory never is). Elsewhere `rename`,
/// the caller syncing the directory after it, as before.
pub fn rename_durable(from: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
        let w = |p: &Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let (f, t) = (w(from), w(to));
        let flags = if replace { MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING } else { MOVEFILE_WRITE_THROUGH };
        unsafe { MoveFileExW(windows::core::PCWSTR(f.as_ptr()), windows::core::PCWSTR(t.as_ptr()), flags) }
            .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF))
    }
    #[cfg(not(windows))]
    {
        let _ = replace;
        fs::rename(from, to)
    }
}

/// After a hard link on Windows: the file's metadata (its new name among
/// them) flushed through a handle that can write, as `FlushFileBuffers`
/// needs. Elsewhere the caller syncs the directory.
fn flush_linked(p: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        OpenOptions::new().append(true).open(p).and_then(|f| f.sync_all()).map_err(|e| io(p, e))?;
    }
    #[cfg(not(windows))]
    let _ = p;
    Ok(())
}

/// Write `j` as `<dir>/journal.json`: a temporary file, synced, renamed.
pub fn write_journal(dir: &Path, j: &Journal) -> Result<(), String> {
    let tmp = dir.join("journal.json.tmp");
    let text = serde_json::to_string_pretty(j).map_err(|e| e.to_string())? + "\n";
    // A leftover (a partial write, or anything put in its place: a link, a
    // FIFO) is removed, never written through: the new one is created
    // exclusively, which follows no link and waits on nothing.
    match fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(io(&tmp, e)),
    }
    let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e| io(&tmp, e))?;
    f.write_all(text.as_bytes()).map_err(|e| io(&tmp, e))?;
    f.sync_all().map_err(|e| io(&tmp, e))?;
    drop(f);
    rename_durable(&tmp, &dir.join("journal.json"), true).map_err(|e| io(dir, e))?;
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

/// A file's text, only if it's a regular file: a link, a directory or a FIFO
/// in its place is refused without being followed or waited on.
pub fn read_regular(p: &Path) -> std::io::Result<String> {
    let not_regular = || std::io::Error::new(ErrorKind::InvalidData, "not a regular file");
    if !fs::symlink_metadata(p)?.file_type().is_file() {
        return Err(not_regular());
    }
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(0x0004 | 0x0100); // O_NONBLOCK | O_NOFOLLOW (Darwin's values)
    }
    let mut f = o.open(p)?;
    if !f.metadata()?.file_type().is_file() {
        return Err(not_regular());
    }
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s)?;
    Ok(s)
}

pub fn journal_state(dir: &Path) -> Result<JournalState, String> {
    let p = dir.join("journal.json");
    match read_regular(&p) {
        Ok(text) => Ok(match serde_json::from_str(&text) {
            Ok(j) => JournalState::Read(Box::new(j)),
            Err(e) => JournalState::Unreadable(format!("{}: {e}", p.display())),
        }),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(JournalState::Missing),
        // Not a regular file in its place, or not text: a contradiction on
        // disk.
        Err(e) if e.kind() == ErrorKind::InvalidData => Ok(JournalState::Unreadable(io(&p, e))),
        // A read that failed: no judgement either way.
        Err(e) => Err(io(&p, e)),
    }
}

pub fn read_journal(dir: &Path) -> Result<Journal, String> {
    let p = dir.join("journal.json");
    let text = read_regular(&p).map_err(|e| io(&p, e))?;
    serde_json::from_str(&text).map_err(|e| io(&p, std::io::Error::new(ErrorKind::InvalidData, e)))
}

/// Claim `req` under `root`. A directory with no journal yet (an agent that
/// died mid-claim) is that ID's: recovered by [`recover`], never claimed again.
pub fn claim(root: &Path, req: Request, now_unix: &dyn Fn() -> u64, arrived_ns: Option<u64>) -> Result<Claim, String> {
    if !valid_id(&req.id) {
        return Err(format!("{:?} isn't a request ID", req.id));
    }
    fs::create_dir_all(root).map_err(|e| io(root, e))?;
    let dir = root.join(&req.id);
    // The claim's time, from before its mkdir: a request published while
    // the claim was being made falls inside its run (F2's ninth verify, 3).
    let claimed = wall_ns();
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            return match journal_state(&dir)? {
                JournalState::Read(j) => Ok(Claim::Existing(*j)),
                JournalState::Missing if marked(&dir) => Ok(Claim::Unjournaled),
                JournalState::Missing => Err(format!("request {} is being claimed (no journal yet)", req.id)),
                JournalState::Unreadable(e) => Err(format!("request {}'s journal is unreadable: {e}", req.id)),
            };
        }
        Err(e) => return Err(io(&dir, e)),
    }
    sync_dir(root)?;
    // The clock read here, after the claim's own I/O.
    let expired = req.expires <= now_unix();
    let j = Journal {
        request: req,
        phase: Phase::Claimed,
        length: None,
        sha256: None,
        target_token: None,
        backup: None,
        attempts: 0,
        notes: Vec::new(),
        bootloader_id: None,
        left_in_update_mode: false,
        held_from: None,
        exits: Default::default(),
        claimed_ns: Some(arrived_ns.map_or(claimed, |a| a.min(claimed))),
        ended_ns: None,
        earlier_runs: Vec::new(),
        macros_skipped: false,
    };
    write_journal(&dir, &j)?;
    let mut t = Txn { dir, journal: j };
    if expired {
        stop_before_decision(&mut t, "claimed", "the request expired before the agent took it")?;
    }
    Ok(Claim::New(t))
}

impl Txn {
    pub fn set(&mut self, phase: Phase) -> Result<(), String> {
        let ending = phase.finished() && self.journal.ended_ns.is_none();
        if !phase.finished() {
            // A finish whose end was never stamped (a stop between its two
            // writes): its journal's publication is its end (F2's eleventh
            // verify, should-fix 1).
            let unstamped = || self.journal.phase.finished().then(|| changed_ns(&self.dir.join("journal.json"))).flatten();
            if let Some(ended) = self.journal.ended_ns.take().or_else(unstamped) {
                // Reopened (Restore Again): the run that ended is kept; this
                // one starts now.
                if let Some(claimed) = self.journal.claimed_ns {
                    self.journal.earlier_runs.push((claimed, ended));
                }
                self.journal.claimed_ns = Some(wall_ns());
            }
        }
        self.journal.phase = phase;
        write_journal(&self.dir, &self.journal)?;
        // Its end, taken after the end is published: a request that arrived
        // while the journal still said it ran is inside its run (F2's tenth
        // verify, 1). Between the two writes, the journal's own status-change
        // time stands for it ([`arrived_during`]).
        if ending {
            self.journal.ended_ns = Some(wall_ns());
            write_journal(&self.dir, &self.journal)?;
        }
        Ok(())
    }

    /// Held: the agent touches nothing until the owner chooses. The phase it
    /// was in is kept for the owner's retry ([`Txn::retry_held`]).
    pub fn hold(&mut self, why: impl Into<String>) -> Result<(), String> {
        if !matches!(self.journal.phase, Phase::Held { .. }) {
            self.journal.held_from = Some(phase_name(&self.journal.phase).to_string());
        }
        self.set(Phase::Held { why: why.into() })
    }

    /// The owner's retry: a hold taken at or past `flashing` goes back to that
    /// phase, and a failed restore to `restoring` (Restore Again), for
    /// finishing from the evidence again; nothing reflashes on a resume.
    /// Anything else stays as it is.
    pub fn retry_by_owner(&mut self) -> Result<(), String> {
        let back = self.retry_phase()?;
        let was = format!("{:?}", self.journal.phase);
        self.journal.notes.push(format!("{was}: the owner retried"));
        self.journal.held_from = None;
        self.set(back)
    }

    /// The phase the owner's retry goes back to, or why there's none.
    pub fn retry_phase(&self) -> Result<Phase, String> {
        Ok(match (&self.journal.phase, self.journal.held_from.as_deref()) {
            (Phase::Held { .. }, Some("flashing")) => Phase::Flashing,
            (Phase::Held { .. }, Some("flashed")) => Phase::Flashed,
            (Phase::Held { .. }, Some("restoring")) => Phase::Restoring,
            (Phase::Failed { at, .. }, _) if at == "restoring" => Phase::Restoring,
            (p, from) => return Err(format!("{} (from {from:?}): nothing the owner can retry", phase_name(p))),
        })
    }

    pub fn fail(&mut self, at: &str, why: impl Into<String>) -> Result<(), String> {
        self.set(Phase::Failed { at: at.into(), why: why.into() })
    }
}

/// Who gets to decide between Cancel and the erase.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// The app's: the owner cancelled.
    Cancel,
    /// The agent's: the erase.
    Authorize,
    /// The agent's: it stopped before the decision (a refusal, a failure),
    /// so the app's Cancel and the agent's stop can't both win.
    Stopped,
}

impl Decision {
    pub fn word(self) -> &'static str {
        match self {
            Decision::Cancel => "cancel",
            Decision::Authorize => "authorize",
            Decision::Stopped => "stopped",
        }
    }
}

/// The decision that stands, if any.
pub fn decision(dir: &Path) -> Result<Option<Decision>, String> {
    let p = dir.join("decision");
    // Present in any form but a readable regular file (a dangling link, a
    // directory) is evidence that can't be read, never "no decision".
    match fs::symlink_metadata(&p) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(&p, e)),
        Ok(m) if !m.file_type().is_file() => return Err(format!("{CONTRADICTED}{}: not a regular file", p.display())),
        Ok(_) => {}
    }
    // Seen above, so gone now is no less evidence than unreadable.
    match read_regular(&p) {
        Ok(s) => match s.as_str() {
            "cancel" => Ok(Some(Decision::Cancel)),
            "authorize" => Ok(Some(Decision::Authorize)),
            "stopped" => Ok(Some(Decision::Stopped)),
            other => Err(format!("{CONTRADICTED}{}: an unreadable decision {other:?}", p.display())),
        },
        // Not text, or no longer a regular file: damaged, not a failed read.
        Err(e) if e.kind() == ErrorKind::InvalidData => Err(format!("{CONTRADICTED}{}", io(&p, e))),
        Err(e) => Err(io(&p, e)),
    }
}

/// A stop before the decision, settled against the owner's Cancel: the
/// agent publishes `stopped` as its decision, so exactly one of the two
/// wins. `Ok(true)`: Cancel had won, and the record is Cancelled (the reason
/// a note); `Ok(false)`: the stop won, and the record is Failed.
pub fn stop_before_decision(t: &mut Txn, at: &str, why: impl Into<String>) -> Result<bool, String> {
    let why = why.into();
    match decide(&t.dir, Decision::Stopped)? {
        Decision::Stopped => {
            t.fail(at, why)?;
            Ok(false)
        }
        Decision::Cancel => {
            t.journal.notes.push(format!("cancelled; the update would have stopped anyway: {why}"));
            t.set(Phase::Cancelled)?;
            Ok(true)
        }
        Decision::Authorize => Err(format!("{}: a stop at {at} after the erase was decided", t.dir.display())),
    }
}

/// The journal's phase as a recovery `at`.
pub fn phase_name(p: &Phase) -> &'static str {
    match p {
        Phase::Claimed => "claimed",
        Phase::Verified => "verified",
        Phase::BackedUp => "backed-up",
        Phase::AwaitingBootloader => "awaiting-bootloader",
        Phase::Authorized => "authorized",
        Phase::Flashing => "flashing",
        Phase::Flashed => "flashed",
        Phase::Restoring => "restoring",
        Phase::Done => "done",
        Phase::Cancelled => "cancelled",
        Phase::Failed { .. } => "failed",
        Phase::Held { .. } => "held",
    }
}

const EVIDENCE_BESIDE: &str = "no journal, and evidence beside it: ";
/// A block that is a failed read, not a contradiction on disk: owed another
/// look, never taken as settled (F2's eleventh verify, 5).
pub const UNINSPECTABLE: &str = "couldn't be read: ";
/// An error that is a contradiction on disk, not a failed read: it blocks,
/// and looking again won't change it.
const CONTRADICTED: &str = "contradicted on disk: ";

/// The name [`decide`] gives its own unpublished file:
/// `.decision-<word>-<pid>-ThreadId(<n>)`.
fn private_name(n: &str, d: Decision) -> bool {
    let Some(rest) = n.strip_prefix(&format!(".decision-{}-", d.word())) else { return false };
    let Some((pid, thread)) = rest.split_once('-') else { return false };
    // As `format!` writes a number: no sign, no padding.
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    digits(pid) && thread.strip_prefix("ThreadId(").and_then(|t| t.strip_suffix(')')).is_some_and(digits)
}

/// The never-journaled marker, a regular file.
fn marked(dir: &Path) -> bool {
    fs::symlink_metadata(dir.join(RECOVERED)).is_ok_and(|m| m.file_type().is_file())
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
            flush_linked(&p)?;
            sync_dir(dir)?;
            Ok(want)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            // The winner may not have synced the link yet: make it durable
            // before this side acts on it (codex, F1's verify, M3).
            flush_linked(&p)?;
            sync_dir(dir)?;
            decision(dir)?.ok_or_else(|| format!("{}: there and then gone", p.display()))
        }
        Err(e) => Err(io(&p, e)),
    }
}

/// The board lock: held while this lives. A platform's own exclusive guard
/// (the Mac's `board.lock` with its reservation) is carried as one, so a
/// single guard serves recovery, the open, the pipeline and the handoff.
pub struct BoardLock(#[allow(dead_code)] Box<dyn std::any::Any + Send>);

impl BoardLock {
    /// A guard the caller already holds, exclusively.
    pub fn held(guard: impl std::any::Any + Send) -> BoardLock {
        BoardLock(Box::new(guard))
    }
}

impl std::fmt::Debug for BoardLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BoardLock")
    }
}

/// Take it without waiting: `Ok(None)` when another client holds it.
pub fn try_lock_board(path: &Path) -> Result<Option<BoardLock>, String> {
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| io(d, e))?;
    }
    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path).map_err(|e| io(path, e))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(BoardLock::held(f))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(io(path, e)),
    }
}

/// What a transaction directory holds, judged against its evidence.
#[derive(Debug)]
pub enum State {
    /// Finished, and nothing on disk says otherwise: its phase.
    Finished(Phase),
    /// The agent published `stopped` and died before journaling why.
    StoppedUnrecorded(Txn),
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

/// A directory's entry names, or why they can't be read: an unreadable
/// directory is evidence that can't be judged, and holds.
fn names(dir: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).map_err(|e| io(dir, e))? {
        let e = e.map_err(|e| io(dir, e))?;
        out.push(e.file_name().into_string().map_err(|n| format!("{}: a name that isn't UTF-8: {n:?}", dir.display()))?);
    }
    out.sort();
    Ok(out)
}

/// The attempt directories, judged against the journal's count: exactly
/// `attempt-1` to `attempt-N`, each a directory. `extra_empty_allowed`:
/// one more, empty, is the pipeline's own order (it makes `attempt-N+1`
/// before it journals `flashing` with the count N+1).
fn attempts_match(dir: &Path, entries: &[String], journaled: u32, extra_empty_allowed: bool) -> Result<bool, String> {
    let mut seen: Vec<u32> = Vec::new();
    for n in entries.iter().filter(|n| n.starts_with("attempt-")) {
        let Some(k) = n["attempt-".len()..].parse::<u32>().ok().filter(|k| *k >= 1 && n == &format!("attempt-{k}")) else {
            return Ok(false);
        };
        // A real directory (not a link), and one that can be listed.
        let a = dir.join(n);
        if !fs::symlink_metadata(&a).map_err(|e| io(&a, e))?.file_type().is_dir() {
            return Ok(false);
        }
        names(&a)?;
        seen.push(k);
    }
    seen.sort();
    let exact = seen.iter().copied().eq(1..=journaled);
    let one_more = extra_empty_allowed
        && seen.iter().copied().eq(1..=journaled + 1)
        && names(&dir.join(format!("attempt-{}", journaled + 1)))?.is_empty();
    Ok(exact || one_more)
}

/// Judge `dir` by its journal and its evidence: the decision file and the
/// attempt directories, against the order the agent writes them in (claim:
/// the journal first; the decision before `authorized`; `attempt-N` made
/// before `flashing` is journaled with N; `done` only after a flash). Every
/// other combination, and anything that can't be read, blocks.
pub fn classify(dir: &Path) -> Result<State, String> {
    let once = || match judge(dir) {
        Ok(s) => s,
        Err(why) if why.starts_with(CONTRADICTED) => State::Blocked(why),
        Err(why) => State::Blocked(format!("{UNINSPECTABLE}{why}")),
    };
    // The app may publish its Cancel while this lists the directory (its
    // private file gone between the listing and the look): that block, and
    // only that one, is judged once more before it stands.
    match once() {
        State::Blocked(why) if why.starts_with(EVIDENCE_BESIDE) => Ok(once()),
        s => Ok(s),
    }
}

fn judge(dir: &Path) -> Result<State, String> {
    // The transaction itself: a directory, not a link to one.
    if !fs::symlink_metadata(dir).map_err(|e| io(dir, e))?.file_type().is_dir() {
        return Ok(State::Blocked("not a directory".into()));
    }
    let entries = names(dir)?;
    let j = match journal_state(dir)? {
        JournalState::Missing => {
            // A claim writes its journal before anything else, by way of its
            // temporary file: only those, the marker, a decider's own
            // unpublished file, and a Cancel or a stop (each may come from
            // the claim's first instant) can be beside a missing journal.
            // The agent journals before it can stop or authorize, so only
            // the app's Cancel can stand beside a missing journal, and only
            // the app's own unpublished file beside that.
            let regular = |n: &str| fs::symlink_metadata(dir.join(n)).is_ok_and(|m| m.file_type().is_file());
            let private_cancel = |n: &str| private_name(n, Decision::Cancel) && regular(n);
            let others: Vec<&String> = entries
                .iter()
                .filter(|n| {
                    *n != RECOVERED
                        && !(*n == "journal.json.tmp" && regular(n))
                        && *n != "decision"
                        && !private_cancel(n)
                        && !(*n == OWNER_CANCEL && regular(n))
                })
                .collect();
            if !others.is_empty() {
                return Ok(State::Blocked(format!(
                    "{EVIDENCE_BESIDE}{}",
                    others.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                )));
            }
            let listed = entries.iter().any(|n| n == "decision");
            match (listed, decision(dir)?) {
                (_, Some(Decision::Cancel)) | (false, None) => {}
                (true, None) => return Ok(State::Blocked("no journal, and a decision listed and then gone".into())),
                (_, Some(d)) => return Ok(State::Blocked(format!("no journal, and the agent's {d:?} beside it"))),
            }
            if entries.iter().any(|n| n == RECOVERED) && !marked(dir) {
                return Ok(State::Blocked(format!("no journal, and a {RECOVERED} that isn't the marker")));
            }
            return Ok(State::Unjournaled { marked: marked(dir) });
        }
        JournalState::Unreadable(why) => return Ok(State::Blocked(why)),
        JournalState::Read(j) => *j,
    };
    let decided = decision(dir)?;
    if decided.is_none() && entries.iter().any(|e| e == "decision") {
        return Ok(State::Blocked("a decision listed and then gone".into()));
    }
    if entries.iter().any(|e| e == RECOVERED) {
        return Ok(State::Blocked(format!("a journal, and the never-journaled {RECOVERED} beside it")));
    }
    let n = j.attempts;
    let none_on_disk = !entries.iter().any(|e| e.starts_with("attempt-"));
    let block = |what: &str| Ok(State::Blocked(format!("{what} (the journal says {:?}, {n} attempt(s))", j.phase)));
    let txn = |j: Journal| Txn { dir: dir.to_path_buf(), journal: j };
    let authorize = decided == Some(Decision::Authorize);
    match j.phase.clone() {
        Phase::Held { why } => Ok(State::Blocked(why)),
        // Before the decision: none may stand, and nothing was attempted.
        // The app may Cancel at any time; the erase is decided only from the
        // wait for update mode.
        Phase::Claimed | Phase::Verified | Phase::BackedUp => {
            if decided == Some(Decision::Authorize) || !none_on_disk || n != 0 {
                block("the erase decided, or an attempt, before the backup's end")
            } else if decided == Some(Decision::Stopped) && j.phase == Phase::BackedUp {
                // The pipeline's last stop before `backed-up` is journaled is
                // the backup's own; after it, the next stop comes only once
                // the wait is.
                block("a stop published after the backup's end and before the wait")
            } else if decided == Some(Decision::Stopped) {
                Ok(State::StoppedUnrecorded(txn(j)))
            } else {
                Ok(State::BeforeDecision(txn(j)))
            }
        }
        // The one phase the erase may be decided in before it's journaled.
        Phase::AwaitingBootloader => match (decided, none_on_disk && n == 0) {
            (_, false) => block("an attempt while waiting for update mode"),
            (Some(Decision::Authorize), true) => Ok(State::AuthorizedNotStarted(txn(j))),
            (Some(Decision::Stopped), true) => Ok(State::StoppedUnrecorded(txn(j))),
            (Some(Decision::Cancel), true) | (None, true) => Ok(State::BeforeDecision(txn(j))),
        },
        Phase::Authorized => {
            if !authorize || n != 0 {
                block("authorized without the erase decided, or with attempts counted")
            } else if attempts_match(dir, &entries, 0, true)? {
                Ok(State::AuthorizedNotStarted(txn(j)))
            } else {
                block("an attempt beyond the one made before flashing is journaled")
            }
        }
        // A retry makes `attempt-N+1` before it journals `flashing` with N+1,
        // as the first attempt does: one more, empty, while flashing.
        Phase::Flashing | Phase::Flashed | Phase::Restoring => {
            if authorize && n >= 1 && attempts_match(dir, &entries, n, j.phase == Phase::Flashing)? {
                Ok(State::Open(txn(j)))
            } else {
                block("flashing without the erase decided or its attempts in order")
            }
        }
        Phase::Done => {
            if authorize && n >= 1 && attempts_match(dir, &entries, n, false)? {
                Ok(State::Finished(Phase::Done))
            } else {
                block("done without a flash")
            }
        }
        Phase::Cancelled => {
            if matches!(decided, None | Some(Decision::Cancel)) && n == 0 && none_on_disk {
                Ok(State::Finished(Phase::Cancelled))
            } else {
                block("cancelled against the erase decided or an attempt")
            }
        }
        Phase::Failed { ref at, .. } => {
            let ok = match at.as_str() {
                // The pipeline's own stops, all before the decision.
                // The pipeline's own stops, all before the decision, each
                // published as `stopped` first (a Cancel that won is
                // recorded Cancelled instead).
                "claimed" | "verified" | "backed-up" | "awaiting-bootloader" => {
                    decided == Some(Decision::Stopped) && n == 0 && none_on_disk
                }
                // Recovery's: the erase decided, the flasher never started.
                "authorized" => authorize && n == 0 && attempts_match(dir, &entries, 0, true)?,
                // A flash's own failure (F2): its attempts in order.
                "flashing" | "flashed" | "restoring" => authorize && n >= 1 && attempts_match(dir, &entries, n, false)?,
                _ => false,
            };
            if ok {
                Ok(State::Finished(j.phase.clone()))
            } else {
                block("failed against its evidence")
            }
        }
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
        // Every entry named like an ID: classify refuses what isn't a real
        // directory, so a link or an unreadable entry holds, never vanishes.
        if let Some(id) = dir.file_name().and_then(|n| n.to_str()).filter(|n| valid_id(n)).map(String::from) {
            out.push((id, dir));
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

/// At the agent's start, under the board lock (its guard the witness: no live
/// coordinator can be mid-claim), every transaction under
/// `root` by [`classify`]: a bare unjournaled claim is marked (nothing past
/// the claim ran); before the decision, cancelled (nothing was erased);
/// authorize standing with no flasher started, failed with nothing written
/// (the flasher starts only after `flashing` is synced and its attempt
/// directory made); the rest returned, open or blocked.
pub fn recover(root: &Path, _held: &BoardLock) -> Result<Recovery, String> {
    let mut found = Recovery::default();
    for (_, dir) in transaction_dirs(root)? {
        match classify(&dir)? {
            State::Finished(_) => stamp_unstamped_end(&dir)?,
            State::Unjournaled { marked: true } => {}
            State::StoppedUnrecorded(mut t) => {
                let at = phase_name(&t.journal.phase);
                // Stopped before any erase was decided: its own update mode,
                // if one was identified and journaled, is sent back by the
                // settling once proved (F2's thirteenth verify, 5).
                t.journal.left_in_update_mode = t.journal.bootloader_id.is_some();
                t.fail(at, "the agent stopped here and its reason was lost")?;
            }
            State::Unjournaled { marked: false } => {
                fs::write(dir.join(RECOVERED), "claimed and never journaled; cancelled at the agent's start\n").map_err(|e| io(&dir, e))?;
                sync_dir(&dir)?;
            }
            State::BeforeDecision(mut t) => {
                t.journal.notes.push("cancelled at the agent's restart, before anything was erased".into());
                // Waiting for update mode with no device recorded: it can't be
                // sent back, so the owner gets the way out (F2's fifteenth
                // verify, 5).
                if t.journal.phase == Phase::AwaitingBootloader && t.journal.bootloader_id.is_none() {
                    t.journal.notes.push("if the keyboard looks off, it's in update mode: the slider to the cable, unplug for 10 s".into());
                }
                // Its own update mode, if one was seen, may still be waiting:
                // the caller's settle sends it back when it can prove it.
                t.journal.left_in_update_mode = t.journal.bootloader_id.is_some();
                t.set(Phase::Cancelled)?;
            }
            State::AuthorizedNotStarted(mut t) => {
                t.journal.notes.push("the agent stopped after deciding to flash and before starting the flasher: nothing was written; the keyboard may be waiting in update mode".into());
                t.journal.left_in_update_mode = t.journal.bootloader_id.is_some();
                t.fail("authorized", "the agent stopped before the flasher started")?;
            }
            State::Open(t) => found.open.push(t),
            State::Blocked(why) => found.blocked.push((dir, why)),
        }
    }
    Ok(found)
}

/// A finish whose end was never stamped (its coordinator stopped between
/// publishing the end and stamping it) gets recovery's own time: later than
/// the true end, so a request that arrived in between reads as during it
/// (busy), never as after it. The journal's publication time, the fallback
/// until recovery, can read earlier than the publication itself on Windows
/// (codex, F4's first round, 6). Under the board lock, before any request
/// is taken; a stamped end is left as it is.
fn stamp_unstamped_end(dir: &Path) -> Result<(), String> {
    let mut j = read_journal(dir)?;
    if j.phase.finished() && j.ended_ns.is_none() {
        j.ended_ns = Some(wall_ns());
        write_journal(dir, &j)?;
    }
    Ok(())
}

/// Another update that ran at any time from a request's arrival
/// (`arrived_ns`) to now, its own claim: one not ended before the arrival,
/// whether it began before it (the request came while it ran) or after it
/// (it began and ended while the request was being prepared; F2's
/// fourteenth verify, 2). Called under the board lock, before the claim, so
/// nothing can begin after it. Such a request is answered busy whenever it's
/// picked up, whatever restarts came between: the journals are the record.
pub fn arrived_during(root: &Path, id: &str, arrived_ns: u64) -> Result<Option<String>, String> {
    let ns = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    for (other, dir) in transaction_dirs(root)? {
        if other == id {
            continue;
        }
        let runs: Vec<(u64, Option<u64>)> = match journal_state(&dir)? {
            JournalState::Read(j) => {
                let mut runs: Vec<(u64, Option<u64>)> = j.earlier_runs.iter().map(|&(c, e)| (c, Some(e))).collect();
                // Finished, its end not yet stamped (a stop between the two
                // writes): the journal's publication stands for it.
                let ended = j.ended_ns.or_else(|| j.phase.finished().then(|| changed_ns(&dir.join("journal.json")).unwrap_or(u64::MAX)));
                // Its send-back still pending (or one done whose end couldn't
                // be saved): the keyboard is still its, so it hasn't ended
                // (F2's seventeenth verify, 2).
                let ended = if j.left_in_update_mode { None } else { ended };
                if let Some(c) = j.claimed_ns {
                    runs.push((c, ended));
                }
                runs
            }
            // A claim that never journaled (its coordinator died at once):
            // it ran from its directory's making to its marking at recovery,
            // or still runs. The owner's own Cancel before any claim, which
            // made the directory itself and says so, isn't a run.
            JournalState::Missing if fs::symlink_metadata(dir.join(OWNER_CANCEL)).is_ok() => continue,
            JournalState::Missing => {
                let made = fs::symlink_metadata(&dir).and_then(|m| m.created().or_else(|_| m.modified())).map(ns).unwrap_or(0);
                let marked = fs::symlink_metadata(dir.join(RECOVERED)).and_then(|m| m.modified()).map(ns).ok();
                vec![(made, marked)]
            }
            // Its history can't be read: no proof this request didn't arrive
            // during it (F2's eleventh verify, 2).
            JournalState::Unreadable(e) => return Err(format!("{}: {e}", dir.display())),
        };
        if runs.iter().any(|&(_, e)| e.is_none_or(|e| arrived_ns <= e)) {
            return Ok(Some(other));
        }
    }
    Ok(None)
}

/// The owner's retry of `id` (a hold at or past `flashing`, or Restore
/// Again), checked under the lock as recovery would judge it: no other
/// update stands; the erase was decided; the attempts are in order; and
/// there's a phase to go back to. Nothing is changed here: the caller marks
/// the account's update first, then [`Txn::retry_by_owner`] (F2's verifies,
/// 3 and 6).
pub fn owner_retry(root: &Path, id: &str, held: &BoardLock) -> Result<Txn, String> {
    let others: Vec<_> = blockers(root)?.into_iter().filter(|(b, _)| b != id).collect();
    if !others.is_empty() {
        return Err(format!("other updates stand first: {others:?}"));
    }
    if let Some(later) = superseded_by(root, id)? {
        return Err(format!(
            "a later update ({later}) has flashed the keyboard since: this one's backup is older than what's on it now, and isn't restored over it (it stays on disk)"
        ));
    }
    owner_retry_alone(root, id, held)
}

/// A later update that flashed the keyboard after `id` began (its journal's
/// run starts later and it made an attempt): `id`'s backup is older than
/// the keyboard's settings since, so Restore Again won't apply it (F2's
/// fourteenth verify, 3). A journal that can't be read is no proof
/// otherwise.
pub fn superseded_by(root: &Path, id: &str) -> Result<Option<String>, String> {
    let since = read_journal(&root.join(id))?.first_run_ns();
    for (other, dir) in transaction_dirs(root)? {
        if other == id {
            continue;
        }
        match journal_state(&dir)? {
            JournalState::Read(j) => {
                // An attempt that may have run: anything but a spawn proved
                // to have failed (F2's fifteenth verify).
                let ran = (1..=j.attempts).any(|k| {
                    let a = dir.join(format!("attempt-{k}"));
                    let never = fs::symlink_metadata(a.join(super::evidence::NOT_STARTED)).is_ok_and(|m| m.file_type().is_file())
                        && matches!(super::evidence::writer(&a), Ok(None));
                    !never
                });
                if j.first_run_ns() > since && ran {
                    return Ok(Some(other));
                }
            }
            JournalState::Missing => {}
            JournalState::Unreadable(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Ok(None)
}

/// [`owner_retry`]'s checks of `id` itself, the others standing aside.
pub fn owner_retry_alone(root: &Path, id: &str, _held: &BoardLock) -> Result<Txn, String> {
    if !valid_id(id) {
        return Err(format!("not an update ID: {id}"));
    }
    let dir = root.join(id);
    if !fs::symlink_metadata(&dir).map_err(|e| io(&dir, e))?.file_type().is_dir() {
        return Err(format!("{}: not a directory", dir.display()));
    }
    let entries = names(&dir)?;
    let j = match journal_state(&dir)? {
        JournalState::Read(j) => *j,
        JournalState::Missing => return Err("no journal".into()),
        JournalState::Unreadable(why) => return Err(why),
    };
    if entries.iter().any(|e| e == RECOVERED) {
        return Err("a never-journaled marker beside the journal".into());
    }
    if decision(&dir)? != Some(Decision::Authorize) {
        return Err("the erase was never decided: nothing past the flash to retry".into());
    }
    if j.attempts < 1 || !attempts_match(&dir, &entries, j.attempts, false)? {
        return Err("the attempts aren't in order".into());
    }
    let t = Txn { dir, journal: j };
    t.retry_phase()?;
    Ok(t)
}

/// A transaction recovery judges finished, cancelled or failed (never done,
/// never blocked), whose attempts (if any) each ended with nothing erased or
/// programmed: its keyboard, if the update left it in update mode, is
/// intact. Its journal, or why not (F2's second verify, 4).
/// Why [`ended_untouched`] said no: proved (`No`), or only not proved, for
/// a failed read (`Unknown`), which a caller keeps pending.
#[derive(Debug)]
pub enum NotUntouched {
    No(String),
    Unknown(String),
}

pub fn ended_untouched(dir: &Path) -> Result<Journal, NotUntouched> {
    use NotUntouched::{No, Unknown};
    match classify(dir).map_err(Unknown)? {
        State::Finished(Phase::Cancelled | Phase::Failed { .. }) => {}
        State::Blocked(why) if why.starts_with(UNINSPECTABLE) => return Err(Unknown(why)),
        other => return Err(No(format!("not an ended update recovery accepts: {other:?}"))),
    }
    let j = read_journal(dir).map_err(Unknown)?;
    for k in 1..=j.attempts {
        let a = dir.join(format!("attempt-{k}"));
        // A flasher that never started (its spawn failed): nothing ran. A
        // look that fails proves nothing either way (F2's twelfth verify, 5).
        let never = a.join(super::evidence::NOT_STARTED);
        let never_marked = match fs::symlink_metadata(&never) {
            Ok(m) => m.file_type().is_file(),
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) => return Err(Unknown(io(&never, e))),
        };
        let writer = super::evidence::writer(&a).map_err(|e| Unknown(format!("attempt {k}'s writer: {e}")))?;
        if never_marked && writer.is_none() && matches!(super::evidence::result(&a), Ok(None)) {
            continue;
        }
        match super::evidence::result(&a) {
            Ok(Some(r))
                if !r.erase_started
                    && !r.programmed
                    && r.checksum == "none"
                    && matches!((r.exit, r.stage.as_str()), (1, "open" | "init") | (2, "refused" | "open")) => {}
            Err(e) => return Err(Unknown(format!("attempt {k}'s result: {e}"))),
            other => return Err(No(format!("attempt {k} may have changed the keyboard: {other:?}"))),
        }
    }
    Ok(j)
}

/// Settled as recovery accepts it: finished, or a claim marked as never
/// journaled (nothing past the claim ran). Its account marker may go.
pub fn settled(dir: &Path) -> bool {
    matches!(classify(dir), Ok(State::Finished(_) | State::Unjournaled { marked: true }))
}

/// Whether an ended transaction still says it left its keyboard in update
/// mode: cleanup a crash cut short, for the caller's settle.
pub fn any_left_in_update_mode(root: &Path) -> bool {
    // A listing that fails can't say there's nothing: looked at again.
    let Ok(dirs) = transaction_dirs(root) else { return true };
    // A journal that can't be read now may say so: looked at again.
    dirs.iter().any(|(_, d)| match journal_state(d) {
        Ok(JournalState::Read(j)) => j.left_in_update_mode && j.phase.finished(),
        Ok(_) => false,
        Err(_) => true,
    })
}

/// Whether [`recover`] has anything to act on: what it settles or resumes,
/// never a hold or a contradiction (those wait for the owner).
pub fn needs_recovery(root: &Path) -> bool {
    // A listing that fails can't say there's nothing: looked at again (F2's
    // tenth verify, 4).
    let Ok(dirs) = transaction_dirs(root) else { return true };
    dirs.iter().any(|(_, d)| {
        match classify(d) {
            Ok(State::StoppedUnrecorded(_)
            | State::Unjournaled { marked: false }
            | State::BeforeDecision(_)
            | State::AuthorizedNotStarted(_)
            | State::Open(_))
            | Err(_) => true,
            Ok(State::Blocked(why)) => why.starts_with(UNINSPECTABLE),
            Ok(_) => false,
        }
    })
}

/// Every transaction under `root` that blocks a new update: anything but
/// finished, or a claim marked as never journaled. A request's own ID is
/// answered from its record before this is asked.
pub fn blockers(root: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (id, dir) in transaction_dirs(root)? {
        let why = match classify(&dir)? {
            State::Finished(_) | State::Unjournaled { marked: true } => continue,
            State::Unjournaled { marked: false } => "claimed, no journal yet".to_string(),
            State::BeforeDecision(t) | State::AuthorizedNotStarted(t) | State::Open(t) | State::StoppedUnrecorded(t) => {
                format!("{:?}", t.journal.phase)
            }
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
            source_id: None,
            tag: "v0.6.1".into(),
            flavor: "daily".into(),
            unknown_confirmed: false,
            macros_dropped_ok: false,
            expires: 2_000,
            image: PathBuf::from("/nonexistent"),
        }
    }

    #[test]
    fn an_id_is_claimed_once_and_its_result_given_again() {
        let root = scratch("once");
        let Claim::New(mut t) = claim(&root, request("a1"), &|| 1_000, None).unwrap() else { panic!() };
        t.set(Phase::Done).unwrap();
        match claim(&root, request("a1"), &|| 1_000, None).unwrap() {
            Claim::Existing(j) => assert_eq!(j.phase, Phase::Done),
            other => panic!("claimed twice: {other:?}"),
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_id_cant_name_a_path() {
        let root = scratch("ids");
        for bad in ["", "../x", "a/b", "a b", "x.json"] {
            assert!(claim(&root, request(bad), &|| 1_000, None).is_err(), "{bad:?}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_expired_request_fails_at_its_claim() {
        let root = scratch("expired");
        let Claim::New(t) = claim(&root, request("old"), &|| 3_000, None).unwrap() else { panic!() };
        assert!(matches!(t.journal.phase, Phase::Failed { .. }));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_and_authorize_one_wins_and_both_know_which() {
        let root = scratch("decide");
        let Claim::New(t) = claim(&root, request("d1"), &|| 1_000, None).unwrap() else { panic!() };
        assert_eq!(decide(&t.dir, Decision::Cancel).unwrap(), Decision::Cancel);
        assert_eq!(decide(&t.dir, Decision::Authorize).unwrap(), Decision::Cancel, "the agent learns Cancel won");
        // Raced from two threads, many times: exactly one creator each time.
        for i in 0..200 {
            let Claim::New(t) = claim(&root, request(&format!("r{i}")), &|| 1_000, None).unwrap() else { panic!() };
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
        let Claim::New(t) = claim(&root, request("x1"), &|| 1_000, None).unwrap() else { panic!() };
        // Its own name written, synced, never linked: the crash's leftovers.
        fs::write(t.dir.join(".decision-authorize-99999-ThreadId(1)"), "authorize").unwrap();
        assert_eq!(decision(&t.dir).unwrap(), None);
        assert_eq!(decide(&t.dir, Decision::Cancel).unwrap(), Decision::Cancel);
        assert_eq!(decision(&t.dir).unwrap(), Some(Decision::Cancel));
        // A damaged decision is an error, never a guess.
        let Claim::New(t) = claim(&root, request("x2"), &|| 1_000, None).unwrap() else { panic!() };
        fs::write(t.dir.join("decision"), "auth").unwrap();
        assert!(decide(&t.dir, Decision::Cancel).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn recovery_stamps_an_unstamped_end_late_so_a_request_before_it_is_busy() {
        let root = scratch("late-stamp");
        let Claim::New(mut t) = claim(&root, request("a1"), &|| 1_000, None).unwrap() else { panic!() };
        stop_before_decision(&mut t, "verified", "the feed's signature doesn't verify").unwrap();
        // Its coordinator stopped between the two writes: finished, no stamp.
        let mut j = read_journal(&t.dir).unwrap();
        assert!(j.ended_ns.is_some());
        j.ended_ns = None;
        write_journal(&t.dir, &j).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let in_the_gap = wall_ns();
        assert_eq!(arrived_during(&root, "b1", in_the_gap).unwrap(), None, "before recovery, the publication is its end");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let before_recovery = wall_ns();
        let found = recover(&root, &held(&root)).unwrap();
        assert!(found.open.is_empty() && found.blocked.is_empty(), "{:?}", found.blocked);
        let stamped = read_journal(&t.dir).unwrap().ended_ns.expect("stamped at recovery");
        assert!(stamped >= before_recovery);
        assert_eq!(arrived_during(&root, "b1", in_the_gap).unwrap(), Some("a1".to_string()), "after recovery: busy");
        assert!(read_journal(&t.dir).unwrap().phase.finished(), "the phase untouched");
        // Once: a later recovery leaves the stamp as it is.
        std::thread::sleep(std::time::Duration::from_millis(20));
        recover(&root, &held(&root)).unwrap();
        assert_eq!(read_journal(&t.dir).unwrap().ended_ns, Some(stamped));
        let _ = fs::remove_dir_all(&root);
    }

    /// The board lock, as recovery's witness: in a directory beside `root`.
    fn held(root: &Path) -> BoardLock {
        let p = PathBuf::from(format!("{}-lock", root.display())).join("board.lock");
        try_lock_board(&p).unwrap().unwrap()
    }

    #[test]
    fn the_agents_own_crash_points_are_recognized() {
        let root = scratch("crashes");
        let mk = |id: &str, phase: Phase| {
            let Claim::New(mut t) = claim(&root, request(id), &|| 1_000, None).unwrap() else { panic!() };
            t.set(phase).unwrap();
            t.dir
        };
        // Died in the first journal write: only its temporary file.
        let d = root.join("c1");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("journal.json.tmp"), "{ partial").unwrap();
        // Authorized, attempt-1 made, `flashing` not yet journaled.
        let d = mk("c2", Phase::AwaitingBootloader);
        decide(&d, Decision::Authorize).unwrap();
        let mut t = Txn { dir: d.clone(), journal: read_journal(&d).unwrap() };
        t.set(Phase::Authorized).unwrap();
        fs::create_dir(d.join("attempt-1")).unwrap();
        // Flashing as the pipeline leaves it.
        let d = mk("c3", Phase::AwaitingBootloader);
        decide(&d, Decision::Authorize).unwrap();
        fs::create_dir(d.join("attempt-1")).unwrap();
        let mut t = Txn { dir: d.clone(), journal: read_journal(&d).unwrap() };
        t.journal.attempts = 1;
        t.set(Phase::Flashing).unwrap();

        let found = recover(&root, &held(&root)).unwrap();
        assert!(found.blocked.is_empty(), "{:?}", found.blocked);
        assert_eq!(found.open.iter().map(|t| t.journal.request.id.as_str()).collect::<Vec<_>>(), ["c3"]);
        assert!(root.join("c1/recovered").exists());
        assert!(matches!(read_journal(&root.join("c2")).unwrap().phase, Phase::Failed { ref at, .. } if at == "authorized"));
        assert_eq!(blockers(&root).unwrap().iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["c3"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_at_any_time_before_the_decision_is_the_agents_own_order() {
        let root = scratch("cancels");
        let mk = |id: &str, phase: Phase| {
            let Claim::New(mut t) = claim(&root, request(id), &|| 1_000, None).unwrap() else { panic!() };
            t.set(phase).unwrap();
            decide(&t.dir, Decision::Cancel).unwrap();
            t.dir
        };
        mk("k1", Phase::Verified);
        // A failure beside a Cancel: the arbitration never writes it.
        mk("k2", Phase::Failed { at: "awaiting-bootloader".into(), why: "stale power".into() });
        let found = recover(&root, &held(&root)).unwrap();
        assert_eq!(found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["k2"]);
        assert_eq!(read_journal(&root.join("k1")).unwrap().phase, Phase::Cancelled);
        assert_eq!(blockers(&root).unwrap().len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_decision_or_attempt_that_cant_be_read_holds() {
        let root = scratch("dangling");
        let Claim::New(t) = claim(&root, request("d1"), &|| 1_000, None).unwrap() else { panic!() };
        std::os::unix::fs::symlink(root.join("nowhere"), t.dir.join("decision")).unwrap();
        let Claim::New(mut t) = claim(&root, request("d2"), &|| 1_000, None).unwrap() else { panic!() };
        decide(&t.dir, Decision::Authorize).unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), t.dir.join("attempt-1")).unwrap();
        t.journal.attempts = 1;
        t.set(Phase::Flashing).unwrap();
        let found = recover(&root, &held(&root)).unwrap();
        assert_eq!(found.blocked.len(), 2, "{:?}", found.blocked);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_agents_stop_and_the_owners_cancel_never_both_win() {
        let root = scratch("stopcancel");
        // Cancel first: the stop records Cancelled.
        let Claim::New(mut t) = claim(&root, request("s1"), &|| 1_000, None).unwrap() else { panic!() };
        decide(&t.dir, Decision::Cancel).unwrap();
        assert!(stop_before_decision(&mut t, "verified", "a refusal").unwrap());
        assert_eq!(read_journal(&t.dir).unwrap().phase, Phase::Cancelled);
        // The stop first: Failed, and a Cancel after learns the agent stopped.
        let Claim::New(mut t) = claim(&root, request("s2"), &|| 1_000, None).unwrap() else { panic!() };
        assert!(!stop_before_decision(&mut t, "verified", "a refusal").unwrap());
        assert!(matches!(read_journal(&t.dir).unwrap().phase, Phase::Failed { .. }));
        assert_eq!(decide(&t.dir, Decision::Cancel).unwrap(), Decision::Stopped);
        // An expired request is a stop at its claim.
        let Claim::New(t) = claim(&root, request("s3"), &|| 3_000, None).unwrap() else { panic!() };
        assert!(matches!(t.journal.phase, Phase::Failed { .. }));
        assert_eq!(decision(&t.dir).unwrap(), Some(Decision::Stopped));
        // A stop published and its record lost: recovery records the failure.
        let Claim::New(mut t) = claim(&root, request("s4"), &|| 1_000, None).unwrap() else { panic!() };
        t.set(Phase::Verified).unwrap();
        decide(&t.dir, Decision::Stopped).unwrap();
        let found = recover(&root, &held(&root)).unwrap();
        assert!(found.blocked.is_empty() && found.open.is_empty(), "{found:?}");
        assert!(matches!(read_journal(&root.join("s4")).unwrap().phase, Phase::Failed { ref at, .. } if at == "verified"));
        assert!(blockers(&root).unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cancel_before_the_first_journal_is_a_bare_claim_and_authorize_there_blocks() {
        let root = scratch("prejournal");
        for (id, d) in [("p1", Decision::Cancel), ("p2", Decision::Stopped), ("p3", Decision::Authorize)] {
            let dir = root.join(id);
            fs::create_dir_all(&dir).unwrap();
            decide(&dir, d).unwrap();
        }
        // A directory named like the marker isn't the marker.
        fs::create_dir_all(root.join("p4/recovered")).unwrap();
        // A junk "private" file beside a missing journal.
        fs::create_dir_all(root.join("p5/.decision-junk")).unwrap();
        let found = recover(&root, &held(&root)).unwrap();
        let mut blocked: Vec<_> = found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap().to_string()).collect();
        blocked.sort();
        assert_eq!(blocked, ["p2", "p3", "p4", "p5"], "only the app's Cancel can stand beside a missing journal");
        assert!(marked(&root.join("p1")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn states_the_agent_never_writes_block() {
        let root = scratch("never");
        let mk = |id: &str, phase: Phase, attempts: u32| {
            let Claim::New(mut t) = claim(&root, request(id), &|| 1_000, None).unwrap() else { panic!() };
            t.journal.attempts = attempts;
            t.set(phase).unwrap();
            t.dir
        };
        // The erase decided before the backup ended.
        let d = mk("n1", Phase::Verified, 0);
        decide(&d, Decision::Authorize).unwrap();
        // Authorized, its attempt already holding a writer's evidence.
        let d = mk("n2", Phase::Authorized, 0);
        decide(&d, Decision::Authorize).unwrap();
        fs::create_dir(d.join("attempt-1")).unwrap();
        fs::write(d.join("attempt-1/writer.json"), "{}").unwrap();
        // Flashing with no attempt, and with only attempt-2.
        let d = mk("n3", Phase::Flashing, 1);
        decide(&d, Decision::Authorize).unwrap();
        let d = mk("n4", Phase::Flashing, 1);
        decide(&d, Decision::Authorize).unwrap();
        fs::create_dir(d.join("attempt-2")).unwrap();
        // Done with no flash; failed early with the erase decided; recovery's
        // failure with Cancel standing.
        mk("n5", Phase::Done, 0);
        let d = mk("n6", Phase::Failed { at: "verified".into(), why: "x".into() }, 0);
        decide(&d, Decision::Authorize).unwrap();
        let d = mk("n7", Phase::Failed { at: "authorized".into(), why: "x".into() }, 0);
        decide(&d, Decision::Cancel).unwrap();
        // A stray attempt name before any decision.
        let d = mk("n8", Phase::BackedUp, 0);
        fs::create_dir(d.join("attempt-x")).unwrap();

        let found = recover(&root, &held(&root)).unwrap();
        let mut blocked: Vec<_> = found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap().to_string()).collect();
        blocked.sort();
        assert_eq!(blocked, ["n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8"]);
        assert!(found.open.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn evidence_the_journal_contradicts_blocks_and_is_never_cleared() {
        let root = scratch("evidence");
        let mk = |id: &str, phase: Option<Phase>| {
            let Claim::New(mut t) = claim(&root, request(id), &|| 1_000, None).unwrap() else { panic!() };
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

        let found = recover(&root, &held(&root)).unwrap();
        assert!(found.open.is_empty());
        let mut blocked: Vec<_> = found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap().to_string()).collect();
        blocked.sort();
        assert_eq!(blocked, ["e1", "e2", "e3", "e4", "e5", "e6"]);
        assert!(!root.join("e1/recovered").exists() && !root.join("e2/recovered").exists(), "never marked as a bare claim");
        assert!(!root.join("requests/recovered").exists());
        assert_eq!(blockers(&root).unwrap().len(), 6, "and each still blocks");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_for_a_journal_is_refused_without_waiting() {
        let root = scratch("fifo");
        let d = root.join("f1");
        fs::create_dir_all(&d).unwrap();
        let c = std::ffi::CString::new(d.join("journal.json").as_os_str().as_encoded_bytes()).unwrap();
        extern "C" {
            fn mkfifo(path: *const std::ffi::c_char, mode: u16) -> i32;
        }
        assert_eq!(unsafe { mkfifo(c.as_ptr(), 0o644) }, 0);
        let t = std::time::Instant::now();
        assert!(matches!(classify(&d).unwrap(), State::Blocked(_)));
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn evidence_beside_a_readable_journal_and_odd_entries_hold() {
        let root = scratch("odd");
        // A stop published after backed-up: the pipeline never does.
        let Claim::New(mut t) = claim(&root, request("o1"), &|| 1_000, None).unwrap() else { panic!() };
        t.set(Phase::BackedUp).unwrap();
        decide(&t.dir, Decision::Stopped).unwrap();
        // A journal beside the never-journaled marker.
        let Claim::New(t) = claim(&root, request("o2"), &|| 1_000, None).unwrap() else { panic!() };
        fs::write(t.dir.join(RECOVERED), "x").unwrap();
        // A temporary journal that isn't a file, beside no journal.
        fs::create_dir_all(root.join("o3/journal.json.tmp")).unwrap();
        // A private Cancel name of the wrong shape.
        fs::create_dir_all(root.join("o4")).unwrap();
        fs::write(root.join("o4/.decision-cancel-"), "cancel").unwrap();
        // An ID that's a file, and one that's a link to a directory.
        fs::write(root.join("o5"), "x").unwrap();
        let elsewhere = PathBuf::from(format!("{}-elsewhere", root.display()));
        fs::create_dir_all(&elsewhere).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, root.join("o6")).unwrap();
        let found = recover(&root, &held(&root)).unwrap();
        let mut blocked: Vec<_> = found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap().to_string()).collect();
        blocked.sort();
        #[cfg(unix)]
        assert_eq!(blocked, ["o1", "o2", "o3", "o4", "o5", "o6"]);
        assert!(!elsewhere.join("recovered").exists(), "never written through a link");
        let _ = fs::remove_dir_all(&elsewhere);
        // A genuine private Cancel and a partial temporary journal are a bare claim.
        let d = root.join("o7");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join(".decision-cancel-4242-ThreadId(3)"), "cancel").unwrap();
        assert!(!private_name(".decision-cancel-4242-ThreadId(03)", Decision::Cancel), "padded: never decide's");
        fs::write(d.join("journal.json.tmp"), "{ part").unwrap();
        assert!(matches!(classify(&d).unwrap(), State::Unjournaled { marked: false }));
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_journal_write_never_goes_through_a_replaced_temporary_file() {
        let root = scratch("tmplink");
        let Claim::New(mut t) = claim(&root, request("w1"), &|| 1_000, None).unwrap() else { panic!() };
        let victim = root.join("victim");
        fs::write(&victim, "keep").unwrap();
        std::os::unix::fs::symlink(&victim, t.dir.join("journal.json.tmp")).unwrap();
        t.set(Phase::Verified).unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
        assert_eq!(read_journal(&t.dir).unwrap().phase, Phase::Verified);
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
            let Claim::New(mut t) = claim(&root, request(id), &|| 1_000, None).unwrap() else { panic!() };
            if phase == Phase::Flashing || phase == Phase::Done {
                // As the agent writes it: the decision, then the attempt.
                decide(&t.dir, Decision::Authorize).unwrap();
                fs::create_dir(t.dir.join("attempt-1")).unwrap();
                t.journal.attempts = 1;
            }
            t.set(phase).unwrap();
        }
        fs::create_dir(root.join("p5")).unwrap(); // claimed, never journaled
        // A damaged journal; a held one; authorize decided, the flasher not yet started.
        let Claim::New(_) = claim(&root, request("p6"), &|| 1_000, None).unwrap() else { panic!() };
        fs::write(root.join("p6/journal.json"), "{ not json").unwrap();
        let Claim::New(mut t) = claim(&root, request("p7"), &|| 1_000, None).unwrap() else { panic!() };
        t.set(Phase::Held { why: "a mismatch".into() }).unwrap();
        let Claim::New(mut t) = claim(&root, request("p8"), &|| 1_000, None).unwrap() else { panic!() };
        t.set(Phase::AwaitingBootloader).unwrap();
        assert_eq!(decide(&t.dir, Decision::Authorize).unwrap(), Decision::Authorize);

        let before = blockers(&root).unwrap();
        assert_eq!(before.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["p1", "p2", "p3", "p5", "p6", "p7", "p8"]);

        let found = recover(&root, &held(&root)).unwrap();
        assert_eq!(found.open.iter().map(|t| t.journal.request.id.as_str()).collect::<Vec<_>>(), ["p3"]);
        let mut blocked: Vec<_> = found.blocked.iter().map(|b| b.0.file_name().unwrap().to_str().unwrap().to_string()).collect();
        blocked.sort();
        assert_eq!(blocked, ["p6", "p7"], "damaged and held evidence blocks, never cancelled");
        assert_eq!(read_journal(&root.join("p1")).unwrap().phase, Phase::Cancelled);
        assert_eq!(read_journal(&root.join("p2")).unwrap().phase, Phase::Cancelled);
        assert_eq!(read_journal(&root.join("p4")).unwrap().phase, Phase::Done);
        assert!(matches!(read_journal(&root.join("p8")).unwrap().phase, Phase::Failed { .. }), "authorize stood: not recorded as Cancel");
        assert!(root.join("p5/recovered").exists());
        assert!(matches!(claim(&root, request("p5"), &|| 1_000, None).unwrap(), Claim::Unjournaled), "never claimed again");
        // What still blocks a new update: the open one, the damaged and the held.
        let after = blockers(&root).unwrap();
        assert_eq!(after.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["p3", "p6", "p7"]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_run_is_recorded_from_its_requests_arrival() {
        let root = scratch("arrival-start");
        let arrived = wall_ns() - 5_000_000_000;
        let Claim::New(t) = claim(&root, request("a1"), &|| 1_000, Some(arrived)).unwrap() else { panic!() };
        assert_eq!(t.journal.claimed_ns, Some(arrived), "from its arrival, not its claim");
        // A second request made while the first was being prepared, before
        // its claim: inside its run.
        assert_eq!(arrived_during(&root, "b1", arrived + 1).unwrap(), Some("a1".to_string()));
        // An arrival given as later than the claim never moves the start
        // past it.
        let Claim::New(t) = claim(&root, request("a2"), &|| 1_000, Some(u64::MAX)).unwrap() else { panic!() };
        assert!(t.journal.claimed_ns.unwrap() <= wall_ns());
    }

    #[test]
    fn the_run_log_keeps_runs_that_never_journaled() {
        let root = scratch("run-log");
        let before = wall_ns();
        assert_eq!(ran_since(&root, "b1", before).unwrap(), None, "no log, no run");
        record_run(&root, "cli-update-1", wall_ns()).unwrap();
        assert_eq!(ran_since(&root, "b1", before).unwrap(), Some("cli-update-1".to_string()), "ended after the arrival");
        assert_eq!(ran_since(&root, "b1", wall_ns()).unwrap(), None, "ended before it");
        assert_eq!(ran_since(&root, "cli-update-1", before).unwrap(), None, "never its own");
        assert!(transaction_dirs(&root).unwrap().is_empty(), "the log is no transaction");
    }
}
