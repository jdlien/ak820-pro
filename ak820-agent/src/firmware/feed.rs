//! The firmware feed, its signature, and the image's checks
//! (`plans/FIRMWARE-UPDATE-PLAN.md`, "Which build" and "The signature").
//!
//! Each release publishes `firmware-release.json` and
//! `firmware-release.json.sig`: the release's builds (each flavour's file
//! name, token, length and SHA-256), its assets' CRC, and the history of every
//! released build's token, so an older app learns of a newer firmware, and of
//! every released token, without an app update. The signature is Ed25519 over
//! the file's exact bytes, made with the key that signs the Mac app's updates
//! (Sparkle's, `sign_update -p --account ak820-agent`), base64 as
//! `sign_update` prints it. The agent checks it itself, here, with that
//! public key pinned, when it claims a request and again on every resume.

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Sparkle's public key: the Mac app's `SUPublicEDKey`
/// (`WrHxkKyOyrxEEmorGqjbLR8kZVcH74AYGg+95DiYX3E=`), decoded.
pub const UPDATE_KEY: [u8; 32] = [
    0x5a, 0xb1, 0xf1, 0x90, 0xac, 0x8e, 0xca, 0xbc, 0x44, 0x12, 0x6a, 0x2b, 0x1a, 0xa8, 0xdb, 0x2d, 0x1f, 0x24, 0x65,
    0x57, 0x07, 0xef, 0x80, 0x18, 0x1a, 0x0f, 0xbd, 0xe4, 0x38, 0x98, 0x5f, 0x71,
];

/// One build of a release.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Build {
    /// `daily` (the common panel) or `fpb` (the other revision).
    pub flavor: String,
    pub file: String,
    /// Health page 6's token, `0x%08x`.
    pub token: String,
    pub length: u64,
    /// Lowercase hex.
    pub sha256: String,
    /// Its VIA keymap's layers, and its macro buffer's bytes: a backup that
    /// won't restore onto it is refused before the board leaves QMK.
    pub layers: u8,
    pub macro_buffer: usize,
}

/// One released build, for the history.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Released {
    pub tag: String,
    pub flavor: String,
    pub token: String,
    /// The release's `flash_assets.bin` CRC-32, `%08x`.
    pub assets_crc: String,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub schema: u32,
    pub tag: String,
    pub assets_crc: String,
    pub builds: Vec<Build>,
    pub history: Vec<Released>,
}

/// Standard base64 with padding, as `sign_update` prints a signature.
pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    if !s.len().is_multiple_of(4) {
        return Err("base64 of a length not a multiple of 4".into());
    }
    let val = |c: u8| -> Result<u32, String> {
        Ok(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("not base64: {:?}", c as char)),
        } as u32)
    };
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for (i, chunk) in bytes.chunks(4).enumerate() {
        let last = i == bytes.len() / 4 - 1;
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) || chunk[..4 - pad].contains(&b'=') {
            return Err("misplaced base64 padding".into());
        }
        let mut n = 0u32;
        for &c in &chunk[..4 - pad] {
            n = n << 6 | val(c)?;
        }
        n <<= 6 * pad as u32;
        // The bits a padded group doesn't carry must be zero, so a signature
        // has one spelling (codex, F1's review).
        if (pad == 1 && n & 0xFF != 0) || (pad == 2 && n & 0xFFFF != 0) {
            return Err("base64 with non-zero padding bits".into());
        }
        let three = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&three[..3 - pad]);
    }
    Ok(out)
}

/// Check `sig` (base64, as published) over `bytes` with `key`.
pub fn verify(bytes: &[u8], sig: &str, key: &[u8; 32]) -> Result<(), String> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let raw = base64_decode(sig)?;
    let sig: [u8; 64] = raw.try_into().map_err(|_| "a signature isn't 64 bytes".to_string())?;
    let key = VerifyingKey::from_bytes(key).map_err(|e| format!("the update key: {e}"))?;
    key.verify(bytes, &Signature::from_bytes(&sig)).map_err(|_| "the firmware feed's signature doesn't verify".to_string())
}

/// A feed's bytes and signature, verified, then parsed. Nothing in an
/// unverified feed is read.
pub fn open(bytes: &[u8], sig: &str, key: &[u8; 32]) -> Result<Release, String> {
    verify(bytes, sig, key)?;
    let r: Release = serde_json::from_slice(bytes).map_err(|e| format!("the firmware feed: {e}"))?;
    if r.schema != 1 {
        return Err(format!("the firmware feed's schema {} is new to this agent", r.schema));
    }
    validate(&r, BUNDLED)?;
    Ok(r)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// `v0.6.0` -> (0, 6, 0).
pub fn version(tag: &str) -> Option<(u32, u32, u32)> {
    let parts: Vec<&str> = tag.strip_prefix('v')?.split('.').collect();
    let [a, b, c] = parts.as_slice() else { return None };
    let n = |p: &str| if !p.is_empty() && p.bytes().all(|x| x.is_ascii_digit()) { p.parse::<u32>().ok() } else { None };
    Some((n(a)?, n(b)?, n(c)?))
}

fn hex_field(s: &str, digits: usize) -> bool {
    s.len() == digits && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn token_field(s: &str) -> bool {
    s.strip_prefix("0x").is_some_and(|h| hex_field(h, 8))
}

/// The app's own table of released builds (`ak820-agent/firmware-releases.json`),
/// compiled in: every token in it must be in a feed's history, with the same
/// tag and flavour.
pub const BUNDLED: &str = include_str!("../../firmware-releases.json");

#[derive(Deserialize)]
struct Bundled {
    builds: Vec<BundledBuild>,
}

#[derive(Deserialize)]
struct BundledBuild {
    tag: String,
    flavor: String,
    token: String,
}

/// The release a token names in the bundled table, if any (for the owner's
/// words only: never for a decision).
pub fn bundled_tag(token: u32) -> Option<String> {
    let table: Bundled = serde_json::from_str(BUNDLED).ok()?;
    let t = format!("0x{token:08x}");
    table.builds.into_iter().find(|b| b.token.eq_ignore_ascii_case(&t)).map(|b| b.tag)
}

/// The release a token names, for the owner's words only: the bundled
/// table, then a feed's history once its signature checks.
pub fn tag_of(token: u32, feed: &[u8], sig: &str, key: &[u8; 32]) -> Option<String> {
    bundled_tag(token).or_else(|| {
        let t = format!("0x{token:08x}");
        open(feed, sig, key).ok()?.history.into_iter().find(|h| h.token.eq_ignore_ascii_case(&t)).map(|h| h.tag)
    })
}

/// A feed's own consistency, and its agreement with the bundled table:
/// well-formed fields, unique history tokens, every build of the release in
/// the history under its tag, and every bundled token there too.
pub fn validate(r: &Release, bundled: &str) -> Result<(), String> {
    let bad = |what: String| Err(format!("the firmware feed is inconsistent: {what}"));
    if version(&r.tag).is_none() || !hex_field(&r.assets_crc, 8) {
        return bad(format!("its tag {:?} or assets CRC {:?}", r.tag, r.assets_crc));
    }
    for h in &r.history {
        if version(&h.tag).is_none() || !token_field(&h.token) || !hex_field(&h.assets_crc, 8) {
            return bad(format!("a history row {h:?}"));
        }
    }
    let mut tokens: Vec<String> = r.history.iter().map(|h| h.token.to_ascii_lowercase()).collect();
    tokens.sort();
    if tokens.windows(2).any(|w| w[0] == w[1]) {
        return bad("a token twice in the history".into());
    }
    // One row per release and flavour, one asset CRC per release, one build
    // per flavour: nothing a row's order could decide (codex, F1's verify, M5).
    for (i, a) in r.history.iter().enumerate() {
        for b in &r.history[i + 1..] {
            if a.tag == b.tag && a.flavor == b.flavor {
                return bad(format!("two {} {} rows in the history", a.tag, a.flavor));
            }
            if a.tag == b.tag && !a.assets_crc.eq_ignore_ascii_case(&b.assets_crc) {
                return bad(format!("two asset CRCs for {}", a.tag));
            }
        }
    }
    for (i, a) in r.builds.iter().enumerate() {
        if r.builds[i + 1..].iter().any(|b| b.flavor == a.flavor) {
            return bad(format!("two {} builds", a.flavor));
        }
    }
    for b in &r.builds {
        if !token_field(&b.token) || !hex_field(&b.sha256, 64) {
            return bad(format!("a build {b:?}"));
        }
        let ok = r.history.iter().any(|h| {
            h.token.eq_ignore_ascii_case(&b.token) && h.tag == r.tag && h.flavor == b.flavor && h.assets_crc.eq_ignore_ascii_case(&r.assets_crc)
        });
        if !ok {
            return bad(format!("the {} build isn't in the history under {}", b.flavor, r.tag));
        }
    }
    let table: Bundled = serde_json::from_str(bundled).map_err(|e| format!("the bundled table: {e}"))?;
    for t in &table.builds {
        let ok = r.history.iter().any(|h| h.token.eq_ignore_ascii_case(&t.token) && h.tag == t.tag && h.flavor == t.flavor);
        if !ok {
            return bad(format!("the released {} {} build {} is missing from its history", t.tag, t.flavor, t.token));
        }
    }
    Ok(())
}

/// What the running board is, by its token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A released build: its tag, flavour and assets' CRC.
    Released(Released),
    /// A dev or unreleased build: the owner names the panel and confirms.
    Unknown,
}

pub fn identify(release: &Release, token: u32) -> Source {
    let t = format!("0x{token:08x}");
    match release.history.iter().find(|r| r.token.eq_ignore_ascii_case(&t)) {
        Some(r) => Source::Released(r.clone()),
        None => Source::Unknown,
    }
}

/// The build to flash, refused where the plan refuses it: a flavour the
/// release doesn't ship; a released source on the other panel's flavour; a
/// released source newer than the target (no downgrades); assets that differ
/// from the source's (that flash stays `ak820ctl`'s). An unknown source (a
/// dev or unreleased build) needs the owner's confirmation, and its assets
/// can't be known, so it is refused for a release that changed them from the
/// release before it.
pub fn select<'a>(
    release: &'a Release,
    source: &Source,
    flavor: &str,
    unknown_confirmed: bool,
) -> Result<&'a Build, String> {
    let build = release
        .builds
        .iter()
        .find(|b| b.flavor == flavor)
        .ok_or_else(|| format!("{} ships no {flavor} build", release.tag))?;
    match source {
        Source::Released(r) => {
            if r.flavor != flavor {
                return Err(format!("the keyboard runs the {} build; refusing to flash the {flavor} one", r.flavor));
            }
            match (version(&r.tag), version(&release.tag)) {
                (Some(from), Some(to)) if from > to => {
                    return Err(format!("the keyboard runs {}, newer than {}: no downgrades", r.tag, release.tag))
                }
                (Some(_), Some(_)) => {}
                _ => return Err("a release tag this agent can't compare".into()),
            }
            if !r.assets_crc.eq_ignore_ascii_case(&release.assets_crc) {
                return Err(format!(
                    "{} changes the screen's assets ({} on the keyboard, {} in the release): see the release notes",
                    release.tag, r.assets_crc, release.assets_crc
                ));
            }
        }
        Source::Unknown => {
            if !unknown_confirmed {
                return Err("the keyboard runs a build this release doesn't name: confirm the panel and the update first".into());
            }
            // Its assets can't be known: only a target whose assets every
            // release shared is safe for it (codex, F1's review, 5).
            if release.history.iter().any(|h| !h.assets_crc.eq_ignore_ascii_case(&release.assets_crc)) {
                return Err(format!(
                    "the keyboard runs a build no release names, and releases have changed the screen's assets, so which it has can't be known: update it with flash.sh ({})",
                    release.tag
                ));
            }
        }
    }
    Ok(build)
}

/// The staged image against the selected build: its length and SHA-256.
/// The largest image: the chip's 256 KiB (the release images are exactly that).
pub const MAX_IMAGE: usize = 256 * 1024;
/// The smallest `sonixflasher` takes (`MIN_FIRMWARE`).
pub const MIN_IMAGE: usize = 0x100;
/// `sonixflasher`'s report: it pads (rewriting the file) to a multiple of it.
pub const IMAGE_ALIGN: usize = 64;

pub fn check_image(image: &[u8], build: &Build) -> Result<(), String> {
    if image.len() < MIN_IMAGE || image.len() > MAX_IMAGE || !image.len().is_multiple_of(IMAGE_ALIGN) {
        return Err(format!(
            "an image of {} bytes can't be this keyboard's ({MIN_IMAGE} to {MAX_IMAGE}, a multiple of {IMAGE_ALIGN})",
            image.len()
        ));
    }
    if image.len() as u64 != build.length {
        return Err(format!("the image is {} bytes, the release says {}", image.len(), build.length));
    }
    let got = sha256_hex(image);
    if !got.eq_ignore_ascii_case(&build.sha256) {
        return Err("the image's SHA-256 isn't the release's".into());
    }
    Ok(())
}

#[cfg(any(test, debug_assertions))]
pub mod test_key {
    //! A key of the tests' own, never the update key: RFC 8032's first test
    //! vector's secret. Debug builds only: a release build can't verify, or
    //! sign, with it.
    use ed25519_dalek::{Signer, SigningKey};

    pub const SECRET: [u8; 32] = [
        0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4, 0x44, 0x49,
        0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
    ];

    pub fn public() -> [u8; 32] {
        SigningKey::from_bytes(&SECRET).verifying_key().to_bytes()
    }

    pub fn sign_b64(bytes: &[u8]) -> String {
        let sig = SigningKey::from_bytes(&SECRET).sign(bytes).to_bytes();
        base64_encode(&sig)
    }

    pub fn base64_encode(b: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in b.chunks(3) {
            let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
            out.push(A[(n >> 18) as usize & 63] as char);
            out.push(A[(n >> 12) as usize & 63] as char);
            out.push(if c.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
            out.push(if c.len() > 2 { A[n as usize & 63] as char } else { '=' });
        }
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn base64_encode(b: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in b.chunks(3) {
            let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
            for i in 0..4 {
                if i <= c.len() {
                    s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    /// The bundled table's rows, as a feed's history must carry them, less
    /// the two the sample names itself.
    pub fn bundled_rows(skip_a: &str, skip_b: &str) -> String {
        let t: Bundled = serde_json::from_str(BUNDLED).unwrap();
        t.builds
            .iter()
            .filter(|b| b.token != skip_a && b.token != skip_b)
            .map(|b| format!(r#", {{"tag": "{}", "flavor": "{}", "token": "{}", "assets_crc": "5c829f45"}}"#, b.tag, b.flavor, b.token))
            .collect()
    }

    /// A release whose history has v0.1.0 with other assets.
    pub fn sample_release(image: &[u8]) -> Vec<u8> {
        sample_release_with(image, "deadbeef")
    }

    pub fn sample_release_with(image: &[u8], v010_assets: &str) -> Vec<u8> {
        format!(
            r#"{{"schema": 1, "tag": "v0.6.1", "assets_crc": "5c829f45",
  "builds": [{{"flavor": "daily", "file": "ak820pro-via.bin", "token": "0x11111111", "length": {len}, "sha256": "{sha}", "layers": 4, "macro_buffer": 18}}],
  "history": [
    {{"tag": "v0.6.0", "flavor": "daily", "token": "0xd9f6c353", "assets_crc": "5c829f45"}},
    {{"tag": "v0.6.0", "flavor": "fpb", "token": "0x3f74b1d3", "assets_crc": "5c829f45"}},
    {{"tag": "v0.6.1", "flavor": "daily", "token": "0x11111111", "assets_crc": "5c829f45"}},
    {{"tag": "v9.0.0", "flavor": "daily", "token": "0x77777777", "assets_crc": "5c829f45"}},
    {{"tag": "v0.1.0", "flavor": "daily", "token": "0x01010101", "assets_crc": "{old}"}}{bundled}]}}"#,
            len = image.len(),
            sha = sha256_hex(image),
            old = v010_assets,
            bundled = bundled_rows("0xd9f6c353", "0x3f74b1d3")
        )
        .into_bytes()
    }

    #[test]
    fn base64_decodes_as_sign_update_encodes() {
        assert_eq!(base64_decode("WrHxkKyOyrxEEmorGqjbLR8kZVcH74AYGg+95DiYX3E=").unwrap(), UPDATE_KEY);
        assert_eq!(base64_decode("aGk=").unwrap(), b"hi");
        assert_eq!(base64_decode("aGkh").unwrap(), b"hi!");
        assert!(base64_decode("aG=k").is_err());
        assert!(base64_decode("aGk").is_err());
        assert!(base64_decode("aGl=").is_err(), "non-zero padding bits: one spelling only");
        for n in 0..70u8 {
            let b: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37)).collect();
            assert_eq!(base64_decode(&base64_encode(&b)).unwrap(), b);
        }
    }

    #[test]
    fn a_feed_opens_only_with_a_good_signature() {
        let image = vec![0x5Au8; 1024];
        let feed = sample_release(&image);
        let key = test_key::public();
        let sig = test_key::sign_b64(&feed);
        let r = open(&feed, &sig, &key).unwrap();
        assert_eq!(r.tag, "v0.6.1");
        // One byte changed, the wrong key, garbage: each refused.
        let mut bent = feed.clone();
        bent[20] ^= 1;
        assert!(open(&bent, &sig, &key).is_err());
        assert!(open(&feed, &sig, &UPDATE_KEY).is_err(), "signed by another key");
        assert!(open(&feed, "AAAA", &key).is_err());
    }

    #[test]
    fn the_running_build_is_identified_from_the_history() {
        let feed = sample_release(&[1]);
        let r: Release = serde_json::from_slice(&feed).unwrap();
        match identify(&r, 0xD9F6C353) {
            Source::Released(x) => assert_eq!((x.tag.as_str(), x.flavor.as_str()), ("v0.6.0", "daily")),
            other => panic!("{other:?}"),
        }
        assert_eq!(identify(&r, 0x6536CBC3), Source::Unknown, "white's dev build");
    }

    #[test]
    fn select_refuses_downgrades_other_panels_assets_and_unconfirmed_unknowns() {
        let feed = sample_release(&[1]);
        let r: Release = serde_json::from_slice(&feed).unwrap();
        let v060 = identify(&r, 0xD9F6C353);
        assert_eq!(select(&r, &v060, "daily", false).unwrap().token, "0x11111111");
        assert!(select(&r, &v060, "fpb", false).is_err(), "the release ships no fpb");
        assert!(select(&r, &identify(&r, 0x3F74B1D3), "daily", false).is_err(), "the other panel's build");
        assert!(select(&r, &identify(&r, 0x77777777), "daily", false).is_err(), "a downgrade from a later release (v9.0.0, invented)");
        assert!(select(&r, &identify(&r, 0x01010101), "daily", false).is_err(), "the assets changed since");
        assert!(select(&r, &Source::Unknown, "daily", false).is_err());
        // An unknown build's assets can't be known: refused while any release
        // had other assets (v0.1.0 here), confirmed or not.
        assert!(select(&r, &Source::Unknown, "daily", true).is_err(), "v0.1.0 had other assets");
        let same: Release = serde_json::from_slice(&sample_release_with(&[1], "5c829f45")).unwrap();
        assert!(select(&same, &Source::Unknown, "daily", true).is_ok(), "every release had these assets");
        assert!(select(&same, &Source::Unknown, "daily", false).is_err(), "but only confirmed");
    }

    #[test]
    fn the_image_must_be_the_releases_length_and_hash() {
        let image = vec![0x5Au8; 1024];
        let r: Release = serde_json::from_slice(&sample_release(&image)).unwrap();
        let b = &r.builds[0];
        assert!(check_image(&image, b).is_ok());
        let mut same_length = image.clone();
        same_length[100] ^= 1;
        assert!(check_image(&same_length, b).is_err(), "a replaced image of the same length");
        assert!(check_image(&image[..1000], b).is_err(), "a short one");
    }

    #[test]
    fn a_feed_must_be_consistent_and_carry_every_bundled_token() {
        let feed = String::from_utf8(sample_release(&[1u8; 64])).unwrap();
        let ok: Release = serde_json::from_str(&feed).unwrap();
        assert!(validate(&ok, BUNDLED).is_ok());
        let parse = |s: &str| serde_json::from_str::<Release>(s).unwrap();
        // A bundled token dropped from the history.
        let first = bundled_rows("", "");
        let dropped = feed.replacen(&first[..first[2..].find(", {").map(|i| i + 2).unwrap_or(first.len())], "", 1);
        assert!(validate(&parse(&dropped), BUNDLED).is_err(), "a released token missing");
        // A token twice; a malformed tag; the build absent from the history.
        assert!(validate(&parse(&feed.replace("0x77777777", "0x11111111")), BUNDLED).is_err());
        assert!(validate(&parse(&feed.replace(r#""tag": "v0.1.0""#, r#""tag": "v0.1""#)), BUNDLED).is_err());
        assert!(validate(&parse(&feed.replacen(r#""token": "0x11111111", "length""#, r#""token": "0x22222222", "length""#, 1)), BUNDLED).is_err());
        // A second row for one release and flavour; another CRC for a release; a second daily build.
        let twice = feed.replace(r#"{"tag": "v9.0.0", "flavor": "daily", "token": "0x77777777""#, r#"{"tag": "v0.6.1", "flavor": "daily", "token": "0x77777777""#);
        assert!(validate(&parse(&twice), BUNDLED).unwrap_err().contains("two v0.6.1 daily rows"));
        let crc = feed.replace(r#""tag": "v0.6.0", "flavor": "fpb", "token": "0x3f74b1d3", "assets_crc": "5c829f45""#, r#""tag": "v0.6.0", "flavor": "fpb", "token": "0x3f74b1d3", "assets_crc": "0badf00d""#);
        assert_ne!(crc, feed);
        assert!(validate(&parse(&crc), BUNDLED).unwrap_err().contains("two asset CRCs"));
        let two = feed.replacen(r#""builds": [{"#, r#""builds": [{"flavor": "daily", "file": "y", "token": "0x77777777", "length": 64, "sha256": "0000000000000000000000000000000000000000000000000000000000000000", "layers": 4, "macro_buffer": 18}, {"#, 1);
        assert!(validate(&parse(&two), BUNDLED).unwrap_err().contains("two daily builds"));
    }

    #[test]
    fn an_image_must_be_a_possible_one() {
        let build = |img: &[u8]| Build {
            flavor: "daily".into(),
            file: "x".into(),
            token: "0x1".into(),
            length: img.len() as u64,
            sha256: sha256_hex(img),
            layers: 4,
            macro_buffer: 18,
        };
        for bad in [vec![], vec![1u8; 64], vec![1u8; 192], vec![1u8; 100], vec![1u8; MAX_IMAGE + 64]] {
            assert!(check_image(&bad, &build(&bad)).is_err(), "{} bytes, signed or not", bad.len());
        }
        let good = vec![1u8; MAX_IMAGE];
        assert!(check_image(&good, &build(&good)).is_ok());
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(version("v0.10.0") > version("v0.9.9"));
        assert_eq!(version("v0.6.0"), Some((0, 6, 0)));
        assert_eq!(version("0.6.0"), None);
        assert_eq!(version("v0.6.0.1"), None);
        assert_eq!(version("v0.6.+1"), None);
    }
}
