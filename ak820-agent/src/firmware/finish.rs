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

/// What finishing needs beyond F1's [`Hardware`].
pub trait Finish: Hardware {
    type Opened: Board;
    fn writer_state(&self, pid: i32, start_sec: i64, start_usec: i64) -> Liveness;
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
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            writer_start: Duration::from_secs(30),
            writer_limit: Duration::from_secs(600),
            keyboard_return: Duration::from_secs(45),
            reopen_pause: Duration::from_secs(4),
            poll: Duration::from_millis(250),
        }
    }
}

#[derive(Debug)]
enum Ended {
    Verified,
    Failed(WriterResult),
    Lost(String),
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
    let b = release
        .builds
        .iter()
        .find(|b| b.flavor == r.flavor && b.token.eq_ignore_ascii_case(token))
        .ok_or_else(|| format!("the kept feed has no {} build {token}", r.flavor))?;
    if t.journal.length != Some(b.length) || !t.journal.sha256.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&b.sha256)) {
        return Err("the journal's image disagrees with the signed feed".into());
    }
    Ok((b.length, b.sha256.clone()))
}

/// One attempt's evidence, judged as a pair: `None` while there's no result.
fn judge(attempt: &Path, sha256: &str, length: u64, location: &str) -> Result<Option<Ended>, String> {
    let Some(r) = evidence::result(attempt)? else { return Ok(None) };
    let lost = |why: &str| Ok(Some(Ended::Lost(format!("{} ({})", why, attempt.display()))));
    let Some(w) = evidence::writer(attempt)? else {
        // Only a refusal before the flasher's writer.json can stand alone.
        return if r.exit == 2 && r.stage == "refused" && !r.erase_started && !r.programmed {
            Ok(Some(Ended::Failed(r)))
        } else {
            lost("a result without writer.json")
        };
    };
    if w.pid != r.pid || (w.start_sec, w.start_usec) != (r.start_sec, r.start_usec) || w.mode != "flash" || r.mode != "flash" {
        return lost("writer.json and its result are from different runs");
    }
    if !w.sha256.eq_ignore_ascii_case(sha256) || w.length != length || w.location != location {
        return lost("the flasher was given another image or device");
    }
    if r.verified(sha256) {
        return Ok(Some(Ended::Verified));
    }
    if !r.sha256.is_empty() && !r.sha256.eq_ignore_ascii_case(sha256) {
        return lost("the flasher's result is for another image");
    }
    Ok(Some(Ended::Failed(r)))
}

/// The attempt's writer, waited for: its judged result, or why there is none.
fn wait_writer(attempt: &Path, sha256: &str, length: u64, location: &str, hw: &impl Finish, timing: &Timing) -> Result<Ended, String> {
    let started = Instant::now();
    loop {
        if let Some(e) = judge(attempt, sha256, length, location)? {
            return Ok(e);
        }
        match evidence::writer(attempt)? {
            Some(w) => {
                let state = hw.writer_state(w.pid, w.start_sec, w.start_usec);
                if state == Liveness::Dead {
                    // Its result may have landed between the two looks.
                    if let Some(e) = judge(attempt, sha256, length, location)? {
                        return Ok(e);
                    }
                    return Ok(Ended::Lost(format!("the flasher (PID {}) ended without its result", w.pid)));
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
    (1..=t.journal.attempts).any(|k| match evidence::result(&t.dir.join(format!("attempt-{k}"))) {
        Ok(Some(r)) => r.erase_started || r.programmed,
        _ => true,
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
pub fn finish(t: &mut Txn, hw: &impl Finish, key: &[u8; 32], resumed: bool, timing: &Timing, say: &mut dyn FnMut(&str)) -> Result<Phase, String> {
    let location = t.journal.request.location.clone();
    let (length, sha256) = match target(t, key) {
        Ok(x) => x,
        Err(why) => return hold(t, why),
    };
    let image = t.dir.join("image.bin");
    let mut board = None;
    loop {
        match t.journal.phase.clone() {
            Phase::Flashing => {
                let n = t.journal.attempts;
                // A retry made its directory and died before journaling it:
                // its flasher starts only after the journal, so nothing ran.
                let next = t.dir.join(format!("attempt-{}", n + 1));
                if next.is_dir() {
                    std::fs::remove_dir(&next).map_err(|e| format!("{}: {e}", next.display()))?;
                }
                let attempt = t.dir.join(format!("attempt-{n}"));
                say(&format!("flashing (attempt {n}): waiting for the flasher"));
                match wait_writer(&attempt, &sha256, length, &location, hw, timing)? {
                    Ended::Verified => {
                        say("the flasher's checksum is OK");
                        t.set(Phase::Flashed)?;
                    }
                    Ended::Lost(why) => return hold(t, why),
                    Ended::Failed(r) => {
                        let here = hw.bootloader_id_at(&location).ok().flatten();
                        let same = here.is_some() && here == t.journal.bootloader_id;
                        if !resumed && n < MAX_ATTEMPTS && same {
                            t.journal.notes.push(format!("attempt {n}: {}; flashed again from the same verified image", r.summary()));
                            say(&format!("attempt {n} failed ({}); flashing again", r.summary()));
                            std::fs::create_dir(&next).map_err(|e| format!("{}: {e}", next.display()))?;
                            t.journal.attempts = n + 1;
                            t.set(Phase::Flashing)?;
                            if let Err(e) = hw.start_flasher(&next, &location, &image, length, &sha256) {
                                return hold(t, format!("the flasher's start, attempt {}: {e}", n + 1));
                            }
                            continue;
                        }
                        if !erased_any(t) {
                            // No attempt changed the board: this
                            // transaction's own, unerased keyboard may be
                            // sent back; any other gets the cold exit.
                            t.journal.left_in_update_mode = same;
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
                match judge(&attempt, &sha256, length, &location)? {
                    Some(Ended::Verified) => {}
                    Some(Ended::Lost(why)) => return hold(t, why),
                    other => return hold(t, format!("past the flash without a verified result: {other:?}")),
                }
                say("waiting for the keyboard to come back");
                match returned(t, hw, timing) {
                    Ok(b) => board = Some(b),
                    Err(why) => return hold(t, why),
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
                let result = restore::restore_set(first, &set, &kept, |_| {
                    std::thread::sleep(timing.reopen_pause);
                    match hw.await_keyboard(&location, Instant::now() + timing.keyboard_return) {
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
                            None | Some(restore::Partial::MacrosSkipped) => t.set(Phase::Done)?,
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
