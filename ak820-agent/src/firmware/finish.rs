//! After the handoff, and on a resume: F2 of `plans/FIRMWARE-UPDATE-PLAN.md`.
//!
//! The flasher's evidence decides, never a guess. A flash counts only with
//! all three: its result's checksum line and exit 0 for this image's digest,
//! and the keyboard back on QMK at the recorded location with the target's
//! token, read before the first restore write. A failed flash in this run,
//! with the keyboard still alone in update mode at its location, is flashed
//! once more from the same verified image. Anything else after the erase may
//! have started holds, for the owner. A resume never reflashes on its own:
//! the power can't be read in update mode.

use std::path::Path;
use std::time::{Duration, Instant};

use super::backup;
use super::evidence::{self, WriterResult};
use super::pipeline::{read_token, Board, Hardware};
use super::restore::{self, Reopen};
use super::txn::{Phase, Txn};

/// What finishing needs beyond F1's [`Hardware`].
pub trait Finish: Hardware {
    type Opened: Board;
    /// Whether the process with this PID and start time still runs.
    fn writer_alive(&self, pid: i32, start_sec: i64, start_usec: i64) -> bool;
    /// The keyboard back on QMK at `location`, opened, by `deadline`.
    fn await_keyboard(&self, location: &str, deadline: Instant) -> Result<Self::Opened, String>;
    /// Update mode at `location` now, alone: one bootloader, no keyboard.
    fn in_update_mode(&self, location: &str) -> Result<bool, String>;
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

enum Ended {
    Verified,
    Failed(WriterResult),
    Lost(String),
}

/// The attempt's writer, waited for: its result, or why there is none.
fn wait_writer(attempt: &Path, sha256: &str, hw: &impl Finish, timing: &Timing) -> Result<Ended, String> {
    let started = Instant::now();
    loop {
        if let Some(r) = evidence::result(attempt)? {
            return Ok(if r.verified(sha256) { Ended::Verified } else { Ended::Failed(r) });
        }
        match evidence::writer(attempt)? {
            Some(w) => {
                if !w.sha256.eq_ignore_ascii_case(sha256) {
                    return Ok(Ended::Lost(format!("the flasher's writer.json names another image ({})", w.sha256)));
                }
                if !hw.writer_alive(w.pid, w.start_sec, w.start_usec) {
                    // Its result may have landed between the two looks.
                    if let Some(r) = evidence::result(attempt)? {
                        return Ok(if r.verified(sha256) { Ended::Verified } else { Ended::Failed(r) });
                    }
                    return Ok(Ended::Lost(format!("the flasher (PID {}) ended without its result", w.pid)));
                }
                if started.elapsed() > timing.writer_limit {
                    return Ok(Ended::Lost(format!("the flasher (PID {}) is still running after {} s", w.pid, timing.writer_limit.as_secs())));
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
    t.set(Phase::Held { why })?;
    Ok(t.journal.phase.clone())
}

/// Take `t` from wherever it stands at or past `flashing` to its end: done,
/// failed, or held. `resumed`: the agent restarted since this transaction's
/// flasher was started, so nothing is flashed again here.
pub fn finish(t: &mut Txn, hw: &impl Finish, resumed: bool, timing: &Timing, say: &mut dyn FnMut(&str)) -> Result<Phase, String> {
    let location = t.journal.request.location.clone();
    let sha256 = t.journal.sha256.clone().ok_or("the journal has no image digest")?;
    let length = t.journal.length.ok_or("the journal has no image length")?;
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
                match wait_writer(&attempt, &sha256, hw, timing)? {
                    Ended::Verified => {
                        say("the flasher's checksum is OK");
                        t.set(Phase::Flashed)?;
                    }
                    Ended::Lost(why) => return hold(t, why),
                    Ended::Failed(r) => {
                        let alone = hw.in_update_mode(&location).unwrap_or(false);
                        if !resumed && n < MAX_ATTEMPTS && alone {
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
                        if !r.erase_started && alone {
                            t.journal.notes.push(
                                "nothing was erased; the keyboard is left in update mode: the agent can send it back, or move the slider to the cable and unplug it for 10 s".into(),
                            );
                            t.fail("flashing", r.summary())?;
                            return Ok(t.journal.phase.clone());
                        }
                        return hold(t, format!("{}; the keyboard may be erased and needs flashing again", r.summary()));
                    }
                }
            }
            Phase::Flashed => {
                say("waiting for the keyboard to come back");
                match returned(t, hw, timing) {
                    Ok(b) => board = Some(b),
                    Err(why) => return hold(t, why),
                }
                t.set(Phase::Restoring)?;
            }
            Phase::Restoring => {
                let first = match board.take() {
                    Some(b) => b,
                    None => match returned(t, hw, timing) {
                        Ok(b) => b,
                        Err(why) => return hold(t, why),
                    },
                };
                let dir = t.journal.backup.clone().ok_or("the journal has no backup set")?;
                let set = backup::read(&dir)?;
                say("restoring the keymap, the profiles and the lighting");
                let kept = dir.display().to_string();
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
