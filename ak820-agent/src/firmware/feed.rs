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
    if s.len() % 4 != 0 {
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
    Ok(r)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// `v0.6.0` -> (0, 6, 0).
pub fn version(tag: &str) -> Option<(u32, u32, u32)> {
    let mut it = tag.strip_prefix('v')?.split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next()??))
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
            let to = version(&release.tag).ok_or("a release tag this agent can't compare")?;
            let before = release
                .history
                .iter()
                .filter(|h| h.flavor == flavor && version(&h.tag).is_some_and(|v| v < to))
                .max_by_key(|h| version(&h.tag));
            match before {
                Some(h) if h.assets_crc.eq_ignore_ascii_case(&release.assets_crc) => {}
                Some(_) => {
                    return Err(format!(
                        "{} changes the screen's assets, and a keyboard on an unreleased build can't show which it has: see the release notes",
                        release.tag
                    ))
                }
                None => return Err("no earlier release to compare the screen's assets with".into()),
            }
        }
    }
    Ok(build)
}

/// The staged image against the selected build: its length and SHA-256.
pub fn check_image(image: &[u8], build: &Build) -> Result<(), String> {
    if image.len() as u64 != build.length {
        return Err(format!("the image is {} bytes, the release says {}", image.len(), build.length));
    }
    let got = sha256_hex(image);
    if !got.eq_ignore_ascii_case(&build.sha256) {
        return Err("the image's SHA-256 isn't the release's".into());
    }
    Ok(())
}

#[cfg(test)]
pub mod test_key {
    //! A key of the tests' own, never the update key: RFC 8032's first test
    //! vector's secret.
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
        super::tests::base64_encode(&sig)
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

    pub fn sample_release(image: &[u8]) -> Vec<u8> {
        format!(
            r#"{{"schema": 1, "tag": "v0.6.1", "assets_crc": "5c829f45",
  "builds": [{{"flavor": "daily", "file": "ak820pro-via.bin", "token": "0x11111111", "length": {len}, "sha256": "{sha}"}}],
  "history": [
    {{"tag": "v0.6.0", "flavor": "daily", "token": "0xd9f6c353", "assets_crc": "5c829f45"}},
    {{"tag": "v0.6.0", "flavor": "fpb", "token": "0x3f74b1d3", "assets_crc": "5c829f45"}},
    {{"tag": "v0.6.1", "flavor": "daily", "token": "0x11111111", "assets_crc": "5c829f45"}},
    {{"tag": "v0.7.0", "flavor": "daily", "token": "0x77777777", "assets_crc": "5c829f45"}},
    {{"tag": "v0.1.0", "flavor": "daily", "token": "0x01010101", "assets_crc": "deadbeef"}}]}}"#,
            len = image.len(),
            sha = sha256_hex(image)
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
        assert!(select(&r, &identify(&r, 0x77777777), "daily", false).is_err(), "a downgrade from v0.7.0");
        assert!(select(&r, &identify(&r, 0x01010101), "daily", false).is_err(), "the assets changed since");
        assert!(select(&r, &Source::Unknown, "daily", false).is_err());
        assert!(select(&r, &Source::Unknown, "daily", true).is_ok(), "v0.6.0 had the same assets");
        // A release that changed the assets: refused for an unknown source.
        let changed: Release = serde_json::from_slice(&sample_release(&[1])).map(|mut r: Release| {
            r.assets_crc = "0badf00d".into();
            r
        }).unwrap();
        assert!(select(&changed, &Source::Unknown, "daily", true).is_err());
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
    fn versions_compare_numerically() {
        assert!(version("v0.10.0") > version("v0.9.9"));
        assert_eq!(version("v0.6.0"), Some((0, 6, 0)));
        assert_eq!(version("0.6.0"), None);
    }
}
