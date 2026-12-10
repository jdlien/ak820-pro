//! Updates (plans/WINDOWS-INSTALLER-PLAN.md, "Updates"): Velopack's feed
//! read over HTTPS with no redirect followed, then **authentication before
//! any replacement code runs**. After the download the running app:
//! verifies the manifest's signature over its bytes, parses it strictly,
//! requires the offered version in it and newer than its own, requires the
//! downloaded file's size and hash, the archive's member set exactly, each
//! member's hash, the `.nuspec`'s id and version, and each executable's
//! Authenticode signature; keeps the proof (the manifest and its signature,
//! under the target version) **before** the handoff; and hands that very
//! file to `Update.exe`, its hash checked again just before.

use std::path::{Path, PathBuf};
use std::time::Duration;

use velopack::{VelopackAsset, VelopackAssetFeed};

use crate::manifest::{self, Manifest, Package};
use crate::trust;

/// The feed, compiled into every install (JD, 12-07). Never redirected.
pub const FEED: &str = "https://downloads.jdlien.com/ak820-agent/win/";

/// The update keys this build trusts (`packaging/windows/update-keys.txt`),
/// plus, in a development build only, a test key given at build time.
pub fn keys() -> Vec<ed25519_dalek::VerifyingKey> {
    let mut text = include_str!("../../packaging/windows/update-keys.txt").to_string();
    if let Some(test) = option_env!("AK820_UPDATE_TEST_KEY") {
        text.push('\n');
        text.push_str(test);
    }
    manifest::trusted_keys(&text)
}

/// Where the feed is: the compiled-in URL, or for a development build's
/// offline test, `AK820_UPDATE_FEED` (a local folder).
#[derive(Clone)]
pub enum Feed {
    Https(String),
    Folder(PathBuf),
}

impl Feed {
    pub fn get() -> Feed {
        if option_env!("AK820_UPDATE_TEST_KEY").is_some() {
            if let Some(dir) = std::env::var_os("AK820_UPDATE_FEED") {
                return Feed::Folder(PathBuf::from(dir));
            }
        }
        Feed::Https(FEED.to_string())
    }

    fn agent() -> Result<ureq::Agent, String> {
        let tls = native_tls::TlsConnector::new().map_err(|e| format!("TLS: {e}"))?;
        Ok(ureq::AgentBuilder::new()
            .tls_connector(std::sync::Arc::new(tls))
            .redirects(0)
            .timeout_connect(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .build())
    }

    fn url(base: &str, name: &str) -> Result<String, String> {
        if !base.starts_with("https://") || !base.ends_with('/') {
            return Err(format!("the feed {base} isn't an https folder"));
        }
        if name.is_empty() || name.contains(['/', '\\', '?', '#', ':']) || name.starts_with('.') {
            return Err(format!("{name:?} isn't a plain file name"));
        }
        Ok(format!("{base}{name}"))
    }

    /// A file of the feed, whole, as bytes (the index, the manifest, its
    /// signature): no redirect followed, a non-200 an error.
    pub fn fetch(&self, name: &str) -> Result<Vec<u8>, String> {
        match self {
            Feed::Folder(dir) => std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}")),
            Feed::Https(base) => {
                let url = Feed::url(base, name)?;
                let r = Feed::agent()?.get(&url).call().map_err(|e| format!("{name}: {e}"))?;
                if r.status() != 200 {
                    return Err(format!("{name}: HTTP {} (redirects are refused)", r.status()));
                }
                let mut out = Vec::new();
                std::io::Read::read_to_end(&mut r.into_reader().take(16 << 20), &mut out).map_err(|e| format!("{name}: {e}"))?;
                Ok(out)
            }
        }
    }

    fn download(&self, name: &str, dest: &str, mut progress: impl FnMut(i16)) -> Result<(), String> {
        match self {
            Feed::Folder(dir) => std::fs::copy(dir.join(name), dest).map(|_| ()).map_err(|e| format!("{name}: {e}")),
            Feed::Https(base) => {
                let url = Feed::url(base, name)?;
                let r = Feed::agent()?.get(&url).call().map_err(|e| format!("{name}: {e}"))?;
                if r.status() != 200 {
                    return Err(format!("{name}: HTTP {} (redirects are refused)", r.status()));
                }
                let total: Option<u64> = r.header("Content-Length").and_then(|s| s.parse().ok());
                let mut reader = r.into_reader().take(256 << 20);
                let mut f = std::fs::File::create(dest).map_err(|e| format!("{dest}: {e}"))?;
                let mut buf = vec![0u8; 1 << 16];
                let mut got = 0u64;
                loop {
                    let n = std::io::Read::read(&mut reader, &mut buf).map_err(|e| format!("{name}: {e}"))?;
                    if n == 0 {
                        break;
                    }
                    std::io::Write::write_all(&mut f, &buf[..n]).map_err(|e| format!("{dest}: {e}"))?;
                    got += n as u64;
                    if let Some(t) = total.filter(|t| *t > 0) {
                        progress(((got * 100) / t).min(100) as i16);
                    }
                }
                Ok(())
            }
        }
    }
}

use std::io::Read as _;

/// An update found and its manifest authenticated; nothing downloaded yet.
#[derive(Clone)]
pub struct Offer {
    pub asset: VelopackAsset,
    pub version: String,
    pub notes: String,
    manifest_bytes: Vec<u8>,
    sig: String,
    package: Package,
}

/// This app's own version, from Velopack's install (`sq.version`). `None`
/// for a copy that isn't installed.
pub fn own_version() -> Option<semver::Version> {
    let loc = velopack::locator::auto_locate().ok()?;
    semver::Version::parse(&loc.manifest.version.to_string()).ok()
}

/// The feed's newest full package for this app, if newer than this install
/// and in the signed manifest. `Ok(None)`: up to date.
pub fn check() -> Result<Option<Offer>, String> {
    let feed = Feed::get();
    let own = own_version().ok_or("this copy isn't installed (no Update.exe beside it)")?;
    let index = match feed.fetch(&format!("releases.{}.json", manifest::CHANNEL)) {
        Ok(i) => i,
        // nothing published yet: up to date
        Err(e) if e.contains("status code 404") => return Ok(None),
        Err(e) => return Err(e),
    };
    let index: VelopackAssetFeed = serde_json::from_slice(&index).map_err(|e| format!("the feed's index: {e}"))?;
    if index.Assets.iter().any(|a| !a.Type.eq_ignore_ascii_case("Full")) {
        return Err("the feed lists a delta package, which this app refuses".into());
    }
    let newest = index
        .Assets
        .iter()
        .filter(|a| a.PackageId == manifest::PACKAGE_ID)
        .filter_map(|a| semver::Version::parse(&a.Version).ok().map(|v| (v, a)))
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((v, asset)) = newest else { return Ok(None) };
    if v <= own {
        return Ok(None);
    }
    let asset = asset.clone();
    let manifest_bytes = feed.fetch(manifest::MANIFEST_FILE)?;
    let sig = String::from_utf8(feed.fetch(manifest::SIGNATURE_FILE)?).map_err(|_| "the signature file isn't text".to_string())?;
    manifest::verify(&manifest_bytes, &sig, &keys())?;
    let m = Manifest::parse(&manifest_bytes)?;
    let package = m
        .package(&asset.Version)
        .ok_or_else(|| format!("version {} isn't in the signed manifest", asset.Version))?
        .clone();
    let offered = semver::Version::parse(&package.version).map_err(|e| e.to_string())?;
    if offered <= own {
        return Ok(None);
    }
    if package.file_name != asset.FileName || package.size != asset.Size {
        return Err("the feed's package isn't the one the signed manifest lists".into());
    }
    Ok(Some(Offer {
        version: package.version.clone(),
        notes: asset.NotesMarkdown.clone(),
        asset,
        manifest_bytes,
        sig,
        package,
    }))
}

/// The proof kept for a version: `%LOCALAPPDATA%\ak820pro\app\manifests\`.
pub fn proof_dir() -> Result<PathBuf, String> {
    Ok(app_root()?.join("manifests"))
}

/// The app's root, `%LOCALAPPDATA%\ak820pro\app`, from the known folder and
/// checked: no fallback to the environment, and no reparse point anywhere in
/// it (codex, the code's verify, 4, and its second verify, 3).
fn app_root() -> Result<PathBuf, String> {
    use ak820_agent::platform::windows::identity::Roots;
    let r = Roots::get()?;
    Roots::check(&r.app)?;
    Ok(r.app)
}

fn keep_proof(version: &str, bytes: &[u8], sig: &str) -> Result<(), String> {
    let dir = proof_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, data) in [(format!("{version}.json"), bytes.to_vec()), (format!("{version}.sig"), sig.as_bytes().to_vec())] {
        let tmp = dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, &data).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, dir.join(&name)).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// The kept proof for a version, re-verified: its package entry.
pub fn kept_package(version: &str) -> Option<Result<Package, String>> {
    let dir = match proof_dir() {
        Ok(d) => d,
        Err(e) => return Some(Err(e)),
    };
    // Absent is no proof; present but unreadable, or half there, is a proof
    // that fails, never the signature alone (codex, F4's first round).
    let (json, sigf) = (dir.join(format!("{version}.json")), dir.join(format!("{version}.sig")));
    let read = |p: &Path| match std::fs::read(p) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    };
    let (bytes, sig) = match (read(&json), read(&sigf)) {
        (Ok(None), Ok(None)) => return None,
        (Ok(Some(b)), Ok(Some(s))) => match String::from_utf8(s) {
            Ok(s) => (b, s),
            Err(_) => return Some(Err(format!("{}: not text", sigf.display()))),
        },
        (Err(e), _) | (_, Err(e)) => return Some(Err(e)),
        _ => return Some(Err(format!("the kept proof for {version} is incomplete"))),
    };
    Some((|| {
        manifest::verify(&bytes, &sig, &keys())?;
        let m = Manifest::parse(&bytes)?;
        m.package(version).cloned().ok_or_else(|| format!("version {version} isn't in its kept manifest"))
    })())
}

/// The daemon's copy against the kept proof for this app's version: its
/// member `lib/app/ak820-agent.exe`. `Ok(false)` when there's no proof (a
/// first install from Setup.exe: the signature alone).
pub fn daemon_matches_proof(staged: &Path) -> Result<bool, String> {
    member_matches_proof(staged, "ak820-agent.exe", "the agent's executable")
}

/// [`daemon_matches_proof`] for any of the package's files (`name` under
/// `lib/app/`): the flasher's too.
pub fn member_matches_proof(staged: &Path, name: &str, what: &str) -> Result<bool, String> {
    let Some(v) = own_version() else { return Ok(false) };
    let Some(pkg) = kept_package(&v.to_string()) else { return Ok(false) };
    let pkg = pkg?;
    let member = pkg
        .members
        .iter()
        .find(|m| m.path.eq_ignore_ascii_case(&format!("lib/app/{name}")))
        .ok_or_else(|| format!("the kept manifest lists no {name}"))?;
    let (size, sha) = manifest::sha256_file(staged)?;
    if size != member.size || sha != member.sha256 {
        return Err(format!("{what} isn't the one this version's signed manifest lists"));
    }
    Ok(true)
}

/// Download the offer and authenticate it completely; keep the proof.
/// Returns the package file to hand to `Update.exe`.
pub fn download(offer: &Offer, progress: impl FnMut(i16)) -> Result<PathBuf, String> {
    let loc = velopack::locator::auto_locate().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&loc.packages_dir).map_err(|e| format!("{}: {e}", loc.packages_dir.display()))?;
    let file = loc.packages_dir.join(&offer.package.file_name);
    let partial = loc.packages_dir.join(format!("{}.partial", offer.package.file_name));
    let _ = std::fs::remove_file(&partial);
    Feed::get().download(&offer.package.file_name, &partial.to_string_lossy(), progress)?;
    // nothing of it is trusted until it matches the signed manifest
    if let Err(e) = manifest::check_package(&offer.package, &partial) {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }
    let _ = std::fs::remove_file(&file);
    std::fs::rename(&partial, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    // A package that fails any later check doesn't stay in Velopack's folder.
    let authenticated = (|| -> Result<(), String> {
        manifest::check_package(&offer.package, &file)?;
        let scratch = app_root()?.join("verify");
        let _ = std::fs::remove_dir_all(&scratch);
        // Said by the file's own name in the update, not the scratch copy's
        // path (`verify\0-AK820 Agent.exe`), which means nothing to the owner.
        let checked = manifest::extract_exes(&offer.package, &file, &scratch).and_then(|exes| {
            exes.iter().try_for_each(|e| {
                trust::require_like_me(e).map_err(|why| {
                    let staged = e.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let name = staged.split_once('-').map_or(staged.as_str(), |(_, n)| n);
                    why.replace(&e.display().to_string(), &format!("{name} in the update"))
                })
            })
        });
        let _ = std::fs::remove_dir_all(&scratch);
        checked
    })();
    if let Err(e) = authenticated {
        let _ = std::fs::remove_file(&file);
        return Err(e);
    }
    keep_proof(&offer.version, &offer.manifest_bytes, &offer.sig)?;
    Ok(file)
}

/// Hand the authenticated package to `Update.exe` and exit: it waits for
/// this process, applies, and starts the new version.
pub fn hand_off(offer: &Offer, file: &Path) -> Result<std::convert::Infallible, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (size, sha) = manifest::sha256_file(file)?;
    if size != offer.package.size || sha != offer.package.sha256 {
        return Err("the package changed after it was checked".into());
    }
    crate::log::line(&format!("update: {} authenticated; handing it to Update.exe", offer.version));
    // Let the version Update.exe starts come to the front: this app has
    // the foreground now (the click), the new one won't.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
    }
    let loc = velopack::locator::auto_locate().map_err(|e| e.to_string())?;
    // Never under a keyboard update: checked under the board lock, held to
    // this process's exit (every caller's way here, the window's and the
    // weekly check's).
    let lock = crate::firmware::hold_for_handoff()?;
    std::process::Command::new(&loc.update_exe_path)
        .arg("apply")
        .arg("--waitPid")
        .arg(std::process::id().to_string())
        .arg("--package")
        .arg(file)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("starting Update.exe: {e}"))?;
    // Released by the exit, not before it.
    std::mem::forget(lock);
    std::process::exit(0)
}
