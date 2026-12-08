//! The signed update manifest (plans/WINDOWS-INSTALLER-PLAN.md, "Updates").
//!
//! `releases.win.manifest.json`, cumulative, beside Velopack's
//! `releases.win.json`: for each package its version (strict semantic
//! versioning), file name, size and SHA-256, and **every member** of the
//! archive by normalised relative path with its size and SHA-256, the
//! executables marked. `releases.win.manifest.sig` signs the JSON file's
//! exact bytes with Ed25519: one line per key, `ed25519 <public key hex>
//! <signature hex>`, so a rotation signs with both and a client that knows
//! either verifies.
//!
//! The app authenticates a downloaded package against it before any of the
//! package's code runs, and keeps the proof.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const FORMAT: u32 = 1;
pub const PACKAGE_ID: &str = "AK820Agent";
pub const CHANNEL: &str = "win";
pub const MANIFEST_FILE: &str = "releases.win.manifest.json";
pub const SIGNATURE_FILE: &str = "releases.win.manifest.sig";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Manifest {
    pub format: u32,
    pub package_id: String,
    pub channel: String,
    pub packages: Vec<Package>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Package {
    pub version: String,
    pub file_name: String,
    pub size: u64,
    pub sha256: String,
    pub members: Vec<Member>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Member {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub exe: bool,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("not hex: {s:?}"));
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| e.to_string())).collect()
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A member path as the manifest holds it: relative, forward slashes, no
/// empty, `.` or `..` component, no drive or colon, no backslash.
pub fn normal_member(p: &str) -> Result<(), String> {
    if p.is_empty() || p.starts_with('/') || p.contains('\\') || p.contains(':') {
        return Err(format!("member path {p:?} is not a plain relative path"));
    }
    if p.split('/').any(|c| c.is_empty() || c == "." || c == "..") {
        return Err(format!("member path {p:?} has an empty, . or .. component"));
    }
    Ok(())
}

impl Manifest {
    /// Parse strictly: unknown fields and duplicate keys refused (serde's
    /// derive refuses a field given twice), then every rule checked.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, String> {
        let m: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("the update manifest doesn't parse: {e}"))?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT {
            return Err(format!("the update manifest's format is {}, not {FORMAT}", self.format));
        }
        if self.package_id != PACKAGE_ID || self.channel != CHANNEL {
            return Err(format!("the update manifest is for {}/{}, not {PACKAGE_ID}/{CHANNEL}", self.package_id, self.channel));
        }
        let mut versions = HashSet::new();
        let mut files = HashSet::new();
        for p in &self.packages {
            let v = semver::Version::parse(&p.version).map_err(|e| format!("version {:?}: {e}", p.version))?;
            if !versions.insert(v) {
                return Err(format!("version {} is listed twice", p.version));
            }
            if p.file_name.is_empty() || p.file_name.contains(['/', '\\', ':']) {
                return Err(format!("package file name {:?} isn't a plain name", p.file_name));
            }
            if !files.insert(p.file_name.to_ascii_lowercase()) {
                return Err(format!("package file {} is listed twice", p.file_name));
            }
            if !is_sha256(&p.sha256) {
                return Err(format!("package {}'s SHA-256 isn't 64 lowercase hex digits", p.file_name));
            }
            let mut seen = HashSet::new();
            for m in &p.members {
                normal_member(&m.path)?;
                if !seen.insert(m.path.to_lowercase()) {
                    return Err(format!("member {} is listed twice in {}", m.path, p.file_name));
                }
                if !is_sha256(&m.sha256) {
                    return Err(format!("member {}'s SHA-256 isn't 64 lowercase hex digits", m.path));
                }
            }
        }
        Ok(())
    }

    pub fn package(&self, version: &str) -> Option<&Package> {
        let want = semver::Version::parse(version).ok()?;
        self.packages.iter().find(|p| semver::Version::parse(&p.version).ok().as_ref() == Some(&want))
    }

    /// Pretty, stable bytes: what is signed and published.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut s = serde_json::to_string_pretty(self).expect("a manifest serialises");
        s.push('\n');
        s.into_bytes()
    }
}

// ---------------------------------------------------------------------------
// Signatures
// ---------------------------------------------------------------------------

/// The update keys this build trusts: `packaging/windows/update-keys.txt`,
/// one public key in hex a line (`#` comments). Empty until JD's key exists,
/// and then no update is accepted.
pub fn trusted_keys(text: &str) -> Vec<VerifyingKey> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .filter_map(|l| unhex(l).ok())
        .filter_map(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
        .filter_map(|b| VerifyingKey::from_bytes(&b).ok())
        .collect()
}

/// Verify the signature file over the manifest's exact bytes: any line by
/// a trusted key that verifies is enough; lines by other keys are ignored.
pub fn verify(bytes: &[u8], sig_text: &str, keys: &[VerifyingKey]) -> Result<(), String> {
    if keys.is_empty() {
        return Err("this build trusts no update key".into());
    }
    let mut tried = 0;
    for line in sig_text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let [kind, key, sig] = parts.as_slice() else {
            return Err(format!("a signature line isn't `ed25519 <key> <signature>`: {line:?}"));
        };
        if *kind != "ed25519" {
            continue;
        }
        let (Ok(key), Ok(sig)) = (unhex(key), unhex(sig)) else { continue };
        let Some(k) = keys.iter().find(|k| k.as_bytes().as_slice() == key.as_slice()) else { continue };
        tried += 1;
        let Ok(sig) = <[u8; 64]>::try_from(sig.as_slice()).map(|s| Signature::from_bytes(&s)) else { continue };
        if k.verify(bytes, &sig).is_ok() {
            return Ok(());
        }
    }
    Err(if tried == 0 {
        "the update manifest isn't signed by a key this build trusts".into()
    } else {
        "the update manifest's signature doesn't verify".into()
    })
}

/// A signature line for `bytes` by a 32-byte seed.
pub fn sign_line(bytes: &[u8], seed: &[u8; 32]) -> String {
    let key = SigningKey::from_bytes(seed);
    let sig = key.sign(bytes);
    format!("ed25519 {} {}", hex(key.verifying_key().as_bytes()), hex(&sig.to_bytes()))
}

pub fn public_of(seed: &[u8; 32]) -> String {
    hex(SigningKey::from_bytes(seed).verifying_key().as_bytes())
}

// ---------------------------------------------------------------------------
// Packages
// ---------------------------------------------------------------------------

pub fn sha256_file(path: &Path) -> Result<(u64, String), String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((n, hex(&h.finalize())))
}

fn is_exe(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    l.ends_with(".exe") || l.ends_with(".dll")
}

/// Every file member of a package (directories left out), hashed.
pub fn members_of(file: &Path) -> Result<Vec<Member>, String> {
    let f = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("{} isn't a readable package: {e}", file.display()))?;
    let mut out = Vec::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| format!("{}: {e}", file.display()))?;
        if e.is_dir() {
            continue;
        }
        let path = e.name().to_string();
        normal_member(&path)?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut n = 0u64;
        loop {
            let k = e.read(&mut buf).map_err(|err| format!("{path}: {err}"))?;
            if k == 0 {
                break;
            }
            h.update(&buf[..k]);
            n += k as u64;
        }
        out.push(Member { exe: is_exe(&path), path, size: n, sha256: hex(&h.finalize()) });
    }
    Ok(out)
}

/// The `<id>` and `<version>` of a package's `.nuspec` (its root member).
fn nuspec_of(file: &Path) -> Result<(String, String), String> {
    let f = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("{}: {e}", file.display()))?;
    let names: Vec<String> = z.file_names().map(str::to_string).collect();
    let specs: Vec<&String> = names.iter().filter(|n| !n.contains('/') && n.to_ascii_lowercase().ends_with(".nuspec")).collect();
    let [spec] = specs.as_slice() else {
        return Err(format!("{} has {} .nuspec files at its root, not one", file.display(), specs.len()));
    };
    let mut text = String::new();
    z.by_name(spec).map_err(|e| e.to_string())?.read_to_string(&mut text).map_err(|e| e.to_string())?;
    let tag = |t: &str| -> Result<String, String> {
        let open = format!("<{t}>");
        let close = format!("</{t}>");
        let i = text.find(&open).ok_or_else(|| format!("the .nuspec has no <{t}>"))? + open.len();
        let j = text[i..].find(&close).ok_or_else(|| format!("the .nuspec's <{t}> isn't closed"))? + i;
        Ok(text[i..j].trim().to_string())
    };
    Ok((tag("id")?, tag("version")?))
}

/// The manifest entry for a package file, from its final bytes (the
/// release tool).
pub fn describe(file: &Path) -> Result<Package, String> {
    let (size, sha256) = sha256_file(file)?;
    let (id, version) = nuspec_of(file)?;
    if id != PACKAGE_ID {
        return Err(format!("{} is package {id}, not {PACKAGE_ID}", file.display()));
    }
    semver::Version::parse(&version).map_err(|e| format!("its version {version:?}: {e}"))?;
    let mut members = members_of(file)?;
    members.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Package {
        version,
        file_name: file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        size,
        sha256,
        members,
    })
}

/// A downloaded package against its manifest entry: size and hash, then the
/// archive's member set equal to the manifest's exactly, each member's
/// size and hash, and the `.nuspec`'s id and version.
pub fn check_package(p: &Package, file: &Path) -> Result<(), String> {
    let (size, sha) = sha256_file(file)?;
    if size != p.size || sha != p.sha256 {
        return Err(format!("the downloaded package isn't the one the manifest lists ({size} B, {sha})"));
    }
    let got = members_of(file)?;
    let mut want: Vec<&Member> = p.members.iter().collect();
    want.sort_by(|a, b| a.path.cmp(&b.path));
    let mut have: Vec<&Member> = got.iter().collect();
    have.sort_by(|a, b| a.path.cmp(&b.path));
    let mut lower = HashSet::new();
    for m in &have {
        if !lower.insert(m.path.to_lowercase()) {
            return Err(format!("the package holds {} twice (ignoring case)", m.path));
        }
    }
    if want.len() != have.len() || want.iter().zip(&have).any(|(a, b)| a.path != b.path) {
        return Err("the package's files aren't the manifest's".into());
    }
    for (a, b) in want.iter().zip(&have) {
        if a.size != b.size || a.sha256 != b.sha256 {
            return Err(format!("{} in the package isn't the manifest's", a.path));
        }
    }
    let (id, version) = nuspec_of(file)?;
    if id != PACKAGE_ID || semver::Version::parse(&version).ok() != semver::Version::parse(&p.version).ok() {
        return Err(format!("the package says it is {id} {version}, not {PACKAGE_ID} {}", p.version));
    }
    Ok(())
}

/// Write the package's executables (the marked members) into `dir`, for
/// their Authenticode check, and return their paths.
pub fn extract_exes(p: &Package, file: &Path, dir: &Path) -> Result<Vec<PathBuf>, String> {
    let f = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("{}: {e}", file.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for (i, m) in p.members.iter().filter(|m| m.exe).enumerate() {
        let mut e = z.by_name(&m.path).map_err(|e| format!("{}: {e}", m.path))?;
        let name = Path::new(&m.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let dest = dir.join(format!("{i}-{name}"));
        let mut w = std::fs::File::create(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        std::io::copy(&mut e, &mut w).map_err(|e| format!("{}: {e}", dest.display()))?;
        out.push(dest);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        Manifest {
            format: 1,
            package_id: PACKAGE_ID.into(),
            channel: CHANNEL.into(),
            packages: vec![Package {
                version: "0.6.0".into(),
                file_name: "AK820Agent-0.6.0-full.nupkg".into(),
                size: 10,
                sha256: "a".repeat(64),
                members: vec![Member { path: "lib/app/AK820 Agent.exe".into(), size: 3, sha256: "b".repeat(64), exe: true }],
            }],
        }
    }

    #[test]
    fn a_manifest_round_trips_and_validates() {
        let m = sample();
        assert_eq!(Manifest::parse(&m.to_bytes()).unwrap(), m);
    }

    #[test]
    fn strictness() {
        let ok = String::from_utf8(sample().to_bytes()).unwrap();
        // a duplicate key
        let dup = ok.replacen("\"format\": 1,", "\"format\": 1, \"format\": 1,", 1);
        assert!(Manifest::parse(dup.as_bytes()).is_err());
        // an unknown field
        let extra = ok.replacen("\"format\": 1,", "\"format\": 1, \"extra\": 1,", 1);
        assert!(Manifest::parse(extra.as_bytes()).is_err());
        let mut m = sample();
        m.package_id = "Other".into();
        assert!(m.validate().is_err());
        let mut m = sample();
        m.channel = "osx".into();
        assert!(m.validate().is_err());
        let mut m = sample();
        m.packages[0].version = "0.6".into();
        assert!(m.validate().is_err(), "strict semver");
        let mut m = sample();
        m.packages.push(m.packages[0].clone());
        assert!(m.validate().is_err(), "a version twice");
        for bad in ["../x", "/x", "a\\b", "C:x", "a//b", "a/./b", ""] {
            let mut m = sample();
            m.packages[0].members[0].path = bad.into();
            assert!(m.validate().is_err(), "{bad}");
        }
        let mut m = sample();
        let mut twin = m.packages[0].members[0].clone();
        twin.path = twin.path.to_uppercase();
        m.packages[0].members.push(twin);
        assert!(m.validate().is_err(), "the same member ignoring case");
    }

    #[test]
    fn signatures_verify_by_any_trusted_key_and_nothing_else() {
        let k1 = [1u8; 32];
        let k2 = [2u8; 32];
        let bytes = sample().to_bytes();
        let line1 = sign_line(&bytes, &k1);
        let line2 = sign_line(&bytes, &k2);
        let keys1 = trusted_keys(&public_of(&k1));
        let keys2 = trusted_keys(&format!("# rotated\n{}\n", public_of(&k2)));
        verify(&bytes, &line1, &keys1).unwrap();
        verify(&bytes, &format!("{line2}\n{line1}\n"), &keys1).unwrap();
        verify(&bytes, &format!("{line1}\n{line2}\n"), &keys2).unwrap();
        assert!(verify(&bytes, &line2, &keys1).is_err(), "another key");
        assert!(verify(&bytes, &line1, &[]).is_err(), "no keys");
        let mut altered = bytes.clone();
        altered[5] ^= 1;
        assert!(verify(&altered, &line1, &keys1).is_err(), "altered bytes");
        assert!(verify(&bytes, "", &keys1).is_err(), "no signature");
        assert!(verify(&bytes, "garbage", &keys1).is_err());
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write;
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        for (name, data) in entries {
            z.start_file(*name, zip::write::FileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    #[test]
    fn a_package_is_checked_member_by_member() {
        let dir = std::env::temp_dir().join(format!("ak820-manifest-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spec: &[u8] = b"<package><metadata><id>AK820Agent</id><version>0.6.0</version></metadata></package>";
        let good = dir.join("AK820Agent-0.6.0-full.nupkg");
        write_zip(&good, &[("AK820Agent.nuspec", spec), ("lib/app/AK820 Agent.exe", b"exe"), ("lib/app/x.txt", b"x")]);
        let p = describe(&good).unwrap();
        assert_eq!(p.version, "0.6.0");
        assert_eq!(p.members.iter().filter(|m| m.exe).count(), 1);
        check_package(&p, &good).unwrap();

        let extra = dir.join("extra.nupkg");
        write_zip(&extra, &[("AK820Agent.nuspec", spec), ("lib/app/AK820 Agent.exe", b"exe"), ("lib/app/x.txt", b"x"), ("lib/app/y.dll", b"y")]);
        let mut q = p.clone();
        let (size, sha) = sha256_file(&extra).unwrap();
        q.size = size;
        q.sha256 = sha;
        assert!(check_package(&q, &extra).is_err(), "an extra member");

        let changed = dir.join("changed.nupkg");
        write_zip(&changed, &[("AK820Agent.nuspec", spec), ("lib/app/AK820 Agent.exe", b"EXE"), ("lib/app/x.txt", b"x")]);
        let mut q = p.clone();
        let (size, sha) = sha256_file(&changed).unwrap();
        q.size = size;
        q.sha256 = sha;
        assert!(check_package(&q, &changed).is_err(), "a changed member");
        assert!(check_package(&p, &changed).is_err(), "another file than listed");

        let older: &[u8] = b"<package><metadata><id>AK820Agent</id><version>0.5.0</version></metadata></package>";
        let relabelled = dir.join("relabelled.nupkg");
        write_zip(&relabelled, &[("AK820Agent.nuspec", older), ("lib/app/AK820 Agent.exe", b"exe"), ("lib/app/x.txt", b"x")]);
        let mut q = describe(&relabelled).unwrap();
        q.version = "0.6.0".into();
        assert!(check_package(&q, &relabelled).is_err(), "an older package relabelled as newer");

        let out = extract_exes(&p, &good, &dir.join("x")).unwrap();
        assert_eq!(std::fs::read(&out[0]).unwrap(), b"exe");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
