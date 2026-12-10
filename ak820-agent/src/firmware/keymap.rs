//! The VIA keymap's backup and restore: `hostagent/ak820keymap.py`, ported.
//!
//! The raw dynamic-keymap buffer, the encoders (outside that buffer: skipping
//! them silently drops the knob's per-layer mapping) and the macro buffer, as
//! the board holds them. No keycode table to keep in sync: whatever the board
//! holds is what comes back. The file format (`to_json`, to come with the
//! backup set) is the Python's, so a backup either side makes restores on the
//! other.
//!
//! The rules the Python learned, kept:
//! - an all-zero keymap is refused as a backup (KC_NO everywhere is no keymap
//!   worth keeping);
//! - the restore is read back, keys and encoders: a write that didn't land
//!   mustn't pass for one;
//! - macros that don't fit the board's buffer are skipped, with the keymap
//!   and the knob restored all the same ([`Restored::MacrosSkipped`]):
//!   `flash.sh` restores after the erase, and refusing whole left everything
//!   at its defaults (codex, 10-31);
//! - the macro buffer is written in QMK's order: its last byte non-zero
//!   first, so a cut transfer leaves the macros disabled, then the contents,
//!   then the last byte zero.

use std::fmt;

use crate::hid::exchange::Wire;
use crate::hid::Error as HidError;

use super::via_rw::{self, BUDGET, CHUNK};

/// VIA's command ids (`quantum/via.h`); protocol `0x000C` on this firmware.
pub const GET_PROTOCOL: u8 = 0x01;
pub const GET_MACRO_SIZE: u8 = 0x0D;
pub const GET_MACRO_BUFFER: u8 = 0x0E;
pub const SET_MACRO_BUFFER: u8 = 0x0F;
pub const GET_LAYER_COUNT: u8 = 0x11;
pub const GET_BUFFER: u8 = 0x12;
pub const SET_BUFFER: u8 = 0x13;
pub const GET_ENCODER: u8 = 0x14;
pub const SET_ENCODER: u8 = 0x15;

/// `keyboard.json`'s matrix.
pub const ROWS: u8 = 6;
pub const COLS: u8 = 15;
pub const ENCODERS: u8 = 1;
/// QMK's `DYNAMIC_KEYMAP_MACRO_COUNT`, left at its default.
pub const MACRO_COUNT: usize = 16;

/// What a backup holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    pub protocol: u16,
    pub layers: u8,
    pub rows: u8,
    pub cols: u8,
    /// The dynamic keymap, `layers * rows * cols` big-endian keycodes.
    pub keymap: Vec<u8>,
    /// Per layer, per encoder, `[counter-clockwise, clockwise]`.
    pub encoders: Vec<Vec<[u16; 2]>>,
    /// The whole macro buffer; `None` in a backup from before P5a.
    pub macros: Option<Vec<u8>>,
}

/// QMK's bootloader keycode (`QK_BOOT`, `quantum/keycodes.h`).
pub const QK_BOOT: u16 = 0x7C00;

/// Whether `Fn`+`Esc` still enters update mode, on each side of the Win/Mac
/// switch: `QK_BOOT` at row 0, column 0 (Esc) of the Fn layers, 1 (Windows)
/// and 3 (Mac), where the board's default keymap puts it. A remapped one
/// sends the owner to the menu instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FnEsc {
    pub win: bool,
    pub mac: bool,
}

/// `None` where the keymap isn't this board's shape (fewer than four layers,
/// or a buffer too short to hold them): the prompt then says Fn+Esc, as
/// before.
pub fn fn_esc(k: &Keymap) -> Option<FnEsc> {
    if k.layers < 4 || k.rows == 0 || k.cols == 0 {
        return None;
    }
    let at = |layer: usize| {
        let i = layer * usize::from(k.rows) * usize::from(k.cols) * 2;
        k.keymap.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) == QK_BOOT)
    };
    Some(FnEsc { win: at(1)?, mac: at(3)? })
}

/// How a restore ended, short of an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restored {
    /// Everything, read back.
    All { macro_bytes: usize },
    /// The keymap and the encoders, read back; the macros didn't fit this
    /// firmware's buffer and were left as the board had them (the Python's
    /// exit 3).
    MacrosSkipped { used: usize, room: usize },
    /// Everything, read back; the macros as the backup had them, disabled by
    /// QMK's validity byte (a VIA write cut short): none plays.
    MacrosDisabled { macro_bytes: usize },
}

#[derive(Debug)]
pub enum KeymapError {
    Hid(HidError),
    /// A backup refused: KC_NO everywhere.
    AllZero,
    /// The backup doesn't describe this board.
    Shape(String),
    /// A restore that didn't land, found by the read-back.
    ReadBack(String),
}

impl fmt::Display for KeymapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeymapError::Hid(e) => write!(f, "{e}"),
            KeymapError::AllZero => write!(f, "the board returned an all-zero keymap (KC_NO everywhere), not a keymap worth keeping"),
            KeymapError::Shape(s) | KeymapError::ReadBack(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for KeymapError {}

impl From<HidError> for KeymapError {
    fn from(e: HidError) -> Self {
        KeymapError::Hid(e)
    }
}

fn xfer(wire: &impl Wire, payload: &[u8]) -> Result<[u8; 32], KeymapError> {
    Ok(via_rw::xfer(wire, payload, BUDGET)?)
}

fn be16(hi: u8, lo: u8) -> u16 {
    u16::from(hi) << 8 | u16::from(lo)
}

fn keymap_len(layers: u8, rows: u8, cols: u8) -> usize {
    usize::from(layers) * usize::from(rows) * usize::from(cols) * 2
}

/// Read `size` bytes of a buffer `CHUNK` at a time with `get`.
fn read_buffer(wire: &impl Wire, get: u8, size: usize) -> Result<Vec<u8>, KeymapError> {
    let mut buf = Vec::with_capacity(size);
    while buf.len() < size {
        let off = buf.len();
        let n = CHUNK.min(size - off);
        let r = xfer(wire, &[get, (off >> 8) as u8, off as u8, n as u8])?;
        buf.extend_from_slice(&r[4..4 + n]);
    }
    Ok(buf)
}

/// Write `data` at `base` with `set`, `CHUNK` at a time.
fn write_buffer(wire: &impl Wire, set: u8, base: usize, data: &[u8]) -> Result<(), KeymapError> {
    let mut off = 0;
    while off < data.len() {
        let n = CHUNK.min(data.len() - off);
        let at = base + off;
        let mut req = vec![set, (at >> 8) as u8, at as u8, n as u8];
        req.extend_from_slice(&data[off..off + n]);
        xfer(wire, &req)?;
        off += n;
    }
    Ok(())
}

pub fn layer_count(wire: &impl Wire) -> Result<u8, KeymapError> {
    Ok(xfer(wire, &[GET_LAYER_COUNT])?[1])
}

fn read_encoders(wire: &impl Wire, layers: u8) -> Result<Vec<Vec<[u16; 2]>>, KeymapError> {
    let mut out = Vec::new();
    for layer in 0..layers {
        let mut row = Vec::new();
        for idx in 0..ENCODERS {
            let mut pair = [0u16; 2];
            for (cw, slot) in pair.iter_mut().enumerate() {
                let r = xfer(wire, &[GET_ENCODER, layer, idx, cw as u8])?;
                *slot = be16(r[4], r[5]);
            }
            row.push(pair);
        }
        out.push(row);
    }
    Ok(out)
}

fn write_encoders(wire: &impl Wire, enc: &[Vec<[u16; 2]>]) -> Result<(), KeymapError> {
    for (layer, row) in enc.iter().enumerate() {
        for (idx, pair) in row.iter().enumerate() {
            for (cw, &kc) in pair.iter().enumerate() {
                xfer(wire, &[SET_ENCODER, layer as u8, idx as u8, cw as u8, (kc >> 8) as u8, kc as u8])?;
            }
        }
    }
    Ok(())
}

pub fn macro_size(wire: &impl Wire) -> Result<usize, KeymapError> {
    let r = xfer(wire, &[GET_MACRO_SIZE])?;
    Ok(usize::from(be16(r[1], r[2])))
}

/// The bytes the macros use: up to the last non-zero byte before the
/// sixteenth NUL, and its NUL. The buffer's last byte is QMK's validity flag,
/// not a macro, and nothing past the last macro's NUL is a macro's (a dev
/// build's Write test toggled one there on 10-27).
pub fn macros_used(buf: &[u8]) -> &[u8] {
    let Some((_, body)) = buf.split_last() else { return &[] };
    let mut end = body.len();
    let mut nuls = 0;
    for (i, &b) in body.iter().enumerate() {
        if b == 0 {
            nuls += 1;
            if nuls == MACRO_COUNT {
                end = i + 1;
                break;
            }
        }
    }
    let n = body[..end].iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    if n == 0 {
        &[]
    } else {
        &buf[..n + 1]
    }
}

/// The macros written with QMK's validity byte last: `flag` 0 plays them; any
/// other value leaves them as a backup had them, disabled (a VIA write cut
/// short), and nothing plays.
fn write_macros(wire: &impl Wire, used: &[u8], size: usize, flag: u8) -> Result<(), KeymapError> {
    let last = size - 1;
    xfer(wire, &[SET_MACRO_BUFFER, (last >> 8) as u8, last as u8, 1, 0xFF])?;
    let mut data = used.to_vec();
    data.resize(last, 0);
    write_buffer(wire, SET_MACRO_BUFFER, 0, &data)?;
    xfer(wire, &[SET_MACRO_BUFFER, (last >> 8) as u8, last as u8, 1, flag])?;
    Ok(())
}

/// Read everything a backup holds.
pub fn dump(wire: &impl Wire) -> Result<Keymap, KeymapError> {
    let proto = xfer(wire, &[GET_PROTOCOL])?;
    let layers = layer_count(wire)?;
    let keymap = read_buffer(wire, GET_BUFFER, keymap_len(layers, ROWS, COLS))?;
    let encoders = read_encoders(wire, layers)?;
    let size = macro_size(wire)?;
    let macros = read_buffer(wire, GET_MACRO_BUFFER, size)?;
    if keymap.iter().all(|&b| b == 0) {
        return Err(KeymapError::AllZero);
    }
    Ok(Keymap {
        protocol: be16(proto[1], proto[2]),
        layers,
        rows: ROWS,
        cols: COLS,
        keymap,
        encoders,
        macros: Some(macros),
    })
}

/// Write a backup back, and read it back. Its shape is checked against this
/// board before anything is written.
/// The keymap's own shape, as the restore checks it before it writes: the
/// buffer's length for its layers, this board's matrix, and the encoders one
/// row a layer when there are any. `layers`: the board's (or the target
/// build's) layer count. Checked again before every erase (F2's second
/// verify, 5).
pub fn shape(km: &Keymap, layers: u8) -> Result<(), KeymapError> {
    if km.keymap.len() != keymap_len(km.layers, km.rows, km.cols) {
        return Err(KeymapError::Shape(format!(
            "the backup's keymap is {} bytes, expected {}",
            km.keymap.len(),
            keymap_len(km.layers, km.rows, km.cols)
        )));
    }
    if (km.rows, km.cols) != (ROWS, COLS) {
        return Err(KeymapError::Shape(format!(
            "the backup is for a {}x{} matrix, this board is {ROWS}x{COLS}",
            km.rows, km.cols
        )));
    }
    if layers != km.layers {
        return Err(KeymapError::Shape(format!("the board has {layers} layers, the backup {}", km.layers)));
    }
    let rows_ok = km.encoders.len() == usize::from(layers) && km.encoders.iter().all(|r| r.len() == usize::from(ENCODERS));
    if !km.encoders.is_empty() && !rows_ok {
        return Err(KeymapError::Shape(format!("the backup's encoders are {} rows, expected {layers}", km.encoders.len())));
    }
    Ok(())
}

pub fn restore(wire: &impl Wire, km: &Keymap) -> Result<Restored, KeymapError> {
    let layers = layer_count(wire)?;
    shape(km, layers)?;
    // The macros, checked before anything is written.
    let mut used: &[u8] = km.macros.as_deref().map(macros_used).unwrap_or(&[]);
    // The backup's validity byte: set, its macros were disabled on the board
    // (a VIA write cut short), and they come back disabled, never playing
    // what was never finished (F2's eleventh verify, 3).
    let flag = km.macros.as_deref().and_then(|b| b.last().copied()).unwrap_or(0);
    let size = if used.is_empty() { 0 } else { macro_size(wire)? };
    let mut skipped = None;
    // QMK's capacity: the last macro's NUL may be the validity byte itself.
    if !used.is_empty() && used.len() > size {
        skipped = Some(Restored::MacrosSkipped { used: used.len(), room: size });
        used = &[];
    }

    write_buffer(wire, SET_BUFFER, 0, &km.keymap)?;
    if !km.encoders.is_empty() {
        write_encoders(wire, &km.encoders)?;
    }
    let back = read_buffer(wire, GET_BUFFER, km.keymap.len())?;
    if let Some(i) = back.iter().zip(&km.keymap).position(|(a, b)| a != b) {
        return Err(KeymapError::ReadBack(format!("the keymap read back differs at keycode {}", i / 2)));
    }
    if !km.encoders.is_empty() && read_encoders(wire, layers)? != km.encoders {
        return Err(KeymapError::ReadBack("the encoders read back differ".into()));
    }
    if !used.is_empty() {
        // The macros' own bytes, ending in their last NUL: at a full source
        // buffer that position is the source's validity byte, which is the
        // flag's, never a macro's (F2's thirteenth verify).
        let mut text = used.to_vec();
        if let Some(l) = text.last_mut() {
            *l = 0;
        }
        write_macros(wire, &text, size, flag)?;
        let back = read_buffer(wire, GET_MACRO_BUFFER, size)?;
        // The body below the validity byte, then the byte itself (the last
        // macro's NUL when it fills the buffer).
        let body = text.len().min(size - 1);
        if back[..body] != text[..body] || back[size - 1] != flag {
            return Err(KeymapError::ReadBack("the macros read back differ".into()));
        }
    } else if skipped.is_none() && km.macros.is_some() {
        // A backup with no macros restores as none: the board's own, if it
        // has any, are cleared (a backup from before P5a carries no buffer,
        // and leaves them). After a flash they're already empty, and nothing
        // is written.
        // Macros on the board, or its validity byte left set by a clear
        // that was cut short (F2's review): cleared.
        let size = macro_size(wire)?;
        let board = if size > 0 { read_buffer(wire, GET_MACRO_BUFFER, size)? } else { Vec::new() };
        // The backup's validity byte kept, an empty buffer's too.
        if size > 0 && (!macros_used(&board).is_empty() || board[size - 1] != flag) {
            write_macros(wire, &[], size, flag)?;
            let back = read_buffer(wire, GET_MACRO_BUFFER, size)?;
            if !macros_used(&back).is_empty() || back[size - 1] != flag {
                return Err(KeymapError::ReadBack("the board's macros, cleared, read back differ".into()));
            }
        }
    }
    Ok(skipped.unwrap_or(if flag != 0 && !used.is_empty() {
        Restored::MacrosDisabled { macro_bytes: used.len() }
    } else {
        Restored::All { macro_bytes: used.len() }
    }))
}

#[cfg(test)]
pub mod fake {
    //! A board that answers VIA's keymap commands from its own state, with
    //! foreign reports interleaved on request.
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::*;
    use crate::hid::exchange::Sent;

    pub struct Board {
        pub layers: u8,
        pub keymap: RefCell<Vec<u8>>,
        pub encoders: RefCell<Vec<[u16; 2]>>,
        pub macros: RefCell<Vec<u8>>,
        pub queue: RefCell<VecDeque<Vec<u8>>>,
        /// A foreign report delivered before each reply, while set.
        pub chatty: std::cell::Cell<bool>,
        /// Writes the board ignores (a write that didn't land), by command.
        pub drop_writes_of: std::cell::Cell<Option<u8>>,
        pub writes: RefCell<Vec<Vec<u8>>>,
    }

    impl Board {
        pub fn new(layers: u8, macro_size: usize) -> Board {
            let n = keymap_len(layers, ROWS, COLS);
            Board {
                layers,
                keymap: RefCell::new((0..n).map(|i| (i % 251) as u8).collect()),
                encoders: RefCell::new(vec![[0x00E9, 0x00EA]; usize::from(layers)]),
                macros: RefCell::new(vec![0; macro_size]),
                queue: RefCell::new(VecDeque::new()),
                chatty: std::cell::Cell::new(false),
                drop_writes_of: std::cell::Cell::new(None),
                writes: RefCell::new(Vec::new()),
            }
        }

        fn reply(&self, req: &[u8]) -> Vec<u8> {
            let mut r = req[..32].to_vec();
            let off = usize::from(req[1]) << 8 | usize::from(req[2]);
            let n = usize::from(req[3]);
            let dropped = self.drop_writes_of.get() == Some(req[0]);
            match req[0] {
                GET_PROTOCOL => {
                    r[1] = 0;
                    r[2] = 0x0C;
                }
                GET_LAYER_COUNT => r[1] = self.layers,
                GET_BUFFER => r[4..4 + n].copy_from_slice(&self.keymap.borrow()[off..off + n]),
                SET_BUFFER if !dropped => self.keymap.borrow_mut()[off..off + n].copy_from_slice(&req[4..4 + n]),
                GET_ENCODER => {
                    let kc = self.encoders.borrow()[usize::from(req[1])][usize::from(req[3])];
                    r[4] = (kc >> 8) as u8;
                    r[5] = kc as u8;
                }
                SET_ENCODER if !dropped => {
                    self.encoders.borrow_mut()[usize::from(req[1])][usize::from(req[3])] = be16(req[4], req[5])
                }
                GET_MACRO_SIZE => {
                    let s = self.macros.borrow().len();
                    r[1] = (s >> 8) as u8;
                    r[2] = s as u8;
                }
                GET_MACRO_BUFFER => r[4..4 + n].copy_from_slice(&self.macros.borrow()[off..off + n]),
                SET_MACRO_BUFFER if !dropped => self.macros.borrow_mut()[off..off + n].copy_from_slice(&req[4..4 + n]),
                _ => {}
            }
            r
        }
    }

    impl Wire for Board {
        fn write_report(&self, data: &[u8], _: Duration) -> Result<Sent, HidError> {
            let req = &data[1..];
            if [SET_BUFFER, SET_ENCODER, SET_MACRO_BUFFER].contains(&req[0]) {
                self.writes.borrow_mut().push(req.to_vec());
            }
            if self.chatty.get() {
                // Another process's GET_BUFFER reply at another offset, and the
                // daemon's text echo.
                let mut other = vec![0u8; 33];
                other[1] = GET_BUFFER;
                other[3] = 0xEE;
                self.queue.borrow_mut().push_back(other);
                let mut text = vec![0u8; 33];
                text[1..4].copy_from_slice(&[0x07, 0x12, 0x04]);
                self.queue.borrow_mut().push_back(text);
            }
            let mut out = vec![0u8];
            out.extend(self.reply(req));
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

    fn macro_text(texts: &[&str], size: usize) -> Vec<u8> {
        let mut b = Vec::new();
        for t in texts {
            b.extend_from_slice(t.as_bytes());
            b.push(0);
        }
        b.resize(size, 0);
        b
    }

    #[test]
    fn a_dump_reads_the_keymap_the_knob_and_the_macros() {
        let b = Board::new(4, 18);
        *b.macros.borrow_mut() = macro_text(&["hi"], 18);
        b.chatty.set(true);
        let km = dump(&b).unwrap();
        assert_eq!((km.protocol, km.layers, km.rows, km.cols), (0x000C, 4, 6, 15));
        assert_eq!(km.keymap, *b.keymap.borrow(), "foreign reports discarded, not decoded");
        assert_eq!(km.encoders, vec![vec![[0x00E9, 0x00EA]]; 4]);
        assert_eq!(macros_used(km.macros.as_ref().unwrap()), b"hi\0");
    }

    #[test]
    fn an_all_zero_keymap_is_no_backup() {
        let b = Board::new(4, 18);
        b.keymap.borrow_mut().fill(0);
        assert!(matches!(dump(&b), Err(KeymapError::AllZero)));
    }

    #[test]
    fn a_restore_writes_back_and_reads_back() {
        let src = Board::new(4, 18);
        *src.macros.borrow_mut() = macro_text(&["ab", "c"], 18);
        src.encoders.borrow_mut()[3] = [0x7E00, 0x7E01];
        let km = dump(&src).unwrap();

        let dst = Board::new(4, 18);
        dst.keymap.borrow_mut().fill(0x01);
        dst.chatty.set(true);
        assert_eq!(restore(&dst, &km).unwrap(), Restored::All { macro_bytes: 5 });
        assert_eq!(*dst.keymap.borrow(), km.keymap);
        assert_eq!(dst.encoders.borrow()[3], [0x7E00, 0x7E01]);
        assert_eq!(&dst.macros.borrow()[..5], b"ab\0c\0");
        assert_eq!(dst.macros.borrow()[17], 0, "the validity byte cleared last");
    }

    #[test]
    fn the_macro_buffer_is_written_in_qmks_order() {
        let src = Board::new(4, 18);
        *src.macros.borrow_mut() = macro_text(&["x"], 18);
        let km = dump(&src).unwrap();
        let dst = Board::new(4, 18);
        restore(&dst, &km).unwrap();
        let macro_writes: Vec<Vec<u8>> =
            dst.writes.borrow().iter().filter(|w| w[0] == SET_MACRO_BUFFER).cloned().collect();
        assert_eq!(&macro_writes[0][..5], &[SET_MACRO_BUFFER, 0, 17, 1, 0xFF], "the last byte non-zero first");
        assert_eq!(&macro_writes.last().unwrap()[..5], &[SET_MACRO_BUFFER, 0, 17, 1, 0x00], "then zero, last");
    }

    #[test]
    fn macros_too_big_are_skipped_and_the_rest_restored() {
        let src = Board::new(4, 64);
        *src.macros.borrow_mut() = macro_text(&["a much longer macro than fits"], 64);
        let km = dump(&src).unwrap();
        let dst = Board::new(4, 18);
        dst.keymap.borrow_mut().fill(0x01);
        assert_eq!(restore(&dst, &km).unwrap(), Restored::MacrosSkipped { used: 30, room: 18 });
        assert_eq!(*dst.keymap.borrow(), km.keymap, "the keymap restored all the same");
        assert!(dst.macros.borrow().iter().all(|&b| b == 0), "the board's own macros left as they were");
    }

    #[test]
    fn a_backup_with_no_macros_clears_the_boards() {
        let km = dump(&Board::new(4, 18)).unwrap();
        assert_eq!(macros_used(km.macros.as_ref().unwrap()), b"");
        let dst = Board::new(4, 18);
        *dst.macros.borrow_mut() = macro_text(&["a"], 18);
        assert_eq!(restore(&dst, &km).unwrap(), Restored::All { macro_bytes: 0 });
        assert!(dst.macros.borrow().iter().all(|&b| b == 0), "cleared, the validity byte last");
        let macro_writes: Vec<Vec<u8>> =
            dst.writes.borrow().iter().filter(|w| w[0] == SET_MACRO_BUFFER).cloned().collect();
        assert_eq!(&macro_writes[0][..5], &[SET_MACRO_BUFFER, 0, 17, 1, 0xFF], "in QMK's order");
        // Already empty (as after a flash): nothing written.
        let dst = Board::new(4, 18);
        restore(&dst, &km).unwrap();
        assert!(!dst.writes.borrow().iter().any(|w| w[0] == SET_MACRO_BUFFER));
        // A backup from before P5a has no buffer: the board's own are left.
        let mut old = km.clone();
        old.macros = None;
        let dst = Board::new(4, 18);
        *dst.macros.borrow_mut() = macro_text(&["a"], 18);
        restore(&dst, &old).unwrap();
        assert_eq!(macros_used(&dst.macros.borrow()), b"a\0");
        // A clear that doesn't land fails the read-back.
        let dst = Board::new(4, 18);
        *dst.macros.borrow_mut() = macro_text(&["a"], 18);
        dst.drop_writes_of.set(Some(SET_MACRO_BUFFER));
        assert!(matches!(restore(&dst, &km), Err(KeymapError::ReadBack(_))));
    }

    #[test]
    fn a_write_that_didnt_land_fails_the_read_back() {
        let km = dump(&Board::new(4, 18)).unwrap();
        let dst = Board::new(4, 18);
        dst.keymap.borrow_mut().fill(0x01);
        dst.drop_writes_of.set(Some(SET_BUFFER));
        assert!(matches!(restore(&dst, &km), Err(KeymapError::ReadBack(_))));
        let dst = Board::new(4, 18);
        dst.encoders.borrow_mut().fill([0, 0]);
        dst.drop_writes_of.set(Some(SET_ENCODER));
        assert!(matches!(restore(&dst, &km), Err(KeymapError::ReadBack(_))));
    }

    #[test]
    fn a_backup_for_another_shape_is_refused_before_any_write() {
        let mut km = dump(&Board::new(4, 18)).unwrap();
        let dst = Board::new(6, 18);
        assert!(matches!(restore(&dst, &km), Err(KeymapError::Shape(_))));
        km.rows = 5;
        assert!(matches!(restore(&dst, &km), Err(KeymapError::Shape(_))));
        assert!(dst.writes.borrow().is_empty());
    }

    #[test]
    fn macros_used_stops_at_the_sixteenth_nul_and_ignores_the_flag() {
        assert_eq!(macros_used(&[0u8; 18]), b"");
        let mut b = macro_text(&["ab"], 18);
        b[17] = 0xFF; // the validity flag
        assert_eq!(macros_used(&b), b"ab\0");
        // Sixteen empty macros, then a stray byte (a dev build's Write test).
        let mut b = vec![0u8; 40];
        b[30] = 0x5A;
        assert_eq!(macros_used(&b), b"", "a byte past the last macro's NUL is no macro's");
    }

    #[test]
    fn macros_disabled_in_the_backup_come_back_disabled() {
        let src = fake::Board::new(4, 18);
        {
            let mut m = src.macros.borrow_mut();
            m[0] = b'h';
            m[1] = 0;
            let n = m.len();
            m[n - 1] = 0xFF;
        }
        let km = dump(&src).unwrap();
        let dst = fake::Board::new(4, 18);
        let r = restore(&dst, &km).unwrap();
        assert!(matches!(r, Restored::MacrosDisabled { macro_bytes: 2 }), "{r:?}");
        let m = dst.macros.borrow();
        assert_eq!(m[m.len() - 1], 0xFF, "still disabled: nothing plays");
        assert_eq!(macros_used(&m), b"h\0");
    }

    #[test]
    fn a_macro_filling_the_buffer_to_its_validity_byte_fits() {
        // 17 bytes and their NUL, which is the buffer's last byte: QMK plays
        // it (dynamic_keymap.h), so it restores.
        let src = fake::Board::new(4, 18);
        src.macros.borrow_mut()[..17].copy_from_slice(b"abcdefghijklmnopq");
        let km = dump(&src).unwrap();
        assert_eq!(macros_used(km.macros.as_ref().unwrap()).len(), 18);
        let dst = fake::Board::new(4, 18);
        assert!(matches!(restore(&dst, &km).unwrap(), Restored::All { macro_bytes: 18 }));
        assert_eq!(&dst.macros.borrow()[..17], b"abcdefghijklmnopq");
        assert_eq!(dst.macros.borrow()[17], 0);
    }

    #[test]
    fn a_full_disabled_buffer_restores_into_a_larger_one_without_its_flag_in_the_text() {
        let src = fake::Board::new(4, 18);
        {
            let mut m = src.macros.borrow_mut();
            m[..17].copy_from_slice(b"abcdefghijklmnopq");
            m[17] = 0xFF;
        }
        let km = dump(&src).unwrap();
        let dst = fake::Board::new(4, 20);
        assert!(matches!(restore(&dst, &km).unwrap(), Restored::MacrosDisabled { .. }));
        let m = dst.macros.borrow();
        assert_eq!(&m[..18], b"abcdefghijklmnopq\0", "the text ends in its NUL, not the old flag");
        assert_eq!(m[19], 0xFF, "still disabled");
        // An empty buffer that was disabled stays so.
        let src = fake::Board::new(4, 18);
        src.macros.borrow_mut()[17] = 0xFF;
        let km = dump(&src).unwrap();
        let dst = fake::Board::new(4, 18);
        restore(&dst, &km).unwrap();
        assert_eq!(dst.macros.borrow()[17], 0xFF);
    }

    #[test]
    fn fn_esc_reads_qk_boot_on_both_fn_layers() {
        // 4 layers of 2 x 2; Esc (0x29) at (0,0) of the base layers.
        let km = |win: u16, mac: u16| {
            // Layer by layer, row 0 column 0 first, the other three keys 0.
            let keys: Vec<u16> = [0x29, win, 0x29, mac].iter().flat_map(|&k| [k, 0, 0, 0]).collect();
            Keymap {
                protocol: 12,
                layers: 4,
                rows: 2,
                cols: 2,
                keymap: keys.iter().flat_map(|k| k.to_be_bytes()).collect(),
                encoders: vec![],
                macros: None,
            }
        };
        assert_eq!(fn_esc(&km(QK_BOOT, QK_BOOT)), Some(FnEsc { win: true, mac: true }));
        assert_eq!(fn_esc(&km(0x29, QK_BOOT)), Some(FnEsc { win: false, mac: true }));
        assert_eq!(fn_esc(&km(QK_BOOT, 0x3a)), Some(FnEsc { win: true, mac: false }));
        assert_eq!(fn_esc(&km(0x29, 0x29)), Some(FnEsc { win: false, mac: false }));
        // Not this board's shape, or cut short: unknown.
        let mut short = km(QK_BOOT, QK_BOOT);
        short.layers = 3;
        assert_eq!(fn_esc(&short), None);
        let mut cut = km(QK_BOOT, QK_BOOT);
        cut.keymap.truncate(3 * 4 * 2);
        assert_eq!(fn_esc(&cut), None);
    }
}
