//! The backup set: one per update, in the Python tools' file formats, so a set
//! either side makes restores on the other (`plans/FIRMWARE-UPDATE-PLAN.md`,
//! "The backups").
//!
//! A set is a directory: `keymap.json` (`ak820keymap.py`'s), `lighting.json`
//! (`ak820lighting.py`'s), `profiles.json` (`ak820profiles.py`'s, less its
//! `decoded`, which that tool recomputes to show a backup; absent on a
//! firmware before profiles) and `set.json` (what this set is: the source
//! board, the time, each part's result). It is **published only when every
//! part is written, synced and read back**: written into `<dir>.partial`, then
//! renamed to `<dir>`. A set that isn't published doesn't exist, so nothing
//! past the backup can run on half of one.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::hid::exchange::Wire;

use super::keymap::{self, Keymap};
use super::lighting::{self, Lighting};
use super::profiles::{self, Profiles, ProfilesError, Side, REC};

pub fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn from_hex(s: &str) -> Result<Vec<u8>, String> {
    let digit = |c: u8| -> Result<u8, String> {
        (c as char).to_digit(16).map(|d| d as u8).ok_or_else(|| format!("not hex: {:?}", c as char))
    };
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return Err("odd-length hex".into());
    }
    b.chunks(2).map(|p| Ok(digit(p[0])? << 4 | digit(p[1])?)).collect()
}

/// `ak820keymap.py`'s file.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct KeymapFile {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    #[serde(default)]
    pub saved: String,
    pub protocol: u16,
    pub layers: u8,
    pub rows: u8,
    pub cols: u8,
    pub keymap: String,
    #[serde(default)]
    pub encoders: Vec<Vec<[u16; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macros: Option<String>,
}

impl KeymapFile {
    pub fn new(km: &Keymap, saved: &str) -> KeymapFile {
        KeymapFile {
            comment: "Raw VIA dynamic-keymap buffer for the AJAZZ AK820 Pro. Restore with ak820keymap.py restore.".into(),
            saved: saved.into(),
            protocol: km.protocol,
            layers: km.layers,
            rows: km.rows,
            cols: km.cols,
            keymap: to_hex(&km.keymap),
            encoders: km.encoders.clone(),
            macros: km.macros.as_deref().map(to_hex),
        }
    }

    pub fn keymap(&self) -> Result<Keymap, String> {
        Ok(Keymap {
            protocol: self.protocol,
            layers: self.layers,
            rows: self.rows,
            cols: self.cols,
            keymap: from_hex(&self.keymap)?,
            encoders: self.encoders.clone(),
            macros: self.macros.as_deref().map(from_hex).transpose()?,
        })
    }
}

/// `ak820lighting.py`'s file: `keyboard.json`'s field names.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Copy, Clone)]
pub struct LightingFile {
    pub animation_index: u8,
    pub hue: u8,
    pub sat: u8,
    pub val: u8,
    pub speed: u8,
}

impl From<Lighting> for LightingFile {
    fn from(l: Lighting) -> Self {
        LightingFile { animation_index: l.animation_index, hue: l.hue, sat: l.sat, val: l.val, speed: l.speed }
    }
}

impl From<LightingFile> for Lighting {
    fn from(l: LightingFile) -> Self {
        Lighting { animation_index: l.animation_index, hue: l.hue, sat: l.sat, val: l.val, speed: l.speed }
    }
}

/// `ak820profiles.py`'s file, without `decoded`.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct ProfilesFile {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    #[serde(default)]
    pub saved: String,
    pub format: u8,
    pub switch: Option<String>,
    pub block: String,
    pub live: String,
}

impl ProfilesFile {
    pub fn new(p: &Profiles, saved: &str) -> ProfilesFile {
        ProfilesFile {
            comment: "AK820 Pro settings profiles and the live settings, as HC_PROFILES reads them. Restore with ak820profiles.py restore.".into(),
            saved: saved.into(),
            format: p.format,
            switch: p.switch.map(|s| s.name().to_string()),
            block: to_hex(&p.block),
            live: to_hex(&p.live),
        }
    }

    pub fn profiles(&self) -> Result<Profiles, String> {
        let live: [u8; REC] = from_hex(&self.live)?.try_into().map_err(|_| "the live record isn't 27 bytes".to_string())?;
        Ok(Profiles {
            format: self.format,
            switch: self.switch.as_deref().and_then(Side::from_name),
            block: from_hex(&self.block)?,
            live,
        })
    }
}

/// What a set is.
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone)]
pub struct SetFile {
    pub saved: String,
    /// Health page 6's token, as `0x%08x`.
    pub source_token: String,
    /// The board's USB location (`locationID` on the Mac).
    pub location: String,
    /// Each part's result: `saved`, or why not (`none: a firmware before
    /// profiles`).
    pub keymap: String,
    pub lighting: String,
    pub profiles: String,
}

/// A set in memory.
#[derive(Debug, PartialEq, Eq)]
pub struct BackupSet {
    pub set: SetFile,
    pub keymap: Keymap,
    pub lighting: Lighting,
    /// `None` on a firmware before profiles (`HC_PROFILES` unhandled).
    pub profiles: Option<Profiles>,
}

/// Read everything off the board. Every failure is fatal, as `flash.sh`
/// makes it, but one: a firmware before profiles, whose lighting backup then
/// stands for the live settings.
pub fn take(wire: &impl Wire, saved: &str, source_token: u32, location: &str) -> Result<BackupSet, String> {
    let keymap = keymap::dump(wire).map_err(|e| format!("the keymap's backup failed: {e}"))?;
    let lighting = lighting::read(wire).map_err(|e| format!("the lighting's backup failed: {e}"))?;
    let (profiles, said) = match profiles::snapshot(wire) {
        Ok(p) => (Some(p), "saved".to_string()),
        Err(ProfilesError::Unhandled) => (None, "none: a firmware before profiles".to_string()),
        Err(e) => return Err(format!("the profiles' backup failed: {e}")),
    };
    if let Some(p) = &profiles {
        profiles::check_records(&p.block).map_err(|e| format!("the board's own profiles: {e}"))?;
    }
    Ok(BackupSet {
        set: SetFile {
            saved: saved.into(),
            source_token: format!("0x{source_token:08x}"),
            location: location.into(),
            keymap: "saved".into(),
            lighting: "saved".into(),
            profiles: said,
        },
        keymap,
        lighting,
        profiles,
    })
}

fn write_synced(path: &Path, text: &str) -> Result<(), String> {
    let mut f = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    f.sync_all().map_err(|e| format!("{}: {e}", path.display()))
}

fn json<T: Serialize>(v: &T) -> Result<String, String> {
    serde_json::to_string_pretty(v).map(|s| s + "\n").map_err(|e| e.to_string())
}

/// Write `set` as `dir`: into `<dir>.partial`, each file synced, the whole
/// read back and compared, then renamed into place. A `dir` that already
/// exists is refused: a published set is never overwritten.
pub fn publish(dir: &Path, set: &BackupSet) -> Result<(), String> {
    if dir.exists() {
        return Err(format!("{} already exists: a published set is never overwritten", dir.display()));
    }
    let partial = PathBuf::from(format!("{}.partial", dir.display()));
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    }
    fs::create_dir_all(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    let saved = &set.set.saved;
    write_synced(&partial.join("keymap.json"), &json(&KeymapFile::new(&set.keymap, saved))?)?;
    write_synced(&partial.join("lighting.json"), &json(&LightingFile::from(set.lighting))?)?;
    if let Some(p) = &set.profiles {
        write_synced(&partial.join("profiles.json"), &json(&ProfilesFile::new(p, saved))?)?;
    }
    write_synced(&partial.join("set.json"), &json(&set.set)?)?;
    let back = read(&partial)?;
    if back != *set {
        return Err(format!("the backup set read back differently from {}", partial.display()));
    }
    fs::rename(&partial, dir).map_err(|e| format!("publishing {}: {e}", dir.display()))?;
    if let Some(parent) = dir.parent() {
        // The rename itself made durable.
        if let Ok(d) = fs::File::open(parent) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

fn parse<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Read a set back (published or partial).
pub fn read(dir: &Path) -> Result<BackupSet, String> {
    let set: SetFile = parse(&dir.join("set.json"))?;
    let keymap = parse::<KeymapFile>(&dir.join("keymap.json"))?.keymap()?;
    let lighting = parse::<LightingFile>(&dir.join("lighting.json"))?.into();
    let pf = dir.join("profiles.json");
    let profiles = if pf.exists() { Some(parse::<ProfilesFile>(&pf)?.profiles()?) } else { None };
    Ok(BackupSet { set, keymap, lighting, profiles })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ak820-backup-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(format!("{}.partial", d.display()));
        d
    }

    fn sample() -> BackupSet {
        let mut live = [0u8; REC];
        live[0] = 1;
        live[26] = profiles::crc8(&live[1..26]);
        BackupSet {
            set: SetFile {
                saved: "2026-12-08 15:40:00".into(),
                source_token: "0xd9f6c353".into(),
                location: "0x01120000".into(),
                keymap: "saved".into(),
                lighting: "saved".into(),
                profiles: "saved".into(),
            },
            keymap: Keymap {
                protocol: 0x0C,
                layers: 4,
                rows: 6,
                cols: 15,
                keymap: (0..720).map(|i| (i % 7) as u8).collect(),
                encoders: vec![vec![[0x00E9, 0x00EA]]; 4],
                macros: Some(vec![b'h', b'i', 0, 0, 0]),
            },
            lighting: Lighting { animation_index: 9, hue: 191, sat: 255, val: 125, speed: 60 },
            profiles: Some(Profiles { format: 4, switch: Some(Side::Mac), block: vec![0xA4, 0xFF], live }),
        }
    }

    #[test]
    fn a_set_is_published_whole_and_reads_back_equal() {
        let d = scratch("whole");
        publish(&d, &sample()).unwrap();
        assert!(!PathBuf::from(format!("{}.partial", d.display())).exists());
        assert_eq!(read(&d).unwrap(), sample());
        assert!(publish(&d, &sample()).is_err(), "never overwritten");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_set_without_profiles_has_no_profiles_file() {
        let d = scratch("noprof");
        let mut s = sample();
        s.profiles = None;
        s.set.profiles = "none: a firmware before profiles".into();
        publish(&d, &s).unwrap();
        assert!(!d.join("profiles.json").exists());
        assert_eq!(read(&d).unwrap(), s);
        let _ = fs::remove_dir_all(&d);
    }

    /// The Python tools' own files read here, and this side's in their
    /// shape: the field names and the hex they use.
    #[test]
    fn the_files_are_the_python_tools_formats() {
        let py_keymap = r#"{
  "_comment": "Raw VIA dynamic-keymap buffer",
  "saved": "2026-12-07 23:22:00",
  "protocol": 12,
  "layers": 1,
  "rows": 1,
  "cols": 2,
  "keymap": "00290029",
  "encoders": [[[233, 234]]],
  "macros": "686900ff"
}"#;
        let k: KeymapFile = serde_json::from_str(py_keymap).unwrap();
        let km = k.keymap().unwrap();
        assert_eq!(km.keymap, vec![0x00, 0x29, 0x00, 0x29]);
        assert_eq!(km.encoders, vec![vec![[233, 234]]]);
        assert_eq!(km.macros, Some(vec![b'h', b'i', 0, 0xFF]));
        // A backup from before P5a has no macros.
        let old: KeymapFile = serde_json::from_str(&py_keymap.replace(",\n  \"macros\": \"686900ff\"", "")).unwrap();
        assert_eq!(old.keymap().unwrap().macros, None);

        let l: LightingFile = serde_json::from_str(r#"{"animation_index": 9, "hue": 191, "sat": 255, "val": 125, "speed": 60}"#).unwrap();
        assert_eq!(Lighting::from(l).hue, 191);

        // ak820profiles.py's, with its decoded, which this side ignores.
        let live = to_hex(&sample().profiles.unwrap().live);
        let py_prof = format!(
            r#"{{"_comment": "x", "saved": "s", "format": 4, "switch": "mac", "block": "a4ff", "live": "{live}", "decoded": {{"block": {{}}, "live": {{}}}}}}"#
        );
        let p: ProfilesFile = serde_json::from_str(&py_prof).unwrap();
        let pr = p.profiles().unwrap();
        assert_eq!((pr.format, pr.switch, pr.block.clone()), (4, Some(Side::Mac), vec![0xA4, 0xFF]));
        let none: ProfilesFile = serde_json::from_str(&py_prof.replace("\"mac\"", "null")).unwrap();
        assert_eq!(none.profiles().unwrap().switch, None);

        // This side's keymap file carries every field the Python reads.
        let mine = serde_json::to_value(KeymapFile::new(&sample().keymap, "t")).unwrap();
        for key in ["saved", "protocol", "layers", "rows", "cols", "keymap", "encoders", "macros"] {
            assert!(mine.get(key).is_some(), "{key}");
        }
    }
}
