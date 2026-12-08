//! What the window shows: the agent's status file read and turned into the
//! rows' texts, as the Mac app's `Model.swift` and `Status.swift` do, plus
//! what only Windows observes (the app task, the managed daemon, Repair).
//!
//! Each line says what it knows and how fresh (plans/WINDOWS-INSTALLER-PLAN.md,
//! "The window"): the daemon alive when the status file's `pid` is a process
//! of ours and `updated` is within a minute; the firmware only from a health
//! sample taken from the board on USB now.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use ak820_agent::platform::windows::lifecycle::Observed;

/// The agent's status file, read.
#[derive(Clone, Debug, Default)]
pub struct AgentStatus {
    pub values: HashMap<String, String>,
    pub modified: Option<SystemTime>,
}

pub fn status_path() -> PathBuf {
    ak820_agent::platform::windows::default_dir().join("ak820-agent.status")
}

pub fn log_path() -> PathBuf {
    ak820_agent::platform::windows::default_dir().join("ak820-agent.log")
}

impl AgentStatus {
    pub fn read() -> AgentStatus {
        let path = status_path();
        let values = ak820_agent::status::read(&path).unwrap_or_default().into_iter().collect();
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        AgentStatus { values, modified }
    }

    pub fn get(&self, k: &str) -> Option<&str> {
        self.values.get(k).map(String::as_str)
    }

    /// Written within the last minute by a daemon that is running now (the
    /// pid one of the managed daemons observed).
    pub fn fresh(&self, observed: &Observed) -> bool {
        let recent = self
            .modified
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(60));
        let pid_ok = self.get("pid").and_then(|p| p.parse::<u32>().ok()).is_some_and(|p| observed.daemons.contains(&p));
        recent && pid_ok
    }

    pub fn on_usb(&self) -> bool {
        self.get("board") == Some("present")
    }

    /// The firmware build token, only if read from the board on USB now (after
    /// the board last appeared), not left from an earlier board.
    pub fn current_build_token(&self) -> Option<&str> {
        if !self.on_usb() {
            return None;
        }
        let token = self.get("health_build_token")?;
        let read = self.get("health_read_at")?;
        if let Some(changed) = self.get("board_changed_at") {
            if read < changed {
                return None;
            }
        }
        // and a sample under ten minutes old (the plan's "The window")
        if age_s(read).is_none_or(|a| a > 600) {
            return None;
        }
        Some(token)
    }

    /// `media_last_text`: "play  Artist - Title", "pause Artist - Title" or
    /// "none". The agent writes the artist, then " - " (or the em dash the
    /// player gave), then the title.
    pub fn now_playing(&self) -> Option<(bool, String, String)> {
        let t = self.get("media_last_text")?;
        if t.starts_with("none") {
            return None;
        }
        let (playing, rest) = if let Some(r) = t.strip_prefix("play ") {
            (true, r)
        } else if let Some(r) = t.strip_prefix("pause ") {
            (false, r)
        } else {
            (false, t)
        };
        let rest = rest.trim();
        match rest.split_once(" - ") {
            Some((artist, title)) => Some((playing, title.trim().to_string(), artist.trim().to_string())),
            None => Some((playing, rest.to_string(), String::new())),
        }
    }

    /// The last successful sync's residual.
    pub fn clock_offset_ms(&self) -> Option<f64> {
        if let Some(v) = self.get("clock_last_offset_ms") {
            return v.parse().ok();
        }
        let line = self.get("clock_last_line")?;
        let i = line.find("after ")? + 6;
        let num: String = line[i..].chars().take_while(|c| "+-.0123456789".contains(*c)).collect();
        num.parse().ok()
    }
}

/// The firmware builds each release shipped, by token: the agent's
/// `firmware-releases.json`, compiled in.
pub fn release_of(token: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Build {
        tag: String,
        token: String,
    }
    #[derive(serde::Deserialize)]
    struct Table {
        builds: Vec<Build>,
    }
    static TABLE: std::sync::OnceLock<HashMap<String, String>> = std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| {
            serde_json::from_str::<Table>(include_str!("../../firmware-releases.json"))
                .map(|t| t.builds.into_iter().map(|b| (b.token.to_ascii_lowercase(), b.tag)).collect())
                .unwrap_or_default()
        })
        .get(&token.to_ascii_lowercase())
        .cloned()
}

/// Seconds since a status-file time, `None` when it doesn't parse.
pub fn age_s(t: &str) -> Option<i64> {
    Some((local_now() - parse_local(t)?).max(0))
}

/// Minutes ago, in words.
fn ago(t: &str) -> String {
    let Some(then) = parse_local(t) else { return String::new() };
    let now = local_now();
    let mins = (now - then).max(0) / 60;
    match mins {
        0 => "just now".into(),
        1 => "1 min ago".into(),
        m if m < 120 => format!("{m} min ago"),
        m => format!("{} h ago", m / 60),
    }
}

/// "YYYY-MM-DD HH:MM:SS" as seconds since an arbitrary epoch (only
/// differences are used).
fn parse_local(t: &str) -> Option<i64> {
    let b = t.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    // days from civil (Howard Hinnant)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + mi * 60 + s)
}

fn local_now() -> i64 {
    let unix = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    // local time, as the agent writes its stamps (codex, the code's review, 15:
    // utc_local is UTC's fields, six hours off on gremlin)
    use ak820_agent::clock::host::Host;
    let lt = ak820_agent::platform::windows::SystemHost.local(unix);
    parse_local(&format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        lt.year, lt.month, lt.day, lt.hour, lt.minute, lt.second
    ))
    .unwrap_or(0)
}

/// The rows' texts from a status and an observation.
pub struct Texts {
    pub keyboard: String,
    pub now_playing: Option<(bool, String, String)>,
    pub clock: String,
    pub firmware: String,
    /// From a current health sample: `None` when there is none.
    pub healthy: Option<bool>,
    pub bluetooth: String,
}

pub fn texts(s: &AgentStatus, o: &Observed) -> Texts {
    let fresh = s.fresh(o);
    let keyboard = if !fresh {
        "—".to_string()
    } else if s.on_usb() {
        "USB".into()
    } else if s.get("transport") == Some("radio") {
        "2.4G dongle".into()
    } else if s.get("lockchan_granted") == Some("yes") || s.get("lockchan") == Some("sending") {
        "Bluetooth".into()
    } else {
        "Not connected".into()
    };
    let clock = if !fresh || s.get("clock").is_none() {
        "Not syncing".to_string()
    } else if s.get("transport") == Some("radio") {
        match (s.get("radio_clock"), s.get("radio_clock_correction_ms"), s.get("radio_clock_correction_at")) {
            (Some("on"), Some(ms), Some(at)) => {
                let ms = ms.parse::<i64>().unwrap_or(0).abs();
                format!("Corrected {ms} ms, {}", ago(at))
            }
            (Some("on"), _, _) => "Waiting for the dongle".into(),
            (Some(_), _, _) => "Not on the dongle".into(),
            _ => "Not syncing".into(),
        }
    } else if !s.on_usb() {
        match s.get("lockchan") {
            Some("sending") => "Over Bluetooth".into(),
            _ => match s.clock_offset_ms() {
                Some(_) => format!("Last synced {}", s.get("clock_last_sync").map(ago).unwrap_or_default()),
                None => "Waiting for the keyboard".into(),
            },
        }
    } else {
        match s.clock_offset_ms() {
            // a sync this recent is current; an older one says its age
            Some(ms) if s.get("clock_last_sync").and_then(age_s).is_some_and(|a| a <= 900) => format!("In sync ({:.0} ms)", ms.abs()),
            Some(ms) => format!("Last synced {} ({:.0} ms)", s.get("clock_last_sync").map(ago).unwrap_or_default(), ms.abs()),
            None => "Waiting for a sync".into(),
        }
    };
    // the latest attempt beside the last success (codex, the code's verify, 15)
    let clock = if fresh && s.get("clock_last_line").is_some_and(|l| l.contains("[rc=")) {
        format!("{clock} · last try failed")
    } else {
        clock
    };
    let stall = s.get("health_stall_ge_25ms_nonflash").or(s.get("health_stall_ge_25ms")).unwrap_or("0");
    let sampled = fresh && s.current_build_token().is_some();
    let healthy = sampled.then(|| stall == "0" && s.get("health_wdt_consecutive_resets").unwrap_or("0") == "0");
    let firmware = match s.current_build_token().filter(|_| fresh) {
        Some(token) => {
            let release = release_of(token).unwrap_or_else(|| format!("build {}", token.trim_start_matches("0x")));
            format!("{release} · {}", if healthy == Some(false) { "stalling" } else { "healthy" })
        }
        None if fresh && s.on_usb() => "Reading…".into(),
        None if fresh => "Connect by USB to check".into(),
        None => "—".into(),
    };
    let bluetooth = match s.get("lockchan") {
        _ if !fresh => "—".to_string(),
        // one line while the channel is up: "waiting" is only the gap between
        // two frames, which is most of the time (JD, 12-08: it "seems to
        // perpetually say waiting")
        Some("sending" | "waiting" | "idle") => {
            format!("In use · {} frames sent", s.get("lockchan_frames_sent").unwrap_or("0"))
        }
        Some("held") => "Paused while you're away".into(),
        Some("absent") => "Not connected".into(),
        // the cable or the dongle carries everything, whatever the slider says
        // (JD, 12-08: "Not in use" with the cable in read as broken)
        Some("off") | None if s.on_usb() => "Not needed: USB connected".into(),
        Some("off") | None if s.get("transport") == Some("radio") => "Not needed: on the 2.4G dongle".into(),
        Some("off") | None => "Not in use".into(),
        Some(other) => other.to_string(),
    };
    Texts { keyboard, now_playing: if fresh { s.now_playing() } else { None }, clock, firmware, healthy, bluetooth }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(pairs: &[(&str, &str)]) -> AgentStatus {
        AgentStatus {
            values: pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            modified: Some(SystemTime::now()),
        }
    }

    fn alive(pid: u32) -> Observed {
        Observed { task: Some(true), foreign: false, daemons: vec![pid], copy: true }
    }

    #[test]
    fn freshness_needs_a_running_pid_of_ours() {
        let s = status(&[("pid", "42")]);
        assert!(s.fresh(&alive(42)));
        assert!(!s.fresh(&alive(43)));
        let mut old = s.clone();
        old.modified = Some(SystemTime::now() - Duration::from_secs(120));
        assert!(!old.fresh(&alive(42)));
    }

    #[test]
    fn now_playing_splits_artist_and_title() {
        let s = status(&[("media_last_text", "play  Timecop1983 - Awakening")]);
        assert_eq!(s.now_playing(), Some((true, "Awakening".into(), "Timecop1983".into())));
        let s = status(&[("media_last_text", "pause Solo")]);
        assert_eq!(s.now_playing(), Some((false, "Solo".into(), String::new())));
        assert_eq!(status(&[("media_last_text", "none")]).now_playing(), None);
    }

    /// A status-file time this many seconds ago, local.
    fn ago_stamp(secs: i64) -> String {
        use ak820_agent::clock::host::Host;
        let unix = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as i64 - secs;
        let lt = ak820_agent::platform::windows::SystemHost.local(unix);
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", lt.year, lt.month, lt.day, lt.hour, lt.minute, lt.second)
    }

    #[test]
    fn the_firmware_is_only_known_from_a_recent_sample_after_the_board_came() {
        let (before, changed, after) = (ago_stamp(120), ago_stamp(90), ago_stamp(60));
        let s = status(&[("board", "present"), ("health_build_token", "0xabc"), ("health_read_at", &before), ("board_changed_at", &changed)]);
        assert_eq!(s.current_build_token(), None, "a sample from before the board came");
        let s = status(&[("board", "present"), ("health_build_token", "0xabc"), ("health_read_at", &after), ("board_changed_at", &changed)]);
        assert_eq!(s.current_build_token(), Some("0xabc"));
        let s = status(&[("board", "absent"), ("health_build_token", "0xabc"), ("health_read_at", &after)]);
        assert_eq!(s.current_build_token(), None, "not on USB");
        let stale = ago_stamp(700);
        let s = status(&[("board", "present"), ("health_build_token", "0xabc"), ("health_read_at", &stale)]);
        assert_eq!(s.current_build_token(), None, "a sample over ten minutes old");
    }

    #[test]
    fn the_rows_read_as_the_macs() {
        let (read, changed) = (ago_stamp(30), ago_stamp(300));
        let s = status(&[
            ("pid", "7"),
            ("board", "present"),
            ("transport", "usb"),
            ("clock", "this daemon"),
            ("clock_last_offset_ms", "-18.3"),
            ("health_build_token", "0x8c6de7d9"),
            ("health_read_at", &read),
            ("board_changed_at", &changed),
            ("clock_last_sync", &read),
            ("health_stall_ge_25ms", "0"),
            ("lockchan", "off"),
        ]);
        let t = texts(&s, &alive(7));
        assert_eq!(t.keyboard, "USB");
        assert_eq!(t.clock, "In sync (18 ms)");
        assert!(t.firmware.ends_with("· healthy"), "{}", t.firmware);
        assert_eq!(t.bluetooth, "Not needed: USB connected");
        let dead = texts(&s, &Observed { task: Some(true), foreign: false, daemons: vec![], copy: true });
        assert_eq!(dead.keyboard, "—");
        assert_eq!(dead.clock, "Not syncing");
        assert_eq!(dead.healthy, None, "no current sample without a running agent");
        let mut old = s.clone();
        let long_ago = ago_stamp(3 * 3600);
        old.values.insert("clock_last_sync".into(), long_ago);
        assert!(texts(&old, &alive(7)).clock.starts_with("Last synced 3 h ago"), "{}", texts(&old, &alive(7)).clock);
    }

    #[test]
    fn a_released_token_names_its_release() {
        // v0.5.0's daily, from the table
        assert_eq!(release_of("0x8c6de7d9").as_deref(), Some("v0.5.0"));
    }

    #[test]
    fn local_times_subtract() {
        assert_eq!(parse_local("2026-12-07 22:01:00").unwrap() - parse_local("2026-12-07 22:00:00").unwrap(), 60);
        assert_eq!(parse_local("2026-12-08 00:00:00").unwrap() - parse_local("2026-12-07 23:59:59").unwrap(), 1);
    }
}
