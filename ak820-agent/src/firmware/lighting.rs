//! The RGB lighting's backup and restore: `hostagent/ak820lighting.py`,
//! ported.
//!
//! VIA's custom-value protocol on QMK's RGB-matrix channel (3), not ours:
//! `[command id, channel 0-4, value id]` against our `[0x07, channel
//! 0x10-0x13, command]`, which is why our channels sit above QMK's. The field
//! names are `keyboard.json`'s `rgb_matrix.default`'s, and the file's.
//!
//! Since P5a the live settings' record is a flash's one RGB restore where both
//! firmwares have `HC_PROFILES`; this is the restore for a firmware before
//! them, or when the live record's restore failed (`flash.sh`).

use std::fmt;

use crate::hid::exchange::Wire;
use crate::hid::Error as HidError;

use super::via_rw::{self, BUDGET};

pub const GET_VALUE: u8 = 0x08;
pub const SET_VALUE: u8 = 0x07;
pub const SAVE: u8 = 0x09;
pub const RGB_MATRIX_CHANNEL: u8 = 3;
/// QMK's stock `via_qmk_rgb_matrix_value` ids.
pub const BRIGHTNESS: u8 = 1;
pub const EFFECT: u8 = 2;
pub const SPEED: u8 = 3;
pub const COLOR: u8 = 4;

/// Keyed on the id, the channel and the value id: a set's echo may carry a
/// clamped value (`ak820lighting.py`'s `xfer`).
const KEY: usize = 3;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Lighting {
    pub animation_index: u8,
    pub hue: u8,
    pub sat: u8,
    pub val: u8,
    pub speed: u8,
}

impl fmt::Display for Lighting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "effect {}, hue {}, sat {}, val {}, speed {}",
            self.animation_index, self.hue, self.sat, self.val, self.speed
        )
    }
}

/// How a restore ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Restored {
    /// The board already held it: nothing written.
    AlreadySo,
    /// Written, saved, and read back as asked.
    Restored,
    /// Written and saved, and the board reads back otherwise: it clamped a
    /// value, or a changed animation set renumbered the effect. Not an error
    /// (the Python's note).
    Adjusted(Lighting),
}

fn xfer(wire: &impl Wire, payload: &[u8]) -> Result<[u8; 32], HidError> {
    via_rw::xfer_on(wire, payload, KEY, BUDGET)
}

fn get(wire: &impl Wire, value: u8) -> Result<[u8; 32], HidError> {
    xfer(wire, &[GET_VALUE, RGB_MATRIX_CHANNEL, value])
}

pub fn read(wire: &impl Wire) -> Result<Lighting, HidError> {
    let colour = get(wire, COLOR)?;
    Ok(Lighting {
        animation_index: get(wire, EFFECT)?[3],
        hue: colour[3],
        sat: colour[4],
        val: get(wire, BRIGHTNESS)?[3],
        speed: get(wire, SPEED)?[3],
    })
}

/// Set every value, then commit (the commit last; the firmware also saves
/// itself ~0.9 s after values stop moving, so it's belt and braces).
fn write(wire: &impl Wire, l: &Lighting) -> Result<(), HidError> {
    xfer(wire, &[SET_VALUE, RGB_MATRIX_CHANNEL, EFFECT, l.animation_index])?;
    xfer(wire, &[SET_VALUE, RGB_MATRIX_CHANNEL, BRIGHTNESS, l.val])?;
    xfer(wire, &[SET_VALUE, RGB_MATRIX_CHANNEL, SPEED, l.speed])?;
    xfer(wire, &[SET_VALUE, RGB_MATRIX_CHANNEL, COLOR, l.hue, l.sat])?;
    xfer(wire, &[SAVE, RGB_MATRIX_CHANNEL])?;
    Ok(())
}

pub fn restore(wire: &impl Wire, want: &Lighting) -> Result<Restored, HidError> {
    if read(wire)? == *want {
        return Ok(Restored::AlreadySo);
    }
    write(wire, want)?;
    let after = read(wire)?;
    Ok(if after == *want { Restored::Restored } else { Restored::Adjusted(after) })
}

#[cfg(test)]
pub mod fake {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::*;
    use crate::hid::exchange::Sent;

    /// A board holding lighting values, which can clamp the brightness.
    pub struct Board {
        pub l: Cell<Lighting>,
        pub max_val: u8,
        queue: RefCell<VecDeque<Vec<u8>>>,
        pub saves: Cell<u32>,
    }

    impl Board {
        pub fn new(l: Lighting) -> Board {
            Board { l: Cell::new(l), max_val: 255, queue: RefCell::new(VecDeque::new()), saves: Cell::new(0) }
        }
    }

    impl Wire for Board {
        fn write_report(&self, data: &[u8], _: Duration) -> Result<Sent, HidError> {
            let req = &data[1..];
            let mut r = req[..32].to_vec();
            let mut l = self.l.get();
            match (req[0], req[2]) {
                (GET_VALUE, BRIGHTNESS) => r[3] = l.val,
                (GET_VALUE, EFFECT) => r[3] = l.animation_index,
                (GET_VALUE, SPEED) => r[3] = l.speed,
                (GET_VALUE, COLOR) => {
                    r[3] = l.hue;
                    r[4] = l.sat
                }
                (SET_VALUE, BRIGHTNESS) => {
                    l.val = req[3].min(self.max_val);
                    r[3] = l.val; // the echo carries the clamped value
                }
                (SET_VALUE, EFFECT) => l.animation_index = req[3],
                (SET_VALUE, SPEED) => l.speed = req[3],
                (SET_VALUE, COLOR) => {
                    l.hue = req[3];
                    l.sat = req[4]
                }
                (SAVE, _) => self.saves.set(self.saves.get() + 1),
                _ => {}
            }
            self.l.set(l);
            // The daemon's text echo first, as Windows delivers it.
            let mut text = vec![0u8; 33];
            text[1..4].copy_from_slice(&[0x07, 0x12, 0x04]);
            self.queue.borrow_mut().push_back(text);
            let mut out = vec![0u8];
            out.extend(r);
            self.queue.borrow_mut().push_back(out);
            Ok(Sent::Yes)
        }
        fn read_report(&self, _: Duration) -> Result<Option<Vec<u8>>, HidError> {
            Ok(self.queue.borrow_mut().pop_front())
        }
    }

}

#[cfg(test)]
mod tests {
    use super::fake::Board;
    use super::*;

    const MINE: Lighting = Lighting { animation_index: 9, hue: 191, sat: 255, val: 125, speed: 60 };

    #[test]
    fn a_restore_sets_saves_and_reads_back() {
        let b = Board::new(Lighting { animation_index: 1, hue: 0, sat: 0, val: 255, speed: 127 });
        assert_eq!(restore(&b, &MINE).unwrap(), Restored::Restored);
        assert_eq!(b.l.get(), MINE);
        assert_eq!(b.saves.get(), 1);
    }

    #[test]
    fn a_board_that_already_holds_it_is_left_alone() {
        let b = Board::new(MINE);
        assert_eq!(restore(&b, &MINE).unwrap(), Restored::AlreadySo);
        assert_eq!(b.saves.get(), 0);
    }

    #[test]
    fn a_clamped_value_is_a_note_not_an_error() {
        let mut b = Board::new(Lighting { animation_index: 1, hue: 0, sat: 0, val: 10, speed: 127 });
        b.max_val = 100;
        match restore(&b, &MINE).unwrap() {
            Restored::Adjusted(got) => assert_eq!(got.val, 100),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_read_names_keyboard_jsons_fields() {
        assert_eq!(read(&Board::new(MINE)).unwrap(), MINE);
        assert_eq!(MINE.to_string(), "effect 9, hue 191, sat 255, val 125, speed 60");
    }
}

/// Selects the effect, then checks the persisted state in a separate request.
/// The keyboard's normal settled EEPROM write runs outside the HID callback.
pub fn save_vivid_ripples(wire: &impl Wire) -> Result<(), String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let first = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos() as u32
        ^ SEQUENCE.fetch_add(1, Ordering::Relaxed).rotate_left(16);
    let mut nonce = first;
    let mut request = |operation| -> Result<(bool, bool), String> {
        let mut packet = [SET_VALUE, 0x14, operation, 0, 0, 0, 0];
        nonce = nonce.wrapping_add(1);
        packet[3..7].copy_from_slice(&nonce.to_le_bytes());
        let reply = via_rw::xfer_on(wire, &packet, packet.len(), BUDGET)
            .map_err(|e| format!("Vivid Ripples firmware did not answer: {e}"))?;
        if reply[7] != 1 || reply[8] > 1 || reply[9] > 1 || reply[10] > 1 {
            return Err("The keyboard returned an unrecognized lighting reply.".into());
        }
        if reply[10] == 1 {
            return Err("The keyboard reported a settings storage failure. Vivid Rainbow Ripples could not be confirmed saved.".into());
        }
        Ok((reply[8] == 1, reply[9] == 1))
    };

    // Check support read-only before requesting any changes to lighting.
    let (active, saved) = request(1)?;
    if active && saved {
        return Ok(());
    }
    if !request(2)?.0 {
        return Err("The keyboard did not activate Vivid Rainbow Ripples.".into());
    }

    let end = Instant::now() + Duration::from_secs(4);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(150));
        match request(1)? {
            (true, true) => return Ok(()),
            (false, _) => return Err("The keyboard changed effects before the save completed.".into()),
            (true, false) => {}
        }
    }
    Err("Vivid Rainbow Ripples is active, but the keyboard did not confirm the save.".into())
}

#[cfg(test)]
mod vivid_tests {
    use super::*;
    use crate::hid::exchange::Sent;
    use std::{cell::{Cell, RefCell}, time::Duration};

    #[derive(Default)]
    struct Board {
        version: u8,
        fail_on_save: bool,
        active: Cell<bool>,
        saves: Cell<usize>,
        polls: Cell<usize>,
        reply: RefCell<Option<Vec<u8>>>,
    }

    impl Wire for Board {
        fn write_report(&self, report: &[u8], _: Duration) -> Result<Sent, HidError> {
            assert_eq!(&report[1..3], &[SET_VALUE, 0x14]);
            match report[3] {
                1 if self.saves.get() > 0 => self.polls.set(self.polls.get() + 1),
                1 => {}
                2 => {
                    self.active.set(true);
                    self.saves.set(self.saves.get() + 1);
                }
                op => panic!("unexpected op {op}"),
            }
            let mut reply = report.to_vec();
            reply[8] = self.version;
            reply[9] = self.active.get().into();
            reply[10] = (self.polls.get() >= 2).into();
            reply[11] = (self.fail_on_save && self.polls.get() >= 2).into();
            self.reply.replace(Some(reply));
            Ok(Sent::Yes)
        }

        fn read_report(&self, _: Duration) -> Result<Option<Vec<u8>>, HidError> {
            Ok(self.reply.take())
        }
    }

    #[test]
    fn vivid_ripples_waits_for_the_persisted_state() {
        let board = Board { version: 1, ..Board::default() };
        save_vivid_ripples(&board).unwrap();
        assert_eq!(board.saves.get(), 1);
        assert_eq!(board.polls.get(), 2);
        save_vivid_ripples(&board).unwrap();
        assert_eq!(board.saves.get(), 1);
    }

    #[test]
    fn vivid_ripples_saves_an_active_but_unsaved_effect() {
        let board = Board { version: 1, active: Cell::new(true), ..Board::default() };
        save_vivid_ripples(&board).unwrap();
        assert_eq!(board.saves.get(), 1);
        assert_eq!(board.polls.get(), 2);
    }

    #[test]
    fn vivid_ripples_reports_storage_failure_even_with_matching_readback() {
        let board = Board { version: 1, fail_on_save: true, ..Board::default() };
        let error = save_vivid_ripples(&board).unwrap_err();
        assert!(error.contains("storage failure"));
        assert_eq!(board.saves.get(), 1);
        assert_eq!(board.polls.get(), 2);
    }

    #[test]
    fn old_firmware_never_receives_a_lighting_write() {
        let board = Board::default();
        assert!(save_vivid_ripples(&board).is_err());
        assert_eq!(board.saves.get(), 0);
    }
}
