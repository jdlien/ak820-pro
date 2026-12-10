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
//!
//! The staging directory is this call's own, created exclusively beside the
//! target under a name nothing else uses; nothing that exists is ever
//! removed or overwritten. A set read back must hold exactly the files its
//! `set.json` says it does, so a missing `profiles.json` is an error, never
//! a firmware before profiles.

use std::fs;
use std::io::Write;
use std::path::Path;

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
    if !b.len().is_multiple_of(2) {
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
        if !profiles::rec_ok(&live) {
            return Err("the live record fails its crc".into());
        }
        let block = from_hex(&self.block)?;
        profiles::block_slots(&block).map_err(|e| e.to_string())?;
        Ok(Profiles {
            format: self.format,
            switch: self.switch.as_deref().and_then(Side::from_name),
            block,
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
        Ok(p) => (Some(p), SAVED.to_string()),
        Err(ProfilesError::Unhandled) => (None, NO_PROFILES.to_string()),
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

/// Write `set` as `dir`: into a staging directory of this call's own, each
/// file synced, the whole read back and compared, the directory synced, then
/// renamed into place and the parent synced. A `dir` that exists is refused:
/// a published set is never overwritten.
pub fn publish(dir: &Path, set: &BackupSet) -> Result<(), String> {
    if dir.exists() {
        return Err(format!("{} already exists: a published set is never overwritten", dir.display()));
    }
    let name = dir.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("{}: no name", dir.display()))?;
    let parent = dir.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let staging = parent.join(format!(".{name}.staging-{}-{nanos}", std::process::id()));
    fs::create_dir(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let result = stage_and_rename(&staging, dir, parent, set);
    if result.is_err() {
        // Only this call's own directory, and only if it is still there.
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn stage_and_rename(staging: &Path, dir: &Path, parent: &Path, set: &BackupSet) -> Result<(), String> {
    let saved = &set.set.saved;
    write_synced(&staging.join("keymap.json"), &json(&KeymapFile::new(&set.keymap, saved))?)?;
    write_synced(&staging.join("lighting.json"), &json(&LightingFile::from(set.lighting))?)?;
    if let Some(p) = &set.profiles {
        write_synced(&staging.join("profiles.json"), &json(&ProfilesFile::new(p, saved))?)?;
    }
    write_synced(&staging.join("set.json"), &json(&set.set)?)?;
    let back = read(staging)?;
    if back != *set {
        return Err(format!("the backup set read back differently from {}", staging.display()));
    }
    super::txn::sync_dir(staging)?;
    rename_exclusive(staging, dir).map_err(|e| format!("publishing {}: {e}", dir.display()))?;
    super::txn::sync_dir(parent)
}

/// A rename that fails if the target exists, even an empty directory made
/// since the check (macOS's `renamex_np(RENAME_EXCL)`). Elsewhere `rename`:
/// Windows won't replace a directory, and the agent runs on nothing else.
#[cfg(target_os = "macos")]
fn rename_exclusive(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn renamex_np(from: *const std::ffi::c_char, to: *const std::ffi::c_char, flags: u32) -> i32;
    }
    const RENAME_EXCL: u32 = 0x0000_0004; // <stdio.h>
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (f, t) = (c(from)?, c(to)?);
    if unsafe { renamex_np(f.as_ptr(), t.as_ptr(), RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Windows: a move that never replaces (no `MOVEFILE_REPLACE_EXISTING`),
/// written through, since its directory can't be synced (codex, F4's first
/// round, 7).
#[cfg(not(target_os = "macos"))]
fn rename_exclusive(from: &Path, to: &Path) -> std::io::Result<()> {
    super::txn::rename_durable(from, to, false)
}

fn parse<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// What `set.json` records for a part: saved by this side, imported from a
/// Python file, or one of the two absences the profiles can have.
pub const SAVED: &str = "saved";
pub const NO_PROFILES: &str = "none: a firmware before profiles";
pub const NOT_IMPORTED: &str = "none: not imported";
pub const IMPORTED: &str = "unknown (imported)";

fn present(part: &str) -> bool {
    part == SAVED || part.starts_with("imported from ")
}

/// A part `set.json` records as absent; anything neither present nor absent
/// is a set this agent didn't write.
fn absent(part: &str) -> Result<bool, String> {
    match part {
        NO_PROFILES | NOT_IMPORTED => Ok(true),
        p if present(p) => Ok(false),
        other => Err(format!("set.json records a part as {other:?}")),
    }
}

/// Where a set came from, its whole inventory checked: `Native` (this side's
/// backup of one board: every part `saved` but the profiles, which may be
/// absent; a real token) or `Imported` (every part `imported from` a named
/// file, the profiles possibly not imported; the board and its location
/// unknown). Anything mixed is refused.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Provenance {
    Native,
    Imported,
}

fn imported_from(part: &str) -> bool {
    part.strip_prefix("imported from ").is_some_and(|f| !f.trim().is_empty())
}

pub fn provenance(set: &SetFile) -> Result<Provenance, String> {
    let token_ok = set.source_token.strip_prefix("0x").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    if set.keymap == SAVED
        && set.lighting == SAVED
        && (set.profiles == SAVED || set.profiles == NO_PROFILES)
        && token_ok
        && !set.location.is_empty()
        && set.location != IMPORTED
    {
        return Ok(Provenance::Native);
    }
    if imported_from(&set.keymap)
        && imported_from(&set.lighting)
        && (imported_from(&set.profiles) || set.profiles == NOT_IMPORTED)
        && set.source_token == IMPORTED
        && set.location == IMPORTED
    {
        return Ok(Provenance::Imported);
    }
    Err(format!("set.json's inventory and provenance don't add up: {set:?}"))
}

/// Read a set back, its files checked against `set.json`'s inventory: the
/// keymap and the lighting always; the profiles exactly when it says so.
pub fn read(dir: &Path) -> Result<BackupSet, String> {
    let set: SetFile = parse(&dir.join("set.json"))?;
    provenance(&set).map_err(|e| format!("{}: {e}", dir.display()))?;
    let keymap = parse::<KeymapFile>(&dir.join("keymap.json"))?.keymap()?;
    let lighting = parse::<LightingFile>(&dir.join("lighting.json"))?.into();
    let pf = dir.join("profiles.json");
    let profiles = match (absent(&set.profiles)?, pf.exists()) {
        (false, true) => Some(parse::<ProfilesFile>(&pf)?.profiles()?),
        (true, false) => None,
        (false, false) => {
            return Err(format!("{}: set.json says the profiles were saved, and profiles.json is missing", dir.display()))
        }
        (true, true) => {
            return Err(format!("{}: set.json says there were no profiles, and profiles.json is there", dir.display()))
        }
    };
    Ok(BackupSet { set, keymap, lighting, profiles })
}

/// Whether the set published in `dir` restores onto a build of `layers`
/// layers, read back from disk and checked as the restore checks it before
/// it writes: its own regular files, the keymap's shape, the profiles'
/// records. Called at the erase's boundary, the first flash and a retry
/// (F2's second verify, 5).
pub fn restorable(dir: &Path, layers: u8) -> Result<BackupSet, String> {
    let real = |p: &Path, want_dir: bool| {
        std::fs::symlink_metadata(p).is_ok_and(|m| if want_dir { m.file_type().is_dir() } else { m.file_type().is_file() })
    };
    if !real(dir, true) {
        return Err(format!("{}: the backup set isn't a real directory", dir.display()));
    }
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        if !real(&p, false) {
            return Err(format!("{} isn't a regular file", p.display()));
        }
    }
    let set = read(dir)?;
    super::keymap::shape(&set.keymap, layers).map_err(|e| format!("the backup set's keymap: {e}"))?;
    if let Some(p) = &set.profiles {
        super::profiles::preflight(p).map_err(|e| format!("the backup set's profiles: {e}"))?;
    }
    Ok(set)
}

/// The Python tools' three files (`ak820keymap.py dump`, `ak820lighting.py
/// dump`, `ak820profiles.py dump`; the last absent for a firmware before
/// profiles) published as a set, its provenance said: the board and its
/// location unknown, each part named by the file it came from.
pub fn import(dir: &Path, saved: &str, keymap: &Path, lighting: &Path, profiles: Option<&Path>) -> Result<BackupSet, String> {
    let named = |p: &Path| format!("imported from {}", p.display());
    let set = BackupSet {
        set: SetFile {
            saved: saved.into(),
            source_token: IMPORTED.into(),
            location: IMPORTED.into(),
            keymap: named(keymap),
            lighting: named(lighting),
            profiles: profiles.map(named).unwrap_or_else(|| NOT_IMPORTED.into()),
        },
        keymap: parse::<KeymapFile>(keymap)?.keymap()?,
        lighting: parse::<LightingFile>(lighting)?.into(),
        profiles: profiles.map(|p| parse::<ProfilesFile>(p)?.profiles()).transpose()?,
    };
    if let Some(p) = &set.profiles {
        profiles::check_records(&p.block).map_err(|e| e.to_string())?;
    }
    publish(dir, &set)?;
    Ok(set)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ak820-backup-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(format!("{}.partial", d.display()));
        d
    }

    fn four_slots_v4() -> Vec<u8> {
        let mut b = vec![0xA4, 0xFF];
        b.resize(2 + 8 * REC, 0);
        b
    }

    #[test]
    fn a_set_restorable_on_disk_and_one_damaged_in_place() {
        let d = scratch("restorable");
        let mut set = sample();
        // One occupied profile record, whole.
        let p = set.profiles.as_mut().unwrap();
        p.block[2] = 0x01;
        p.block[2 + 26] = profiles::crc8(&p.block[3..2 + 26]);
        publish(&d, &set).unwrap();
        assert!(restorable(&d, 4).is_ok());
        assert!(restorable(&d, 3).unwrap_err().contains("layers"), "the target's layers");
        // The record's crc damaged in place, the same length: refused
        // before an erase, not found after it.
        let pf = d.join("profiles.json");
        let mut v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&pf).unwrap()).unwrap();
        let mut bad = set.profiles.clone().unwrap();
        bad.block[2 + 26] ^= 1;
        let hex: String = bad.block.iter().map(|b| format!("{b:02x}")).collect();
        let key = v.as_object().unwrap().iter().find(|(_, x)| x.as_str().is_some_and(|t| t.len() == hex.len())).map(|(k, _)| k.clone());
        let key = key.expect("the block's hex field");
        v[key.as_str()] = serde_json::Value::String(hex);
        fs::write(&pf, v.to_string()).unwrap();
        let e = restorable(&d, 4).unwrap_err();
        assert!(e.contains("damaged"), "{e}");
        let _ = fs::remove_dir_all(&d);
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
            profiles: Some(Profiles { format: 4, switch: Some(Side::Mac), block: four_slots_v4(), live }),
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
    fn a_set_is_read_only_whole() {
        let d = scratch("inventory");
        publish(&d, &sample()).unwrap();
        let pf = d.join("profiles.json");
        let kept = fs::read(&pf).unwrap();
        fs::remove_file(&pf).unwrap();
        assert!(read(&d).unwrap_err().contains("profiles.json is missing"), "never read as a firmware before profiles");
        fs::write(&pf, kept).unwrap();
        let original = fs::read_to_string(d.join("set.json")).unwrap();
        fs::write(d.join("set.json"), original.replace("\"profiles\": \"saved\"", &format!("\"profiles\": \"{NO_PROFILES}\""))).unwrap();
        assert!(read(&d).unwrap_err().contains("no profiles"));
        // A value this agent never writes isn't taken for an absence.
        fs::write(d.join("set.json"), original.replace("\"profiles\": \"saved\"", "\"profiles\": \"none of yours\"")).unwrap();
        assert!(read(&d).unwrap_err().contains("none of yours"));
        // A native set claiming an imported location; an import with no file named.
        fs::write(d.join("set.json"), original.replace("\"0x01120000\"", &format!("\"{IMPORTED}\""))).unwrap();
        assert!(read(&d).unwrap_err().contains("provenance"));
        let s = sample();
        let mixed = SetFile { keymap: "imported from ".into(), lighting: "imported from l.json".into(), profiles: NOT_IMPORTED.into(), source_token: IMPORTED.into(), location: IMPORTED.into(), ..s.set };
        assert!(provenance(&mixed).is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn publishing_never_removes_what_exists() {
        let d = scratch("sibling");
        // A published set named like the old staging name sits beside it.
        let sibling = PathBuf::from(format!("{}.partial", d.display()));
        publish(&sibling, &sample()).unwrap();
        let before = fs::read(sibling.join("set.json")).unwrap();
        publish(&d, &sample()).unwrap();
        assert_eq!(fs::read(sibling.join("set.json")).unwrap(), before);
        // A failed publish leaves nothing of its own behind (counted by its
        // own name: other tests stage in the same temporary directory).
        let parent = d.parent().unwrap();
        let e = scratch("failed");
        let own = format!(".{}.staging-", e.file_name().unwrap().to_string_lossy());
        let leftovers = || {
            fs::read_dir(parent).unwrap().filter(|x| x.as_ref().unwrap().file_name().to_string_lossy().starts_with(&own)).count()
        };
        let mut bad = sample();
        bad.profiles.as_mut().unwrap().live[26] ^= 1; // its own crc wrong: the read-back refuses
        assert!(publish(&e, &bad).is_err());
        assert!(!e.exists());
        assert_eq!(leftovers(), 0);
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&sibling);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn publishing_never_replaces_an_empty_directory_made_since() {
        let from = scratch("excl-from");
        let to = scratch("excl-to");
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        assert!(rename_exclusive(&from, &to).is_err());
        assert!(from.exists());
        fs::remove_dir(&to).unwrap();
        rename_exclusive(&from, &to).unwrap();
        assert!(to.exists() && !from.exists());
        let _ = fs::remove_dir_all(&to);
    }

    #[test]
    fn the_python_tools_dumps_import_as_a_set() {
        let d = scratch("import");
        let src = scratch("import-src");
        fs::create_dir_all(&src).unwrap();
        let s = sample();
        fs::write(src.join("k.json"), json(&KeymapFile::new(&s.keymap, "t")).unwrap()).unwrap();
        fs::write(src.join("l.json"), json(&LightingFile::from(s.lighting)).unwrap()).unwrap();
        fs::write(src.join("p.json"), json(&ProfilesFile::new(s.profiles.as_ref().unwrap(), "t")).unwrap()).unwrap();
        let got = import(&d, "now", &src.join("k.json"), &src.join("l.json"), Some(&src.join("p.json"))).unwrap();
        assert_eq!(read(&d).unwrap(), got);
        assert_eq!((got.keymap, got.lighting, got.profiles), (s.keymap, s.lighting, s.profiles));
        assert!(got.set.source_token.contains("imported"));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&src);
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
        let block = to_hex(&four_slots_v4());
        let py_prof = format!(
            r#"{{"_comment": "x", "saved": "s", "format": 4, "switch": "mac", "block": "{block}", "live": "{live}", "decoded": {{"block": {{}}, "live": {{}}}}}}"#
        );
        let p: ProfilesFile = serde_json::from_str(&py_prof).unwrap();
        let pr = p.profiles().unwrap();
        assert_eq!((pr.format, pr.switch, pr.block.clone()), (4, Some(Side::Mac), four_slots_v4()));
        let none: ProfilesFile = serde_json::from_str(&py_prof.replace("\"mac\"", "null")).unwrap();
        assert_eq!(none.profiles().unwrap().switch, None);

        // This side's keymap file carries every field the Python reads.
        let mine = serde_json::to_value(KeymapFile::new(&sample().keymap, "t")).unwrap();
        for key in ["saved", "protocol", "layers", "rows", "cols", "keymap", "encoders", "macros"] {
            assert!(mine.get(key).is_some(), "{key}");
        }
    }
}
