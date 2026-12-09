//! A backup set back onto the board, in `flash.sh`'s order: the keymap (three
//! attempts, each after the first on a fresh handle to the same keyboard),
//! then the profiles and the live settings, then the lighting's own restore
//! only where the live record definitely didn't land. `ak820 firmware
//! restore` and an update's restore (F2) are this one function.

use std::fmt::Write as _;

use crate::hid::exchange::Wire;

use super::backup::BackupSet;
use super::{keymap, lighting, profiles};

/// How a restore ended short of whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Partial {
    /// The macros didn't fit this firmware: they stay in the set
    /// (`ak820keymap.py`'s exit 3).
    MacrosSkipped,
    /// The profiles or the live settings weren't restored, and why
    /// (`ak820profiles.py`'s exit 4).
    Profiles(String),
}

/// What happened, line by line, and how it ended.
#[derive(Debug, Default)]
pub struct Report {
    pub lines: Vec<String>,
    pub partial: Option<Partial>,
}

pub const KEYMAP_ATTEMPTS: u32 = 3;

/// A fresh handle for a later keymap attempt.
pub enum Reopen<B> {
    Opened(B),
    /// Not opened: the attempt is spent.
    Spent(String),
    /// Another keyboard, or something that ends the restore: nothing more is
    /// written.
    Abort(String),
}

/// Restore `set` onto `first`. `reopen` gives a fresh handle to the same
/// keyboard for the keymap's later attempts (the caller waits and checks
/// it is the same one). `kept` names where
/// the set stays, for the messages. Errors are the keymap's (after its three
/// attempts) and the lighting's.
pub fn restore_set<B: Wire>(
    first: B,
    set: &BackupSet,
    kept: &str,
    mut reopen: impl FnMut(u32) -> Reopen<B>,
) -> Result<Report, String> {
    let mut report = Report::default();
    let mut handle = Some(first);
    let mut last = String::new();
    let mut km = None;
    for attempt in 1..=KEYMAP_ATTEMPTS {
        if attempt > 1 {
            report.lines.push(format!("{last}; attempt {attempt} of {KEYMAP_ATTEMPTS}, on a fresh handle"));
            handle = None;
            match reopen(attempt) {
                Reopen::Opened(d) => handle = Some(d),
                Reopen::Spent(e) => {
                    last = format!("reopening the keyboard: {e}");
                    continue;
                }
                Reopen::Abort(e) => return Err(e),
            }
        }
        let d = handle.as_ref().expect("opened");
        match keymap::restore(d, &set.keymap) {
            Ok(r) => {
                km = Some(r);
                break;
            }
            Err(e @ (keymap::KeymapError::Hid(_) | keymap::KeymapError::ReadBack(_))) => last = format!("the keymap's restore: {e}"),
            Err(e) => return Err(format!("the keymap: {e}")),
        }
    }
    let (Some(km), Some(dev)) = (km, handle) else { return Err(format!("the keymap: {last}, {KEYMAP_ATTEMPTS} attempts")) };
    match km {
        keymap::Restored::All { macro_bytes } => report.lines.push(format!("keymap restored and read back ({macro_bytes} macro bytes)")),
        keymap::Restored::MacrosDisabled { macro_bytes } => report.lines.push(format!(
            "keymap restored and read back ({macro_bytes} macro bytes, disabled as they were: a VIA macro write had been cut short, so none plays until VIA saves them again)"
        )),
        keymap::Restored::MacrosSkipped { used, room } => {
            report.lines.push(format!(
                "keymap restored and read back; the macros use {used} bytes and this firmware holds {room}: not restored, they stay in {kept}"
            ));
            report.partial = Some(Partial::MacrosSkipped);
        }
    }
    let mut notes = Vec::new();
    let (lighting_wanted, profiles_left) = match &set.profiles {
        Some(p) => match profiles::restore(&dev, p, &mut notes) {
            Ok(profiles::Restored::All) => {
                report.lines.push("profiles and live settings restored and read back".into());
                (false, None)
            }
            Ok(profiles::Restored::LiveOnly(why)) => {
                (false, Some(format!("the live settings were restored and the profiles not ({why}); they stay in {kept}: restore again")))
            }
            Ok(profiles::Restored::Uncertain(why)) => {
                // Nothing more written, the lighting least of all.
                (false, Some(format!("the live settings may or may not have landed ({why}): restore again")))
            }
            Err(profiles::ProfilesError::Unhandled) => (true, Some(format!("this firmware has no settings profiles: they stay in {kept}"))),
            Err(e) => (true, Some(format!("the profiles and live settings weren't restored ({e}); they stay in {kept}: restore again"))),
        },
        None => (true, None),
    };
    for n in &notes {
        report.lines.push(format!("note: {n}"));
    }
    if let Some(why) = &profiles_left {
        report.lines.push(why.clone());
    }
    if lighting_wanted {
        match lighting::restore(&dev, &set.lighting) {
            Ok(lighting::Restored::AlreadySo) => report.lines.push("lighting already as backed up".into()),
            Ok(lighting::Restored::Restored) => report.lines.push("lighting restored and read back".into()),
            Ok(lighting::Restored::Adjusted(got)) => {
                let mut l = String::new();
                let _ = write!(l, "lighting restored; the board reads back {got} (clamped or renumbered)");
                report.lines.push(l);
            }
            Err(e) => {
                // What landed before it is kept in the answer: the owner
                // learns the keymap (and what else) is back (F2's fourth
                // verify, should-fix 4).
                let failed = match profiles_left {
                    Some(why) => format!("the lighting: {e}; and {why}"),
                    None => format!("the lighting: {e}"),
                };
                return Err(format!("{failed} (done before it: {})", report.lines.join("; ")));
            }
        }
    }
    if let Some(why) = profiles_left {
        report.partial = Some(Partial::Profiles(why));
    }
    Ok(report)
}
