//! `ak820 radio anchor N`: the dongle path's clock latency, measured
//! (`plans/RADIO-CLOCK-PLAN.md`, A6). Shared by the platforms' CLIs, which
//! bring their own handles: the board over USB for the readback (HC_DEVHOOK
//! op 17 sub 9, a dev build) and the dongle.
//!
//! The lock-light anchor's method (`history/lockchan-clock-latency-mac-20261021/`):
//! for each sample one [`Link::clock`] with the production builder's body,
//! its month set to 0 so the board rejects it and no sample touches the
//! clock; the body's build instant, the board's reservation (`r81_clock_rx_ms`)
//! read back, kept only when the frame count advanced by exactly one; the
//! board's ms mapped onto this process's clock through the tightest of 40
//! sub-9 round trips at the start and at the end (the offset and the drift).
//! `L` is the board's reservation minus the build instant: what a frame's
//! body must add to the wall clock at its build.

use std::time::{Duration, Instant};

use super::link::{ClockResult, Failure, Link, SystemClock, QUIET};
use crate::clock::host::LocalTime;
use crate::hid::exchange::Wire;
use crate::lockchan::clock as clk;

/// One sub-9 read: the host's midpoint of the exchange, its round trip, and
/// the page (the frames dispatched, the last one's anchor, the board's ms
/// at the read, the frames refused as late).
#[derive(Debug, Clone, Copy)]
pub struct Page9 {
    pub at: Instant,
    pub rtt: Duration,
    pub frames: u32,
    pub anchor_ms: u32,
    pub board_ms: u32,
    pub late: u32,
}

/// The devhook request a CLI sends for a [`Page9`]: op 17, sub 9.
pub const OP: [u8; 2] = [17, 9];

/// The page from the devhook reply (`[0x07, 0x13, 0x76, 17, 9, ...]`), or
/// why not: a build without the radio clock answers otherwise.
pub fn parse9(rep: &[u8; 32], at: Instant, rtt: Duration) -> Result<Page9, String> {
    if rep[0] == 0xFF || rep[3] != OP[0] || rep[4] != OP[1] {
        return Err(format!("devhook op 17 sub 9 not answered as itself ({:02X?}): a dev build with the radio clock?", &rep[..5]));
    }
    let le = |i: usize| u32::from_le_bytes([rep[i], rep[i + 1], rep[i + 2], rep[i + 3]]);
    Ok(Page9 { at, rtt, frames: le(5), anchor_ms: le(9), board_ms: le(13), late: le(17) })
}

/// The measurement. `read9`: one sub-9 read over USB. `out`: the report's
/// lines.
pub fn measure<W: Wire>(
    n: u32,
    read9: &mut dyn FnMut() -> Result<Page9, String>,
    radio: &W,
    wall_ms_at: &dyn Fn(Instant) -> Option<i64>,
    local: &dyn Fn(i64) -> Option<LocalTime>,
    out: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let best = |read9: &mut dyn FnMut() -> Result<Page9, String>| -> Result<Page9, String> {
        let mut b: Option<Page9> = None;
        for _ in 0..40 {
            let p = read9()?;
            if b.is_none_or(|x| p.rtt < x.rtt) {
                b = Some(p);
            }
        }
        Ok(b.expect("40 reads"))
    };

    // A session as the daemon starts one: its quiet, then the probe.
    let seed = Instant::now().elapsed().as_nanos() as u64 ^ u64::from(std::process::id());
    let mut link = Link::new(Instant::now(), seed | 1);
    std::thread::sleep(QUIET + Duration::from_millis(100));
    let mut probed = Err(Failure::Unknown);
    for _ in 0..3 {
        probed = link.probe(radio, &SystemClock);
        if probed.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1200));
    }
    probed.map_err(|f| format!("the board did not answer the radio's probe ({f}): the slider on 2.4G, the dongle in?"))?;

    let first = best(read9)?;
    let mut samples: Vec<(Instant, u32)> = Vec::new();
    let (mut lost, mut late, mut wrote_ms) = (0u32, 0u32, Vec::new());
    for i in 0..n {
        let before = read9()?;
        let r = link.clock(radio, &SystemClock, |anchor| {
            let b = clk::body(wall_ms_at, local, anchor, 0, false, None, None).ok()?;
            let mut bytes: [u8; 12] = b.bytes.as_slice().try_into().ok()?;
            bytes[1] = 0; // month 0: rejected, so no sample sets the clock
            Some(bytes)
        });
        std::thread::sleep(Duration::from_millis(400));
        let after = read9()?;
        match r {
            Ok(sent) if after.frames == before.frames.wrapping_add(1) => {
                wrote_ms.push(sent.written.saturating_duration_since(sent.built).as_secs_f64() * 1e3);
                if after.late != before.late {
                    late += 1;
                    out(&format!("{i:3}: refused as late (it may have waited in the board's queue): not counted"));
                } else {
                    if sent.result != ClockResult::Rejected {
                        out(&format!("{i:3}: answered {:?}, not Rejected: the body was taken?", sent.result));
                    }
                    samples.push((sent.built, after.anchor_ms));
                }
            }
            other => {
                lost += 1;
                let why = match other {
                    Ok(s) => format!("answered {:?} but the count went {} -> {}", s.result, before.frames, after.frames),
                    Err(f) => f.to_string(),
                };
                out(&format!("{i:3}: lost ({why})"));
            }
        }
    }
    let last = best(read9)?;

    // Host instants onto board ms, linear between the two tight pairs.
    let rate = last.board_ms.wrapping_sub(first.board_ms) as f64 / last.at.duration_since(first.at).as_secs_f64();
    let lat: Vec<f64> = samples
        .iter()
        .map(|&(at, a)| a.wrapping_sub(first.board_ms) as i32 as f64 - at.duration_since(first.at).as_secs_f64() * rate)
        .collect();
    out(&format!("samples {n}, kept {}, lost {lost}, refused as late {late}; board ms per host s {rate:.3}", lat.len()));
    out(&format!(
        "mapping rtt ms     {:.2} at the start, {:.2} at the end",
        first.rtt.as_secs_f64() * 1e3,
        last.rtt.as_secs_f64() * 1e3
    ));
    if lat.is_empty() {
        return Err("no sample kept".into());
    }
    let stats = |v: &[f64]| -> String {
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
        let mut s = v.to_vec();
        s.sort_by(f64::total_cmp);
        let pct = |p: f64| s[((s.len() - 1) as f64 * p).round() as usize];
        format!(
            "mean {mean:.1}, sd {sd:.1}, min {:.1}, p10 {:.1}, median {:.1}, p90 {:.1}, max {:.1}",
            s[0],
            pct(0.1),
            pct(0.5),
            pct(0.9),
            s[s.len() - 1]
        )
    };
    out(&format!("L = board reservation minus host build, ms: {}", stats(&lat)));
    out(&format!("build to write completion, ms: {}", stats(&wrote_ms)));
    let each: Vec<String> = lat.iter().map(|x| format!("{x:.1}")).collect();
    out(&format!("each               {}", each.join(" ")));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_read_as_the_firmware_lays_it_out() {
        let mut rep = [0u8; 32];
        rep[..5].copy_from_slice(&[0x07, 0x13, 0x76, 17, 9]);
        rep[5..9].copy_from_slice(&3u32.to_le_bytes());
        rep[9..13].copy_from_slice(&1000u32.to_le_bytes());
        rep[13..17].copy_from_slice(&1010u32.to_le_bytes());
        rep[17..21].copy_from_slice(&1u32.to_le_bytes());
        let t = Instant::now();
        let p = parse9(&rep, t, Duration::from_millis(2)).unwrap();
        assert_eq!((p.frames, p.anchor_ms, p.board_ms, p.late), (3, 1000, 1010, 1));
        rep[4] = 3;
        assert!(parse9(&rep, t, Duration::ZERO).is_err(), "sub 3 clears counters: never mistaken for 9");
        rep[0] = 0xFF;
        assert!(parse9(&rep, t, Duration::ZERO).is_err());
    }
}
