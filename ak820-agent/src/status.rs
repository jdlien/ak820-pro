//! The daemon's status file: what it last did, for a reader who can see only
//! that the task is "Running".
//!
//! The backlog records thirteen minutes of missed clock syncs on 2026-09-05
//! during which the Scheduled Task reported Running throughout. Liveness is
//! not health. So the daemon writes this small file atomically every cycle
//! — `key=value` lines, nothing to parse but `=` — and `ak820 status` prints
//! it next to the tasks' states. If the daemon dies, `updated` stops moving,
//! which is the whole point.

use std::path::{Path, PathBuf};

/// One cycle's worth of "what am I doing".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub version: String,
    /// This process: with `updated`, what tells a live daemon from a stale
    /// file a dead one left (the Windows installer plan's review).
    pub pid: u32,
    /// This process's creation time as the OS keeps it (Windows: a FILETIME):
    /// with `pid`, the process that wrote this file and no later one given
    /// the same pid (codex, the Windows app's second verify, 2).
    pub pid_created: Option<u64>,
    pub started: String,
    pub updated: String,
    /// When `board` last changed (USB presence came or went), so a reader can
    /// tell a health sample (`health_read_at`) taken from the board now
    /// present from one an earlier board left.
    pub board_changed_at: Option<String>,
    /// Who installed and runs this daemon: `app` (AK820 Agent's own job) or
    /// `cli` (`ak820 install`). Absent where the platform doesn't say.
    pub managed: Option<String>,
    /// The presence state machine's current state, as a word.
    pub board: String,
    pub media_last_push: Option<String>,
    pub media_last_text: Option<String>,
    pub media_last_error: Option<String>,
    pub smtc_polls: u64,
    pub smtc_failures: u64,
    pub smtc_last_error: Option<String>,
    /// Seconds since the media snapshot last refreshed; absent before the
    /// first successful poll. Large while `smtc_last_error` is set.
    pub smtc_stale_s: Option<u64>,
    /// Reports that arrived on our handle **while a request was waiting** and
    /// answered someone else — the only direct evidence of another process
    /// talking to the board. Stale reports queued before we asked are not
    /// counted: they are ours from an earlier request as often as not.
    pub foreign_reports: u64,
    /// The clock loop's state, when the daemon runs it (`--clock`).
    pub clock: Option<ClockStatus>,
    /// The firmware's own health counters, read every few minutes: whether
    /// the board is stalling, from the board's point of view.
    pub health: Option<HealthStatus>,
    /// What carried the last media tick: `usb`, `radio`, or `none`. Kept
    /// apart from `board`, which is USB presence alone (raw81 daemon plan,
    /// R2-7).
    pub transport: String,
    /// The 2.4G radio's side, with `--radio`.
    pub radio: Option<RadioStatus>,
    /// The lock-LED channel's side, with `--lockchan`.
    pub lockchan: Option<LockchanStatus>,
    /// Whether this process holds Input Monitoring (macOS's ListenEvent), the
    /// lock-light channel's precondition: `granted`, `denied` or `unknown`
    /// (never asked). Absent without `--lockchan` and off macOS. AK820
    /// Agent.app shows it; the daemon never asks for it (`plans/MAC-APP-PLAN.md`).
    pub input_monitoring: Option<String>,
    /// A firmware update the app asked for (macOS): which, where it stands,
    /// and whether it runs now. While it runs, the app doesn't repair,
    /// restart or unregister this agent (`plans/FIRMWARE-UPDATE-PLAN.md`).
    pub firmware: Option<FirmwareStatus>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirmwareStatus {
    pub id: String,
    /// The journal's phase, as a word (`txn::phase_name`).
    pub phase: String,
    /// The last progress line.
    pub progress: String,
    pub active: bool,
}

/// The lock-LED channel for the status file (`crate::lockchan::sender`).
/// "Sent" is what the host wrote; nothing acknowledges, so never "shown".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockchanStatus {
    /// `off`, `idle`, `absent`, `sending`, `locks unknown`, `held` (the
    /// input idle, `HOLD_IDLE`).
    pub state: String,
    pub granted: bool,
    pub frames: u64,
    pub retries: u64,
    pub failures: u64,
    pub writes: u64,
    pub restore_pending: bool,
    pub last_sent: Option<String>,
    pub last_error: Option<String>,
    /// Clock frames (type 4) sent whole, the last one's age, and why none
    /// go when the daemon owns the clock but cannot send them.
    pub clock_frames: u64,
    pub clock_last: Option<String>,
    pub clock_off: Option<String>,
}

/// The radio's state for the status file (`crate::radio`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RadioStatus {
    /// `off`, `absent`, `contended`, `quiet`, `qualified`, `silent`, `busy`,
    /// `refused`, `unresponsive`, `abandoned`, `lock error`, `held` (no input
    /// on this machine for `HOLD_IDLE`).
    pub state: String,
    pub session: Option<u8>,
    /// Has the board answered this session's probe since the last failure
    /// that could have changed it?
    pub qualified: bool,
    pub sessions: u64,
    pub pushes: u64,
    pub failures: u64,
    /// Of the failures: the board ran a command and its reply was lost.
    pub incomplete: u64,
    /// Of the failures: no answer (the board may not have run it).
    pub silent: u64,
    pub last_push: Option<String>,
    pub last_error: Option<String>,
    pub last_error_at: Option<String>,
    /// The clock over the radio, when this daemon sends it
    /// (`plans/RADIO-CLOCK-PLAN.md`).
    pub clock: Option<RadioClockStatus>,
}

/// The radio's clock frames: what went and what the board did with them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RadioClockStatus {
    /// The dongle path's latency constant the frames carry.
    pub latency_ms: i32,
    /// Frames the board answered (or ran, its reply lost).
    pub frames: u64,
    pub applied: u64,
    pub last: Option<String>,
    /// The last confirmed application's offset before the set (target minus
    /// board, ms), and when: a correction, not a residual.
    pub correction_ms: Option<i16>,
    pub correction_at: Option<String>,
    /// Why no frames go this session.
    pub off: Option<String>,
}

/// Health pages 1 and 2, the counters that decide "is the firmware even
/// involved" — `Fn`+`D` on the LCD, `ak820 health` at the terminal, and here
/// so the takeover gate can compare stalls before and after the daemon took
/// the clock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HealthStatus {
    pub read_at: String,
    pub version: u8,
    pub loop_gap_max_ms: u32,
    pub loop_gap_max_mark: String,
    /// Stalls of 25 ms or more — the threshold below which a press cannot be
    /// lost. Must be 0 on everyday firmware.
    pub count_ge_25ms: u32,
    pub count_ge_25ms_nonflash: u16,
    pub count_ge_10ms: u32,
    pub blit_timeouts: u32,
    pub tx_timeouts: u32,
    pub wdt_consecutive_resets: u8,
    pub crash: Option<crate::health::CrashRecord>,
    /// A page-5 record format this agent cannot read; the rest of the sample
    /// is kept.
    pub crash_format_unsupported: Option<u8>,
    /// Page 6 (health v7): uptime, build token, stack watermarks, the blit
    /// breakdown. For the health history; not in the status file.
    pub vitals: Option<crate::health::Page6>,
    // Already on the wire in pages 1 and 2; kept for the health history
    // (history.rs), not rendered into the status file.
    pub tx_sent: u32,
    pub tx_drops: u32,
    pub rx_malformed: u32,
    pub scan_rate: u16,
    pub wdt_flags: u8,
    pub passes: u32,
    pub flash_writes: u32,
    pub flash_gap_max_ms: u16,
    pub blit_gap_max_ms: u16,
    pub i2c_gap_max_ms: u16,
    pub key_presses: u16,
}

impl HealthStatus {
    /// The page-5 record as one line, or why it could not be read; `None`
    /// below health v6, where there is no record to report.
    pub fn record_summary(&self) -> Option<String> {
        match (&self.crash, self.crash_format_unsupported) {
            (Some(c), _) => Some(c.summary()),
            (None, Some(f)) => Some(format!("record format {f} not understood by this agent -- update it")),
            (None, None) => None,
        }
    }
}

/// What the clock loop last did — the readout the backlog asked for after
/// "Running" hid thirteen minutes of missed syncs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClockStatus {
    pub syncs: u64,
    pub failures: u64,
    pub last_sync: Option<String>,
    /// The last successful sync's residual, ms (the verify read after the
    /// set): how far off the board's clock was left. `last_line` is the last
    /// attempt, success or not.
    pub last_offset_ms: Option<String>,
    /// The log line of the last sync attempt, success or failure.
    pub last_line: Option<String>,
    pub interval_s: u64,
    /// The cache as last read: `lead_ms` to three decimals, and the bias.
    pub lead_ms: String,
    pub bias_ppm: Option<i32>,
    pub last_error: Option<String>,
}

/// The file's text. One value per line; an absent value is an absent line.
pub fn render(s: &Status) -> String {
    let mut out = String::new();
    let mut put = |k: &str, v: &str| {
        out.push_str(k);
        out.push('=');
        // a value with a newline would forge a line; flatten it
        out.push_str(&v.replace(['\r', '\n'], " "));
        out.push('\n');
    };
    put("version", &s.version);
    put("pid", &s.pid.to_string());
    if let Some(v) = s.pid_created {
        put("pid_created", &v.to_string());
    }
    if let Some(v) = &s.managed {
        put("managed", v);
    }
    put("started", &s.started);
    put("updated", &s.updated);
    put("board", &s.board);
    if let Some(v) = &s.board_changed_at {
        put("board_changed_at", v);
    }
    if let Some(v) = &s.media_last_push {
        put("media_last_push", v);
    }
    if let Some(v) = &s.media_last_text {
        put("media_last_text", v);
    }
    if let Some(v) = &s.media_last_error {
        put("media_last_error", v);
    }
    put("smtc_polls", &s.smtc_polls.to_string());
    put("smtc_failures", &s.smtc_failures.to_string());
    if let Some(v) = &s.smtc_last_error {
        put("smtc_last_error", v);
    }
    if let Some(v) = s.smtc_stale_s {
        put("smtc_stale_s", &v.to_string());
    }
    put("foreign_reports", &s.foreign_reports.to_string());
    if let Some(h) = &s.health {
        put("health_read_at", &h.read_at);
        put("health_version", &h.version.to_string());
        put("health_loop_gap_max_ms", &h.loop_gap_max_ms.to_string());
        put("health_loop_gap_max_mark", &h.loop_gap_max_mark);
        put("health_stall_ge_25ms", &h.count_ge_25ms.to_string());
        put("health_stall_ge_25ms_nonflash", &h.count_ge_25ms_nonflash.to_string());
        put("health_stall_ge_10ms", &h.count_ge_10ms.to_string());
        put("health_blit_timeouts", &h.blit_timeouts.to_string());
        put("health_tx_timeouts", &h.tx_timeouts.to_string());
        put("health_wdt_consecutive_resets", &h.wdt_consecutive_resets.to_string());
        if let Some(v) = h.record_summary() {
            put("health_watchdog_record", &v);
        }
        // Which firmware build answered (page 6, v7 and later): health is read
        // over USB only, at `health_read_at`. AK820 Agent.app's update guard
        // maps it to a release (`plans/MAC-APP-PLAN.md`).
        if let Some(v) = &h.vitals {
            put("health_build_token", &format!("0x{:08x}", v.build_token));
        }
    }
    if !s.transport.is_empty() {
        put("transport", &s.transport);
    }
    if let Some(r) = &s.radio {
        put("radio", &r.state);
        if let Some(v) = r.session {
            put("radio_session", &v.to_string());
        }
        put("radio_qualified", if r.qualified { "yes" } else { "no" });
        put("radio_sessions", &r.sessions.to_string());
        put("radio_pushes", &r.pushes.to_string());
        put("radio_failures", &r.failures.to_string());
        put("radio_incomplete", &r.incomplete.to_string());
        put("radio_silent", &r.silent.to_string());
        if let Some(v) = &r.last_push {
            put("radio_last_push", v);
        }
        if let Some(v) = &r.last_error {
            put("radio_last_error", v);
        }
        if let Some(v) = &r.last_error_at {
            put("radio_last_error_at", v);
        }
        if let Some(c) = &r.clock {
            put("radio_clock", c.off.as_deref().unwrap_or("on"));
            put("radio_clock_latency_ms", &c.latency_ms.to_string());
            put("radio_clock_frames", &c.frames.to_string());
            put("radio_clock_applied", &c.applied.to_string());
            if let Some(v) = &c.last {
                put("radio_clock_last", v);
            }
            if let Some(v) = c.correction_ms {
                put("radio_clock_correction_ms", &v.to_string());
            }
            if let Some(v) = &c.correction_at {
                put("radio_clock_correction_at", v);
            }
        }
    }
    if let Some(v) = &s.input_monitoring {
        put("input_monitoring", v);
    }
    if let Some(l) = &s.lockchan {
        put("lockchan", &l.state);
        put("lockchan_granted", if l.granted { "yes" } else { "no" });
        put("lockchan_frames_sent", &l.frames.to_string());
        put("lockchan_retries", &l.retries.to_string());
        put("lockchan_failures", &l.failures.to_string());
        put("lockchan_writes", &l.writes.to_string());
        if l.restore_pending {
            put("lockchan_restore_pending", "yes");
        }
        if let Some(v) = &l.last_sent {
            put("lockchan_last_sent", v);
        }
        if let Some(v) = &l.last_error {
            put("lockchan_last_error", v);
        }
        if l.clock_frames > 0 {
            put("lockchan_clock_frames", &l.clock_frames.to_string());
        }
        if let Some(v) = &l.clock_last {
            put("lockchan_clock_last", v);
        }
        if let Some(v) = &l.clock_off {
            put("lockchan_clock_off", v);
        }
    }
    match &s.clock {
        None => put("clock", "not this daemon (it runs without --clock)"),
        Some(c) => {
            put("clock", "this daemon");
            put("clock_syncs", &c.syncs.to_string());
            put("clock_failures", &c.failures.to_string());
            if let Some(v) = &c.last_sync {
                put("clock_last_sync", v);
            }
            if let Some(v) = &c.last_offset_ms {
                put("clock_last_offset_ms", v);
            }
            if let Some(v) = &c.last_line {
                put("clock_last_line", v);
            }
            put("clock_interval_s", &c.interval_s.to_string());
            put("clock_lead_ms", &c.lead_ms);
            put(
                "clock_bias_ppm",
                &c.bias_ppm.map_or("unknown".to_string(), |b| b.to_string()),
            );
            if let Some(v) = &c.last_error {
                put("clock_last_error", v);
            }
        }
    }
    if let Some(f) = &s.firmware {
        put("firmware_id", &f.id);
        put("firmware_phase", &f.phase);
        put("firmware_progress", &f.progress);
        put("firmware_active", if f.active { "true" } else { "false" });
    }
    out
}

/// Write atomically: a temporary beside it, then a rename, so a reader never
/// sees half a file.
pub fn write(path: &Path, s: &Status) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, render(s))?;
    std::fs::rename(&tmp, path)
}

/// The file as `(key, value)` pairs, in order. `None` if it is not there.
pub fn read(path: &Path) -> Option<Vec<(String, String)>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Status {
        Status {
            version: "ak820-agent 0.1.0 (v0.1.0)".into(),
            pid: 4242,
            pid_created: None,
            board_changed_at: None,
            managed: None,
            started: "2026-09-06 08:00:00".into(),
            updated: "2026-09-06 08:00:03".into(),
            board: "present".into(),
            media_last_push: Some("2026-09-06 08:00:03".into()),
            media_last_text: Some("play  Artist - Title".into()),
            media_last_error: None,
            smtc_polls: 2,
            smtc_failures: 0,
            smtc_last_error: None,
            smtc_stale_s: None,
            foreign_reports: 0,
            clock: None,
            health: None,
            transport: String::new(),
            radio: None,
            lockchan: None,
            input_monitoring: None,
            firmware: None,
        }
    }

    #[test]
    fn the_liveness_keys_render() {
        let mut s = sample();
        s.board_changed_at = Some("2026-09-06 07:59:58".into());
        s.managed = Some("app".into());
        s.clock = Some(ClockStatus { last_offset_ms: Some(format!("{:+.1}", -4.34)), ..ClockStatus::default() });
        let t = render(&s);
        assert!(t.starts_with("version=ak820-agent 0.1.0 (v0.1.0)\npid=4242\nmanaged=app\nstarted="), "{t}");
        assert!(t.contains("\nboard=present\nboard_changed_at=2026-09-06 07:59:58\n"), "{t}");
        assert!(t.contains("\nclock_last_offset_ms=-4.3\n"), "{t}");
        s.managed = None;
        s.board_changed_at = None;
        assert!(!render(&s).contains("managed") && !render(&s).contains("board_changed_at"));
    }

    #[test]
    fn input_monitoring_renders_only_when_known() {
        let mut s = sample();
        assert!(!render(&s).contains("input_monitoring"));
        s.input_monitoring = Some("granted".into());
        assert!(render(&s).contains("\ninput_monitoring=granted\n"), "{}", render(&s));
    }

    #[test]
    fn the_radio_renders_its_own_keys_and_the_transport() {
        let mut s = sample();
        assert!(!render(&s).contains("radio"), "absent without --radio");
        s.transport = "radio".into();
        s.radio = Some(RadioStatus {
            state: "qualified".into(),
            session: Some(0x42),
            qualified: true,
            sessions: 2,
            pushes: 7,
            failures: 1,
            incomplete: 1,
            silent: 0,
            last_push: Some("2026-10-19 23:40:00".into()),
            last_error: Some("the board ran it; the reply was lost".into()),
            last_error_at: Some("2026-10-19 23:39:57".into()),
            clock: None,
        });
        let text = render(&s);
        assert!(text.contains("transport=radio\nradio=qualified\nradio_session=66\nradio_qualified=yes\nradio_sessions=2\nradio_pushes=7\nradio_failures=1\nradio_incomplete=1\nradio_silent=0\nradio_last_push=2026-10-19 23:40:00\nradio_last_error=the board ran it; the reply was lost\nradio_last_error_at=2026-10-19 23:39:57\n"), "{text}");
        assert!(!text.contains("radio_clock"), "no clock lines without the radio's clock");
        // With the clock over the radio: its own keys, a correction only once
        // one was confirmed.
        s.radio.as_mut().unwrap().clock = Some(RadioClockStatus { latency_ms: 9, frames: 3, applied: 2, last: Some("2026-12-07 14:00:00".into()), correction_ms: Some(-12), correction_at: Some("2026-12-07 13:50:00".into()), off: None });
        let text = render(&s);
        assert!(text.contains("radio_last_error_at=2026-10-19 23:39:57\nradio_clock=on\nradio_clock_latency_ms=9\nradio_clock_frames=3\nradio_clock_applied=2\nradio_clock_last=2026-12-07 14:00:00\nradio_clock_correction_ms=-12\nradio_clock_correction_at=2026-12-07 13:50:00\n"), "{text}");
        s.radio.as_mut().unwrap().clock = Some(RadioClockStatus { off: Some("the keyboard's firmware doesn't take the clock over the dongle".into()), ..RadioClockStatus::default() });
        assert!(render(&s).contains("radio_clock=the keyboard's firmware doesn't take the clock over the dongle\n"));
    }

    #[test]
    fn the_health_counters_render_with_their_own_prefix() {
        let mut s = sample();
        s.smtc_stale_s = Some(4);
        s.health = Some(HealthStatus {
            read_at: "2026-09-06 08:05:00".into(),
            version: 5,
            loop_gap_max_ms: 105,
            loop_gap_max_mark: "unexplained".into(),
            count_ge_25ms: 12,
            count_ge_25ms_nonflash: 12,
            count_ge_10ms: 30,
            blit_timeouts: 0,
            tx_timeouts: 1,
            wdt_consecutive_resets: 0,
            crash: None,
            // History-only fields: set, and still absent from the status file.
            scan_rate: 326,
            key_presses: 540,
            ..HealthStatus::default()
        });
        let text = render(&s);
        assert!(text.contains("smtc_stale_s=4\nforeign_reports=0\nhealth_read_at=2026-09-06 08:05:00\nhealth_version=5\nhealth_loop_gap_max_ms=105\nhealth_loop_gap_max_mark=unexplained\nhealth_stall_ge_25ms=12\nhealth_stall_ge_25ms_nonflash=12\nhealth_stall_ge_10ms=30\nhealth_blit_timeouts=0\nhealth_tx_timeouts=1\nhealth_wdt_consecutive_resets=0\nclock="), "{text}");
    }

    /// The build token, from page 6, closes the health block when the board
    /// sent one; a board before v7 sends none and the line is absent.
    #[test]
    fn the_build_token_renders_when_page_6_was_read() {
        let mut s = sample();
        s.health = Some(HealthStatus {
            read_at: "2026-12-07 10:30:00".into(),
            version: 9,
            vitals: Some(crate::health::Page6 { build_token: 0x8c6d_e7d9, ..crate::health::Page6::default() }),
            ..HealthStatus::default()
        });
        assert!(render(&s).contains("\nhealth_build_token=0x8c6de7d9\n"), "{}", render(&s));
        s.health.as_mut().unwrap().vitals = None;
        assert!(!render(&s).contains("health_build_token"));
    }

    #[test]
    fn renders_one_value_per_line_and_omits_absent_ones() {
        let text = render(&sample());
        assert_eq!(
            text,
            "version=ak820-agent 0.1.0 (v0.1.0)\npid=4242\nstarted=2026-09-06 08:00:00\nupdated=2026-09-06 08:00:03\nboard=present\nmedia_last_push=2026-09-06 08:00:03\nmedia_last_text=play  Artist - Title\nsmtc_polls=2\nsmtc_failures=0\nforeign_reports=0\nclock=not this daemon (it runs without --clock)\n"
        );
    }

    #[test]
    fn the_clock_loop_renders_its_own_keys() {
        let mut s = sample();
        s.clock = Some(ClockStatus {
            syncs: 3,
            failures: 1,
            last_sync: Some("2026-09-06 08:05:00".into()),
            last_offset_ms: None,
            last_line: Some("sync (periodic): clock set (sub-second): before +2.9 ms".into()),
            interval_s: 300,
            lead_ms: "2.654".into(),
            bias_ppm: Some(-6),
            last_error: None,
        });
        let text = render(&s);
        assert!(text.contains("clock=this daemon\nclock_syncs=3\nclock_failures=1\nclock_last_sync=2026-09-06 08:05:00\nclock_last_line=sync (periodic): clock set (sub-second): before +2.9 ms\nclock_interval_s=300\nclock_lead_ms=2.654\nclock_bias_ppm=-6\n"), "{text}");
    }

    #[test]
    fn a_newline_in_a_value_cannot_forge_a_line() {
        let mut s = sample();
        s.media_last_error = Some("two\nlines\r\n".into());
        let text = render(&s);
        assert!(text.contains("media_last_error=two lines  \n"));
        assert_eq!(text.lines().count(), 12);
    }

    #[test]
    fn writes_atomically_and_reads_back() {
        let dir = std::env::temp_dir().join(format!("ak820-agent-status-{}", std::process::id()));
        let path = dir.join("agent.status");
        write(&path, &sample()).unwrap();
        let pairs = read(&path).unwrap();
        assert_eq!(pairs[0], ("version".to_string(), "ak820-agent 0.1.0 (v0.1.0)".to_string()));
        assert_eq!(pairs.len(), 11);
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        assert!(!Path::new(&tmp).exists());
        assert_eq!(read(&dir.join("absent")), None);
    }
}
