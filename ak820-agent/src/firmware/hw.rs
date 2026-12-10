//! A firmware update's hardware, the Mac's and Windows' (F2 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`, and F4): the devices (nothing opened, no
//! HID enumeration), the power and a dev build's jump over the board's own
//! handle, the flasher started so it outlives the agent, its liveness by PID
//! and start time, and the keyboard's return. The platform's own calls are
//! `crate::platform::fw`'s: `macos/fw_hw.rs` and `windows/fw_hw.rs`.
//!
//! Every board open here runs under the update's exclusive board lock, which
//! this process holds (`radio_lock`'s `Own`).

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::firmware::finish::{Finish, Liveness};
use crate::firmware::keymap::FnEsc;
use crate::firmware::pipeline::{self, BootloaderSeen, Hardware, Jump, Power, POWER_FRESH};
use crate::firmware::txn::{self, Decision};
use crate::platform::fw as plat;

/// How long update mode may take to appear after the keyboard leaves USB.
pub const LEFT_GAP: Duration = Duration::from_secs(10);

/// The keyboards (`0C45:8009`) and update modes (`0C45:7140`) on USB, by
/// location.
pub fn usb_now() -> Result<(Vec<String>, Vec<String>), String> {
    let s = |v: Vec<plat::Location>| v.into_iter().map(|l| l.to_string()).collect::<Vec<_>>();
    Ok((s(plat::usb_locations(plat::KEYBOARD_VID, plat::KEYBOARD_PID)?), s(plat::usb_locations(plat::SONIX_VID, plat::BOOTLOADER_PID)?)))
}

/// One look at the registry: the keyboards' locations, and every update
/// mode with its registry ID.
pub struct UsbSnapshot {
    /// Each keyboard's location and registry entry ID.
    pub keyboards: Vec<(String, u64)>,
    pub bootloaders: Vec<(String, u64)>,
}

impl UsbSnapshot {
    pub fn now() -> Result<UsbSnapshot, String> {
        Ok(UsbSnapshot {
            keyboards: plat::usb_devices(plat::KEYBOARD_VID, plat::KEYBOARD_PID)?.into_iter().map(|(l, id)| (l.to_string(), id)).collect(),
            bootloaders: plat::usb_devices(plat::SONIX_VID, plat::BOOTLOADER_PID)?.into_iter().map(|(l, id)| (l.to_string(), id)).collect(),
        })
    }

    /// Update mode alone at `location`: exactly one on USB, there, and no
    /// keyboard. Its registry ID.
    pub fn alone_at(&self, location: &str) -> Option<u64> {
        match self.bootloaders.as_slice() {
            [(l, id)] if self.keyboards.is_empty() && l == location => Some(*id),
            _ => None,
        }
    }
}

/// The registry ID of update mode at `location` when it is alone.
pub fn bootloader_alone_at(location: &str) -> Result<Option<u64>, String> {
    Ok(UsbSnapshot::now()?.alone_at(location))
}

/// The owner's words for update mode, for the firmware the keyboard runs
/// and its keymap: v0.6.0 and later have Bootloader under Diagnostics, v0.2.0
/// to v0.5.0 at the top of the menu's second page, anything else Fn+Esc
/// alone. A keymap whose Fn+Esc no longer enters update mode leads with the
/// menu (or the side of the Win/Mac switch that still has it). Every variant
/// names Fn+Esc: the windows show this text as it is.
pub fn update_mode_prompt(source_tag: Option<&str>, fn_esc: Option<FnEsc>) -> String {
    let v = source_tag.and_then(|t| {
        let mut p = t.trim_start_matches('v').split('.').map(|x| x.parse::<u32>().ok());
        Some((p.next()??, p.next()??, p.next()??))
    });
    let menu = match v {
        Some(v) if v >= (0, 6, 0) => Some("press Fn and click the knob, then choose Diagnostics > Bootloader"),
        Some(v) if v >= (0, 2, 0) => Some("press Fn and click the knob, then choose Bootloader at the top of the menu's second page"),
        _ => None,
    };
    let or_menu = menu.map(|m| format!(" (Or {m}.)")).unwrap_or_default();
    match fn_esc {
        Some(FnEsc { win: false, mac: false }) => match menu {
            Some(m) => format!("Your keymap uses Fn+Esc for something else. To continue, {m}."),
            None => "Your keymap uses Fn+Esc for something else. To continue, put the keyboard in update mode with the key your keymap gives it.".into(),
        },
        Some(FnEsc { win: true, mac: false }) => {
            format!("Press Fn+Esc on the keyboard to continue, with the Win/Mac switch on Win (the Mac side's Fn+Esc is remapped).{or_menu}")
        }
        Some(FnEsc { win: false, mac: true }) => {
            format!("Press Fn+Esc on the keyboard to continue, with the Win/Mac switch on Mac (the Win side's Fn+Esc is remapped).{or_menu}")
        }
        _ => format!("Press Fn+Esc on the keyboard to continue.{or_menu}"),
    }
}

pub struct Hw<'a> {
    /// The board's QMK handle: the power, and a dev build's jump (none on a
    /// resume, where neither is asked for).
    pub board: Option<&'a plat::Device>,
    /// Our fork's `sonixflasher`.
    pub flasher: PathBuf,
    /// The transaction's directory, for the owner's Cancel during the wait.
    pub txn_dir: Option<PathBuf>,
    /// Progress for the window or the terminal.
    pub say: &'a dyn Fn(&str),
    /// The release the keyboard runs, for the words for update mode.
    pub source_tag: Option<String>,
    /// Fn+Esc in the update's own backup of the keymap, once it is taken.
    pub fn_esc: Cell<Option<FnEsc>>,
    /// The board's handle is gone (it left for update mode).
    pub left: Cell<bool>,
    /// The F2 gate's forced checksum failure on this update's first attempt
    /// (a debug build's `--test-flip` only).
    pub test_flip: bool,
    /// The keyboard the request named, by its registry entry: the wait for
    /// update mode takes only it as its source (codex, F4's third round, 1).
    /// None where no request names one (the CLI, the Mac's app for now).
    pub source_id: Option<u64>,
}

impl Hw<'_> {
    fn cancelled(&self) -> bool {
        self.txn_dir.as_deref().is_some_and(|d| matches!(txn::decision(d), Ok(Some(Decision::Cancel))))
    }

    fn manual_prompt(&self) {
        (self.say)(&update_mode_prompt(self.source_tag.as_deref(), self.fn_esc.get()));
    }
}

impl Hardware for Hw<'_> {
    fn keymap_backed_up(&self, keymap: &crate::firmware::keymap::Keymap) {
        self.fn_esc.set(crate::firmware::keymap::fn_esc(keymap));
    }

    fn devices(&self) -> Result<(usize, usize), String> {
        let (k, b) = usb_now()?;
        Ok((k.len(), b.len()))
    }

    fn power(&self) -> Power {
        match self.board {
            Some(b) if !self.left.get() => pipeline::read_power(b),
            _ => Power::Unknown,
        }
    }

    fn await_bootloader(&self, location: &str, deadline: Instant) -> Result<BootloaderSeen, String> {
        // The deadline on the clock that counts sleep, from the wait's entry:
        // a sleep anywhere in it (the BUSY retries included) uses it up
        // (F2's thirteenth verify, 2).
        let ends_at = plat::awake_or_asleep() + deadline.saturating_duration_since(Instant::now());
        let Some(board) = self.board else { return Err("no keyboard handle to ask for update mode".into()) };
        // The source keyboard by its registry entry: only it, seen at its
        // location, keeps the continuity window open (F2's fourth verify, 1).
        let source = match UsbSnapshot::now()?.keyboards.as_slice() {
            [(l, id)] if l == location && self.source_id.is_none_or(|want| want == *id) => *id,
            [(l, _)] if l == location => {
                return Err("the keyboard at its location isn't the one the request named (it was replaced since): nothing was written".into())
            }
            other => return Err(format!("the keyboard isn't alone at its location: {other:?}")),
        };
        // The BUSY minute on the clock that counts sleep.
        let busy_until = plat::awake_or_asleep() + Duration::from_secs(60);
        let mut prompted = false;
        // Update mode may be on its way without a prompt: the owner's own
        // Fn+Esc in the BUSY wait, seen or not to be told apart.
        let mut leaving = false;
        let mut asked = false;
        let mut sent = false;
        // The power reading and its time, on the clock that counts sleep.
        // Unknown until the first reading (the loop's first pass always
        // takes one: the early way out is only on a retry).
        let (mut power, mut read_at) = (Power::Unknown, Duration::ZERO);
        // The last time the board itself answered, or its registry entry was
        // seen at its location: the continuity window runs from there, and
        // nothing else moves it (F2's fifth verify, 1).
        let mut keyboard_seen: Option<Duration> = Some(plat::awake_or_asleep());
        // A jump needs room after it to be seen: one sent at the deadline
        // would leave an intact keyboard in update mode, timed out.
        let room = Duration::from_secs(30);
        let stop_now = || -> Option<String> {
            if self.cancelled() {
                Some("cancelled".into())
            } else if plat::awake_or_asleep() + room >= ends_at {
                Some("no time left to ask for update mode".into())
            } else {
                None
            }
        };
        // On a retry (after a BUSY answer), the keyboard may be leaving on
        // the owner's own Fn+Esc, its splash still on USB: every stop and
        // every unanswered reading from there goes to the watch for update
        // mode (its grace, its retried looks), never a return that leaves it
        // unseen (F2's fourteenth to seventeenth verifies).
        loop {
            if let Some(why) = stop_now() {
                // After a BUSY answer the owner may have pressed Fn+Esc, its
                // splash still on USB: the watch's grace, whatever USB shows
                // now (F2's sixteenth verify, 4).
                if asked {
                    leaving = true;
                    // Stopped: no prompt for Fn+Esc from here.
                    prompted = true;
                    break;
                }
                return Err(why);
            }
            // The power, read and admitted immediately before every jump:
            // nothing leaves QMK on a reserve or an unknown supply. A reading
            // is the board answering: a positive sighting.
            // Timed from before the exchange: a reply that waited out a
            // sleep is as old as the request (F2's sixth verify, 3).
            let before = plat::awake_or_asleep();
            let reading = self.power();
            // No answer on a retry, and the keyboard gone from its location:
            // the owner's own Fn+Esc in the BUSY wait. Watched for as update
            // mode, with the reading before it, never left unseen (F2's
            // fourteenth verify, 4).
            // The failed reading stands (Unknown): whatever is found next is
            // refused and sent back, never erased on the reading before it
            // (F2's fifteenth verify, 1).
            power = reading;
            read_at = before;
            // No answer on a retry: the keyboard may be in its Fn+Esc splash,
            // still listed on USB. The watch, whatever USB shows (F2's
            // seventeenth verify, 4).
            if asked && matches!(power, Power::Unknown) {
                leaving = true;
                break;
            }
            if !matches!(power, Power::Unknown) {
                keyboard_seen = Some(read_at);
            }
            if asked && plat::awake_or_asleep() >= busy_until {
                // Busy to the end of its minute: the owner's turn, no more
                // jumps; never after a Cancel.
                if stop_now().is_some() {
                    // Stopped after a BUSY answer: the watch's grace, no
                    // prompt (F2's seventeenth verify, 4).
                    leaving = true;
                    prompted = true;
                    break;
                }
                self.manual_prompt();
                prompted = true;
                break;
            }
            power.admitted()?;
            let retry = asked;
            asked = true;
            // Permission checked again at the write itself, after the queue's
            // drain: a Cancel, the deadline, or the BUSY minute's end that
            // came meanwhile sends nothing (F2's verifies, 8 and 6).
            // The power reading must still be fresh at the write, on the
            // clock that counts sleep.
            let may_send = || {
                stop_now().is_none()
                    && !(retry && plat::awake_or_asleep() >= busy_until)
                    && plat::awake_or_asleep().saturating_sub(read_at) < Duration::from_secs(10)
            };
            match pipeline::request_bootloader(board, may_send) {
                Jump::Jumped => {
                    // Sent: no answer is no sighting; the window runs on from
                    // the last real one.
                    sent = true;
                    (self.say)("asked the keyboard to enter update mode");
                    break;
                }
                Jump::Withheld => {
                    if let Some(why) = stop_now() {
                        if retry {
                            leaving = true;
                            prompted = true;
                            break;
                        }
                        return Err(why);
                    }
                    self.manual_prompt();
                    prompted = true;
                    break;
                }
                Jump::Busy(why) if plat::awake_or_asleep() < busy_until => {
                    keyboard_seen = Some(plat::awake_or_asleep());
                    let why = if why == 1 { "a key moved in the last 2 s" } else { "Bluetooth key releases not yet delivered" };
                    (self.say)(&format!("the keyboard is busy ({why}): asking again"));
                    std::thread::sleep(Duration::from_secs(2).min(busy_until.saturating_sub(plat::awake_or_asleep())));
                }
                Jump::Unhandled | Jump::Busy(_) | Jump::Failed(_) => {
                    if let Some(why) = stop_now() {
                        if retry {
                            leaving = true;
                            prompted = true;
                            break;
                        }
                        return Err(why);
                    }
                    self.manual_prompt();
                    prompted = true;
                    break;
                }
            }
        }
        let jumped_at = Instant::now();
        // When the wait was first told to end (a Cancel, or its deadline);
        // and since when the USB look has failed.
        let mut stop_seen: Option<Instant> = None;
        let mut failing_since: Option<Instant> = None;
        // Update mode on its way may still be seen for this long after the
        // wait is told to end: its device recorded, the keyboard sent back
        // (F2's ninth to eleventh verifies).
        const GRACE: Duration = Duration::from_secs(15);
        // Since when a look has shown update mode beside the source keyboard
        // still listed (one keyboard between modes, seen in both).
        let mut mixed_since: Option<Instant> = None;
        loop {
            // One snapshot: the count and the IDs from the same look. A look
            // that fails is tried again for a few seconds; nothing is
            // decided on it (F2's eleventh verify, 4).
            let snap = match UsbSnapshot::now() {
                Ok(s) => {
                    failing_since = None;
                    s
                }
                Err(e) => {
                    let since = *failing_since.get_or_insert_with(Instant::now);
                    let ending = stop_seen.is_some_and(|s| s.elapsed() > GRACE);
                    if since.elapsed() > Duration::from_secs(5) || ending {
                        return Err(format!(
                            "the USB devices: {e}; if the keyboard looks off, it's in update mode: the slider to the cable, unplug for 10 s"
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
            };
            // Past the deadline, judged once the look is complete (F2's
            // twelfth verify, 2).
            let past = plat::awake_or_asleep() >= ends_at;
            let keyboards = &snap.keyboards;
            let source_here = keyboards.iter().any(|(l, id)| l == location && *id == source);
            // Another keyboard at its location: not this one, whatever comes
            // next (F2's fifth verify, 1).
            if keyboards.iter().any(|(l, id)| l == location && *id != source) {
                return Err("another keyboard appeared at the keyboard's USB location: nothing was written; start the update again".into());
            }
            if source_here {
                keyboard_seen = Some(plat::awake_or_asleep());
            }
            let gap = keyboard_seen.map_or(Duration::MAX, |seen| plat::awake_or_asleep().saturating_sub(seen));
            // Checked on the poll that finds update mode too, on the clock
            // that counts sleep: a wait that stalled or slept past the gap
            // can't accept what it finds (F2's verifies, 1).
            if !source_here && gap > LEFT_GAP {
                return Err(format!(
                    "{} more than {} s after the keyboard was last seen: {}nothing was written{}",
                    if snap.bootloaders.is_empty() { "update mode didn't appear" } else { "update mode appeared" },
                    LEFT_GAP.as_secs(),
                    if snap.bootloaders.is_empty() { "" } else { "it isn't known to be this keyboard; " },
                    if snap.bootloaders.is_empty() { "; start the update again" } else { "; leave update mode by hand: the slider to the cable, unplug for 10 s" },
                ));
            }
            // Update mode beside the source keyboard still listed: one board
            // between modes, its two lists read a moment apart. Looked at
            // again for up to 3 s before it's taken as two devices (F2's
            // twelfth verify, 5).
            if !snap.bootloaders.is_empty() && source_here {
                let since = *mixed_since.get_or_insert_with(Instant::now);
                if since.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            } else {
                mixed_since = None;
            }
            if !snap.bootloaders.is_empty() {
                self.left.set(true);
                let at = if snap.bootloaders.iter().any(|(b, _)| b == location) { location.to_string() } else { snap.bootloaders[0].0.clone() };
                return Ok(BootloaderSeen {
                    location: at,
                    keyboards: keyboards.len(),
                    bootloaders: snap.bootloaders.len(),
                    power,
                    power_age: plat::awake_or_asleep().saturating_sub(read_at),
                    power_at: read_at,
                    id: snap.alone_at(location),
                    late: past,
                });
            }
            // A Cancel while update mode may be on its way (the jump sent, or
            // the keyboard already gone from USB: the owner's Fn+Esc in its
            // splash) waits for it a little, so its device is recorded and
            // the keyboard sent back; with the keyboard still on its
            // firmware and nothing sent, it ends the wait at once (F2's
            // ninth verify, 1).
            // The grace runs past the deadline too: a Cancel, or the
            // deadline itself, in the owner's Fn+Esc splash (F2's eleventh
            // verify, 4).
            let cancelled = self.cancelled();
            if cancelled || past {
                let since = *stop_seen.get_or_insert_with(Instant::now);
                // The owner was asked for Fn+Esc: the firmware shows its
                // splash for 1.5 s, on USB still, before it resets into update
                // mode (F2's tenth verify, 2).
                let on_its_way = sent || prompted || leaving || !source_here;
                if !on_its_way || since.elapsed() > GRACE {
                    return Err(if cancelled {
                        "cancelled".into()
                    } else {
                        "update mode didn't appear within 10 minutes; if the keyboard looks off, it's in update mode: the slider to the cable, unplug for 10 s".into()
                    });
                }
            }
            // A jump that didn't happen: the owner's turn, never after a
            // Cancel.
            if !prompted && !cancelled && !past && jumped_at.elapsed() > Duration::from_secs(10) {
                self.manual_prompt();
                prompted = true;
            }
            // While it waits in QMK, the power once more each minute: the
            // newest reading stands, an unreadable one too (F2's review, 6).
            if source_here && plat::awake_or_asleep().saturating_sub(read_at) >= POWER_FRESH - Duration::from_secs(10) {
                let before = plat::awake_or_asleep();
                power = pipeline::read_power(board);
                read_at = before;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn bootloader_id_at(&self, location: &str) -> Result<Option<u64>, String> {
        bootloader_alone_at(location)
    }

    fn clock(&self) -> Duration {
        plat::awake_or_asleep()
    }

    fn start_flasher(&self, attempt: &Path, location: &str, bootloader_id: u64, image: &Path, length: u64, sha256: &str, not_after: Duration) -> Result<(), String> {
        // Recorded for every account before the writer can start: if it
        // can't be, nothing starts (the attempt never ran, the keyboard is
        // sent back), so no flash ever goes unrecorded (F2's sixteenth
        // verify, 1). A record whose spawn then fails only makes another
        // account's Restore Again refuse where it needn't have.
        match plat::record_flash() {
            Ok(()) => {}
            // The first attempt's record already stands for a later one.
            Err(_) if !attempt.ends_with("attempt-1") => {}
            Err(e) => return Err(format!("this flash couldn't be recorded for other accounts, so it wasn't started: {e}")),
        }
        let args: Vec<std::ffi::OsString> = vec![
            "--vidpid".into(),
            "0c45/7140".into(),
            "--location".into(),
            location.into(),
            "--file".into(),
            image.into(),
            "--length".into(),
            length.to_string().into(),
            "--sha256".into(),
            sha256.into(),
            "--evidence".into(),
            attempt.into(),
            "--registry-id".into(),
            bootloader_id.to_string().into(),
            // The admitted power's window, checked by the flasher at the
            // erase itself (both clocks are CLOCK_MONOTONIC).
            "--not-after".into(),
            (not_after.as_nanos() as u64).to_string().into(),
        ];
        let mut args = args;
        // The F2 gate's forced checksum failure: this transaction's own flag
        // (a debug build's `ak820 firmware update --test-flip`), on its
        // first attempt only; nothing else can arm it (F2's seventh verify, 1).
        if self.test_flip && attempt.ends_with("attempt-1") {
            (self.say)("TEST: this attempt flips one byte in transit, so the board's checksum fails and the retry runs");
            args.extend(["--test-flip-byte".into(), "4096".into()]);
        }
        let pid = plat::spawn_writer(&self.flasher, &args, attempt)?;
        (self.say)(&format!("the flasher started (PID {pid})"));
        Ok(())
    }
}

/// The harmless writer of the installed-app teardown test (S1 part two): our
/// fork's `--test-writer`, started exactly as a flash is, opening nothing.
pub fn start_test_writer(flasher: &Path, dir: &Path, secs: u32) -> Result<u32, String> {
    let args: Vec<std::ffi::OsString> = vec!["--test-writer".into(), secs.to_string().into(), "--evidence".into(), dir.into()];
    plat::spawn_writer(flasher, &args, dir)
}

impl Finish for Hw<'_> {
    type Opened = plat::Device;

    fn writer_state(&self, pid: i32, start_sec: i64, start_usec: i64) -> Liveness {
        plat::liveness(pid, (start_sec, start_usec))
    }

    fn reaped(&self, attempt: &Path) -> crate::firmware::finish::Reaped {
        plat::reaped(attempt)
    }

    fn keyboard_id_at(&self, location: &str) -> Result<Option<u64>, String> {
        Ok(match UsbSnapshot::now()?.keyboards.as_slice() {
            [(l, id)] if l == location => Some(*id),
            _ => None,
        })
    }

    fn await_keyboard(&self, location: &str, deadline: Instant) -> Result<plat::Device, String> {
        let mut last = String::from("not on USB");
        let mut seen_at = None;
        while Instant::now() < deadline {
            let (keyboards, _) = usb_now()?;
            if keyboards.iter().any(|k| k == location) {
                // Let it settle once it's listed.
                let since = *seen_at.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_secs(2) {
                    match plat::open_board() {
                        Ok(d) => {
                            use crate::firmware::pipeline::Board;
                            match d.location() {
                                Ok(l) if l == location => return Ok(d),
                                Ok(l) => last = format!("opened at {l}"),
                                Err(e) => last = e,
                            }
                        }
                        Err(e) => last = e.to_string(),
                    }
                }
            } else {
                seen_at = None;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err(last)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_mode_prompt_is_worded_for_the_running_firmware() {
        let both = Some(FnEsc { win: true, mac: true });
        assert_eq!(
            update_mode_prompt(Some("v0.6.0"), both),
            "Press Fn+Esc on the keyboard to continue. (Or press Fn and click the knob, then choose Diagnostics > Bootloader.)"
        );
        assert!(update_mode_prompt(Some("v0.3.1"), both).contains("top of the menu's second page"));
        let plain = update_mode_prompt(None, None);
        assert!(plain.contains("Fn+Esc") && !plain.contains("knob"));
        // An unknown keymap reads as the default one.
        assert_eq!(update_mode_prompt(Some("v0.6.0"), None), update_mode_prompt(Some("v0.6.0"), both));
    }

    #[test]
    fn a_remapped_fn_esc_leads_with_the_menu_or_the_side_that_keeps_it() {
        let neither = Some(FnEsc { win: false, mac: false });
        assert_eq!(
            update_mode_prompt(Some("v0.6.0"), neither),
            "Your keymap uses Fn+Esc for something else. To continue, press Fn and click the knob, then choose Diagnostics > Bootloader."
        );
        assert!(update_mode_prompt(Some("v0.5.0"), neither).ends_with("Bootloader at the top of the menu's second page."));
        assert!(!update_mode_prompt(None, neither).contains("knob"));
        let mac_only = update_mode_prompt(Some("v0.6.0"), Some(FnEsc { win: false, mac: true }));
        assert!(mac_only.starts_with("Press Fn+Esc on the keyboard to continue, with the Win/Mac switch on Mac"));
        assert!(mac_only.ends_with("(Or press Fn and click the knob, then choose Diagnostics > Bootloader.)"));
        let win_only = update_mode_prompt(Some("v0.6.0"), Some(FnEsc { win: true, mac: false }));
        assert!(win_only.contains("switch on Win"));
        // Every variant names Fn+Esc: the windows key on it.
        for f in [None, neither, Some(FnEsc { win: true, mac: false }), Some(FnEsc { win: false, mac: true })] {
            for tag in [None, Some("v0.3.1"), Some("v0.6.0")] {
                assert!(update_mode_prompt(tag, f).contains("Fn+Esc"), "{tag:?} {f:?}");
            }
        }
    }
}
