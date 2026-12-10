//! The settings profiles and the live settings: `hostagent/ak820profiles.py`,
//! ported (P5a of `plans/SETTINGS-PROFILES-PLAN.md`; `menu/profiles.c` has
//! the framing).
//!
//! `[0x07, 0x13 (health), 0x10 (HC_PROFILES), sub, ...]`:
//! 0 read a 26 B page of the block; 1 begin a restore (a token; the board
//! clears the block's magic); 2 write a page, in order; 3 commit (every
//! page; each record valid; the board writes the magic last); 4 read the live
//! settings as a 27 B record; 5 apply a live record; 6 flush the deferred
//! settings writes; 7 the geometry (P5d).
//!
//! The block: the magic, the active slot byte, then the records. 0xA1 (P5a,
//! P5b) four slots; 0xA2 eight; 0xA3 (10-27) the active byte a slot for each
//! side of the Win/Mac switch; 0xA4 (10-27) seven profiles and an eighth
//! record, the other side's settings as left. A backup of any restores onto
//! any ([`convert`]).
//!
//! Every rule below is the Python's, with the review that put it there; the
//! port keeps them all, and its tests are the Python's cases.

use std::fmt;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::hid::exchange::{drain_until, Queue, Wire};
use crate::hid::Error as HidError;
use crate::proto::{self, REPORT_LEN, WIRE_LEN};

pub const SET_VALUE: u8 = 0x07;
pub const HEALTH_CHANNEL: u8 = 0x13;
pub const HC_PROFILES: u8 = 0x10;
pub const UNHANDLED: u8 = 0xFF;

pub const PAGE: usize = 26;
pub const REC: usize = 27;
pub const MAGIC_V1: u8 = 0xA1;
pub const MAGIC_V2: u8 = 0xA2;
pub const MAGIC_V3: u8 = 0xA3;
pub const MAGIC_V4: u8 = 0xA4;
/// 0xA4's last record: its index, and its state (| the side).
pub const LAST: usize = 7;
pub const PS_LAST: u8 = 0x10;

/// A record's clock byte and readout byte.
pub const PR_CLOCK: usize = 11;
pub const PR_BVIEW: usize = 12;
/// The readout byte: the readout, the menu's face (Small, Regular), Icon only.
pub const BV_VIEW: u8 = 0x03;
pub const BV_SMALL: u8 = 0x04;
pub const BV_REG: u8 = 0x08;
pub const BV_FACE: u8 = BV_SMALL | BV_REG;
pub const BV_ICON: u8 = 0x10;
/// The screen's orientation (12-10, plans/SETTINGS-WINDOW-PLAN.md): bits 5-6,
/// 0 the build's default, 1 Standard, 2 Flipped.
pub const BV_ORIENT: u8 = 0x60;
/// The clock byte (12-07): the clock in bits 0-2, the Music setting in 3-4.
pub const CK_CLOCK: u8 = 0x07;
pub const CK_MUSIC: u8 = 0x18;

/// What an older firmware refuses, newest first, as (the byte, its bits,
/// what): the restore drops each in turn. It refuses the whole record, the
/// live one at its apply, the block at its commit.
pub const FALLBACKS: [(usize, u8, &str); 4] = [
    (PR_BVIEW, BV_ORIENT, "the screen orientation (a firmware from before it), sent again without it"),
    (PR_CLOCK, CK_MUSIC, "Music (a firmware from before it), sent again as Elapsed"),
    (PR_BVIEW, BV_ICON, "Icon only (a firmware from before it), sent again as Percent"),
    (PR_BVIEW, BV_FACE, "the menu's face (a firmware from before the Font setting), sent again without it"),
];

/// Statuses: 3 busy (a deep sleep's recovery, or a restore), 4 invalid,
/// 8 ok with the effect skipped (this build lacks it).
pub const ST_OK: u8 = 0;
pub const ST_BUSY: u8 = 3;
pub const ST_INVALID: u8 = 4;
pub const ST_OK_EFFECT_SKIPPED: u8 = 8;

pub fn status_name(st: u8) -> &'static str {
    match st {
        0 => "ok",
        1 => "bad request",
        2 => "no such restore (token)",
        3 => "busy (a deep sleep's recovery, or a restore)",
        4 => "invalid",
        5 => "write failed",
        6 => "incomplete (a page missing)",
        7 => "unknown record format",
        8 => "ok, the effect skipped (this build lacks it)",
        _ => "an unknown status",
    }
}

pub fn slots_of(magic: u8) -> Option<usize> {
    match magic {
        MAGIC_V1 => Some(4),
        MAGIC_V2 | MAGIC_V3 | MAGIC_V4 => Some(8),
        _ => None,
    }
}

/// The profiles among a block's records (0xA4's eighth isn't one).
pub fn user_of(magic: u8) -> Option<usize> {
    match magic {
        MAGIC_V4 => Some(7),
        m => slots_of(m),
    }
}

/// A backup's `format` field.
pub fn format_of(magic: u8) -> Option<u8> {
    match magic {
        MAGIC_V1 => Some(1),
        MAGIC_V2 => Some(2),
        MAGIC_V3 => Some(3),
        MAGIC_V4 => Some(4),
        _ => None,
    }
}

fn paired(magic: u8) -> bool {
    magic == MAGIC_V3 || magic == MAGIC_V4
}

/// The Win/Mac switch's side, as sub 7's `[9]` and a commit's `[7]` name it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Side {
    Windows,
    Mac,
}

impl Side {
    pub fn from_byte(b: u8) -> Option<Side> {
        match b {
            1 => Some(Side::Windows),
            2 => Some(Side::Mac),
            _ => None,
        }
    }
    pub fn byte(side: Option<Side>) -> u8 {
        match side {
            Some(Side::Windows) => 1,
            Some(Side::Mac) => 2,
            None => 0,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Side::Windows => "windows",
            Side::Mac => "mac",
        }
    }
    pub fn from_name(s: &str) -> Option<Side> {
        match s {
            "windows" => Some(Side::Windows),
            "mac" => Some(Side::Mac),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum ProfilesError {
    Hid(HidError),
    /// The firmware has no `HC_PROFILES` (before P5a): the caller backs up and
    /// restores the lighting the old way. A correlated "unhandled" reply, never
    /// a timeout.
    Unhandled,
    /// Anything the board refused, or a backup that can't be restored here.
    Refused(String),
    /// A request went out and no reply came: whether the board acted on it
    /// can't be known.
    NoReply(String),
}

impl fmt::Display for ProfilesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProfilesError::Hid(e) => write!(f, "{e}"),
            ProfilesError::Unhandled => write!(f, "this firmware has no HC_PROFILES (before P5a)"),
            ProfilesError::Refused(s) | ProfilesError::NoReply(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for ProfilesError {}

impl From<HidError> for ProfilesError {
    fn from(e: HidError) -> Self {
        ProfilesError::Hid(e)
    }
}

fn refused(s: impl Into<String>) -> ProfilesError {
    ProfilesError::Refused(s.into())
}

/// CRC-8, polynomial 0x07, initial 0xFF, MSB first: `profiles.c`'s.
pub fn crc8(b: &[u8]) -> u8 {
    let mut c: u8 = 0xFF;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

pub fn rec_ok(r: &[u8]) -> bool {
    r.len() == REC && r[0] == 0x01 && r[26] == crc8(&r[1..26])
}

/// The board's block, and the switch's side.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub slots: usize,
    pub magic: u8,
    pub side: Option<Side>,
    /// The commit takes the live settings' side (sub 7's `[10]` bit 7).
    pub takes_side: bool,
}

impl Geometry {
    pub fn new(slots: usize, magic: u8) -> Geometry {
        Geometry { slots, magic, side: None, takes_side: false }
    }
    pub fn size(&self) -> usize {
        2 + self.slots * REC
    }
    pub fn pages(&self) -> usize {
        self.size().div_ceil(PAGE)
    }
}

/// One `HC_PROFILES` request and the reply that answers it: its channel,
/// command and sub, and `echo`, the request's offsets the board leaves as
/// sent. An "unhandled" reply is [`ProfilesError::Unhandled`].
pub fn xfer(wire: &impl Wire, sub: u8, body: &[u8], echo: &[usize]) -> Result<[u8; REPORT_LEN], ProfilesError> {
    let mut req = [0u8; REPORT_LEN];
    req[..4].copy_from_slice(&[SET_VALUE, HEALTH_CHANNEL, HC_PROFILES, sub]);
    req[4..4 + body.len()].copy_from_slice(body);
    let deadline = Instant::now() + Duration::from_secs(3);
    let (drained, queue) = drain_until(wire, deadline);
    match queue {
        Queue::Empty => {}
        Queue::Stuck => return Err(HidError::Stuck.into()),
        _ => return Err(HidError::Dirty { queue, drained }.into()),
    }
    let mut out = [0u8; WIRE_LEN];
    out[1..].copy_from_slice(&req);
    // A write cancelled before it left is definite; any other write error
    // may follow the report's submission (the Mac's completion is
    // asynchronous), so its effect is unknown.
    match wire.write_report(&out, Duration::from_millis(1000)) {
        Ok(crate::hid::exchange::Sent::Yes) => {}
        // On the Mac a timeout comes from the completion, after the
        // submission: whether it left is unknown there too.
        Ok(crate::hid::exchange::Sent::TimedOut) => {
            return Err(ProfilesError::NoReply(format!("HC_PROFILES sub {sub}'s write timed out (it may have gone out)")))
        }
        Err(e) => return Err(ProfilesError::NoReply(format!("HC_PROFILES sub {sub}'s write: {e} (it may have gone out)"))),
    }
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ProfilesError::NoReply(format!(
                "no reply to HC_PROFILES sub {sub} in 3 s: is something else holding the board?"
            )));
        }
        // The request went out: a read that fails now leaves its effect
        // unknown, as a reply that never comes does.
        let raw = wire
            .read_report(left.min(Duration::from_millis(500)))
            .map_err(|e| ProfilesError::NoReply(format!("HC_PROFILES sub {sub}'s reply: {e}")))?;
        let Some(raw) = raw else { continue };
        let Ok(r) = proto::normalize_input(&raw) else { continue };
        if r.len() < REPORT_LEN || r[1..4] != req[1..4] || echo.iter().any(|&i| r[i] != req[i]) {
            continue; // another process's report
        }
        if r[0] == UNHANDLED {
            return Err(ProfilesError::Unhandled);
        }
        if r[0] == SET_VALUE {
            let mut reply = [0u8; REPORT_LEN];
            reply.copy_from_slice(&r[..REPORT_LEN]);
            return Ok(reply);
        }
    }
}

/// A deep sleep's recovery refuses writes for a few passes: retried briefly.
fn busy_retry(what: &str, mut f: impl FnMut() -> Result<u8, ProfilesError>) -> Result<u8, ProfilesError> {
    for _ in 0..10 {
        let st = f()?;
        if st != ST_BUSY {
            return Ok(st);
        }
        sleep(Duration::from_millis(500));
    }
    Err(refused(format!("{what}: the board stayed busy")))
}

/// Sub 7's flags (`[10]`): a flip pending, a flip's write failed.
pub const FLAG_FLIP_PENDING: u8 = 0x01;
pub const FLAG_FLIP_FAILED: u8 = 0x02;

/// Sub 7 with its flags, or `None` when it's unhandled (P5a-P5c, or a
/// firmware before profiles: the page read tells them apart).
pub fn geometry_raw(wire: &impl Wire) -> Result<Option<(Geometry, u8)>, ProfilesError> {
    let r = match xfer(wire, 7, &[], &[]) {
        Ok(r) => r,
        Err(ProfilesError::Unhandled) => return Ok(None),
        Err(e) => return Err(e),
    };
    let g = Geometry::new(usize::from(r[4]), r[8]);
    if usize::from(r[5]) != REC || usize::from(r[7]) != PAGE || slots_of(r[8]) != Some(usize::from(r[4])) || g.pages() != usize::from(r[6]) {
        return Err(refused(format!("the board's profile geometry is new to this tool: {:02x?}", &r[4..9])));
    }
    Ok(Some((Geometry { side: Side::from_byte(r[9]), takes_side: r[10] & 0x80 != 0, ..g }, r[10] & 0x7F)))
}

/// Sub 7, or P5a's four slots when it's unhandled.
pub fn geometry(wire: &impl Wire) -> Result<Geometry, ProfilesError> {
    Ok(geometry_raw(wire)?.map(|(g, _)| g).unwrap_or(Geometry::new(4, MAGIC_V1)))
}

/// A block's slot count, from its size (an unformatted one's magic is 0).
pub fn block_slots(block: &[u8]) -> Result<usize, ProfilesError> {
    [4usize, 8]
        .into_iter()
        .find(|n| block.len() == 2 + n * REC)
        .ok_or_else(|| refused(format!("a profile block of {} B is no known size", block.len())))
}

fn rec(block: &[u8], s: usize) -> &[u8] {
    &block[2 + s * REC..2 + (s + 1) * REC]
}

pub fn read_block(wire: &impl Wire, g: &Geometry) -> Result<Vec<u8>, ProfilesError> {
    let mut out = Vec::with_capacity(g.size());
    for p in 0..g.pages() {
        // Unhandled at the first page is a firmware before profiles; past it,
        // the board contradicts itself.
        let r = xfer(wire, 0, &[p as u8], &[4]).map_err(|e| match e {
            ProfilesError::Unhandled if p > 0 => refused(format!("the board answered page 0 and not page {p}")),
            e => e,
        })?;
        if r[5] != ST_OK {
            return Err(refused(format!("the read of page {p} was refused: {}", status_name(r[5]))));
        }
        let n = PAGE.min(g.size() - p * PAGE);
        out.extend_from_slice(&r[6..6 + n]);
    }
    Ok(out)
}

pub fn read_live(wire: &impl Wire) -> Result<[u8; REC], ProfilesError> {
    let r = xfer(wire, 4, &[], &[])?;
    if r[31] != ST_OK {
        return Err(refused(format!("the live read was refused: {}", status_name(r[31]))));
    }
    let mut live = [0u8; REC];
    live.copy_from_slice(&r[4..4 + REC]);
    if !rec_ok(&live) {
        return Err(refused("the board's live record failed its own crc: refusing to save it"));
    }
    Ok(live)
}

/// The active byte from magic `src`'s encoding to `dst`'s: one slot (0xA1,
/// 0xA2; 0xFF none) or the pair (0xA3, 0xA4: bits 0-3 Windows', 4-7 the
/// Mac's, 0xF none). One slot becomes both sides'; the pair, Windows' slot,
/// else the Mac's.
pub fn active_as(a: u8, src: u8, dst: u8) -> u8 {
    if paired(src) == paired(dst) {
        return a;
    }
    if paired(dst) {
        let s = a.min(0xF);
        return s | s << 4;
    }
    for s in [a & 0xF, a >> 4] {
        if s != 0xF {
            return s;
        }
    }
    0xFF
}

/// A backup's block for this board's geometry: four slots into eight as the
/// first four; eight into four only when slots 5-8 are empty; onto 0xA4 a
/// profile in slot 8 moved to the first empty of 1-7, the active byte
/// following it; off 0xA4 the last record dropped; the active byte in the
/// board's encoding.
pub fn convert(block: &[u8], g: &Geometry) -> Result<Vec<u8>, ProfilesError> {
    let n = block_slots(block)?;
    let empty = vec![0u8; REC];
    let mut recs: Vec<Vec<u8>> = (0..n).map(|s| rec(block, s).to_vec()).collect();
    if slots_of(block[0]).is_none() {
        recs.truncate(g.slots);
        recs.resize(g.slots, empty);
        let mut out = vec![block[0], block[1]];
        out.extend(recs.concat());
        return Ok(out);
    }
    let (src, mut a) = (block[0], block[1]);
    if src == MAGIC_V4 && g.magic != MAGIC_V4 {
        recs[LAST] = empty.clone(); // no older firmware reads one
    }
    if n > g.slots {
        if recs[g.slots..].iter().any(|r| r[0] != 0) {
            return Err(refused(format!(
                "the backup holds profiles in slots {}-{n}, which this firmware lacks",
                g.slots + 1
            )));
        }
        recs.truncate(g.slots);
    }
    recs.resize(g.slots, empty.clone());
    a = active_as(a, src, g.magic);
    if g.magic == MAGIC_V4 && src != MAGIC_V4 && recs[LAST][0] != 0 {
        let free = (0..LAST).find(|&s| recs[s][0] == 0).ok_or_else(|| {
            refused("the backup holds eight profiles; this firmware keeps seven (the eighth record is the other side's settings): delete one first")
        })?;
        recs.swap(free, LAST);
        recs[LAST] = empty;
        a = [0u8, 4]
            .iter()
            .map(|&sh| {
                let s = a >> sh & 0xF;
                (if usize::from(s) == LAST { free as u8 } else { s }) << sh
            })
            .sum();
    }
    let mut out = vec![g.magic, a];
    out.extend(recs.concat());
    Ok(out)
}

/// Every occupied record in a backup's block whole, checked before anything
/// is written: the fallbacks below take a record's crc again as they clear a
/// field, so a damaged record the board refused would come back stamped
/// valid (codex, the Music plan's review of the code, 1).
pub fn check_records(block: &[u8]) -> Result<(), ProfilesError> {
    for s in 0..block_slots(block)? {
        let r = rec(block, s);
        if r[0] == 0 {
            continue;
        }
        let last = block[0] == MAGIC_V4 && s == LAST;
        let state_ok = if last { r[0] & !1 == PS_LAST } else { r[0] == 0x01 };
        if !state_ok || r[26] != crc8(&r[1..26]) {
            let what = if last { "the other side's settings as left (the last record)".to_string() } else { format!("slot {}", s + 1) };
            return Err(refused(format!("the backup's {what} is damaged (its state or crc): not restoring the profiles")));
        }
    }
    Ok(())
}

/// What the restore checks with no board, before an erase: the format and
/// the block's length, the live record, every occupied record whole (or no
/// records without a header), and the count a firmware since 10-27 keeps
/// (F2's third verify, 5).
pub fn preflight(b: &Profiles) -> Result<(), String> {
    let slots = if b.format == 1 { 4 } else { 8 };
    if !(1..=4).contains(&b.format) || b.block.len() != 2 + slots * REC || !rec_ok(&b.live) {
        return Err("the profiles backup is malformed".into());
    }
    if slots_of(b.block[0]) == block_slots(&b.block).ok() {
        check_records(&b.block).map_err(|e| e.to_string())?;
    } else if (0..slots).any(|s| rec(&b.block, s)[0] != 0) {
        return Err("the backup's profile block holds records and no header".into());
    }
    fits(&b.block)
}

/// The profiles a backup holds (`fits`'s count).
pub fn held(block: &[u8]) -> usize {
    match (block.first().and_then(|&m| user_of(m)), block_slots(block)) {
        (Some(n), Ok(slots)) if slots_of(block[0]) == Some(slots) => (0..n).filter(|&s| rec(block, s)[0] != 0).count(),
        _ => 0,
    }
}

/// `fits`: a firmware since 10-27 keeps seven profiles, so a backup of eight
/// from an older one can't be restored after a flash to it.
pub fn fits(block: &[u8]) -> Result<(), String> {
    let n = held(block);
    if n > 7 {
        return Err(format!(
            "the backup holds {n} profiles; a firmware since 10-27 keeps 7 (the eighth record is the other side of the Win/Mac switch's settings)"
        ));
    }
    Ok(())
}

/// The block as the board's commit leaves it: an active slot that points at
/// an empty slot, or past the profiles, reads none.
pub fn normalized(block: &[u8]) -> Vec<u8> {
    let mut b = block.to_vec();
    let n = user_of(b[0]).or_else(|| block_slots(block).ok()).unwrap_or(0);
    let saved = |b: &[u8], s: u8| usize::from(s) < n && b[2 + usize::from(s) * REC] != 0;
    if paired(b[0]) {
        let a = b[1];
        b[1] = [0u8, 4]
            .iter()
            .map(|&sh| {
                let s = a >> sh & 0xF;
                (if saved(&b, s) { s } else { 0xF }) << sh
            })
            .sum();
    } else if !saved(&b, b[1]) {
        b[1] = 0xFF;
    }
    b
}

/// A readout byte without `bits`: the face's, the orientation's, and Icon
/// only's, which goes as Percent.
fn bv_without(v: u8, bits: u8) -> u8 {
    let mut v = v;
    if bits & BV_ICON != 0 && v & BV_ICON != 0 {
        v = (v & !BV_ICON) | 1;
    }
    v & !(bits & (BV_FACE | BV_ORIENT))
}

/// Byte `at` of a record without `bits`: the readout byte's as above; the
/// clock byte's Music as Elapsed, its clock kept.
fn field_without(at: usize, v: u8, bits: u8) -> u8 {
    if at == PR_BVIEW {
        bv_without(v, bits)
    } else {
        v & !bits
    }
}

pub fn block_has(block: &[u8], bits: u8, at: usize) -> bool {
    block_slots(block)
        .map(|n| (0..n).any(|s| rec(block, s)[0] != 0 && rec(block, s)[at] & bits != 0))
        .unwrap_or(false)
}

/// Whether an older firmware could refuse the block at its commit.
pub fn block_refusable(block: &[u8]) -> bool {
    FALLBACKS.iter().any(|&(at, bits, _)| block_has(block, bits, at))
}

pub fn block_without(block: &[u8], bits: u8, at: usize) -> Vec<u8> {
    let mut b = block.to_vec();
    if let Ok(n) = block_slots(block) {
        for s in 0..n {
            let o = 2 + s * REC;
            if b[o] != 0 && b[o + at] & bits != 0 {
                b[o + at] = field_without(at, b[o + at], bits);
                b[o + 26] = crc8(&b[o + 1..o + 26]);
            }
        }
    }
    b
}

pub fn rec_without(live: &[u8; REC], bits: u8, at: usize) -> [u8; REC] {
    let mut r = *live;
    r[at] = field_without(at, r[at], bits);
    r[26] = crc8(&r[1..26]);
    r
}

fn token() -> u8 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(7);
    (n % 255) as u8 + 1
}

/// The restore's begin and its pages, in order (P5d refuses a page past a
/// gap); the block stays unpublished (its magic 0) until the commit.
pub fn write_pages(wire: &impl Wire, block: &[u8], g: &Geometry) -> Result<u8, ProfilesError> {
    let t = token();
    let st = busy_retry("begin", || Ok(xfer(wire, 1, &[0, t], &[5])?[6]))?;
    if st != ST_OK {
        return Err(refused(format!("the restore was refused at its begin: {}", status_name(st))));
    }
    for p in 0..g.pages() {
        let data = &block[p * PAGE..((p + 1) * PAGE).min(block.len())];
        let mut body = vec![p as u8, t];
        body.extend_from_slice(data);
        let st = busy_retry(&format!("page {p}"), || Ok(xfer(wire, 2, &body, &[4, 5])?[6]))?;
        if st != ST_OK {
            return Err(refused(format!("the restore was refused at page {p}: {}", status_name(st))));
        }
    }
    Ok(t)
}

/// The commit, naming the live settings' side (`[7]`, which a firmware before
/// the 10-31 audit's review ignores). An invalid commit (4) is returned when
/// `may_refuse`, for the caller's fallback.
pub fn commit(wire: &impl Wire, t: u8, side: u8, may_refuse: bool) -> Result<u8, ProfilesError> {
    let st = busy_retry("commit", || Ok(xfer(wire, 3, &[0, t, 0, side], &[5])?[6]))?;
    if st == ST_INVALID && may_refuse {
        return Ok(st);
    }
    if st != ST_OK {
        return Err(refused(format!("the restore was refused at its commit: {} (the board's profiles read as empty)", status_name(st))));
    }
    Ok(st)
}

/// What the live settings' apply and flush came to.
#[derive(Debug)]
pub enum Live {
    /// Applied and flushed: the apply's status and the record the board took.
    Applied(u8, [u8; REC]),
    /// Definitely not applied: never sent, or refused by the board.
    NotApplied(ProfilesError),
    /// Maybe applied, maybe persisted: a reply lost after an apply went out,
    /// or an apply acknowledged and its flush not.
    Uncertain(String),
}

/// Sub 5 then the flush. An older firmware refuses a record with a newer
/// field's bits, so it goes again without each, newest first.
pub fn apply_live(wire: &impl Wire, live: &[u8; REC], notes: &mut Vec<String>) -> Live {
    let mut live = *live;
    let apply = |live: &[u8; REC]| busy_retry("apply", || Ok(xfer(wire, 5, live, &[])?[31]));
    let sent_unknown = |e: ProfilesError| match e {
        ProfilesError::NoReply(w) => Live::Uncertain(format!("{w} (the live settings may have landed; restore again)")),
        e => Live::NotApplied(e),
    };
    let mut st = match apply(&live) {
        Ok(st) => st,
        Err(e) => return sent_unknown(e),
    };
    for &(at, bits, what) in &FALLBACKS {
        if st == ST_INVALID && live[at] & bits != 0 {
            live = rec_without(&live, bits, at);
            notes.push(format!("the board refused {what}"));
            st = match apply(&live) {
                Ok(st) => st,
                Err(e) => return sent_unknown(e),
            };
        }
    }
    if st != ST_OK && st != ST_OK_EFFECT_SKIPPED {
        return Live::NotApplied(refused(format!("the live settings were refused: {}", status_name(st))));
    }
    // Applied: whatever the flush comes to, the settings are on the board,
    // and only their persistence is in question.
    match busy_retry("flush", || Ok(xfer(wire, 6, &[], &[])?[4])) {
        Ok(ST_OK) => Live::Applied(st, live),
        Ok(f) => Live::Uncertain(format!("the live settings applied and their flush refused: {} (restore again)", status_name(f))),
        Err(e) => Live::Uncertain(format!("the live settings applied and their flush failed: {e} (restore again)")),
    }
}

/// After a commit to a firmware that takes the side: polled through sub 7
/// until its flip (if any) has run; `Ok(true)` when the board flipped to the
/// switch's side after the commit named the other.
pub fn confirm_side(
    wire: &impl Wire,
    g: &Geometry,
    src: Option<Side>,
    committed: Option<Side>,
    notes: &mut Vec<String>,
) -> Result<bool, ProfilesError> {
    if !g.takes_side {
        if let (Some(s), Some(b)) = (src, g.side) {
            if s != b {
                notes.push(format!(
                    "the backup was taken on the {} side of the Win/Mac switch, the board is on the {} side, and this firmware can't be told",
                    s.name(),
                    b.name()
                ));
            }
        }
        return Ok(false);
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    let r = loop {
        let r = xfer(wire, 7, &[], &[])?;
        if r[10] & 2 != 0 {
            return Err(refused("the restore's flip failed: a write failed, and the board refuses the profiles' writes until a reboot"));
        }
        if r[10] & 1 == 0 {
            break r;
        }
        if Instant::now() > deadline {
            return Err(refused("the board didn't finish its flip within 3 s"));
        }
        sleep(Duration::from_millis(100));
    };
    let fin = Side::from_byte(r[9]);
    match (fin, committed) {
        (Some(f), Some(c)) if f != c => {
            notes.push(format!("the live settings were the {} side's: the board flipped to the {} side, each side its own", c.name(), f.name()));
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// What a backup holds: `ak820profiles.py`'s file, less its `decoded`
/// (which that tool recomputes when it shows a backup).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profiles {
    pub format: u8,
    pub switch: Option<Side>,
    pub block: Vec<u8>,
    pub live: [u8; REC],
}

/// The block, the live record and the switch's side, read as one: the
/// geometry before and after must agree, with no flip pending or failed, or
/// one side's label could go with the other side's settings. "Unhandled" means
/// a firmware before profiles only at the first probe and the first page;
/// anywhere after, it is a contradiction and fails the backup.
pub fn snapshot(wire: &impl Wire) -> Result<Profiles, ProfilesError> {
    let unsettled = |flags: u8| flags & (FLAG_FLIP_PENDING | FLAG_FLIP_FAILED) != 0;
    let before = geometry_raw(wire)?;
    if let Some((_, flags)) = before {
        if unsettled(flags) {
            return Err(refused("the board is mid-flip of the Win/Mac switch, or a flip's write failed: try again in a moment"));
        }
    }
    let g = before.map(|(g, _)| g).unwrap_or(Geometry::new(4, MAGIC_V1));
    // "Unhandled" at the first page means no profiles only if the geometry
    // probe was unhandled too (codex, F1's verify, M8).
    let block = read_block(wire, &g).map_err(|e| match e {
        ProfilesError::Unhandled if before.is_some() => refused("the board answered the profiles' geometry and not their pages"),
        e => e,
    })?;
    if block[0] != 0 && block[0] != g.magic {
        return Err(refused(format!(
            "the board's profile block has header 0x{:02X} and its geometry says 0x{:02X}: not backing up a block that can't be read right",
            block[0], g.magic
        )));
    }
    let contradiction = |e: ProfilesError| match e {
        ProfilesError::Unhandled => refused("the board answered the profiles' pages and not the rest"),
        e => e,
    };
    let live = read_live(wire).map_err(contradiction)?;
    let after = geometry_raw(wire).map_err(contradiction)?;
    match (before, after) {
        (None, None) => {}
        (Some((a, _)), Some((b, flags))) if a == b && !unsettled(flags) => {}
        _ => return Err(refused("the Win/Mac switch's side changed during the backup: try again")),
    }
    if slots_of(block[0]).is_none() && block_slots(&block).is_ok_and(|n| (0..n).any(|s| rec(&block, s)[0] != 0)) {
        return Err(refused("the board's profile block holds records and no header (a restore in progress?): try again"));
    }
    Ok(Profiles { format: format_of(g.magic).unwrap_or(0), switch: g.side, block, live })
}

/// How a restore ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restored {
    /// The live settings and the profiles (if any) restored and read back.
    All,
    /// The live settings applied and flushed; the profiles not, or not
    /// confirmed (the Python's exit 4), for the reason given: the backup
    /// keeps them for a restore again, and the caller must not write the
    /// lighting over the live settings that landed.
    LiveOnly(String),
    /// The live settings' apply or flush went out and its reply didn't come
    /// back: they may have landed. Nothing more is written (the lighting
    /// least of all); restore again.
    Uncertain(String),
}

/// The restore, in the order of the 10-31 audit's review: the pages, the
/// block unpublished; the live settings applied, flushed and read back; then
/// the commit naming their side, so a cut anywhere leaves either no profiles
/// or an owner byte that names the live settings' side right. A backup whose
/// profiles can't be restored here still has its live settings restored.
pub fn restore(wire: &impl Wire, b: &Profiles, notes: &mut Vec<String>) -> Result<Restored, ProfilesError> {
    let slots = if b.format == 1 { 4 } else { 8 };
    if !(1..=4).contains(&b.format) || b.block.len() != 2 + slots * REC || !rec_ok(&b.live) {
        return Err(refused("the profiles backup is malformed"));
    }
    let g = geometry(wire)?;
    let mut block_err = None;
    let mut want = None;
    if slots_of(b.block[0]) == block_slots(&b.block).ok() {
        match check_records(&b.block).and_then(|()| convert(&b.block, &g)) {
            Ok(w) => want = Some(w),
            Err(e) => block_err = Some(e.to_string()),
        }
    } else if (0..slots).any(|s| rec(&b.block, s)[0] != 0) {
        block_err = Some("the backup's profile block holds records and no header".into());
    }
    let t = match &want {
        Some(w) => Some(write_pages(wire, w, &g)?),
        None => None,
    };
    let (st, sent) = match apply_live(wire, &b.live, notes) {
        Live::Applied(st, sent) => (st, sent),
        Live::NotApplied(e) => return Err(e),
        Live::Uncertain(why) => return Ok(Restored::Uncertain(why)),
    };
    // From here the live settings have landed: whatever fails after is the
    // profiles' (codex, F1's review, 7).
    let rest = || -> Result<(), ProfilesError> {
        let back = read_live(wire)?;
        if back[1..26] != sent[1..26] && st != ST_OK_EFFECT_SKIPPED {
            notes.push("the live settings read back differently: the board clamped something".into());
        }
        if st == ST_OK_EFFECT_SKIPPED {
            notes.push("the effect skipped (this build lacks it)".into());
        }
        commit_and_confirm(wire, &g, b, want, t, notes)
    };
    Ok(match (rest(), block_err) {
        (Ok(()), None) => Restored::All,
        (Ok(()), Some(e)) => Restored::LiveOnly(e),
        (Err(e), _) => Restored::LiveOnly(format!("{e} (the live settings landed; restore again for the profiles)")),
    })
}

fn commit_and_confirm(
    wire: &impl Wire,
    g: &Geometry,
    b: &Profiles,
    want: Option<Vec<u8>>,
    t: Option<u8>,
    notes: &mut Vec<String>,
) -> Result<(), ProfilesError> {
    let g = *g;
    if let (Some(mut w), Some(t)) = (want, t) {
        let side = Side::byte(b.switch);
        let mut st = commit(wire, t, side, block_refusable(&w))?;
        for &(at, bits, what) in &FALLBACKS {
            if st == ST_INVALID && block_has(&w, bits, at) {
                w = block_without(&w, bits, at);
                notes.push(format!("the board refused the profiles' {what}"));
                let t = write_pages(wire, &w, &g)?;
                st = commit(wire, t, side, block_refusable(&w))?;
            }
        }
        if st == ST_INVALID {
            return Err(refused("the restore was refused at its commit: invalid (the board's profiles read as empty)"));
        }
        let committed = if side != 0 { b.switch } else { g.side };
        let flipped = confirm_side(wire, &g, b.switch, committed, notes)?;
        // A flip rewrites the last record (the side left's settings) and may
        // clear it: the profiles and the active byte are compared.
        let upto = if flipped { 2 + user_of(w[0]).unwrap_or(g.slots) * REC } else { w.len() };
        if read_block(wire, &g)?[..upto] != normalized(&w)[..upto] {
            return Err(refused("the profiles' read-back differs from the backup: the restore didn't land"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(state: u8, fill: u8) -> Vec<u8> {
        let mut r = vec![0u8; REC];
        r[0] = state;
        for (i, x) in r.iter_mut().enumerate().take(26).skip(1) {
            *x = fill.wrapping_add(i as u8);
        }
        r[26] = crc8(&r[1..26]);
        r
    }

    fn block(magic: u8, active: u8, occupied: &[usize], slots: usize) -> Vec<u8> {
        let mut b = vec![magic, active];
        for s in 0..slots {
            b.extend(if occupied.contains(&s) { record(1, s as u8) } else { vec![0; REC] });
        }
        b
    }

    #[test]
    fn crc8_is_profiles_cs() {
        // CRC-8/0x07, init 0xFF, MSB first: "123456789" -> 0xFB.
        assert_eq!(crc8(b"123456789"), 0xFB);
    }

    #[test]
    fn four_slots_go_into_eight_as_the_first_four() {
        let src = block(MAGIC_V1, 1, &[0, 1], 4);
        let out = convert(&src, &Geometry::new(8, MAGIC_V2)).unwrap();
        assert_eq!(out.len(), 2 + 8 * REC);
        assert_eq!(&out[2..2 + 4 * REC], &src[2..]);
        assert!(out[2 + 4 * REC..].iter().all(|&b| b == 0));
    }

    #[test]
    fn eight_into_four_only_when_five_to_eight_are_empty() {
        let ok = block(MAGIC_V2, 0, &[0, 3], 8);
        assert!(convert(&ok, &Geometry::new(4, MAGIC_V1)).is_ok());
        let full = block(MAGIC_V2, 0, &[0, 5], 8);
        assert!(convert(&full, &Geometry::new(4, MAGIC_V1)).is_err());
    }

    #[test]
    fn an_eighth_profile_moves_to_the_first_free_slot_on_0xa4() {
        // 0xA3, the Mac side active on slot 8 (index 7), Windows on slot 1.
        let src = block(MAGIC_V3, 0x70, &[0, 1, 7], 8);
        let out = convert(&src, &Geometry::new(8, MAGIC_V4)).unwrap();
        assert_eq!(rec(&out, 2), &src[2 + 7 * REC..2 + 8 * REC], "slot 8's record now in slot 3");
        assert!(rec(&out, LAST).iter().all(|&b| b == 0));
        assert_eq!(out[1], 0x20, "the Mac's nibble follows it; Windows' stays");
        let full = block(MAGIC_V3, 0, &[0, 1, 2, 3, 4, 5, 6, 7], 8);
        assert!(convert(&full, &Geometry::new(8, MAGIC_V4)).is_err(), "eight profiles don't fit seven");
    }

    #[test]
    fn the_active_byte_converts_between_one_slot_and_the_pair() {
        assert_eq!(active_as(2, MAGIC_V2, MAGIC_V3), 0x22);
        assert_eq!(active_as(0xFF, MAGIC_V2, MAGIC_V3), 0xFF);
        assert_eq!(active_as(0x3F, MAGIC_V3, MAGIC_V2), 3, "Windows none: the Mac's");
        assert_eq!(active_as(0xF3, MAGIC_V3, MAGIC_V2), 3, "Windows' slot");
        assert_eq!(active_as(0x51, MAGIC_V4, MAGIC_V1), 1, "Windows' first");
        assert_eq!(active_as(0xFF, MAGIC_V4, MAGIC_V1), 0xFF);
    }

    #[test]
    fn a_damaged_record_refuses_the_profiles() {
        let mut b = block(MAGIC_V2, 0, &[0, 2], 8);
        assert!(check_records(&b).is_ok());
        b[2 + 2 * REC + 5] ^= 1;
        assert!(check_records(&b).is_err());
        // 0xA4's last record: its own state.
        let mut b = block(MAGIC_V4, 0, &[0], 8);
        b[2 + LAST * REC..2 + 8 * REC].copy_from_slice(&record(PS_LAST | 1, 9));
        assert!(check_records(&b).is_ok());
    }

    #[test]
    fn fits_counts_the_profiles_against_seven() {
        assert!(fits(&block(MAGIC_V2, 0, &[0, 1, 2, 3, 4, 5, 6], 8)).is_ok());
        assert!(fits(&block(MAGIC_V2, 0, &[0, 1, 2, 3, 4, 5, 6, 7], 8)).is_err());
        // 0xA4's eighth record isn't a profile.
        let mut b = block(MAGIC_V4, 0, &[0, 1, 2, 3, 4, 5, 6], 8);
        b[2 + LAST * REC..].copy_from_slice(&record(PS_LAST, 1));
        assert!(fits(&b).is_ok());
    }

    #[test]
    fn normalized_points_an_empty_active_slot_at_none() {
        let b = block(MAGIC_V2, 3, &[0], 8);
        assert_eq!(normalized(&b)[1], 0xFF);
        let b = block(MAGIC_V4, 0x30, &[0], 8);
        assert_eq!(normalized(&b)[1], 0xF0, "the Mac's slot 4 empty, Windows' slot 1 kept");
    }

    #[test]
    fn the_fallbacks_take_the_newest_field_out_and_restamp_the_crc() {
        let mut live = [0u8; REC];
        live.copy_from_slice(&record(1, 3));
        live[PR_CLOCK] = 0x0A; // Remaining (1 << 3), the clock 24h
        live[26] = crc8(&live[1..26]);
        let r = rec_without(&live, CK_MUSIC, PR_CLOCK);
        assert_eq!(r[PR_CLOCK], 0x02, "Music as Elapsed, the clock kept");
        assert!(rec_ok(&r));
        // Icon only goes as Percent; the face goes.
        assert_eq!(bv_without(BV_ICON | BV_SMALL, BV_ICON), 1 | BV_SMALL);
        assert_eq!(bv_without(2 | BV_REG, BV_FACE), 2);
        // 12-10: the orientation's bits go, the readout and the face stay.
        assert_eq!(bv_without(0x40 | 2 | BV_REG, BV_ORIENT), 2 | BV_REG);
        assert_eq!(bv_without(0x20 | BV_ICON, BV_ICON), 0x20 | 1);
    }
}

#[cfg(test)]
pub mod board {
    //! A board that speaks `HC_PROFILES` from its own state, as `profiles.c`
    //! answers: the geometry, the pages, the restore's begin, pages and
    //! commit, the live record's read, apply and flush. It can refuse a newer
    //! field (an older firmware) and logs the subs in order.
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::time::Duration;

    use super::*;
    use crate::hid::exchange::Sent;

    pub struct Board {
        pub g: Geometry,
        pub block: RefCell<Vec<u8>>,
        pub live: RefCell<[u8; REC]>,
        pub flushed: Cell<bool>,
        /// A field this firmware doesn't know: (byte, bits), refused as invalid.
        pub refuses: Cell<Option<(usize, u8)>>,
        pub staged: RefCell<Option<(u8, Vec<u8>)>>,
        pub log: RefCell<Vec<u8>>,
        /// Each commit's side byte (`[7]`).
        pub commit_sides: RefCell<Vec<u8>>,
        /// A flip, after a commit naming the side the switch isn't on: the
        /// sub 7 polls it stays pending (`u32::MAX`: never done), and whether
        /// its write fails.
        pub flip_polls: Cell<u32>,
        pub flip_fails: Cell<bool>,
        pub pending: Cell<u32>,
        failed: Cell<bool>,
        /// A sub this board answers "unhandled", as if its firmware lacked it.
        pub unhandled_sub: Cell<Option<u8>>,
        /// A sub this board acts on and never answers (a lost reply).
        pub unanswered_sub: Cell<Option<u8>>,
        queue: RefCell<VecDeque<Vec<u8>>>,
    }

    impl Board {
        pub fn new(g: Geometry) -> Board {
            let mut live = [0u8; REC];
            live[0] = 1;
            live[26] = crc8(&live[1..26]);
            let mut block = vec![0u8; g.size()];
            block[0] = g.magic;
            block[1] = 0xFF; // no active slot, in either encoding
            Board {
                g,
                block: RefCell::new(block),
                live: RefCell::new(live),
                flushed: Cell::new(false),
                refuses: Cell::new(None),
                staged: RefCell::new(None),
                log: RefCell::new(Vec::new()),
                commit_sides: RefCell::new(Vec::new()),
                flip_polls: Cell::new(1),
                flip_fails: Cell::new(false),
                pending: Cell::new(0),
                failed: Cell::new(false),
                unhandled_sub: Cell::new(None),
                unanswered_sub: Cell::new(None),
                queue: RefCell::new(VecDeque::new()),
            }
        }

        fn knows(&self, r: &[u8]) -> bool {
            !matches!(self.refuses.get(), Some((at, bits)) if r[0] != 0 && r[at] & bits != 0)
        }

        fn answer(&self, req: &[u8]) -> Vec<u8> {
            let mut r = req[..REPORT_LEN].to_vec();
            let sub = req[3];
            self.log.borrow_mut().push(sub);
            if self.unhandled_sub.get() == Some(sub) {
                r[0] = UNHANDLED;
                return r;
            }
            match sub {
                7 => {
                    r[4..11].copy_from_slice(&[
                        self.g.slots as u8,
                        REC as u8,
                        self.g.pages() as u8,
                        PAGE as u8,
                        self.g.magic,
                        Side::byte(self.g.side),
                        (if self.g.takes_side { 0x80 } else { 0 })
                            | (if self.pending.get() > 0 { FLAG_FLIP_PENDING } else { 0 })
                            | (if self.failed.get() { FLAG_FLIP_FAILED } else { 0 }),
                    ]);
                    let p = self.pending.get();
                    if p > 0 && p != u32::MAX {
                        self.pending.set(p - 1);
                    }
                }
                0 => {
                    let p = usize::from(req[4]);
                    let b = self.block.borrow();
                    let n = PAGE.min(b.len() - p * PAGE);
                    r[5] = ST_OK;
                    r[6..6 + n].copy_from_slice(&b[p * PAGE..p * PAGE + n]);
                }
                1 => {
                    *self.staged.borrow_mut() = Some((req[5], vec![0u8; self.g.size()]));
                    self.block.borrow_mut()[0] = 0; // the magic cleared
                    r[6] = ST_OK;
                }
                2 => {
                    let p = usize::from(req[4]);
                    let mut st = self.staged.borrow_mut();
                    let (t, buf) = st.as_mut().unwrap();
                    assert_eq!(*t, req[5], "the page's token");
                    let n = PAGE.min(buf.len() - p * PAGE);
                    buf[p * PAGE..p * PAGE + n].copy_from_slice(&req[6..6 + n]);
                    r[6] = ST_OK;
                }
                3 => {
                    let (_, buf) = self.staged.borrow_mut().take().unwrap();
                    let ok = (0..self.g.slots).all(|s| self.knows(&buf[2 + s * REC..2 + (s + 1) * REC]));
                    if ok {
                        *self.block.borrow_mut() = buf;
                        r[6] = ST_OK;
                        let side = req[7];
                        self.commit_sides.borrow_mut().push(side);
                        if self.g.takes_side && side != 0 && side != Side::byte(self.g.side) {
                            // The flip: the live settings kept as the side
                            // the commit named, in the last record.
                            if self.flip_fails.get() {
                                self.failed.set(true);
                            } else {
                                self.pending.set(self.flip_polls.get());
                                let mut last = *self.live.borrow();
                                last[0] = PS_LAST | (side - 1);
                                last[26] = crc8(&last[1..26]);
                                self.block.borrow_mut()[2 + LAST * REC..2 + (LAST + 1) * REC].copy_from_slice(&last);
                            }
                        }
                    } else {
                        r[6] = ST_INVALID;
                    }
                }
                4 => {
                    r[4..4 + REC].copy_from_slice(&*self.live.borrow());
                    r[31] = ST_OK;
                }
                5 => {
                    let mut l = [0u8; REC];
                    l.copy_from_slice(&req[4..4 + REC]);
                    if self.knows(&l) && rec_ok(&l) {
                        *self.live.borrow_mut() = l;
                        self.flushed.set(false);
                        r[31] = ST_OK;
                    } else {
                        r[31] = ST_INVALID;
                    }
                }
                6 => {
                    self.flushed.set(true);
                    r[4] = ST_OK;
                }
                _ => r[0] = UNHANDLED,
            }
            r
        }
    }

    impl Wire for Board {
        fn write_report(&self, data: &[u8], _: Duration) -> Result<Sent, HidError> {
            let mut out = vec![0u8];
            out.extend(self.answer(&data[1..]));
            if self.unanswered_sub.get() != Some(data[4]) {
                self.queue.borrow_mut().push_back(out);
            }
            Ok(Sent::Yes)
        }
        fn read_report(&self, _: Duration) -> Result<Option<Vec<u8>>, HidError> {
            Ok(self.queue.borrow_mut().pop_front())
        }
    }
}

#[cfg(test)]
mod restore_tests {
    use super::board::Board;
    use super::*;
    use crate::hid::exchange::Sent;

    fn live_with(clock: u8) -> [u8; REC] {
        let mut l = [0u8; REC];
        l[0] = 1;
        l[1] = 0xBF;
        l[PR_CLOCK] = clock;
        l[26] = crc8(&l[1..26]);
        l
    }

    fn backup_from(board: &Board) -> Profiles {
        snapshot(board).unwrap()
    }

    fn with_profiles(g: Geometry, clock: u8) -> Board {
        let b = Board::new(g);
        {
            let mut blk = b.block.borrow_mut();
            blk[1] = 0x00; // slot 1, on both sides when paired
            for s in [0usize, 2] {
                let o = 2 + s * REC;
                blk[o] = 1;
                blk[o + PR_CLOCK] = clock;
                blk[o + 26] = crc8(&blk[o + 1..o + 26]);
            }
        }
        *b.live.borrow_mut() = live_with(clock);
        b
    }

    fn v4() -> Geometry {
        Geometry { slots: 8, magic: MAGIC_V4, side: Some(Side::Mac), takes_side: false }
    }

    #[test]
    fn a_restore_stages_the_pages_then_applies_and_flushes_then_commits() {
        let src = with_profiles(v4(), 0x0A);
        let backup = backup_from(&src);
        let dst = Board::new(v4());
        let mut notes = Vec::new();
        assert_eq!(restore(&dst, &backup, &mut notes).unwrap(), Restored::All);
        assert_eq!(*dst.block.borrow(), normalized(&backup.block));
        assert_eq!(*dst.live.borrow(), backup.live);
        assert!(dst.flushed.get());
        // The order: geometry, begin, pages, apply, flush, the live read-back,
        // then the commit, then the block's read-back.
        let log = dst.log.borrow().clone();
        let pos = |sub: u8| log.iter().position(|&s| s == sub).unwrap();
        assert!(pos(1) < pos(2) && pos(2) < pos(5), "the pages staged before the live settings: {log:?}");
        assert!(pos(5) < pos(6) && pos(6) < pos(3), "applied and flushed before the commit: {log:?}");
        assert!(log.iter().rposition(|&s| s == 4).unwrap() < pos(3), "the live settings read back before the commit");
    }

    #[test]
    fn an_older_firmware_takes_the_settings_without_music() {
        let src = with_profiles(v4(), 0x0A); // Remaining
        let backup = backup_from(&src);
        let dst = Board::new(v4());
        dst.refuses.set(Some((PR_CLOCK, CK_MUSIC)));
        let mut notes = Vec::new();
        assert_eq!(restore(&dst, &backup, &mut notes).unwrap(), Restored::All);
        assert_eq!(dst.live.borrow()[PR_CLOCK], 0x02, "the live record as Elapsed, its clock kept");
        assert_eq!(dst.block.borrow()[2 + PR_CLOCK], 0x02, "the profiles too");
        assert!(notes.iter().any(|n| n.contains("Music")), "{notes:?}");
    }

    #[test]
    fn profiles_that_cant_be_restored_leave_the_live_settings_restored() {
        let src = with_profiles(v4(), 0x02);
        let mut backup = backup_from(&src);
        backup.block[2 + 2 * REC + 5] ^= 1; // a damaged record
        let dst = Board::new(v4());
        let mut notes = Vec::new();
        match restore(&dst, &backup, &mut notes).unwrap() {
            Restored::LiveOnly(why) => assert!(why.contains("damaged"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(*dst.live.borrow(), backup.live);
        assert!(!dst.log.borrow().contains(&3), "nothing committed");
    }

    fn taking_side(side: Side) -> Board {
        Board::new(Geometry { slots: 8, magic: MAGIC_V4, side: Some(side), takes_side: true })
    }

    #[test]
    fn the_commit_names_the_backups_side_and_a_flip_is_confirmed() {
        let backup = backup_from(&with_profiles(v4(), 0x02)); // taken on the Mac side
        // The board on the same side: the commit names it, nothing flips.
        let dst = taking_side(Side::Mac);
        let mut notes = Vec::new();
        assert_eq!(restore(&dst, &backup, &mut notes).unwrap(), Restored::All);
        assert_eq!(*dst.commit_sides.borrow(), [2]);
        // The switch on Windows: the board flips after the commit, and the
        // profiles are compared without the last record it rewrote.
        let dst = taking_side(Side::Windows);
        dst.flip_polls.set(3);
        let mut notes = Vec::new();
        assert_eq!(restore(&dst, &backup, &mut notes).unwrap(), Restored::All);
        assert!(notes.iter().any(|n| n.contains("flipped to the windows side")), "{notes:?}");
    }

    #[test]
    fn a_failure_after_the_live_settings_landed_says_they_landed() {
        let backup = backup_from(&with_profiles(v4(), 0x02));
        // The flip's write failed.
        let dst = taking_side(Side::Windows);
        dst.flip_fails.set(true);
        let mut notes = Vec::new();
        match restore(&dst, &backup, &mut notes).unwrap() {
            Restored::LiveOnly(why) => assert!(why.contains("flip failed") && why.contains("landed"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(*dst.live.borrow(), backup.live);
        // The commit unanswered.
        let dst = Board::new(v4());
        dst.unhandled_sub.set(Some(3));
        match restore(&dst, &backup, &mut notes).unwrap() {
            Restored::LiveOnly(why) => assert!(why.contains("landed"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(*dst.live.borrow(), backup.live);
    }

    #[test]
    fn a_lost_reply_to_the_apply_is_uncertain_not_a_failure() {
        let backup = backup_from(&with_profiles(v4(), 0x02));
        let dst = Board::new(v4());
        dst.unanswered_sub.set(Some(5));
        let mut notes = Vec::new();
        match restore(&dst, &backup, &mut notes) {
            Ok(Restored::Uncertain(why)) => assert!(why.contains("may have landed"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert!(!dst.log.borrow().contains(&3), "nothing committed after");
    }

    #[test]
    fn an_acknowledged_apply_whose_flush_fails_is_uncertain() {
        let backup = backup_from(&with_profiles(v4(), 0x02));
        for (name, board) in [("unanswered", 1u8), ("unhandled", 2)] {
            let dst = Board::new(v4());
            if board == 1 {
                dst.unanswered_sub.set(Some(6));
            } else {
                dst.unhandled_sub.set(Some(6));
            }
            let mut notes = Vec::new();
            match restore(&dst, &backup, &mut notes) {
                Ok(Restored::Uncertain(why)) => assert!(why.contains("applied"), "{name}: {why}"),
                other => panic!("{name}: {other:?}"),
            }
            assert_eq!(*dst.live.borrow(), backup.live, "{name}: the apply landed");
        }
    }

    #[test]
    fn a_write_error_on_the_apply_is_uncertain() {
        struct Failing(Board);
        impl Wire for Failing {
            fn write_report(&self, data: &[u8], t: Duration) -> Result<Sent, HidError> {
                if data[4] == 5 {
                    let _ = self.0.write_report(data, t); // it went out, and then the completion failed
                    self.0.read_report(t).ok();
                    return Err(HidError::Stuck);
                }
                self.0.write_report(data, t)
            }
            fn read_report(&self, t: Duration) -> Result<Option<Vec<u8>>, HidError> {
                self.0.read_report(t)
            }
        }
        let backup = backup_from(&with_profiles(v4(), 0x02));
        let dst = Failing(Board::new(v4()));
        let mut notes = Vec::new();
        assert!(matches!(restore(&dst, &backup, &mut notes), Ok(Restored::Uncertain(_))));
        assert_eq!(*dst.0.live.borrow(), backup.live, "it did land");
    }

    #[test]
    fn an_apply_never_sent_is_a_plain_failure() {
        let backup = backup_from(&with_profiles(v4(), 0x02));
        let dst = Board::new(v4());
        dst.unhandled_sub.set(Some(5)); // refused outright: nothing applied
        let mut notes = Vec::new();
        assert!(matches!(restore(&dst, &backup, &mut notes), Err(ProfilesError::Unhandled)));
    }

    #[test]
    fn a_flip_that_never_ends_is_reported_not_waited_on() {
        let backup = backup_from(&with_profiles(v4(), 0x02));
        let dst = taking_side(Side::Windows);
        dst.flip_polls.set(u32::MAX);
        let mut notes = Vec::new();
        match restore(&dst, &backup, &mut notes).unwrap() {
            Restored::LiveOnly(why) => assert!(why.contains("didn't finish its flip"), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_snapshot_is_consistent_or_refused() {
        // Mid-flip at the start.
        let b = taking_side(Side::Windows);
        b.flip_polls.set(u32::MAX);
        b.pending.set(u32::MAX);
        assert!(matches!(snapshot(&b), Err(ProfilesError::Refused(w)) if w.contains("mid-flip")));
        // Geometry and pages answered, the live read "unhandled": a
        // contradiction, never a firmware before profiles.
        let b = with_profiles(v4(), 0x02);
        b.unhandled_sub.set(Some(4));
        assert!(matches!(snapshot(&b), Err(ProfilesError::Refused(_))));
        // Records with no header.
        let b = with_profiles(v4(), 0x02);
        b.block.borrow_mut()[0] = 0;
        assert!(matches!(snapshot(&b), Err(ProfilesError::Refused(w)) if w.contains("no header")));
        // A four-slot header on an eight-slot board.
        let b = with_profiles(v4(), 0x02);
        b.block.borrow_mut()[0] = MAGIC_V1;
        assert!(matches!(snapshot(&b), Err(ProfilesError::Refused(w)) if w.contains("header 0xA1")));
        // The geometry answered, the first page "unhandled": a contradiction,
        // never a firmware before profiles.
        let b = with_profiles(v4(), 0x02);
        b.unhandled_sub.set(Some(0));
        assert!(matches!(snapshot(&b), Err(ProfilesError::Refused(_))));
    }

    #[test]
    fn a_firmware_without_hc_profiles_says_so() {
        /// A firmware before profiles: every request answered "unhandled",
        /// its header kept, as QMK's VIA dispatcher does.
        struct Old(std::cell::RefCell<Option<Vec<u8>>>);
        impl Wire for Old {
            fn write_report(&self, data: &[u8], _: std::time::Duration) -> Result<crate::hid::exchange::Sent, HidError> {
                let mut r = data.to_vec();
                r[1] = UNHANDLED;
                *self.0.borrow_mut() = Some(r);
                Ok(crate::hid::exchange::Sent::Yes)
            }
            fn read_report(&self, _: std::time::Duration) -> Result<Option<Vec<u8>>, HidError> {
                Ok(self.0.borrow_mut().take())
            }
        }
        let old = Old(std::cell::RefCell::new(None));
        // Sub 7 unhandled reads as P5a's four slots; sub 0 unhandled is the
        // firmware before profiles.
        assert_eq!(geometry(&old).unwrap(), Geometry::new(4, MAGIC_V1));
        assert!(matches!(read_block(&old, &Geometry::new(4, MAGIC_V1)), Err(ProfilesError::Unhandled)));
    }
}
