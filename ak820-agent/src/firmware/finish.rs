//! After the handoff, and on a resume: F2 of `plans/FIRMWARE-UPDATE-PLAN.md`.
//!
//! The flasher's evidence decides, never a guess. A flash counts only with
//! all three: `writer.json` and its result agreeing (one process, this image,
//! this device), the result's checksum line and exit 0 for the digest the
//! signed feed kept at the verification names, and the keyboard back on QMK
//! at the recorded location with the target's token, read before the first
//! restore write. A failure the board reported in this run, with the very
//! update-mode device the decision was about still alone at its location, is
//! flashed once more from the same verified image. Anything else after an
//! erase may have started, by any attempt, holds for the owner, who may retry
//! from the evidence ([`Txn::retry_held`]). A resume never reflashes: the
//! power can't be read in update mode.

use std::path::Path;
use std::time::{Duration, Instant};

use super::backup;
use super::evidence::{self, WriterResult};
use super::feed;
use super::pipeline::{read_token, Board, Hardware};
use super::restore::{self, Reopen};
use super::txn::{read_regular, Phase, Txn};

/// Whether the writer's process still runs, by its PID and start time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    Alive,
    /// Gone, or another process (or a zombie) under its PID.
    Dead,
    /// Couldn't be told: watched, never taken for an end.
    Unknown,
}

/// The flasher's exit as this process saw it, held in memory: so a record
/// that couldn't be written, or a Try Again in the same agent, still has it
/// (F2's third verify, 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reaped {
    /// Not started by this process: another agent's, or one before a
    /// restart. Its record, if any, stands alone.
    NotOurs,
    /// Started by this process and still running.
    Running,
    /// Started by this process and ended: its exit code, or "signal".
    Exited(String),
}

/// What finishing needs beyond F1's [`Hardware`].
pub trait Finish: Hardware {
    type Opened: Board;
    fn writer_state(&self, pid: i32, start_sec: i64, start_usec: i64) -> Liveness;
    /// The attempt's flasher as this process reaped it.
    fn reaped(&self, attempt: &Path) -> Reaped;
    /// The registry entry of the one keyboard at `location`, if exactly one:
    /// the restore's handles must all be that one (F2's fifth verify, 2).
    fn keyboard_id_at(&self, location: &str) -> Result<Option<u64>, String>;
    /// The keyboard back on QMK at `location`, opened, by `deadline`.
    fn await_keyboard(&self, location: &str, deadline: Instant) -> Result<Self::Opened, String>;
}

/// The flasher's runs a transaction may make: the first, and one more after a
/// failure the board reported.
pub const MAX_ATTEMPTS: u32 = 2;

/// How long finishing waits, and how often it looks.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// For `writer.json`, once the flasher was started.
    pub writer_start: Duration,
    /// For the flasher's result while it runs.
    pub writer_limit: Duration,
    /// For the keyboard's return on QMK.
    pub keyboard_return: Duration,
    /// Before a keymap attempt's fresh handle.
    pub reopen_pause: Duration,
    /// After the writer is gone, for its result and its reaped exit.
    pub reaper_grace: Duration,
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            writer_start: Duration::from_secs(30),
            writer_limit: Duration::from_secs(600),
            keyboard_return: Duration::from_secs(45),
            reopen_pause: Duration::from_secs(4),
            reaper_grace: Duration::from_secs(3),
            poll: Duration::from_millis(250),
        }
    }
}

/// The image and device the live caller authorized at the handoff, kept
/// from its own memory rather than read back from disk (F2's second verify,
/// 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorized {
    pub length: u64,
    pub sha256: String,
    pub bootloader_id: u64,
    /// When the erase was authorized, on the clock that counts sleep: a
    /// second erase only soon after, on the power read for the first (F2's
    /// sixth verify, 3).
    pub at: Duration,
}

/// How long after the authorization a second erase may still start.
pub const RETRY_WINDOW: Duration = Duration::from_secs(300);

/// One attempt's evidence, judged by the flasher's protocol (its stages:
/// refused, open, init, code-security, erase, program, verify, reboot, done).
#[derive(Debug)]
enum Ended {
    /// Exit 0, the checksum's OK, every chunk programmed, the erase begun,
    /// the run done, this image: a flash.
    Verified,
    /// Exit 1 after the erase began, at the erase, the programming or the
    /// verify: the board's own failure, and the one case a second erase may
    /// follow.
    Retryable(WriterResult),
    /// Nothing erased or programmed: refused before the open (exit 2), or a
    /// failure before the erase (exit 1 at the open or the handshake, the
    /// host's or the device's). Never retried.
    Untouched(WriterResult),
    /// A failure after the erase began that the board didn't answer: a
    /// transfer that didn't complete. What the board did is unknown: held,
    /// never flashed again on a guess.
    Indeterminate(WriterResult),
    /// Anything else, a contradiction or unreadable: held.
    Lost(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Retryable,
    Untouched,
    Indeterminate,
}

/// The flasher's protocol, as its result must read for each judgement: a
/// failure after the erase began is retryable only on the board's own
/// answer (F2's third verify, 2).
fn classify_result(r: &WriterResult) -> Option<Kind> {
    let none = r.checksum == "none";
    let untouched = !r.erase_started && !r.programmed && none;
    let after_erase = match (r.exit, r.stage.as_str()) {
        (2, "refused" | "open") if untouched => return Some(Kind::Untouched),
        (1, "open" | "init") if untouched => return Some(Kind::Untouched),
        (1, "code-security" | "erase" | "program") => r.erase_started && !r.programmed && none,
        (1, "verify") => r.erase_started && r.programmed && (none || r.checksum == "failed"),
        _ => false,
    };
    if !after_erase {
        return None;
    }
    // A failed checksum is the board's answer by definition.
    Some(if r.cause == "board" { Kind::Retryable } else { Kind::Indeterminate })
}

/// The target as the signed feed kept at the verification names it, checked
/// again with the key, and against the journal: the digest and length every
/// flash of this transaction uses (F2's review, 1).
fn target(t: &Txn, key: &[u8; 32]) -> Result<(u64, String), String> {
    let read = |name: &str| read_regular(&t.dir.join(name)).map_err(|e| format!("{name}: {e}"));
    let release = feed::open(read("firmware-release.json")?.as_bytes(), read("firmware-release.json.sig")?.trim(), key)?;
    let r = &t.journal.request;
    let token = t.journal.target_token.as_deref().ok_or("the journal names no target build")?;
    if release.tag != r.tag {
        return Err(format!("the kept feed is {}, the request {}", release.tag, r.tag));
    }
    // The selection made at the verification, made again from the request's
    // source build: the same row, or nothing.
    let source = u32::from_str_radix(r.source_token.trim_start_matches("0x"), 16).map_err(|_| "the request's source token")?;
    let selected = feed::select(&release, &feed::identify(&release, source), &r.flavor, r.unknown_confirmed)?;
    let b = release
        .builds
        .iter()
        .find(|b| b.flavor == r.flavor && b.token.eq_ignore_ascii_case(token))
        .ok_or_else(|| format!("the kept feed has no {} build {token}", r.flavor))?;
    if !selected.token.eq_ignore_ascii_case(&b.token) {
        return Err("the kept feed's selection for this keyboard isn't the journal's target".into());
    }
    if t.journal.length != Some(b.length) || !t.journal.sha256.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&b.sha256)) {
        return Err("the journal's image disagrees with the signed feed".into());
    }
    Ok((b.length, b.sha256.clone()))
}

/// One attempt's evidence, judged as a pair: `None` while there's no result
/// (or, with `need_exit`, while the reaped exit isn't recorded yet). Anything
/// malformed is `Lost` (a durable hold), never an error that leaves the
/// journal where it was. `device`: the update-mode instance the journal's
/// decision was about, which the flasher must have been given.
fn judge(attempt: &Path, sha256: &str, length: u64, location: &str, device: Option<u64>, reaped: &Reaped) -> Option<Ended> {
    let lost = |why: String| Some(Ended::Lost(format!("{} ({})", why, attempt.display())));
    let r = match evidence::result(attempt) {
        Ok(Some(r)) => r,
        Ok(None) => return None,
        Err(e) => return lost(format!("an unreadable result: {e}")),
    };
    let w = match evidence::writer(attempt) {
        Ok(w) => w,
        Err(e) => return lost(format!("an unreadable writer.json: {e}")),
    };
    // The exit the agent saw when it reaped the flasher, recorded or held in
    // its memory, must agree; the process that started it waits for it
    // (F2's verifies, 3).
    let seen = match read_regular(&attempt.join(evidence::EXIT)) {
        Ok(text) => Some(text.trim().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return lost(format!("the recorded exit status is unreadable: {e}")),
    };
    // The result is the authority (below): an exit not yet reaped is no
    // record, never a reason to wait (F2's eighth verify, should-fix 1).
    let held = match reaped {
        Reaped::Exited(code) => Some(code.clone()),
        _ => None,
    };
    for code in [seen, held].into_iter().flatten() {
        if code != r.exit.to_string() {
            return lost(format!("the result says exit {} and the process exited {code}", r.exit));
        }
    }
    let untouched = !r.erase_started && !r.programmed && r.checksum == "none";
    let Some(w) = w else {
        // Only a refusal before the flasher's writer.json stands alone.
        return if r.exit == 2 && r.stage == "refused" && untouched {
            Some(Ended::Untouched(r))
        } else {
            lost("a result without writer.json".into())
        };
    };
    if w.pid != r.pid || (w.start_sec, w.start_usec) != (r.start_sec, r.start_usec) || w.mode != "flash" || r.mode != "flash" {
        return lost("writer.json and its result are from different runs".into());
    }
    if !w.sha256.eq_ignore_ascii_case(sha256) || w.length != length || w.location != location || !r.sha256.eq_ignore_ascii_case(sha256) {
        return lost("the flasher was given another image or device".into());
    }
    if device.is_none_or(|d| d != w.registry_id) {
        return lost(format!("the flasher was given update-mode device {}, not the one authorized ({device:?})", w.registry_id));
    }
    // The result is the authority: the fork writes it only after its last
    // command to the board and after closing the device, so an exit that
    // disagrees with a result on disk can only be a signal after that, which
    // changes nothing the keyboard holds. A recorded exit that disagrees still
    // holds (a fork that misbehaves); no record anywhere never does (F2's
    // seventh verify, 2: the decision recorded in the review).
    // A test attempt (a byte flipped in transit) is never a flash.
    if w.test_flip >= 0 && r.exit == 0 {
        return lost(format!("a test attempt (byte {} flipped) reported a flash: that can't be", w.test_flip));
    }
    if r.exit == 0 {
        return if r.verified(sha256) && r.erase_started && r.stage == "done" {
            Some(Ended::Verified)
        } else {
            lost(format!("a result that contradicts itself: {}", r.summary()))
        };
    }
    match classify_result(&r) {
        Some(Kind::Retryable) => Some(Ended::Retryable(r)),
        Some(Kind::Untouched) => Some(Ended::Untouched(r)),
        Some(Kind::Indeterminate) => Some(Ended::Indeterminate(r)),
        None => lost(format!("a result that contradicts itself: {}", r.summary())),
    }
}

/// The attempt's writer, waited for: its judged result, or why there is none.
#[allow(clippy::too_many_arguments)]
fn wait_writer(
    attempt: &Path,
    sha256: &str,
    length: u64,
    location: &str,
    device: Option<u64>,
    hw: &impl Finish,
    reaped: &mut dyn FnMut() -> Result<Reaped, String>,
    timing: &Timing,
) -> Result<Ended, String> {
    let started = Instant::now();
    let mut dead_at: Option<Instant> = None;
    loop {
        if let Some(e) = judge(attempt, sha256, length, location, device, &reaped()?) {
            return Ok(e);
        }
        let w = match evidence::writer(attempt) {
            Ok(w) => w,
            Err(e) => return Ok(Ended::Lost(format!("an unreadable writer.json: {e}"))),
        };
        match w {
            Some(w) => {
                let state = hw.writer_state(w.pid, w.start_sec, w.start_usec);
                if state == Liveness::Dead {
                    // Its result, and the reaper's record of its exit, may
                    // land a moment after it's gone.
                    let since = *dead_at.get_or_insert_with(Instant::now);
                    if since.elapsed() >= timing.reaper_grace {
                        // Gone, and still no exit in this process: the
                        // result is the authority (above), and stands alone.
                        let seen = match reaped()? {
                            Reaped::Running => Reaped::NotOurs,
                            other => other,
                        };
                        if let Some(e) = judge(attempt, sha256, length, location, device, &seen) {
                            return Ok(e);
                        }
                        return Ok(Ended::Lost(format!("the flasher (PID {}) ended without its result", w.pid)));
                    }
                }
                if started.elapsed() > timing.writer_limit {
                    let what = if state == Liveness::Alive { "is still running" } else { "can't be told running or not" };
                    return Ok(Ended::Lost(format!("the flasher (PID {}) {what} after {} s", w.pid, timing.writer_limit.as_secs())));
                }
            }
            None if started.elapsed() > timing.writer_start => {
                return Ok(Ended::Lost("the flasher left no evidence: it never started, or ended at once".into()));
            }
            None => {}
        }
        std::thread::sleep(timing.poll);
    }
}

/// Whether any attempt so far may have changed the board: one that started
/// an erase or programmed, or one whose result is missing or unreadable.
fn erased_any(t: &Txn) -> bool {
    (1..=t.journal.attempts).any(|k| {
        let a = t.dir.join(format!("attempt-{k}"));
        !never_started(&a)
            && match evidence::result(&a) {
                Ok(Some(r)) => r.erase_started || r.programmed,
                _ => true,
            }
    })
}

/// The keyboard back on QMK with the target's build, or why not.
fn returned<H: Finish>(t: &Txn, hw: &H, timing: &Timing) -> Result<H::Opened, String> {
    let location = &t.journal.request.location;
    let board = hw
        .await_keyboard(location, Instant::now() + timing.keyboard_return)
        .map_err(|e| format!("the keyboard didn't come back on its firmware at USB location {location}: {e}"))?;
    let token = read_token(&board).map_err(|e| format!("the returned keyboard's build: {e}"))?;
    let want = t.journal.target_token.as_deref().unwrap_or("");
    if !format!("0x{token:08x}").eq_ignore_ascii_case(want) {
        return Err(format!("the keyboard came back as build 0x{token:08x}, not the update's {want}"));
    }
    Ok(board)
}

/// Attempt `k`'s exit as this process reaped it, else as an earlier
/// coordinator recorded it in the journal: one this process has is written
/// to the journal first, so it binds every later coordinator.
fn known_exit(t: &mut Txn, hw: &impl Finish, k: u32) -> Result<Reaped, String> {
    let r = hw.reaped(&t.dir.join(format!("attempt-{k}")));
    match &r {
        Reaped::Exited(code) => {
            if t.journal.exits.get(&k) != Some(code) {
                t.journal.exits.insert(k, code.clone());
                super::txn::write_journal(&t.dir, &t.journal)?;
            }
            Ok(r)
        }
        Reaped::Running => Ok(r),
        Reaped::NotOurs => Ok(t.journal.exits.get(&k).map_or(Reaped::NotOurs, |c| Reaped::Exited(c.clone()))),
    }
}

/// The writer's coordinator as recorded beside its evidence: its PID and
/// start time. For the record (the gate's teardown evidence), not a decision.
fn coordinator(attempt: &Path) -> Option<(i32, i64, i64)> {
    let text = read_regular(&attempt.join(evidence::COORDINATOR)).ok()?;
    match text.split_whitespace().map(str::parse::<i64>).collect::<Result<Vec<_>, _>>().ok()?[..] {
        [pid, s, u] => Some((pid as i32, s, u)),
        _ => None,
    }
}

/// An attempt whose flasher provably never started: its coordinator's
/// marker, and neither `writer.json` nor a result.
fn never_started(attempt: &Path) -> bool {
    std::fs::symlink_metadata(attempt.join(evidence::NOT_STARTED)).is_ok_and(|m| m.file_type().is_file())
        && matches!(evidence::writer(attempt), Ok(None))
        && matches!(evidence::result(attempt), Ok(None))
}

/// The target build's layer count, from the kept signed feed (0, which no
/// keymap matches, if it can't be read: the set then can't be proved).
fn layers_of(t: &Txn, key: &[u8; 32]) -> u8 {
    let read = |name: &str| read_regular(&t.dir.join(name)).ok();
    let (Some(text), Some(sig)) = (read("firmware-release.json"), read("firmware-release.json.sig")) else { return 0 };
    let Ok(release) = feed::open(text.as_bytes(), sig.trim(), key) else { return 0 };
    let token = t.journal.target_token.as_deref().unwrap_or("");
    release.builds.iter().find(|b| b.token.eq_ignore_ascii_case(token)).map_or(0, |b| b.layers)
}

fn hold(t: &mut Txn, why: String) -> Result<Phase, String> {
    t.hold(why)?;
    Ok(t.journal.phase.clone())
}

/// This transaction's own backup set, taken from this keyboard: a journal
/// naming any other set restores nothing (F2's review, 1).
fn own_set(t: &Txn) -> Result<backup::BackupSet, String> {
    let dir = t.dir.join("backup");
    if t.journal.backup.as_deref() != Some(dir.as_path()) {
        return Err("the journal's backup set isn't this update's own".into());
    }
    // Its own directory and files, not links to another set's.
    let real = |p: &Path, dir: bool| std::fs::symlink_metadata(p).is_ok_and(|m| if dir { m.file_type().is_dir() } else { m.file_type().is_file() });
    if !real(&dir, true) {
        return Err("the backup set's directory isn't a real directory".into());
    }
    for e in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        if !real(&p, false) {
            return Err(format!("{} isn't a regular file", p.display()));
        }
    }
    let set = backup::read(&dir)?;
    let r = &t.journal.request;
    if backup::provenance(&set.set)? != backup::Provenance::Native
        || !set.set.source_token.eq_ignore_ascii_case(&r.source_token)
        || set.set.location != r.location
    {
        return Err("the backup set isn't this keyboard's, taken by this update".into());
    }
    Ok(set)
}

/// Take `t` from wherever it stands at or past `flashing` to its end: done,
/// failed, or held. `resumed`: the agent restarted since this transaction's
/// flasher was started, so nothing is flashed again here. `key` is the update
/// key the kept feed is checked with again.
pub fn finish(
    t: &mut Txn,
    hw: &impl Finish,
    key: &[u8; 32],
    authorized: Option<&Authorized>,
    resumed: bool,
    timing: &Timing,
    say: &mut dyn FnMut(&str),
) -> Result<Phase, String> {
    let location = t.journal.request.location.clone();
    let (length, sha256) = match target(t, key) {
        Ok(x) => x,
        Err(why) => return hold(t, why),
    };
    // The update-mode device the erase was decided for: the one every
    // attempt must have been given.
    let Some(device) = t.journal.bootloader_id else {
        return hold(t, "the journal names no update-mode device: no flash can be tied to the one authorized".into());
    };
    // The live caller's authorization, kept from the handoff, must be it.
    if let Some(a) = authorized {
        if a.length != length || !a.sha256.eq_ignore_ascii_case(&sha256) || a.bootloader_id != device {
            return hold(t, "the image or device authorized at the handoff isn't the journal's".into());
        }
    }
    let n = t.journal.attempts;
    if n == 0 || n > MAX_ATTEMPTS {
        return hold(t, format!("{n} attempts: at least one and at most {MAX_ATTEMPTS}"));
    }
    // Every attempt before the last exists only because its predecessor
    // failed in the one retryable way.
    for k in 1..n {
        let a = t.dir.join(format!("attempt-{k}"));
        let seen = known_exit(t, hw, k)?;
        match judge(&a, &sha256, length, &location, Some(device), &seen) {
            Some(Ended::Retryable(_)) => {}
            other => return hold(t, format!("attempt {k} before the last isn't a retryable failure: {other:?}")),
        }
    }
    let image = t.dir.join("image.bin");
    let mut board = None;
    let mut keyboard: Option<u64> = None;
    loop {
        match t.journal.phase.clone() {
            Phase::Flashing => {
                let n = t.journal.attempts;
                if n > MAX_ATTEMPTS {
                    return hold(t, format!("{n} attempts: at most {MAX_ATTEMPTS}"));
                }
                let attempt = t.dir.join(format!("attempt-{n}"));
                // A retry made its directory and died before journaling it:
                // its flasher starts only after the journal, so nothing ran;
                // but only a retryable failure before it could have made it.
                let next = t.dir.join(format!("attempt-{}", n + 1));
                if next.is_dir() {
                    let seen = known_exit(t, hw, n)?;
                    match judge(&attempt, &sha256, length, &location, Some(device), &seen) {
                        Some(Ended::Retryable(_)) => std::fs::remove_dir(&next).map_err(|e| format!("{}: {e}", next.display()))?,
                        other => return hold(t, format!("attempt-{} beside attempt {n}'s {other:?}", n + 1)),
                    }
                }
                // Its flasher provably never started (the spawn failed and
                // its coordinator stopped before journaling that): nothing
                // ran in this attempt (F2's seventh verify, 4).
                if never_started(&attempt) {
                    if !erased_any(t) {
                        // Sent back by the settling, which checks the
                        // device again; a lookup that fails here leaves it
                        // pending rather than forgotten.
                        t.journal.left_in_update_mode = true;
                        t.journal.notes.push("the flasher never started; nothing was written".into());
                        t.fail("flashing", "the flasher never started")?;
                        return Ok(t.journal.phase.clone());
                    }
                    return hold(t, format!("attempt {n}'s flasher never started, after an earlier attempt's erase: the keyboard may be erased"));
                }
                // On a resume, the writer seen running after its coordinator
                // is gone: the gate's teardown evidence, noted once.
                if resumed {
                    if let (Ok(Some(w)), Some((cpid, cs, cu)), Ok(None)) = (evidence::writer(&attempt), coordinator(&attempt), evidence::result(&attempt)) {
                        if hw.writer_state(cpid, cs, cu) == Liveness::Dead && hw.writer_state(w.pid, w.start_sec, w.start_usec) == Liveness::Alive {
                            t.journal.notes.push(format!(
                                "attempt {n}: the writer (PID {}, started {}.{:06}) runs on, its result not yet written, after its coordinator (PID {cpid}) is gone; seen by PID {} at {} ns",
                                w.pid,
                                w.start_sec,
                                w.start_usec,
                                std::process::id(),
                                super::txn::wall_ns()
                            ));
                            super::txn::write_journal(&t.dir, &t.journal)?;
                        }
                    }
                }
                say(&format!("flashing (attempt {n}): waiting for the flasher"));
                let ended = wait_writer(&attempt, &sha256, length, &location, Some(device), hw, &mut || known_exit(t, hw, n), timing)?;
                match ended {
                    Ended::Verified => {
                        say("the flasher's checksum is OK");
                        t.set(Phase::Flashed)?;
                    }
                    Ended::Lost(why) => return hold(t, why),
                    Ended::Indeterminate(r) => {
                        let why = if r.cause == "unrelated" {
                            "the keyboard answered another command, so what this step did is unknown"
                        } else {
                            "the flasher lost its connection after the erase began, so what the keyboard holds is unknown"
                        };
                        return hold(t, format!("{}; {why}: it may be erased; the backup is kept, and nothing more is written", r.summary()));
                    }
                    Ended::Untouched(r) | Ended::Retryable(r) => {
                        let retryable = matches!(classify_result(&r), Some(Kind::Retryable));
                        let here = hw.bootloader_id_at(&location).ok().flatten();
                        let same = here == Some(device);
                        // The backup set restorable before any second erase.
                        let set_ok = own_set(t).is_ok() && backup::restorable(&t.dir.join("backup"), layers_of(t, key)).is_ok();
                        // Soon after the authorization, on the same power:
                        // a Mac that slept since can't vouch for the battery.
                        let soon = authorized.is_some_and(|a| hw.clock().saturating_sub(a.at) < RETRY_WINDOW);
                        if retryable && !resumed && soon && n < MAX_ATTEMPTS && same && set_ok {
                            t.journal.notes.push(format!("attempt {n}: {}; flashed again from the same verified image", r.summary()));
                            say(&format!("attempt {n} failed ({}); flashing again", r.summary()));
                            std::fs::create_dir(&next).map_err(|e| format!("{}: {e}", next.display()))?;
                            t.journal.attempts = n + 1;
                            t.set(Phase::Flashing)?;
                            let not_after = authorized.expect("soon").at + RETRY_WINDOW;
                            if let Err(e) = hw.start_flasher(&next, &location, device, &image, length, &sha256, not_after) {
                                return hold(t, format!("the flasher's start, attempt {}: {e}", n + 1));
                            }
                            continue;
                        }
                        if !erased_any(t) {
                            // No attempt changed the board: pending its
                            // send-back, which the settling proves (the same
                            // device, alone) before anything is sent.
                            t.journal.left_in_update_mode = true;
                            t.journal.notes.push(if same {
                                "nothing was erased; the keyboard is left in update mode, and is sent back to its firmware".into()
                            } else {
                                "nothing was erased; leave update mode by hand: the slider to the cable, unplug for 10 s".into()
                            });
                            t.fail("flashing", r.summary())?;
                            return Ok(t.journal.phase.clone());
                        }
                        return hold(t, format!("{}; the keyboard may be erased and needs flashing again", r.summary()));
                    }
                }
            }
            Phase::Flashed | Phase::Restoring if board.is_none() => {
                // On a resume, the evidence again before anything is restored.
                let attempt = t.dir.join(format!("attempt-{}", t.journal.attempts));
                // Past the flash, its writer's end is established: an exit
                // this process hasn't reaped yet is no record (the result
                // is the authority), not a reason to wait.
                let seen = match known_exit(t, hw, t.journal.attempts)? {
                    Reaped::Running => Reaped::NotOurs,
                    other => other,
                };
                match judge(&attempt, &sha256, length, &location, Some(device), &seen) {
                    Some(Ended::Verified) => {}
                    Some(Ended::Lost(why)) => return hold(t, why),
                    other => return hold(t, format!("past the flash without a verified result: {other:?}")),
                }
                say("waiting for the keyboard to come back");
                match returned(t, hw, timing) {
                    Ok(b) => board = Some(b),
                    Err(why) => return hold(t, why),
                }
                // Its registry entry: every later handle must be it.
                match hw.keyboard_id_at(&location) {
                    Ok(Some(id)) => keyboard = Some(id),
                    other => return hold(t, format!("the returned keyboard's identity can't be read: {other:?}")),
                }
                if t.journal.phase == Phase::Flashed {
                    t.set(Phase::Restoring)?;
                }
            }
            Phase::Flashed => t.set(Phase::Restoring)?,
            Phase::Restoring => {
                let first = board.take().expect("opened above");
                let set = match own_set(t) {
                    Ok(s) => s,
                    Err(why) => return hold(t, why),
                };
                say("restoring the keymap, the profiles and the lighting");
                let kept = t.dir.join("backup").display().to_string();
                let want = t.journal.target_token.clone().unwrap_or_default();
                t.journal.notes.push(format!("restoring by process PID {}", std::process::id()));
                let id = keyboard.expect("read with the board");
                let result = restore::restore_set(first, &set, &kept, |_| {
                    std::thread::sleep(timing.reopen_pause);
                    match hw.await_keyboard(&location, Instant::now() + timing.keyboard_return) {
                        // Opened, then the registry: still the returned
                        // keyboard's entry, so the handle is it.
                        Ok(b) if hw.keyboard_id_at(&location).ok().flatten() != Some(id) => {
                            drop(b);
                            Reopen::Abort("another keyboard is at the keyboard's USB location: nothing more is written".into())
                        }
                        Ok(b) => match read_token(&b) {
                            Ok(tok) if format!("0x{tok:08x}").eq_ignore_ascii_case(&want) => Reopen::Opened(b),
                            Ok(tok) => Reopen::Abort(format!("the keyboard changed during the restore: now build 0x{tok:08x}")),
                            Err(e) => Reopen::Spent(e),
                        },
                        Err(e) => Reopen::Spent(e),
                    }
                });
                match result {
                    Ok(report) => {
                        t.journal.notes.extend(report.lines);
                        match report.partial {
                            None => t.set(Phase::Done)?,
                            // The release said they'd fit and the keyboard
                            // said otherwise, and the owner never agreed:
                            // said plainly (F2's twelfth verify, 4).
                            Some(restore::Partial::MacrosSkipped) => {
                                if !t.journal.request.macros_dropped_ok {
                                    t.journal.macros_skipped = true;
                                    t.journal.notes.push(format!(
                                        "the macros weren't restored: the keyboard's macro space turned out smaller than the release said; they're in {kept}"
                                    ));
                                }
                                t.set(Phase::Done)?
                            }
                            Some(restore::Partial::Profiles(why)) => t.fail("restoring", why)?,
                        }
                    }
                    Err(e) => t.fail("restoring", format!("{e}; the backup set stays in {kept}"))?,
                }
                return Ok(t.journal.phase.clone());
            }
            other => return Ok(other),
        }
    }
}
