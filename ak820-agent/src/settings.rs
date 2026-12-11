//! The keyboard's live settings, for AK820 Agent's settings window
//! (`plans/SETTINGS-WINDOW-PLAN.md`).
//!
//! The agent reads the board's live record (`HC_PROFILES` sub 4,
//! [`crate::firmware::profiles::read_live`]) and describes it through one
//! field table, which every app draws as it is: a new setting is a row here
//! and a firmware change, never two UIs. The values are shown as the
//! keyboard's own menu shows them (`menu/menu.c`, `fmt_value`).
//!
//! The window never opens the keyboard. It asks the agent over a local
//! socket ([`Server`]); the socket's thread only queues the request and wakes
//! the agent's loop, which answers it between its clock and text
//! transactions, on the board it opens as they do (codex, the plan's first
//! review, 3).

use serde_json::{json, Value};

use crate::firmware::profiles::{self, ProfilesError, REC};
use crate::hid::exchange::Wire;

// A record's bytes (`menu/profiles.h`, `PR_*`).
const PR_STATE: usize = 0;
const PR_FIELDS: usize = 1;
const PR_RGB_ON: usize = 2;
const PR_EFFECT: usize = 3;
const PR_HUE: usize = 4;
const PR_SAT: usize = 5;
const PR_VAL: usize = 6;
const PR_SPEED: usize = 7;
const PR_LCD: usize = 8;
const PR_LOCKS: usize = 9;
const PR_CHARGING: usize = 10;
const PR_CLOCK: usize = 11;
const PR_BVIEW: usize = 12;
const PR_POWER: usize = 13;

// Its fields bits (`PF_*`): a record without one says nothing of it.
const PF_LIGHTING: u8 = 1 << 0;
const PF_LCD: u8 = 1 << 1;
const PF_LOCKS: u8 = 1 << 2;
const PF_CHARGING: u8 = 1 << 3;
const PF_CLOCK: u8 = 1 << 4;
const PF_BVIEW: u8 = 1 << 5;
const PF_POWER: u8 = 1 << 7;
const PS_SAVED_V1: u8 = 0x01;

/// The effects the menu offers, in its order, by their stable ids
/// (`rgb_effects.c`; `hostagent/ak820profiles.py`'s `EFFECTS`).
const EFFECTS: [(u8, &str); 11] = [
    (1, "Solid"),
    (2, "Alphas/Mods"),
    (4, "Cycle All"),
    (5, "Cycle L-R"),
    (6, "Cycle U-D"),
    (9, "Jellybean"),
    (10, "Heatmap"),
    (13, "Rain"),
    (11, "Rain RGB"),
    (12, "Drift"),
    (15, "Custom"),
];
const ALPHAS_MODS: u8 = 2;

/// The clock's formats in the menu's order, by `enum display_clock_mode`:
/// named in full, since the window has no preview of each as the menu does.
const CLOCKS: [(u8, &str); 6] = [
    (0, "24-hour with seconds"),
    (4, "24-hour"),
    (1, "12-hour with seconds"),
    (5, "12-hour"),
    (3, "Date"),
    (2, "Off"),
];
/// Named in full, as the clock's: the window has room the menu hasn't.
const MUSICS: [(u8, &str); 4] = [(0, "Elapsed time"), (1, "Time remaining"), (2, "Clock instead"), (3, "Off (hidden)")];
/// The readout byte (`kb_eeconfig.h`): the view in bits 0-1 (0 reads as
/// Percent), Icon only in bit 4, the font in bits 2-3.
const READOUTS: [(u8, &str); 4] = [(1, "Percent"), (2, "Hours of use"), (3, "Both"), (4, "Icon only")];
const BV_VIEW: u8 = 0x03;
const BV_SMALL: u8 = 0x04;
const BV_REG: u8 = 0x08;
const BV_ICON: u8 = 0x10;
/// The font by its bits: none is the default, 10px bold.
const FONTS: [(u8, &str); 3] = [(1, "8px"), (2, "10px"), (0, "10px bold")];
const POWERS: [(u8, &str); 4] = [(0, "Always on"), (1, "Balanced"), (2, "Power saver"), (3, "Lights out")];
/// The screen's orientation (12-10): the panel's now, as sub 7's `[11]` says.
const ORIENTS: [(u8, &str); 2] = [(1, "Standard"), (2, "Flipped")];

/// HC_PROFILES sub 9's fields (`menu/profiles.h`, `PSET_*`, append only), by
/// the table's keys. A value is the field's raw byte, as `describe` gives it.
const FIELDS: [(&str, u8); 15] = [
    ("lights", 1),
    ("effect", 2),
    ("hue", 3),
    ("saturation", 4),
    ("brightness", 5),
    ("speed", 6),
    ("screen", 7),
    ("lock_lights", 8),
    ("charging_light", 9),
    ("clock", 10),
    ("music", 11),
    ("readout", 12),
    ("font", 13),
    ("power", 14),
    ("orientation", 15),
];

/// What this keyboard's firmware offers the window, from sub 7: whether it
/// takes changes (`[10]` bit 3, sub 9; never probed, since a dev build of
/// 10-31 took sub 8 as the settings' owner), and the panel's orientation now
/// (`[11]`, 1 Standard, 2 Flipped; 0 before it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Caps {
    pub editable: bool,
    pub orient: u8,
    /// Sub 10, a profile's load (`[10]` bit 4), with the block's generation
    /// (`[12]`) and the side the profiles go by (`[9]`: 1 Windows, 2 the Mac).
    pub load: bool,
    pub gen: u8,
    pub side: u8,
    /// Sub 11, a profile's write (`[10]` bit 5): save, rename, delete, reset.
    pub write: bool,
}

pub fn caps(wire: &impl Wire) -> Result<Caps, ProfilesError> {
    match profiles::xfer(wire, 7, &[], &[]) {
        Ok(r) => {
            let editable = r[10] & 0x80 != 0 && r[10] & 0x08 != 0;
            let load = editable && r[10] & 0x10 != 0;
            Ok(Caps {
                editable,
                orient: if editable { r[11] } else { 0 },
                load,
                gen: if load { r[12] } else { 0 },
                side: r[9],
                write: load && r[10] & 0x20 != 0,
            })
        }
        Err(ProfilesError::Unhandled) => Ok(Caps::default()),
        Err(e) => Err(e),
    }
}

const NOT_EDITABLE: &str = "this keyboard's firmware can't take changes from the app yet";

/// The menu's percentage of a 0-255 value (`menu.c`'s `pct_of`).
fn pct(v: u8) -> u32 {
    (u32::from(v) * 100 + 127) / 255
}

/// The menu's hue in degrees, and the second colour's offset.
fn degrees(v: u8) -> u32 {
    u32::from(v) * 360 / 256
}

fn choices(list: &[(u8, &str)]) -> Value {
    Value::Array(list.iter().map(|&(v, l)| json!({ "value": v, "label": l })).collect())
}

fn field(key: &str, name: &str, kind: &str, raw: u8, display: String, explain: &str) -> Value {
    json!({ "key": key, "name": name, "kind": kind, "raw": raw, "display": display, "explain": explain })
}

fn choice(key: &str, name: &str, list: &[(u8, &str)], raw: u8, explain: &str) -> Value {
    let display = list.iter().find(|&&(v, _)| v == raw).map_or(format!("Unknown ({raw})"), |&(_, l)| l.to_string());
    let mut f = field(key, name, "choice", raw, display, explain);
    f["choices"] = choices(list);
    f
}

/// Off, then 1-100%: the screen's level and the indicators'.
fn level(key: &str, name: &str, raw: u8, explain: &str) -> Value {
    let display = if raw == 0 { "Off".to_string() } else { format!("{raw}%") };
    let mut f = field(key, name, "level", raw, display, explain);
    f["min"] = json!(0);
    f["max"] = json!(100);
    f
}

fn section(title: &str, fields: Vec<Value>) -> Option<Value> {
    (!fields.is_empty()).then(|| json!({ "title": title, "fields": fields }))
}

/// The profiles' block as last read, by its generation (sub 7's `[12]`): read
/// again when that moves, or after 30 s (another keyboard plugged in with the
/// same generation), not at every one of the window's reads (nine pages).
#[derive(Default)]
pub struct ProfileCache {
    read: Option<(u8, std::time::Instant, Vec<u8>)>,
}

impl ProfileCache {
    fn block(&mut self, wire: &impl Wire, c: Caps) -> Result<&[u8], ProfilesError> {
        // The first page as well, every time (one request): two keyboards
        // fresh from a boot can share a generation of 0, and a swap would
        // otherwise show the first one's names over the second's slots
        // (codex, P1's review, 2).
        let fresh = match &self.read {
            Some((g, t, b)) if *g == c.gen && t.elapsed() < std::time::Duration::from_secs(30) => {
                let r = profiles::xfer(wire, 0, &[0], &[4])?;
                r[5] == profiles::ST_OK && b.get(..profiles::PAGE) == Some(&r[6..6 + profiles::PAGE])
            }
            _ => false,
        };
        if !fresh {
            let g = profiles::geometry(wire)?;
            self.read = Some((c.gen, std::time::Instant::now(), profiles::read_block(wire, &g)?));
        }
        Ok(&self.read.as_ref().expect("just read").2)
    }
}

/// The profiles a keyboard keeps (the menu's seven), the one each side of the
/// Win/Mac switch uses, and the menu's `*`: the live settings differ from it
/// in a field it holds (`profiles.c`'s `prof_differs()`, the orientation never
/// compared).
fn differs(live: &[u8; REC], p: &[u8]) -> bool {
    let f = p[PR_FIELDS] & 0x7F;
    if f & PF_LIGHTING != 0 && live[PR_RGB_ON..=PR_SPEED] != p[PR_RGB_ON..=PR_SPEED] {
        return true;
    }
    for (bit, at) in [(PF_LCD, PR_LCD), (PF_LOCKS, PR_LOCKS), (PF_CHARGING, PR_CHARGING), (PF_CLOCK, PR_CLOCK)] {
        if f & bit != 0 && live[at] != p[at] {
            return true;
        }
    }
    f & PF_BVIEW != 0 && (live[PR_BVIEW] ^ p[PR_BVIEW]) & !0x60 != 0
}

fn profiles_section(block: &[u8], live: &[u8; REC], c: Caps) -> Value {
    const USER: usize = 7;
    // Without a known header the keyboard treats the block as empty (a
    // restore cut before its commit leaves the records under a cleared one):
    // so does the list, or it would offer loads the keyboard refuses (codex,
    // P1's review, 5).
    let block = if matches!(block.first(), Some(0xA1..=0xA4)) { block } else { &[][..] };
    let paired = matches!(block.first(), Some(0xA3) | Some(0xA4));
    let active = match (block.get(1), c.side) {
        (Some(&a), 1) if paired => a & 0x0F,
        (Some(&a), 2) if paired => a >> 4,
        (Some(&a), _) if !paired => a,
        _ => 0xFF,
    };
    // The other side's profile, tagged on its row (JD: both sides' choices at
    // a glance, the check the live one's).
    let (other, other_name) = match (block.get(1), c.side) {
        (Some(&a), 1) if paired => (a >> 4, "Mac"),
        (Some(&a), 2) if paired => (a & 0x0F, "Windows"),
        _ => (0xFF, ""),
    };
    let mut fields = Vec::new();
    for slot in 0..USER {
        let Some(r) = block.get(2 + slot * REC..2 + (slot + 1) * REC) else { break };
        if r[PR_STATE] != PS_SAVED_V1 || !profiles::rec_ok(r) {
            continue;
        }
        let name = if r[PR_FIELDS] & 0x40 != 0 && r[14] != 0 {
            String::from_utf8_lossy(r[14..26].split(|&b| b == 0).next().unwrap_or_default()).into_owned()
        } else {
            format!("Profile {}", slot + 1)
        };
        let summary = if r[PR_FIELDS] & PF_LIGHTING == 0 {
            String::new()
        } else if r[PR_RGB_ON] == 0 {
            "Lights off".into()
        } else {
            let effect = EFFECTS.iter().find(|&&(id, _)| id == r[PR_EFFECT]).map_or(format!("Effect {}", r[PR_EFFECT]), |&(_, n)| n.into());
            format!("{effect}, {}%", pct(r[PR_VAL]))
        };
        let is_active = usize::from(active) == slot;
        let mut f = field(&format!("profile-{slot}"), &name, "profile", slot as u8, String::new(), &summary);
        f["active"] = json!(is_active);
        f["modified"] = json!(is_active && differs(live, r));
        // Its crc: a write names the profile it was shown by it, and the
        // keyboard refuses one whose slot has since changed (codex, P2's
        // review, 1).
        f["crc"] = json!(r[26]);
        if usize::from(other) == slot {
            f["other_side"] = json!(other_name);
        }
        fields.push(f);
    }
    let full = fields.len() >= USER;
    // Titled by the switch's side (JD): which side's choice the check is.
    let title = match c.side {
        1 => "Profiles (Windows)",
        2 => "Profiles (Mac)",
        _ => "Profiles",
    };
    let mut out = json!({ "title": title, "fields": fields, "full": full });
    if fields_empty(&out) {
        out["note"] = json!("No profiles saved yet. Save them in the keyboard's menu (Fn and a knob click, then Profiles).");
    }
    out
}

fn fields_empty(section: &Value) -> bool {
    section["fields"].as_array().is_none_or(|f| f.is_empty())
}

/// The live record, described: sections of fields, each with its raw byte,
/// the menu's display of it, its choices or range, and a sentence or two of
/// explanation; and whether the keyboard takes changes (sub 9).
pub fn describe(rec: &[u8; REC], caps: Caps) -> Value {
    describe_with(rec, caps, None)
}

/// The same with the profiles' block, where the firmware loads (sub 10): a
/// Profiles section first.
pub fn describe_with(rec: &[u8; REC], caps: Caps, block: Option<&[u8]>) -> Value {
    let f = rec[PR_FIELDS];
    let has = |bit: u8| rec[PR_STATE] == PS_SAVED_V1 && f & bit != 0;
    let mut lighting = Vec::new();
    if has(PF_LIGHTING) {
        let on = rec[PR_RGB_ON] != 0;
        let mut lights = field(
            "lights",
            "Lights",
            "toggle",
            rec[PR_RGB_ON],
            if on { "On" } else { "Off" }.into(),
            "Toggle key lighting. Other Lighting settings are preserved while off.",
        );
        lights["value"] = json!(on);
        lighting.push(lights);
        lighting.push(choice("effect", "Effect", &EFFECTS, rec[PR_EFFECT], "The lighting's pattern."));
        let mut b = field(
            "brightness",
            "Brightness",
            "percent",
            rec[PR_VAL],
            format!("{}%", pct(rec[PR_VAL])),
            "How bright the lights are.",
        );
        b["value"] = json!(pct(rec[PR_VAL]));
        lighting.push(b);
        let mut h = field(
            "hue",
            "Hue",
            "hue",
            rec[PR_HUE],
            degrees(rec[PR_HUE]).to_string(),
            "Color as position on a color wheel.",
        );
        h["value"] = json!(degrees(rec[PR_HUE]));
        lighting.push(h);
        let mut s = field(
            "saturation",
            "Saturation",
            "percent",
            rec[PR_SAT],
            format!("{}%", pct(rec[PR_SAT])),
            "How vivid the color is. 0% is white.",
        );
        s["value"] = json!(pct(rec[PR_SAT]));
        lighting.push(s);
        if rec[PR_EFFECT] == ALPHAS_MODS {
            let mut c = field(
                "speed",
                "Second color",
                "hue-offset",
                rec[PR_SPEED],
                format!("+{}", degrees(rec[PR_SPEED])),
                "Modifier keys' color, in degrees from the main hue.",
            );
            c["value"] = json!(degrees(rec[PR_SPEED]));
            // The second colour itself, for a swatch: the hue moved by the
            // offset, as Alphas/Mods renders it (hue + speed, a byte).
            c["swatch"] = json!(rec[PR_HUE].wrapping_add(rec[PR_SPEED]));
            lighting.push(c);
        } else {
            let mut sp = field(
                "speed",
                "Speed",
                "percent",
                rec[PR_SPEED],
                format!("{}%", pct(rec[PR_SPEED])),
                "How fast the effect moves.",
            );
            sp["value"] = json!(pct(rec[PR_SPEED]));
            lighting.push(sp);
        }
    }

    let mut screen = Vec::new();
    if has(PF_LCD) {
        screen.push(level("screen", "Brightness", rec[PR_LCD], "Screen's backlight. 0 is off."));
    }
    if has(PF_CLOCK) {
        let c = rec[PR_CLOCK];
        screen.push(choice("clock", "Clock", &CLOCKS, c & 0x07, "How the dashboard shows the time."));
        screen.push(choice("music", "Music/media info", &MUSICS, (c & 0x18) >> 3, "What the dashboard shows while media plays."));
    }
    if has(PF_BVIEW) {
        let b = rec[PR_BVIEW];
        let view = if b & BV_ICON != 0 {
            4
        } else {
            match b & BV_VIEW {
                0 => 1,
                v => v,
            }
        };
        screen.push(choice(
            "readout",
            "Battery",
            &READOUTS,
            view,
            "What the dashboard shows when on battery.",
        ));
        let font = if b & BV_SMALL != 0 {
            1
        } else if b & BV_REG != 0 {
            2
        } else {
            0
        };
        screen.push(choice("font", "Font", &FONTS, font, "The typeface of the menus and of the song's title and artist."));
    }

    let mut indicators = Vec::new();
    if has(PF_LOCKS) {
        indicators.push(level("lock_lights", "Lock lights", rec[PR_LOCKS], "Brightness of the Caps Lock and Win Lock lights."));
    }
    if has(PF_CHARGING) {
        indicators.push(level("charging_light", "Charging light", rec[PR_CHARGING], "Brightness of the battery charging light."));
    }

    let mut power = Vec::new();
    if has(PF_POWER) {
        power.push(choice(
            "power",
            "Power mode",
            &POWERS,
            rec[PR_POWER],
            // The ladder's own numbers (power.c's `ladders[]`); the window
            // draws the bold and the line breaks.
            "How soon the keyboard dims and sleeps on battery.\n\
             **Always on**: Never dims or sleeps\n\
             **Balanced**: Dims after 10 minutes, sleeps after 20\n\
             **Power saver**: Dims after 1 minute, sleeps after 3\n\
             **Lights out**: Keeps lights off and sleeps after 1 minute",
        ));
    }

    // 12-10: the orientation, last: a fix for a wrong screen, not a setting
    // to change often. Only a firmware that has it says what the panel is.
    let mut trouble = Vec::new();
    if caps.write {
        trouble.push(field(
            "reset",
            "Reset settings",
            "action",
            0,
            String::new(),
            "Every setting back to its default. Profiles and the screen orientation are kept.",
        ));
    }
    if caps.orient == 1 || caps.orient == 2 {
        trouble.push(choice(
            "orientation",
            "Screen orientation",
            &ORIENTS,
            caps.orient,
            "If the keyboard's screen shows upside down with its colors inverted, your keyboard has the other screen panel: choose Flipped. It's kept through firmware updates, and loading a profile doesn't change it.",
        ));
    }

    let profiles = block.filter(|_| caps.load).map(|b| profiles_section(b, rec, caps));
    let sections: Vec<Value> = [
        profiles,
        section("Lighting", lighting),
        section("Screen", screen),
        section("Indicators", indicators),
        section("Power", power),
        section("Troubleshooting", trouble),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut out = json!({ "ok": true, "editable": caps.editable, "sections": sections, "side": caps.side, "profile_writes": caps.write });
    if !caps.editable {
        out["not_editable"] = json!(NOT_EDITABLE);
    }
    out
}

/// The live record as sub 4's look takes it (`[4]` 1, 12-10): an edit open
/// on the keyboard's knob is left alone, where a backup's read cancels it
/// (codex, the code's review, 2). Only a firmware with sub 9 has the look; an
/// older one ignores `[4]` and cancels, so the window doesn't poll it.
fn read_look(wire: &impl Wire) -> Result<[u8; REC], ProfilesError> {
    let r = profiles::xfer(wire, 4, &[1], &[])?;
    if r[31] != profiles::ST_OK {
        return Err(ProfilesError::Refused(format!("the live read was refused: {}", profiles::status_name(r[31]))));
    }
    let mut live = [0u8; REC];
    live.copy_from_slice(&r[4..4 + REC]);
    if !profiles::rec_ok(&live) {
        return Err(ProfilesError::Refused("the board's live record failed its own crc".into()));
    }
    Ok(live)
}

/// The keyboard's settings now: sub 7, then the live record (a look where
/// the firmware has one), and the profiles where it loads them.
fn describe_now(wire: &impl Wire, cache: &mut ProfileCache) -> Value {
    let mut read = || -> Result<Value, ProfilesError> {
        let c = caps(wire)?;
        let rec = if c.editable { read_look(wire)? } else { profiles::read_live(wire)? };
        let block = if c.load { Some(cache.block(wire, c)?.to_vec()) } else { None };
        Ok(describe_with(&rec, c, block.as_deref()))
    };
    read().unwrap_or_else(|e| refusal(&format!("the keyboard's settings couldn't be read: {e}"), false))
}

/// Skipped: a look asked of a firmware without one. Nothing read or written.
fn skipped() -> Value {
    json!({ "ok": false, "busy": false, "skipped": true, "why": "this keyboard's firmware can't be read without cancelling an edit on its knob" })
}

fn fresh(at: u64) -> bool {
    let now = now_ms();
    now.saturating_sub(at) <= SET_FRESH_MS && at <= now + 2_000
}

/// Whether this keyboard's firmware has the look (and sub 9 with it).
fn has_look(wire: &impl Wire) -> Result<bool, Value> {
    caps(wire).map(|c| c.editable).map_err(|e| refusal(&format!("the keyboard's settings couldn't be read: {e}"), false))
}

/// A request answered on the board's handle: the loop's, between its own
/// transactions. A change is one field, merged by the firmware into what it
/// has now (sub 9), and its answer is the settings read back after it.
pub fn answer(wire: &impl Wire, req: &Request, cache: &mut ProfileCache) -> Value {
    match *req {
        Request::Describe { look } => {
            if look {
                match has_look(wire) {
                    Ok(true) => {}
                    Ok(false) => return skipped(),
                    Err(v) => return v,
                }
            }
            describe_now(wire, cache)
        }
        Request::Set { field, value, at } => {
            if !fresh(at) {
                return refusal("the change came too late to apply (was the agent paused?): not applied", false);
            }
            match caps(wire) {
                Ok(c) if c.editable => {}
                Ok(_) => return refusal(NOT_EDITABLE, false),
                Err(e) => return refusal(&format!("the keyboard's settings couldn't be read: {e}"), false),
            }
            // Busy while a flip of the Win/Mac switch settles (200-300 ms)
            // or a wake's recovery runs: asked again for up to 600 ms.
            // Fresh again before every write (codex, the code's third review, 2).
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(600);
            let mut sent = profiles::xfer(wire, 9, &[field, value], &[4, 5]);
            while matches!(&sent, Ok(r) if r[6] == profiles::ST_BUSY) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if !fresh(at) {
                    return refusal("the change came too late to apply: not applied", false);
                }
                sent = profiles::xfer(wire, 9, &[field, value], &[4, 5]);
            }
            match sent {
                Ok(r) if r[6] == profiles::ST_OK => describe_now(wire, cache),
                Ok(r) => refusal(&format!("the keyboard refused it: {}", profiles::status_name(r[6])), r[6] == profiles::ST_BUSY),
                Err(e) => refusal(&format!("the change may not have reached the keyboard: {e}"), false),
            }
        }
        Request::Load { slot, side, at } => {
            if !fresh(at) {
                return refusal("the load came too late to apply (was the agent paused?): not applied", false);
            }
            match caps(wire) {
                Ok(c) if c.load => {}
                Ok(_) => return refusal("this keyboard's firmware can't load a profile from the app", false),
                Err(e) => return refusal(&format!("the keyboard's settings couldn't be read: {e}"), false),
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(600);
            let mut sent = profiles::xfer(wire, 10, &[slot, side], &[4]);
            while matches!(&sent, Ok(r) if r[5] == profiles::ST_BUSY) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if !fresh(at) {
                    return refusal("the load came too late to apply: not applied", false);
                }
                sent = profiles::xfer(wire, 10, &[slot, side], &[4]);
            }
            match sent {
                Ok(r) if r[5] == profiles::ST_OK || r[5] == profiles::ST_OK_EFFECT_SKIPPED => describe_now(wire, cache),
                // Bad: the switch is on another side than the window saw.
                Ok(r) if r[5] == 1 => refusal("the Win/Mac switch moved since: not loaded", false),
                Ok(r) => refusal(&format!("the keyboard didn't load it: {}", profiles::status_name(r[5])), r[5] == profiles::ST_BUSY),
                Err(e) => refusal(&format!("the load may not have reached the keyboard: {e}"), false),
            }
        }
        Request::Write { op, slot, name, side, at, crc } => {
            if !fresh(at) {
                return refusal("the change came too late to apply (was the agent paused?): not applied", false);
            }
            match caps(wire) {
                Ok(c) if c.write => {}
                Ok(_) => return refusal("this keyboard's firmware can't change profiles from the app", false),
                Err(e) => return refusal(&format!("the keyboard's settings couldn't be read: {e}"), false),
            }
            let mut body = [0u8; 17];
            body[..3].copy_from_slice(&[op, slot, side]);
            body[3..15].copy_from_slice(&name);
            if let Some(c) = crc {
                body[15..].copy_from_slice(&[1, c]);
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(600);
            let mut sent = profiles::xfer(wire, 11, &body, &[4]);
            while matches!(&sent, Ok(r) if r[31] == profiles::ST_BUSY) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if !fresh(at) {
                    return refusal("the change came too late to apply: not applied", false);
                }
                sent = profiles::xfer(wire, 11, &body, &[4]);
            }
            // A save with a name (Save as New): the rename after it, on the
            // slot the keyboard chose ([30]).
            if let (1, Ok(r)) = (op, &sent) {
                if r[31] == profiles::ST_OK && name[0] != 0 {
                    let mut b = body;
                    b[..2].copy_from_slice(&[2, r[30]]);
                    b[15..].copy_from_slice(&[0, 0]);   // the slot just saved: no crc to check
                    let saved = r[30];
                    let named = profiles::xfer(wire, 11, &b, &[4]);
                    if !matches!(&named, Ok(n) if n[31] == profiles::ST_OK) {
                        // Saved, not named: said so, or a retry would save
                        // a second one (codex, P2's review, 4).
                        let mut v = describe_now(wire, cache);
                        v["ok"] = json!(false);
                        v["why"] = json!(format!("saved as Profile {}, but the name didn't take: rename it", saved + 1));
                        return v;
                    }
                }
            }
            match sent {
                Ok(r) if r[31] == profiles::ST_OK || r[31] == profiles::ST_OK_EFFECT_SKIPPED => describe_now(wire, cache),
                Ok(r) if r[31] == 1 => refusal("the Win/Mac switch moved since: not done", false),
                Ok(r) if r[31] == 2 => refusal("that profile has changed since it was shown: not done", false),
                Ok(r) if r[31] == profiles::ST_INVALID && op == 1 => refusal("all seven profiles are saved: delete one first", false),
                Ok(r) => refusal(&format!("the keyboard didn't do it: {}", profiles::status_name(r[31])), r[31] == profiles::ST_BUSY),
                Err(e) => refusal(&format!("the change may not have reached the keyboard: {e}"), false),
            }
        }
        Request::Flush { look } => {
            if look {
                match has_look(wire) {
                    Ok(true) => {}
                    Ok(false) => return json!({ "ok": true, "skipped": true }),
                    Err(v) => return v,
                }
            }
            flush(wire)
        }
    }
}

fn flush(wire: &impl Wire) -> Value {
    match profiles::xfer(wire, 6, &[], &[]) {
            Ok(r) if r[4] == profiles::ST_OK => json!({ "ok": true }),
            Ok(r) => refusal(&format!("the keyboard couldn't save: {}", profiles::status_name(r[4])), r[4] == profiles::ST_BUSY),
            Err(e) => refusal(&format!("the keyboard couldn't save: {e}"), false),
    }
}

/// An answer that isn't a description: the keyboard busy, absent, or the
/// request not understood.
pub fn refusal(why: &str, busy: bool) -> Value {
    json!({ "ok": false, "busy": busy, "why": why })
}

/// A request the window may send: the settings; one changed (`{"op":"set",
/// "key":"hue","value":17}`, the field's raw byte); the keyboard's deferred
/// saves now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `look`: the window's own reads (its poll, its return to the front):
    /// only from a firmware whose read leaves an edit open on the knob alone,
    /// and skipped on any other, whatever keyboard the window last showed
    /// (codex, the code's third review, 4).
    Describe { look: bool },
    /// `at`: when the user made the change, in Unix ms.
    Set { field: u8, value: u8, at: u64 },
    /// `look`: the window's closing save, skipped on a firmware without the
    /// look (a keyboard swapped in since the change: a flush there would
    /// cancel its knob edit; codex, the code's third review, 1).
    Flush { look: bool },
    /// A saved profile loaded (sub 10), `at` as a change's; `side` the
    /// switch's side the window saw (`describe`'s, 1 Windows, 2 the Mac, 0
    /// any), which the firmware checks at the load.
    Load { slot: u8, side: u8, at: u64 },
    /// A profile's write (sub 11): `op` PWR_* (1 save, 2 rename, 3 delete,
    /// 4 Reset settings), `slot` (a save's 0xFF the first free), a rename's
    /// name (ASCII 0x20-0x7E, NUL-padded), `side` and `at` as a load's.
    Write { op: u8, slot: u8, name: [u8; 12], side: u8, at: u64, crc: Option<u8> },
}

/// A change older than this is refused, never applied: its sender gave up
/// (the socket's 10 s, the window's 12) and a paused agent (a flash's)
/// mustn't apply it later over what a restore put back (codex, the code's
/// second review, 2).
const SET_FRESH_MS: u64 = 8_000;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn parse(line: &str) -> Result<Request, String> {
    let v: Value = serde_json::from_str(line.trim()).map_err(|e| format!("not a request: {e}"))?;
    let look = v.get("look").and_then(Value::as_bool).unwrap_or(false);
    match v.get("op").and_then(Value::as_str) {
        Some("describe") => Ok(Request::Describe { look }),
        Some("flush") => Ok(Request::Flush { look }),
        Some(op @ ("save" | "rename" | "delete" | "reset")) => {
            let code = match op {
                "save" => 1,
                "rename" => 2,
                "delete" => 3,
                _ => 4,
            };
            let slot = match (op, v.get("slot").and_then(Value::as_u64)) {
                ("reset", _) => 0,
                ("save", None) => 0xFF,
                (_, Some(n)) if n < 7 => n as u8,
                _ => return Err(format!("a {op} names its slot, 0-6")),
            };
            let mut name = [0u8; 12];
            // A rename's name, or a save's (Save as New, named in one go).
            if op == "rename" || (op == "save" && v.get("name").is_some()) {
                let n = v.get("name").and_then(Value::as_str).ok_or("a rename carries its name")?;
                if n.len() > 12 || !n.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
                    return Err("a profile's name is up to 12 plain ASCII characters".into());
                }
                name[..n.len()].copy_from_slice(n.as_bytes());
            }
            let at = v.get("at").and_then(Value::as_u64).ok_or("a profile's change carries when it was sent (\"at\", Unix ms)")?;
            let side = v.get("side").and_then(Value::as_u64).filter(|&n| n <= 2).unwrap_or(0) as u8;
            let crc = v.get("crc").and_then(Value::as_u64).filter(|&n| n <= 255).map(|n| n as u8);
            Ok(Request::Write { op: code, slot, name, side, at, crc })
        }
        Some("load") => {
            let slot = v.get("slot").and_then(Value::as_u64).filter(|&n| n < 7).ok_or("a load names its slot, 0-6")? as u8;
            let at = v.get("at").and_then(Value::as_u64).ok_or("a load carries when it was sent (\"at\", Unix ms)")?;
            let side = v.get("side").and_then(Value::as_u64).filter(|&n| n <= 2).unwrap_or(0) as u8;
            Ok(Request::Load { slot, side, at })
        }
        Some("set") => {
            let key = v.get("key").and_then(Value::as_str).ok_or("a change names its key")?;
            let field = FIELDS.iter().find(|&&(k, _)| k == key).map(|&(_, f)| f).ok_or_else(|| format!("no setting {key:?}"))?;
            let value = v
                .get("value")
                .and_then(Value::as_u64)
                .and_then(|n| u8::try_from(n).ok())
                .ok_or("a change's value is a byte, 0-255")?;
            let at = v.get("at").and_then(Value::as_u64).ok_or("a change carries when it was sent (\"at\", Unix ms)")?;
            Ok(Request::Set { field, value, at })
        }
        Some(other) => Err(format!("unknown op {other:?}")),
        None => Err("a request names its op".into()),
    }
}

/// A request waiting for the loop, and where its answer goes.
pub struct Pending {
    pub request: Result<Request, String>,
    reply: std::sync::mpsc::Sender<Value>,
}

impl Pending {
    pub fn answer(self, v: Value) {
        let _ = self.reply.send(v);
    }
}

/// The socket and the loop's side of it. On a platform without one yet
/// (Windows, until its named pipe), nothing ever arrives and [`Server::wait`]
/// is a sleep.
pub struct Server {
    queue: std::sync::mpsc::Receiver<Pending>,
    wake: std::sync::mpsc::Receiver<()>,
    /// [`Server::none`]'s senders, kept so its channels never disconnect.
    _keep: Option<(std::sync::mpsc::Sender<Pending>, std::sync::mpsc::Sender<()>)>,
    /// A pass stopped at [`SERVE_MAX`] with requests left: the next wait
    /// doesn't sleep.
    backlog: std::cell::Cell<bool>,
}

/// Requests a pass answers at most, so a busy client can't hold the loop
/// from its clock and its text (codex, the code's review, 4).
const SERVE_MAX: usize = 4;

/// How long the socket's thread waits for the loop's answer: the loop serves
/// requests at its next pass, which a request wakes; a clock transaction in
/// progress is the longest it waits.
const ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// One connection's requests, a line each, queued for the loop and each
/// answered within [`ANSWER_WITHIN`], until the client closes: the pipe's
/// (Windows), as the socket's thread does it.
#[cfg(windows)]
fn converse(read: impl std::io::Read, mut write: impl std::io::Write, qt: &std::sync::mpsc::Sender<Pending>, wt: &std::sync::mpsc::Sender<()>) {
    use std::io::BufRead;
    for line in std::io::BufReader::new(read).lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        let (rt, rr) = std::sync::mpsc::channel();
        if qt.send(Pending { request: parse(&line), reply: rt }).is_err() {
            return;
        }
        let _ = wt.send(());
        let answer = rr.recv_timeout(ANSWER_WITHIN).unwrap_or_else(|_| refusal("the agent didn't answer in time", true));
        if writeln!(write, "{answer}").and_then(|_| write.flush()).is_err() {
            return;
        }
    }
}

impl Server {
    /// A server that never hears anything (no socket, or one that couldn't be
    /// made).
    pub fn none() -> Server {
        let (qt, queue) = std::sync::mpsc::channel();
        let (wt, wake) = std::sync::mpsc::channel();
        Server { queue, wake, _keep: Some((qt, wt)), backlog: Default::default() }
    }

    /// The socket at `path` (per user, mode 0600), its listener on a thread
    /// of its own. A stale socket file from an earlier run is replaced; a
    /// path that isn't a socket is left alone and refused.
    #[cfg(unix)]
    pub fn start(path: &std::path::Path) -> Result<Server, String> {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        use std::os::unix::net::UnixListener;
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_socket() => std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?,
            Ok(_) => return Err(format!("{} is there and isn't a socket: not replaced", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
        let listener = UnixListener::bind(path).map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| format!("{}: {e}", path.display()))?;
        let (qt, queue) = std::sync::mpsc::channel::<Pending>();
        let (wt, wake) = std::sync::mpsc::channel::<()>();
        std::thread::Builder::new()
            .name("settings".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    let Ok(conn) = conn else { continue };
                    let (qt, wt) = (qt.clone(), wt.clone());
                    // One thread a connection: a window that stops reading
                    // never holds the listener.
                    let _ = std::thread::Builder::new().name("settings-conn".into()).spawn(move || {
                        let Ok(read) = conn.try_clone() else { return };
                        let mut write = conn;
                        for line in BufReader::new(read).lines() {
                            let Ok(line) = line else { return };
                            if line.trim().is_empty() {
                                continue;
                            }
                            let (rt, rr) = std::sync::mpsc::channel();
                            if qt.send(Pending { request: parse(&line), reply: rt }).is_err() {
                                return;
                            }
                            let _ = wt.send(());
                            let answer = rr
                                .recv_timeout(ANSWER_WITHIN)
                                .unwrap_or_else(|_| refusal("the agent didn't answer in time", true));
                            if writeln!(write, "{answer}").and_then(|_| write.flush()).is_err() {
                                return;
                            }
                        }
                    });
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Server { queue, wake, _keep: None, backlog: Default::default() })
    }

    /// Windows: a named pipe standing for the socket at `path`, per user and
    /// status folder, owned by the user and open to the user alone
    /// (`platform/windows/settings_pipe.rs`). A name already taken (another
    /// agent, or another account first) is refused.
    #[cfg(windows)]
    pub fn start(path: &std::path::Path) -> Result<Server, String> {
        let (qt, queue) = std::sync::mpsc::channel::<Pending>();
        let (wt, wake) = std::sync::mpsc::channel::<()>();
        crate::platform::windows::settings_pipe::listen(path, std::sync::Arc::new(move |conn: std::fs::File| converse(&conn, &conn, &qt, &wt)))?;
        Ok(Server { queue, wake, _keep: None, backlog: Default::default() })
    }

    /// The requests waiting, up to [`SERVE_MAX`], each answered by `answer`
    /// (the loop's own pass: it opens the board as its clock and text do).
    pub fn serve(&self, mut answer: impl FnMut(&Result<Request, String>) -> Value) {
        self.backlog.set(false);
        for _ in 0..SERVE_MAX {
            let Ok(p) = self.queue.try_recv() else { return };
            let v = answer(&p.request);
            p.answer(v);
        }
        self.backlog.set(true);
    }

    /// The loop's sleep, cut short by a request; none after a pass that left
    /// some. A channel whose sender is gone (the listener's thread ended)
    /// still sleeps: `recv_timeout` would return at once, and the loop spin
    /// (codex, the code's review, 3).
    pub fn wait(&self, d: std::time::Duration) {
        if self.backlog.get() {
            return;
        }
        match self.wake.recv_timeout(d) {
            // Coalesced: one pass serves every request that woke it.
            Ok(()) => while self.wake.try_recv().is_ok() {},
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(d),
        }
    }
}

/// One request to the running agent's socket, and its answer: the CLI's
/// `ak820 settings get`, and a test of the path the window takes.
#[cfg(unix)]
pub fn ask(path: &std::path::Path, request: &str) -> Result<Value, String> {
    use std::io::{BufRead, BufReader, Write};
    let mut s = std::os::unix::net::UnixStream::connect(path)
        .map_err(|e| format!("{}: {e} (is AK820 Agent's agent running?)", path.display()))?;
    s.set_read_timeout(Some(ANSWER_WITHIN + std::time::Duration::from_secs(2))).map_err(|e| e.to_string())?;
    writeln!(s, "{request}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| format!("the agent's answer: {e}"))
}

/// The same over the agent's pipe (Windows): `path` names the socket it
/// stands for, beside the status file. Checked as the agent's own (its
/// owner this user) before anything is written.
#[cfg(windows)]
pub fn ask(path: &std::path::Path, request: &str) -> Result<Value, String> {
    let deadline = std::time::Instant::now() + ANSWER_WITHIN + std::time::Duration::from_secs(2);
    let mut c = crate::platform::windows::settings_pipe::connect(path, std::time::Duration::from_secs(2))?;
    let line = c.exchange(request, deadline)?;
    serde_json::from_str(&line).map_err(|e| format!("the agent's answer: {e}"))
}

/// A description as lines for a terminal: each section, each field's name
/// and value.
pub fn lines(d: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if d["ok"] != true {
        out.push(format!("not now: {}", d["why"].as_str().unwrap_or("?")));
        return out;
    }
    for s in d["sections"].as_array().into_iter().flatten() {
        out.push(s["title"].as_str().unwrap_or("?").to_string());
        for f in s["fields"].as_array().into_iter().flatten() {
            if f["kind"] == "profile" {
                let mark = if f["active"] == true { if f["modified"] == true { "*" } else { "<" } } else if f.get("other_side").is_some() { "~" } else { " " };
                // The slot as the CLI's commands number it (1-7), gaps and all
                // (codex, P2's review, 5).
                let slot = f["raw"].as_u64().unwrap_or(0) + 1;
                out.push(format!("  {} {} {:<14} {}", mark, slot, f["name"].as_str().unwrap_or("?"), f["explain"].as_str().unwrap_or("")));
            } else {
                out.push(format!("  {:<16} {}", f["name"].as_str().unwrap_or("?"), f["display"].as_str().unwrap_or("?")));
            }
        }
    }
    if let Some(why) = d["not_editable"].as_str() {
        out.push(format!("(read-only: {why})"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// White's live record on 12-10 (its 09:19 backup).
    fn white() -> [u8; REC] {
        let hex = "01bf0102b1db21e7640100090b000000000000000000000000005c";
        let v: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        v.try_into().unwrap()
    }

    fn find<'a>(d: &'a Value, key: &str) -> &'a Value {
        d["sections"].as_array().unwrap().iter().flat_map(|s| s["fields"].as_array().unwrap()).find(|f| f["key"] == key).unwrap()
    }

    #[test]
    fn whites_record_reads_as_its_menu_shows_it() {
        let d = describe(&white(), Caps::default());
        assert_eq!(d["ok"], true);
        assert_eq!(d["editable"], false);
        assert_eq!(d["not_editable"], NOT_EDITABLE);
        let titles: Vec<&str> = d["sections"].as_array().unwrap().iter().map(|s| s["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["Lighting", "Screen", "Indicators", "Power"]);
        let shown = |k: &str| find(&d, k)["display"].as_str().unwrap().to_string();
        assert_eq!(shown("lights"), "On");
        assert_eq!(shown("effect"), "Alphas/Mods");
        assert_eq!(shown("brightness"), "13%"); // 33 of 255
        assert_eq!(shown("hue"), "248"); // 177 * 360 / 256
        assert_eq!(shown("saturation"), "86%");
        // Alphas/Mods: the speed byte is the second colour's offset.
        assert_eq!(find(&d, "speed")["name"], "Second color");
        assert_eq!(shown("speed"), "+324");
        // Its swatch is the second colour itself: 177 + 231 wraps to 152.
        assert_eq!(find(&d, "speed")["swatch"], 152);
        assert_eq!(shown("screen"), "100%");
        assert_eq!(shown("clock"), "12-hour with seconds");
        assert_eq!(shown("music"), "Time remaining");
        assert_eq!(shown("readout"), "Both");
        assert_eq!(shown("font"), "10px");
        assert_eq!(shown("lock_lights"), "1%");
        assert_eq!(shown("charging_light"), "Off");
        assert_eq!(shown("power"), "Always on");
        // Its explanation: a line, then a mode a line, for the window's Markdown.
        let lines: Vec<&str> = find(&d, "power")["explain"].as_str().unwrap().lines().collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[2], "**Balanced**: Dims after 10 minutes, sleeps after 20");
        for f in d["sections"].as_array().unwrap().iter().flat_map(|s| s["fields"].as_array().unwrap()) {
            assert!(!f["explain"].as_str().unwrap().is_empty(), "{f}");
        }
    }

    #[test]
    fn custom_effect_has_a_named_dropdown_choice() {
        let mut r = white();
        r[PR_EFFECT] = 15;
        let d = describe(&r, Caps::default());
        let effect = find(&d, "effect");
        assert_eq!(effect["raw"], 15);
        assert_eq!(effect["display"], "Custom");
        assert!(effect["choices"].as_array().unwrap().contains(&json!({ "value": 15, "label": "Custom" })));

        r[PR_EFFECT] = 255;
        let d = describe(&r, Caps::default());
        assert_eq!(find(&d, "effect")["display"], "Unknown (255)");
    }

    #[test]
    fn other_effects_show_speed_and_odd_bytes_show_as_unknown() {
        let mut r = white();
        r[PR_EFFECT] = 12; // Drift
        r[PR_SPEED] = 128;
        r[PR_BVIEW] = BV_ICON | BV_SMALL;
        r[PR_CLOCK] = 0x07; // out of range
        let d = describe(&r, Caps { editable: true, orient: 2, ..Caps::default() });
        assert_eq!(d["editable"], true);
        assert_eq!(find(&d, "orientation")["display"], "Flipped");
        assert!(d.get("not_editable").is_none());
        assert_eq!(find(&d, "speed")["name"], "Speed");
        assert_eq!(find(&d, "speed")["display"], "50%");
        assert_eq!(find(&d, "readout")["display"], "Icon only");
        assert_eq!(find(&d, "font")["display"], "8px");
        assert_eq!(find(&d, "clock")["display"], "Unknown (7)");
    }

    #[test]
    fn a_record_without_a_field_says_nothing_of_it() {
        let mut r = white();
        r[PR_FIELDS] = PF_LIGHTING | PF_POWER;
        let d = describe(&r, Caps::default());
        let titles: Vec<&str> = d["sections"].as_array().unwrap().iter().map(|s| s["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["Lighting", "Power"]);
        // An empty or unsaved record: nothing.
        r[PR_STATE] = 0;
        assert!(describe(&r, Caps::default())["sections"].as_array().unwrap().is_empty());
    }

    #[test]
    fn a_server_without_a_socket_still_sleeps() {
        let s = Server::none();
        let t = std::time::Instant::now();
        s.wait(std::time::Duration::from_millis(60));
        assert!(t.elapsed() >= std::time::Duration::from_millis(50), "{:?}", t.elapsed());
        let mut n = 0;
        s.serve(|_| {
            n += 1;
            refusal("", false)
        });
        assert_eq!(n, 0);
    }

    #[test]
    fn requests_parse_strictly() {
        assert_eq!(parse(r#"{"op":"describe"}"#), Ok(Request::Describe { look: false }));
        assert_eq!(parse(r#"{"op":"flush"}"#), Ok(Request::Flush { look: false }));
        assert_eq!(parse(r#"{"op":"set","key":"hue","value":17,"at":5}"#), Ok(Request::Set { field: 3, value: 17, at: 5 }));
        assert_eq!(parse(r#"{"op":"set","key":"orientation","value":2,"at":5}"#), Ok(Request::Set { field: 15, value: 2, at: 5 }));
        assert!(parse(r#"{"op":"set","key":"hue","value":17}"#).is_err(), "a change carries its time");
        assert!(parse(r#"{"op":"set"}"#).is_err());
        assert!(parse(r#"{"op":"set","key":"hue","value":256}"#).is_err());
        assert!(parse(r#"{"op":"set","key":"hue","value":-1}"#).is_err());
        assert!(parse(r#"{"op":"set","key":"nope","value":1}"#).is_err());
        assert!(parse("describe").is_err());
        assert!(parse("{}").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_socket_queues_wakes_and_answers() {
        use std::io::{BufRead, BufReader, Write};
        let dir = std::env::temp_dir().join(format!("ak820-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.sock");
        let server = Server::start(&path).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let client = std::thread::spawn({
            let path = path.clone();
            move || {
                let mut s = std::os::unix::net::UnixStream::connect(&path).unwrap();
                writeln!(s, r#"{{"op":"describe"}}"#).unwrap();
                let mut line = String::new();
                BufReader::new(s).read_line(&mut line).unwrap();
                line
            }
        });
        // The request wakes the wait, and the loop's pass answers it.
        let t = std::time::Instant::now();
        server.wait(std::time::Duration::from_secs(5));
        assert!(t.elapsed() < std::time::Duration::from_secs(4), "woken, not timed out");
        let mut seen = 0;
        server.serve(|r| {
            seen += 1;
            assert_eq!(r, &Ok(Request::Describe { look: false }));
            describe(&white(), Caps::default())
        });
        assert_eq!(seen, 1);
        assert!(!server.backlog.get());
        let line = client.join().unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["ok"], true);
        // A second start replaces the stale socket; a file that isn't one is
        // never replaced.
        drop(server);
        assert!(Server::start(&path).is_ok());
        let plain = dir.join("plain");
        std::fs::write(&plain, "x").unwrap();
        assert!(Server::start(&plain).is_err());
        assert_eq!(std::fs::read_to_string(&plain).unwrap(), "x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Windows: the pipe as the socket, its name the agent's alone, and a
    /// client answered on each connection, one after another.
    #[cfg(windows)]
    #[test]
    fn the_pipe_queues_wakes_and_answers() {
        let dir = std::env::temp_dir().join(format!("ak820-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.sock");
        // Nobody serving: said plainly.
        let e = ask(&path, r#"{"op":"describe"}"#).unwrap_err();
        assert!(e.contains("isn't answering"), "{e}");
        let server = Server::start(&path).unwrap();
        // The name is this agent's: a second start is refused.
        assert!(Server::start(&path).is_err());
        for round in 0..3 {
            let client = std::thread::spawn({
                let path = path.clone();
                move || ask(&path, r#"{"op":"describe"}"#)
            });
            let t = std::time::Instant::now();
            server.wait(std::time::Duration::from_secs(5));
            assert!(t.elapsed() < std::time::Duration::from_secs(4), "woken, not timed out (round {round})");
            let mut seen = 0;
            server.serve(|r| {
                seen += 1;
                assert_eq!(r, &Ok(Request::Describe { look: false }));
                describe(&white(), Caps::default())
            });
            assert_eq!(seen, 1);
            let v = client.join().unwrap().unwrap();
            assert_eq!(v["ok"], true);
            assert_eq!(v["sections"][0]["title"], "Lighting");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A keyboard answering HC_PROFILES subs 4, 6, 7 and 9 as the firmware
    /// does: sub 9 merges one field into its live record; `sub9` false is a
    /// firmware from before it (sub 7's bit 3 clear).
    struct Kb {
        live: std::cell::RefCell<[u8; REC]>,
        orient: std::cell::Cell<u8>,
        sub9: bool,
        sets: std::cell::Cell<u32>,
        flushes: std::cell::Cell<u32>,
        /// Sub 9 answers busy this many times first (a flip settling).
        busy_left: std::cell::Cell<u32>,
        /// Sub 4's `[4]` as last asked: 1 a look; and the sub 4s asked.
        look: std::cell::Cell<u8>,
        reads: std::cell::Cell<u32>,
        /// The profiles' block (0xA4, the switch on the Mac), its generation,
        /// and the pages read; `load` false a firmware before sub 10.
        block: std::cell::RefCell<Vec<u8>>,
        gen: std::cell::Cell<u8>,
        pages: std::cell::Cell<u32>,
        load: bool,
        queue: std::cell::RefCell<std::collections::VecDeque<Vec<u8>>>,
    }

    impl Kb {
        fn new(sub9: bool) -> Kb {
            Kb {
                live: std::cell::RefCell::new(white()),
                orient: std::cell::Cell::new(1),
                sub9,
                sets: Default::default(),
                flushes: Default::default(),
                busy_left: Default::default(),
                look: Default::default(),
                reads: Default::default(),
                block: std::cell::RefCell::new(Self::block()),
                gen: Default::default(),
                pages: Default::default(),
                load: sub9,
                queue: Default::default(),
            }
        }
    }

    impl Kb {
        /// Slot 0 "Purple/Blue", white's live settings; slot 1 unnamed, hue 0;
        /// the Mac's side on slot 0, Windows' on slot 1.
        fn block() -> Vec<u8> {
            let mut b = vec![0u8; 2 + 8 * REC];
            b[0] = 0xA4;
            b[1] = 0x01;
            let mut r0 = white();
            r0[PR_FIELDS] = 0x7F;
            r0[14..25].copy_from_slice(b"Purple/Blue");
            r0[26] = crate::firmware::profiles::crc8(&r0[1..26]);
            b[2..2 + REC].copy_from_slice(&r0);
            let mut r1 = white();
            r1[PR_FIELDS] = 0x3F;
            r1[PR_HUE] = 0;
            r1[26] = crate::firmware::profiles::crc8(&r1[1..26]);
            b[2 + REC..2 + 2 * REC].copy_from_slice(&r1);
            b
        }
    }

    impl Wire for Kb {
        fn write_report(&self, data: &[u8], _: std::time::Duration) -> Result<crate::hid::exchange::Sent, crate::hid::Error> {
            let mut r = data[1..].to_vec();
            let crc = |l: &mut [u8; REC]| l[26] = crate::firmware::profiles::crc8(&l[1..26]);
            match r[3] {
                4 => {
                    self.look.set(r[4]);
                    self.reads.set(self.reads.get() + 1);
                    r[4..4 + REC].copy_from_slice(&*self.live.borrow());
                    r[31] = 0;
                }
                6 => {
                    self.flushes.set(self.flushes.get() + 1);
                    r[4] = 0;
                }
                7 => {
                    let flags = 0x80 | if self.sub9 { 8 } else { 0 } | if self.load { 0x30 } else { 0 };
                    r[4..13].copy_from_slice(&[8, 27, 9, 26, 0xA4, 2, flags, self.orient.get(), self.gen.get()]);
                }
                0 => {
                    self.pages.set(self.pages.get() + 1);
                    let (b, p) = (self.block.borrow(), usize::from(r[4]));
                    let n = 26.min(b.len() - p * 26);
                    r[5] = 0;
                    r[6..6 + n].copy_from_slice(&b[p * 26..p * 26 + n]);
                }
                11 if self.load && r[6] != 0 && r[6] != 2 => r[31] = 1,   // the switch is on the Mac
                11 if self.load && r[19] == 1 && self.block.borrow()[2 + usize::from(r[5]) * REC + 26] != r[20] => r[31] = 2,
                11 if self.load => {
                    let (op, slot) = (r[4], r[5]);
                    let mut b = self.block.borrow_mut();
                    let free = (0..7).find(|&s| b[2 + s * REC] == 0);
                    let slot = usize::from(if op == 1 && slot == 0xFF { free.map_or(0xFF, |s| s as u8) } else { slot });
                    r[31] = match op {
                        1 if slot == 0xFF => 4,
                        1 => {
                            let mut rec = *self.live.borrow();
                            rec[PR_FIELDS] = 0x3F;
                            rec[26] = crate::firmware::profiles::crc8(&rec[1..26]);
                            b[2 + slot * REC..2 + (slot + 1) * REC].copy_from_slice(&rec);
                            0
                        }
                        2 => {
                            let o = 2 + slot * REC;
                            b[o + PR_FIELDS] |= 0x40;
                            let name: Vec<u8> = r[7..19].to_vec();
                            b[o + 14..o + 26].copy_from_slice(&name);
                            let crc = crate::firmware::profiles::crc8(&b[o + 1..o + 26]);
                            b[o + 26] = crc;
                            0
                        }
                        3 => {
                            b[2 + slot * REC] = 0;
                            0
                        }
                        _ => 0,
                    };
                    r[30] = slot as u8;
                    self.gen.set(self.gen.get() + 1);
                }
                10 if self.load && r[5] != 0 && r[5] != 2 => r[5] = 1,   // the switch is on the Mac
                10 if self.load => {
                    let slot = usize::from(r[4]);
                    let rec: Vec<u8> = self.block.borrow()[2 + slot * REC..2 + (slot + 1) * REC].to_vec();
                    let mut l = self.live.borrow_mut();
                    l[PR_RGB_ON..=PR_BVIEW].copy_from_slice(&rec[PR_RGB_ON..=PR_BVIEW]);
                    l[26] = crate::firmware::profiles::crc8(&l[1..26]);
                    self.block.borrow_mut()[1] = (slot as u8) << 4 | 0x01;
                    self.gen.set(self.gen.get() + 1);
                    r[5] = 0;
                }
                9 if self.sub9 && self.busy_left.get() > 0 => {
                    self.busy_left.set(self.busy_left.get() - 1);
                    r[6] = profiles::ST_BUSY;
                }
                9 if self.sub9 => {
                    self.sets.set(self.sets.get() + 1);
                    let mut l = self.live.borrow_mut();
                    r[6] = match (r[4], r[5]) {
                        (3, v) => {
                            l[PR_HUE] = v;
                            crc(&mut l);
                            0
                        }
                        (7, v) if v <= 100 => {
                            l[PR_LCD] = v;
                            crc(&mut l);
                            0
                        }
                        (7, _) => 4,
                        (15, v @ 1..=2) => {
                            self.orient.set(v);
                            0
                        }
                        _ => 1,
                    };
                }
                _ => r[0] = 0xFF,
            }
            let mut out = vec![0u8];
            out.extend(r);
            self.queue.borrow_mut().push_back(out);
            Ok(crate::hid::exchange::Sent::Yes)
        }
        fn read_report(&self, _: std::time::Duration) -> Result<Option<Vec<u8>>, crate::hid::Error> {
            Ok(self.queue.borrow_mut().pop_front())
        }
    }

    #[test]
    fn a_change_is_one_field_and_answers_with_the_settings_read_back() {
        let kb = Kb::new(true);
        let d = answer(&kb, &Request::Describe { look: false }, &mut ProfileCache::default());
        assert_eq!(d["editable"], true);
        assert_eq!(find(&d, "orientation")["display"], "Standard");
        let d = answer(&kb, &Request::Set { field: 3, value: 17, at: now_ms() }, &mut ProfileCache::default());
        assert_eq!(d["ok"], true, "{d}");
        assert_eq!(find(&d, "hue")["raw"], 17);
        assert_eq!(kb.live.borrow()[PR_HUE], 17);
        let d = answer(&kb, &Request::Set { field: 15, value: 2, at: now_ms() }, &mut ProfileCache::default());
        assert_eq!(find(&d, "orientation")["display"], "Flipped");
        // Refused: out of range; the settings unchanged.
        let d = answer(&kb, &Request::Set { field: 7, value: 101, at: now_ms() }, &mut ProfileCache::default());
        assert_eq!(d["ok"], false);
        assert!(d["why"].as_str().unwrap().contains("invalid"), "{d}");
        assert_eq!(kb.live.borrow()[PR_LCD], 100);
        assert_eq!(answer(&kb, &Request::Flush { look: false }, &mut ProfileCache::default())["ok"], true);
        assert_eq!(kb.flushes.get(), 1);
        // The window's read is a look: an edit open on the knob is left alone.
        answer(&kb, &Request::Describe { look: false }, &mut ProfileCache::default());
        assert_eq!(kb.look.get(), 1);
        // A flip settling: asked again until it's done.
        kb.busy_left.set(3);
        let d = answer(&kb, &Request::Set { field: 3, value: 40, at: now_ms() }, &mut ProfileCache::default());
        assert_eq!(d["ok"], true, "{d}");
        assert_eq!(kb.live.borrow()[PR_HUE], 40);
        // Still busy past 600 ms: refused as busy, nothing changed.
        kb.busy_left.set(1000);
        let d = answer(&kb, &Request::Set { field: 3, value: 41, at: now_ms() }, &mut ProfileCache::default());
        assert_eq!((d["ok"].clone(), d["busy"].clone()), (json!(false), json!(true)));
        assert_eq!(kb.live.borrow()[PR_HUE], 40);
        // A change its sender gave up on (a paused agent): refused, never sent.
        let sets = kb.sets.get();
        let d = answer(&kb, &Request::Set { field: 3, value: 42, at: now_ms() - SET_FRESH_MS - 1 }, &mut ProfileCache::default());
        assert_eq!(d["ok"], false);
        assert_eq!((kb.sets.get(), kb.live.borrow()[PR_HUE]), (sets, 40));
    }

    #[test]
    fn a_pass_answers_four_and_the_next_wait_doesnt_sleep() {
        let (qt, queue) = std::sync::mpsc::channel();
        let (wt, wake) = std::sync::mpsc::channel();
        let s = Server { queue, wake, _keep: Some((qt.clone(), wt)), backlog: Default::default() };
        let mut replies = Vec::new();
        for _ in 0..6 {
            let (rt, rr) = std::sync::mpsc::channel();
            qt.send(Pending { request: Ok(Request::Flush { look: false }), reply: rt }).unwrap();
            replies.push(rr);
        }
        let mut n = 0;
        s.serve(|_| {
            n += 1;
            json!({ "ok": true })
        });
        assert_eq!(n, SERVE_MAX);
        let t = std::time::Instant::now();
        s.wait(std::time::Duration::from_secs(2));
        assert!(t.elapsed() < std::time::Duration::from_millis(100), "a backlog doesn't sleep");
        s.serve(|_| {
            n += 1;
            json!({ "ok": true })
        });
        assert_eq!(n, 6);
        assert!(replies.iter().all(|r| r.try_recv().is_ok()), "every request answered");
    }

    #[test]
    fn an_older_firmware_is_read_only_and_never_sent_a_change() {
        let kb = Kb::new(false);
        let d = answer(&kb, &Request::Describe { look: false }, &mut ProfileCache::default());
        assert_eq!(d["editable"], false);
        assert!(d["sections"].as_array().unwrap().iter().all(|s| s["title"] != "Troubleshooting"));
        // The window's looks and its closing save: skipped, nothing read or
        // written (sub 4 would cancel an edit on the knob, sub 6 too).
        let reads = kb.reads.get();
        assert_eq!(answer(&kb, &Request::Describe { look: true }, &mut ProfileCache::default())["skipped"], true);
        assert_eq!(answer(&kb, &Request::Flush { look: true }, &mut ProfileCache::default())["skipped"], true);
        assert_eq!((kb.flushes.get(), kb.reads.get()), (0, reads));
        let d = answer(&kb, &Request::Set { field: 3, value: 17, at: now_ms() }, &mut ProfileCache::default());
        assert_eq!(d["ok"], false);
        assert_eq!(kb.sets.get(), 0, "sub 9 never sent");
        assert_eq!(kb.live.borrow()[PR_HUE], 0xB1);
    }

    fn section<'a>(d: &'a Value, title: &str) -> &'a Value {
        d["sections"].as_array().unwrap().iter().find(|s| s["title"].as_str().unwrap().starts_with(title)).unwrap()
    }

    #[test]
    fn the_profiles_show_their_side_and_star_and_load() {
        let kb = Kb::new(true);
        let mut cache = ProfileCache::default();
        let d = answer(&kb, &Request::Describe { look: true }, &mut cache);
        assert_eq!(d["sections"][0]["title"], "Profiles (Mac)", "first, titled by the switch's side");
        let p = &section(&d, "Profiles")["fields"];
        assert_eq!((p[0]["name"].clone(), p[0]["active"].clone(), p[0]["modified"].clone()), (json!("Purple/Blue"), json!(true), json!(false)));
        assert_eq!((p[1]["name"].clone(), p[1]["active"].clone()), (json!("Profile 2"), json!(false)));
        assert_eq!(p[0]["explain"], "Alphas/Mods, 13%");
        assert_eq!(p[1]["other_side"], "Windows", "the other side's, tagged");
        assert!(p[0].get("other_side").is_none());
        assert!(section(&d, "Profiles").get("note").is_none(), "no note with profiles listed");
        assert_eq!(d["side"], 2);
        // Read once: the same generation reads only its first page again.
        let pages = kb.pages.get();
        assert_eq!(pages, 9);
        let d = answer(&kb, &Request::Set { field: 3, value: 5, at: now_ms() }, &mut cache);
        assert_eq!(kb.pages.get(), pages + 1, "the first page only, without a new generation");
        let pages = pages + 1;
        assert_eq!(section(&d, "Profiles")["fields"][0]["modified"], true, "the *");
        // A load: its slot checked, the settings its, the block read again.
        let d = answer(&kb, &Request::Load { slot: 1, side: 2, at: now_ms() }, &mut cache);
        assert_eq!(d["ok"], true, "{d}");
        let p = &section(&d, "Profiles")["fields"];
        assert_eq!((p[0]["active"].clone(), p[1]["active"].clone(), p[1]["modified"].clone()), (json!(false), json!(true), json!(false)));
        assert_eq!(kb.live.borrow()[PR_HUE], 0);
        assert_eq!(kb.pages.get(), pages + 9, "all nine at a new generation");
        // For the side the window saw before a flip: refused, nothing loaded.
        let d = answer(&kb, &Request::Load { slot: 0, side: 1, at: now_ms() }, &mut cache);
        assert_eq!(d["ok"], false);
        assert!(d["why"].as_str().unwrap().contains("switch moved"), "{d}");
        assert_eq!(kb.live.borrow()[PR_HUE], 0);
        // A block without a known header (a restore cut before its commit):
        // no profiles listed.
        kb.block.borrow_mut()[0] = 0;
        kb.gen.set(kb.gen.get() + 1);
        let d = answer(&kb, &Request::Describe { look: true }, &mut cache);
        assert!(section(&d, "Profiles")["fields"].as_array().unwrap().is_empty());
        kb.block.borrow_mut()[0] = 0xA4;
        // Too late: refused, nothing loaded.
        let d = answer(&kb, &Request::Load { slot: 0, side: 2, at: now_ms() - SET_FRESH_MS - 1 }, &mut cache);
        assert_eq!(d["ok"], false);
        assert_eq!(kb.live.borrow()[PR_HUE], 0);
        assert!(parse(r#"{"op":"load","slot":7,"at":1}"#).is_err(), "the eighth record isn't a profile");
    }

    #[test]
    fn a_profile_saved_renamed_and_deleted_from_the_window() {
        let kb = Kb::new(true);
        let mut cache = ProfileCache::default();
        let d = answer(&kb, &Request::Describe { look: true }, &mut cache);
        assert_eq!(d["profile_writes"], true);
        assert!(section(&d, "Troubleshooting")["fields"].as_array().unwrap().iter().any(|f| f["key"] == "reset"));
        let names = |d: &Value| -> Vec<String> {
            section(d, "Profiles")["fields"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(names(&d), ["Purple/Blue", "Profile 2"]);
        let w = |op: &str, extra: Value| {
            let mut v = json!({ "op": op, "at": now_ms(), "side": 2 });
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            parse(&v.to_string()).unwrap()
        };
        let d = answer(&kb, &w("save", json!({})), &mut cache);
        assert_eq!(names(&d), ["Purple/Blue", "Profile 2", "Profile 3"], "{d}");
        let d = answer(&kb, &w("save", json!({ "name": "Night" })), &mut cache);
        assert_eq!(names(&d), ["Purple/Blue", "Profile 2", "Profile 3", "Night"], "saved and named in one go");
        let d = answer(&kb, &w("delete", json!({ "slot": 3 })), &mut cache);
        assert_eq!(names(&d).len(), 3);
        let d = answer(&kb, &w("rename", json!({ "slot": 2, "name": "Desk lamp" })), &mut cache);
        assert_eq!(names(&d), ["Purple/Blue", "Profile 2", "Desk lamp"]);
        // A delete for the profile once shown in slot 1, but the slot's crc
        // since changed: refused, nothing deleted.
        let crc1 = kb.block.borrow()[2 + REC + 26];
        let d = answer(&kb, &w("delete", json!({ "slot": 1, "crc": crc1 ^ 0x5A })), &mut cache);
        assert!(d["why"].as_str().unwrap().contains("changed since"), "{d}");
        assert_eq!(names(&answer(&kb, &Request::Describe { look: true }, &mut cache)).len(), 3);
        let d = answer(&kb, &w("delete", json!({ "slot": 1, "crc": crc1 })), &mut cache);
        assert_eq!(names(&d), ["Purple/Blue", "Desk lamp"]);
        assert_eq!(section(&d, "Profiles")["full"], false);
        // The side seen: refused once the switch has left it.
        let mut v = json!({ "op": "delete", "slot": 0, "at": now_ms(), "side": 1 });
        let d = answer(&kb, &parse(&v.to_string()).unwrap(), &mut cache);
        assert!(d["why"].as_str().unwrap().contains("switch moved"), "{d}");
        // Names the keyboard can't show, refused before anything is sent.
        v = json!({ "op": "rename", "slot": 0, "name": "Thirteen chars", "at": 1 });
        assert!(parse(&v.to_string()).is_err());
        v = json!({ "op": "rename", "slot": 0, "name": "Café", "at": 1 });
        assert!(parse(&v.to_string()).is_err());
    }
}
