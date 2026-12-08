//! VIA's own protocol, read and write: one correlated round trip.
//!
//! `hostagent/ak820keymap.py`'s `xfer`, ported. VIA echoes each request's
//! header (the command, then the offset and size, or the layer, index and
//! direction), so a reply must match the request's first four bytes, or all
//! of a shorter request. The command byte alone isn't enough: a `GET_BUFFER`
//! reply for another process's offset is also `0x12`, and Windows delivers
//! every input report to every open handle (CLAUDE.md). Anything else on the
//! handle is discarded and the wait goes on.

use std::time::{Duration, Instant};

use crate::hid::exchange::{drain_until, Queue, Sent, Wire};
use crate::hid::{Drained, Error, OsError};
use crate::proto::{self, REPORT_LEN, WIRE_LEN};

/// The longest a VIA request's payload can be: the report less its four-byte
/// header (`ak820keymap.py`'s `CHUNK` is this).
pub const CHUNK: usize = REPORT_LEN - 4;

/// The usual budget for one round trip (the Python's `overall_s` is 5 s; a
/// healthy board answers in a few milliseconds).
pub const BUDGET: Duration = Duration::from_secs(5);

/// `[report id 0, payload..., zero padding]`.
pub fn frame(payload: &[u8]) -> [u8; WIRE_LEN] {
    assert!(payload.len() <= REPORT_LEN, "a VIA request is at most {REPORT_LEN} bytes");
    let mut buf = [0u8; WIRE_LEN];
    buf[1..1 + payload.len()].copy_from_slice(payload);
    buf
}

/// Is `report` the answer to `payload`? Its first four bytes (or all of a
/// shorter payload) must echo the request's.
pub fn answers(report: &[u8], payload: &[u8]) -> bool {
    answers_on(report, payload, 4)
}

/// As [`answers`], on the first `key` bytes. VIA's custom values are keyed on
/// three (`ak820lighting.py`): the id, the channel and the value id, so a set
/// whose value the firmware clamped in its echo still matches.
pub fn answers_on(report: &[u8], payload: &[u8], key: usize) -> bool {
    let n = payload.len().min(key);
    report.len() >= n && report[..n] == payload[..n]
}

/// One request and its reply, correlated as above. The queue is drained
/// first and must be empty, as [`crate::hid::exchange::exchange`] requires:
/// a leftover report could answer this request perfectly.
pub fn xfer(wire: &impl Wire, payload: &[u8], budget: Duration) -> Result<[u8; REPORT_LEN], Error> {
    xfer_on(wire, payload, 4, budget)
}

/// As [`xfer`], the reply matched on its first `key` bytes ([`answers_on`]).
pub fn xfer_on(wire: &impl Wire, payload: &[u8], key: usize, budget: Duration) -> Result<[u8; REPORT_LEN], Error> {
    let deadline = Instant::now()
        .checked_add(budget)
        .ok_or(Error::Timeout { drained: Vec::new() })?;
    let (drained, queue) = drain_until(wire, deadline);
    match queue {
        Queue::Empty => {}
        Queue::Stuck => return Err(Error::Stuck),
        _ => return Err(Error::Dirty { queue, drained }),
    }
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Error::Timeout { drained });
    }
    if wire.write_report(&frame(payload), left.min(Duration::from_millis(1000)))? == Sent::TimedOut {
        // Cancelled before it left: nothing of ours is coming, and another
        // client's reply would match it (codex, F1's review, 8).
        return Err(timed_out());
    }

    let mut discarded: Vec<Drained> = drained;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Timeout { drained: discarded });
        }
        let Some(raw) = wire.read_report(left.min(Duration::from_millis(250)))? else {
            continue;
        };
        let report = match proto::normalize_input(&raw) {
            Ok(r) => r,
            Err(m) => {
                discarded.push(Drained::StaleUnreadable(m));
                continue;
            }
        };
        if answers_on(report, payload, key) {
            let mut out = [0u8; REPORT_LEN];
            out.copy_from_slice(&report[..REPORT_LEN]);
            return Ok(out);
        }
        discarded.push(Drained::Foreign(proto::Mismatch::NotOurs {
            header: [report[0], report[1], report[2]],
        }));
    }
}

/// A write cancelled before it left, as `exchange` reports one.
pub fn timed_out() -> Error {
    Error::Io { op: "write", source: OsError::new(0x800703E3_u32 as i32 as i64, "the write timed out and was cancelled before it left") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_must_echo_the_requests_header() {
        let req = [0x12, 0x00, 0x1C, 28];
        let mut ours = [0u8; REPORT_LEN];
        ours[..4].copy_from_slice(&req);
        assert!(answers(&ours, &req));
        // Another process's GET_BUFFER at another offset: same command byte.
        let mut theirs = ours;
        theirs[2] = 0x38;
        assert!(!answers(&theirs, &req));
        // A short request (GET_LAYER_COUNT) is matched on its own length.
        assert!(answers(&[0x11, 4, 0, 0], &[0x11]));
        assert!(!answers(&[0x07, 0x12, 0x04, 0], &[0x11]), "the daemon's text echo");
    }

    #[test]
    fn a_frame_carries_the_report_id_then_the_payload() {
        let f = frame(&[0x13, 0x00, 0x1C, 2, 0xAB, 0xCD]);
        assert_eq!(f.len(), WIRE_LEN);
        assert_eq!(&f[..7], &[0, 0x13, 0x00, 0x1C, 2, 0xAB, 0xCD]);
        assert!(f[7..].iter().all(|&b| b == 0));
    }
}
