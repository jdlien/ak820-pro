//! Shared state for the Linux and Windows Keyboard Settings windows.
//! Each window sends requests through its platform transport and renders
//! the fields returned by the Agent.
//!
//! The model does no I/O, so its rules are tested here: [`Model::next_request`] gives
//! the one request to send, the window's worker sends it, and
//! [`Model::done`] takes its answer.
//!
//! The rules, each from a codex finding on the Mac's:
//! - one request in flight at a time;
//! - changes queued in the order of the user's actions, a setting changed
//!   again moved to the end (a slider's last value can't land after a Load
//!   and undo part of it);
//! - each change's `at` is the moment the user made it, kept while it waits
//!   (the agent refuses one older than 8 s);
//! - a load's or a profile write's side is the one seen at the click;
//! - the reads after the first are looks, and only from editable firmware;
//! - the flush on close only after a change, and a failed one said.

use serde_json::{json, Value};

/// What the window shows.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Loading,
    Unavailable(String),
    Loaded(Value),
}

/// The request in flight.
#[derive(Debug, Clone, PartialEq)]
enum Job {
    Describe,
    /// A change, by its queue key, with its value where it's a setting's.
    Change { key: String, value: Option<u8> },
    Flush,
}

#[derive(Debug, Clone)]
struct Change {
    key: String,
    body: Value,
    at: u64,
}

/// Something the window must do after an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// The closing flush failed: the window is closed by now, so a dialog of
    /// its own says so.
    SaveFailed(String),
}

#[derive(Debug, Default)]
pub struct Model {
    pub state: Option<State>,
    /// The last change the keyboard didn't take, and why.
    pub last_error: Option<String>,
    pending: Vec<Change>,
    in_flight: Option<Job>,
    /// A read wanted, `true` a look: sent when nothing else waits.
    want_read: Option<bool>,
    flush_owed: bool,
    /// A change was made since the window opened: only then does closing it
    /// flush (a flush cancels an edit open on the knob, which a window that
    /// only looked must leave alone).
    changed: bool,
    /// A slider held: the periodic read waits, so it can't move it.
    pub dragging: bool,
    /// The switch's side the window last saw (1 Windows, 2 the Mac).
    side: u64,
    writes: u32,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// The agent's reasons begin in lower case, for its log.
pub fn sentence(s: &str) -> String {
    let mut c = s.chars();
    let Some(first) = c.next() else { return String::new() };
    let t: String = first.to_uppercase().chain(c).collect();
    if t.ends_with('.') { t } else { t + "." }
}

/// A profile's name as the keyboard's screen can show it: up to 12 plain
/// ASCII characters (the firmware refuses anything else).
pub fn keyboard_name(s: &str) -> String {
    s.chars().filter(|c| (' '..='~').contains(c)).take(12).collect()
}

impl Model {
    pub fn state(&self) -> &State {
        static LOADING: State = State::Loading;
        self.state.as_ref().unwrap_or(&LOADING)
    }

    /// Changes, or the closing flush, still to go: the app's quit waits for
    /// them. A read in flight doesn't count.
    pub fn busy(&self) -> bool {
        matches!(self.in_flight, Some(Job::Change { .. } | Job::Flush)) || !self.pending.is_empty() || self.flush_owed
    }

    fn loaded_editable(&self) -> bool {
        matches!(self.state(), State::Loaded(d) if d["editable"] == true)
    }

    /// The window opened: a first read (not a look: it shows what it can
    /// on any firmware).
    pub fn start(&mut self) {
        self.changed = false;
        self.last_error = None;
        self.want_read = Some(false);
    }

    /// The window's second-by-second read while it can be seen, and its read
    /// when it comes to the front: only from a firmware that takes changes,
    /// whose read leaves an edit open on the knob alone, and never while
    /// something waits or a slider is held.
    pub fn poll(&mut self) {
        if !self.busy() && !self.dragging && self.loaded_editable() && self.in_flight.is_none() {
            self.want_read = Some(true);
        }
    }

    /// Try Again: a first read once more.
    pub fn retry(&mut self) {
        self.state = Some(State::Loading);
        self.want_read = Some(false);
    }

    /// The window closed: the keyboard's deferred saves now, after the last
    /// change has gone, if anything was changed.
    pub fn stop(&mut self) {
        self.want_read = None;
        if self.changed {
            self.flush_owed = true;
        }
    }

    /// A setting's earlier value still waiting is dropped, but never across a
    /// Load or a profile's write queued after it: that one takes the settings
    /// as they were when it was asked for (codex, P2's review, 2).
    fn queue(&mut self, key: String, body: Value) {
        let barrier = self.pending.iter().rposition(|c| c.key.starts_with('\0'));
        let mut i = 0;
        self.pending.retain(|c| {
            let keep = c.key != key || barrier.is_some_and(|b| i <= b);
            i += 1;
            keep
        });
        self.pending.push(Change { key, body, at: now_ms() });
        self.changed = true;
    }

    /// One setting changed (its raw byte).
    pub fn set(&mut self, key: &str, value: i64) {
        let v = value.clamp(0, 255);
        self.queue(key.to_string(), json!({ "op": "set", "key": key, "value": v }));
    }

    /// A saved profile loaded (no dialog: the side is the click's).
    pub fn load(&mut self, slot: u8) {
        let side = self.side;
        self.queue("\0load".into(), json!({ "op": "load", "slot": slot, "side": side }));
    }

    /// The Win/Mac switch's side the window shows now: taken at a click,
    /// before any dialog, and given back to [`Model::profile`] after it.
    pub fn side(&self) -> u64 {
        self.side
    }

    /// A profile saved (a slot; none, a new one, named if given), renamed,
    /// deleted, or Reset settings: each its own request, in order. `crc` and
    /// `side`: the profile and the switch's side as shown when the user
    /// chose it, before any dialog, so the keyboard refuses a write to a slot
    /// that has changed since, or for a side the switch has left. A poll
    /// while the dialog is open moves the window's side; taken after it,
    /// Replace could save the other side's settings over the profile (codex,
    /// the Windows review, 1).
    pub fn profile(&mut self, op: &str, slot: Option<u8>, name: Option<&str>, crc: Option<u64>, side: u64) {
        self.writes += 1;
        let mut body = json!({ "op": op, "side": side });
        if let Some(s) = slot {
            body["slot"] = json!(s);
        }
        if let Some(n) = name {
            body["name"] = json!(n);
        }
        if let Some(c) = crc {
            body["crc"] = json!(c);
        }
        self.queue(format!("\0w{}", self.writes), body);
    }

    /// What a setting shows while a change to it waits or is in flight: the
    /// value the user chose, not the keyboard's last answer.
    pub fn shown(&self, key: &str) -> Option<u8> {
        if let Some(c) = self.pending.iter().rev().find(|c| c.key == key) {
            return c.body["value"].as_u64().map(|v| v as u8);
        }
        match &self.in_flight {
            Some(Job::Change { key: k, value }) if k == key => *value,
            _ => None,
        }
    }

    /// The one request to send now, if any: none while one is in flight.
    pub fn next_request(&mut self) -> Option<String> {
        if self.in_flight.is_some() {
            return None;
        }
        if !self.pending.is_empty() {
            let c = self.pending.remove(0);
            let mut body = c.body;
            body["at"] = json!(c.at);
            let value = body["value"].as_u64().map(|v| v as u8);
            self.in_flight = Some(Job::Change { key: c.key, value });
            return Some(body.to_string());
        }
        if self.flush_owed {
            // Owed again if the window opens and closes with a change while
            // this one is in flight.
            self.flush_owed = false;
            self.in_flight = Some(Job::Flush);
            // A look: skipped by a keyboard without one (a different
            // keyboard plugged in since the change).
            return Some(r#"{"op":"flush","look":true}"#.into());
        }
        if let Some(look) = self.want_read.take() {
            self.in_flight = Some(Job::Describe);
            return Some(if look { r#"{"op":"describe","look":true}"# } else { r#"{"op":"describe"}"# }.into());
        }
        None
    }

    /// The answer to the request in flight.
    pub fn done(&mut self, answer: Result<Value, String>) -> Option<Effect> {
        match self.in_flight.take()? {
            Job::Describe => match answer {
                // A look a keyboard without one skipped: the window stays.
                Ok(d) if d["skipped"] == true => {}
                // A read from before a change still waiting would put the
                // control back for a moment: the change's own answer brings
                // the settings after it.
                Ok(d) if d["ok"] == true => {
                    if self.pending.is_empty() {
                        self.side = d["side"].as_u64().unwrap_or(0);
                        self.state = Some(State::Loaded(d));
                    }
                }
                Ok(d) => {
                    self.state = Some(State::Unavailable(sentence(
                        d["why"].as_str().unwrap_or("the keyboard's settings can't be read right now"),
                    )))
                }
                Err(e) => self.state = Some(State::Unavailable(e)),
            },
            Job::Change { .. } => match answer {
                Ok(d) if d["ok"] == true => {
                    self.side = d["side"].as_u64().unwrap_or(0);
                    self.state = Some(State::Loaded(d));
                    self.last_error = None;
                }
                Ok(d) => {
                    self.last_error = Some(sentence(d["why"].as_str().unwrap_or("the keyboard didn't take the change")));
                    // A refusal that read the settings anyway (a Save as New
                    // saved but not named) shows them.
                    if d.get("sections").is_some() {
                        self.side = d["side"].as_u64().unwrap_or(0);
                        self.state = Some(State::Loaded(d));
                    }
                }
                Err(e) => self.last_error = Some(e),
            },
            Job::Flush => {
                // A save that failed is said, not swallowed: the change would
                // be gone at the keyboard's next start.
                let why = match answer {
                    Ok(d) if d["ok"] == true || d["skipped"] == true => None,
                    Ok(d) => Some(sentence(d["why"].as_str().unwrap_or("the keyboard couldn't save"))),
                    Err(e) => Some(e),
                };
                return why.map(Effect::SaveFailed);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(editable: bool, side: u64) -> Value {
        json!({ "ok": true, "editable": editable, "side": side, "sections": [] })
    }

    fn req(m: &mut Model) -> Value {
        serde_json::from_str(&m.next_request().expect("a request")).unwrap()
    }

    #[test]
    fn one_request_at_a_time_in_the_users_order() {
        let mut m = Model::default();
        m.start();
        assert_eq!(req(&mut m)["op"], "describe");
        assert!(req_none(&mut m), "nothing else while the read is out");
        m.done(Ok(loaded(true, 2)));
        // A drag: hue, then brightness, then hue again: hue moves to the end.
        m.set("hue", 10);
        m.set("brightness", 50);
        m.set("hue", 20);
        assert!(m.busy());
        assert_eq!(m.shown("hue"), Some(20));
        let r = req(&mut m);
        assert_eq!((r["key"].as_str(), r["value"].as_u64()), (Some("brightness"), Some(50)));
        assert!(r["at"].as_u64().unwrap() > 0, "the moment it was made");
        assert!(req_none(&mut m));
        // While brightness is in flight it shows what was chosen.
        assert_eq!(m.shown("brightness"), Some(50));
        m.done(Ok(loaded(true, 2)));
        let r = req(&mut m);
        assert_eq!((r["key"].as_str(), r["value"].as_u64()), (Some("hue"), Some(20)));
        m.done(Ok(loaded(true, 2)));
        assert!(!m.busy());
        assert!(m.next_request().is_none());
    }

    fn req_none(m: &mut Model) -> bool {
        m.next_request().is_none()
    }

    #[test]
    fn a_change_keeps_the_time_it_was_made() {
        let mut m = Model::default();
        m.set("hue", 1);
        let made = m.pending[0].at;
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(req(&mut m)["at"].as_u64(), Some(made));
    }

    #[test]
    fn a_load_carries_the_side_seen_at_the_click_and_loads_go_in_order() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(loaded(true, 1)));
        m.set("hue", 5);
        m.load(2);
        // A second click: after the first, never merged with it (the queue's
        // barrier, as the Mac's since codex's P2 review): the last one wins.
        m.load(3);
        let r = req(&mut m);
        assert_eq!(r["key"], "hue");
        m.done(Ok(loaded(true, 2))); // the switch flipped meanwhile
        let r = req(&mut m);
        assert_eq!((r["op"].as_str(), r["slot"].as_u64(), r["side"].as_u64()), (Some("load"), Some(2), Some(1)));
        m.done(Ok(loaded(true, 2)));
        let r = req(&mut m);
        assert_eq!((r["op"].as_str(), r["slot"].as_u64(), r["side"].as_u64()), (Some("load"), Some(3), Some(1)));
    }

    #[test]
    fn profile_writes_are_each_their_own_in_order() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(loaded(true, 2)));
        m.profile("rename", Some(1), Some("Night"), Some(0x5c), 2);
        m.profile("save", None, None, None, 2);
        m.profile("delete", Some(4), None, Some(7), 2);
        let ops: Vec<Value> = (0..3)
            .map(|_| {
                let r = req(&mut m);
                m.done(Ok(loaded(true, 2)));
                r
            })
            .collect();
        assert_eq!(ops[0]["op"], "rename");
        assert_eq!(ops[0]["name"], "Night");
        assert_eq!(ops[0]["side"], 2);
        assert_eq!(ops[1]["op"], "save");
        assert!(ops[1].get("slot").is_none(), "a new one");
        assert_eq!((ops[2]["op"].as_str(), ops[2]["slot"].as_u64()), (Some("delete"), Some(4)));
        // Each with the profile as shown, where it names one.
        assert_eq!((ops[0]["crc"].as_u64(), ops[2]["crc"].as_u64()), (Some(0x5c), Some(7)));
        assert!(ops[1].get("crc").is_none());
    }

    /// Save clicked on Windows, the switch flipped to the Mac while the
    /// confirmation is open, the poll moving the window's side: Replace sends
    /// the side seen at the click, which the keyboard refuses (codex, the
    /// Windows review, 1).
    #[test]
    fn a_profile_write_keeps_the_side_seen_at_the_click() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(loaded(true, 1)));
        let at_click = m.side();
        m.poll();
        req(&mut m);
        m.done(Ok(loaded(true, 2))); // the flip, seen by the poll
        assert_eq!(m.side(), 2);
        m.profile("save", Some(0), None, Some(9), at_click);
        assert_eq!(req(&mut m)["side"], 1);
    }

    #[test]
    fn a_setting_is_never_merged_across_a_load_or_a_write() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(loaded(true, 2)));
        // Hue 1 waits behind an in-flight change; then a Save over slot 0,
        // then hue 2: the save takes hue 1, so hue 1 goes first and stays.
        m.set("screen", 5);
        req(&mut m); // screen in flight
        m.set("hue", 1);
        m.profile("save", Some(0), None, Some(9), 2);
        m.set("hue", 2);
        m.set("hue", 3); // after the barrier: merged with hue 2
        assert_eq!(m.shown("hue"), Some(3));
        m.done(Ok(loaded(true, 2)));
        let order: Vec<(String, Option<u64>)> = (0..3)
            .map(|_| {
                let r = req(&mut m);
                m.done(Ok(loaded(true, 2)));
                (r["op"].as_str().unwrap().to_string(), r["value"].as_u64())
            })
            .collect();
        assert_eq!(order, [("set".into(), Some(1)), ("save".into(), None), ("set".into(), Some(3))]);
        assert!(m.next_request().is_none());
    }

    #[test]
    fn a_save_as_new_saved_but_not_named_shows_the_settings_and_says_so() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(loaded(true, 2)));
        m.profile("save", None, Some("Night"), None, 2);
        req(&mut m);
        let mut d = loaded(true, 2);
        d["ok"] = json!(false);
        d["why"] = json!("saved as Profile 3, but the name didn't take");
        d["sections"] = json!([{ "title": "Profiles (Mac)", "fields": [] }]);
        m.done(Ok(d));
        assert_eq!(m.last_error.as_deref(), Some("Saved as Profile 3, but the name didn't take."));
        match m.state() {
            State::Loaded(d) => assert_eq!(d["sections"][0]["title"], "Profiles (Mac)"),
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn the_poll_only_reads_editable_firmware_and_never_over_a_change_or_a_drag() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(loaded(false, 1)));
        m.poll();
        assert!(m.next_request().is_none(), "read-only firmware: its read would cancel a knob edit");
        m.state = Some(State::Loaded(loaded(true, 1)));
        m.dragging = true;
        m.poll();
        assert!(m.next_request().is_none(), "a slider held");
        m.dragging = false;
        m.set("hue", 3);
        m.poll();
        assert_eq!(req(&mut m)["op"], "set");
        m.done(Ok(loaded(true, 1)));
        assert!(m.next_request().is_none(), "the poll wasn't queued behind the change");
        m.poll();
        let r = req(&mut m);
        assert_eq!((r["op"].as_str(), r["look"].as_bool()), (Some("describe"), Some(true)));
        // Skipped (a keyboard without the look): the window stays as it was.
        m.done(Ok(json!({ "ok": false, "skipped": true, "busy": false })));
        assert!(matches!(m.state(), State::Loaded(_)));
    }

    #[test]
    fn a_read_from_before_a_waiting_change_doesnt_put_the_control_back() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.set("hue", 9); // made while the first read is out
        m.done(Ok(loaded(true, 1)));
        assert_eq!(m.state(), &State::Loading, "the read is from before the change");
        req(&mut m);
        m.done(Ok(loaded(true, 1)));
        assert!(matches!(m.state(), State::Loaded(_)));
    }

    #[test]
    fn closing_flushes_only_after_a_change_and_says_when_it_fails() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(loaded(true, 1)));
        m.stop();
        assert!(!m.busy() && m.next_request().is_none(), "a window that only looked: no flush");
        m.start();
        req(&mut m);
        m.done(Ok(loaded(true, 1)));
        m.set("hue", 1);
        m.stop();
        assert!(m.busy());
        assert_eq!(req(&mut m)["op"], "set", "the change first");
        m.done(Ok(loaded(true, 1)));
        let r = req(&mut m);
        assert_eq!((r["op"].as_str(), r["look"].as_bool()), (Some("flush"), Some(true)));
        assert!(m.busy(), "the flush in flight holds the quit");
        let e = m.done(Ok(json!({ "ok": false, "busy": true, "why": "the keyboard couldn't save: busy" })));
        assert_eq!(e, Some(Effect::SaveFailed("The keyboard couldn't save: busy.".into())));
        assert!(!m.busy());
        // A skipped flush (another keyboard since) is fine.
        m.start();
        m.set("hue", 2);
        m.stop();
        req(&mut m);
        m.done(Ok(loaded(true, 1)));
        req(&mut m);
        assert_eq!(m.done(Ok(json!({ "ok": true, "skipped": true }))), None);
    }

    #[test]
    fn a_change_refused_is_said_and_an_unreadable_keyboard_shows_why() {
        let mut m = Model::default();
        m.start();
        req(&mut m);
        m.done(Ok(json!({ "ok": false, "busy": false, "why": "connect the keyboard by USB to see its settings" })));
        assert_eq!(m.state(), &State::Unavailable("Connect the keyboard by USB to see its settings.".into()));
        m.poll();
        assert!(m.next_request().is_none(), "no polling an unavailable keyboard");
        m.retry();
        req(&mut m);
        m.done(Ok(loaded(true, 1)));
        m.set("screen", 101);
        req(&mut m);
        m.done(Ok(json!({ "ok": false, "busy": false, "why": "the keyboard refused it: invalid" })));
        assert_eq!(m.last_error.as_deref(), Some("The keyboard refused it: invalid."));
        assert!(matches!(m.state(), State::Loaded(_)), "the settings stay shown");
    }

    #[test]
    fn opening_while_the_keyboard_is_reserved_waits_for_retry() {
        let mut m = Model::default();
        m.start();
        assert_eq!(req(&mut m)["op"], "describe");
        let reason = "A firmware operation owns the keyboard";
        m.done(Ok(crate::settings::refusal(reason, true)));
        assert_eq!(m.state(), &State::Unavailable(sentence(reason)));
        m.poll();
        assert!(m.next_request().is_none());
        m.retry();
        assert_eq!(req(&mut m)["op"], "describe");
        m.done(Ok(loaded(true, 1)));
        assert!(matches!(m.state(), State::Loaded(_)));
    }

    #[test]
    fn names_are_what_the_keyboard_can_show() {
        assert_eq!(keyboard_name("Night ☾ mode, long name"), "Night  mode,");
        assert_eq!(keyboard_name("Café"), "Caf");
    }
}
