//! The Windows release's helper (scripts/release-windows.ps1;
//! plans/WINDOWS-INSTALLER-PLAN.md, "The release" and "Updates"):
//!
//! ```text
//! ak820-release-tool keygen                       a new update key: prints AK820_UPDATE_KEY=<seed> and the public half
//! ak820-release-tool public                       the public half of $env:AK820_UPDATE_KEY
//! ak820-release-tool manifest OUT [PREVIOUS] PKG...  the cumulative manifest: PREVIOUS's packages plus PKG's, from their final bytes
//! ak820-release-tool sign MANIFEST SIG            sign with $env:AK820_UPDATE_KEY (never a command-line argument)
//! ak820-release-tool verify MANIFEST SIG [KEYHEX] verify with the committed keys (or KEYHEX)
//! ```

use std::path::Path;
use std::process::ExitCode;

use ak820_agent_app::manifest::{self, Manifest};

/// The active signing keys: `AK820_UPDATE_KEY`, one seed or several separated
/// by commas (a rotation signs every manifest with both; codex, the code's
/// review, 13).
fn seeds_from_env() -> Result<Vec<[u8; 32]>, String> {
    let s = std::env::var("AK820_UPDATE_KEY").map_err(|_| "AK820_UPDATE_KEY isn't set (it comes from .env.release)".to_string())?;
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let b = manifest::unhex(p)?;
            <[u8; 32]>::try_from(b.as_slice()).map_err(|_| "AK820_UPDATE_KEY isn't 32 bytes of hex".to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .and_then(|v| if v.is_empty() { Err("AK820_UPDATE_KEY is empty".into()) } else { Ok(v) })
}

/// The production keys, as committed: never a development key (codex, 12).
fn committed_keys() -> Vec<ed25519_dalek::VerifyingKey> {
    manifest::trusted_keys(include_str!("../../../packaging/windows/update-keys.txt"))
}

fn random_seed() -> Result<[u8; 32], String> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let mut seed = [0u8; 32];
    unsafe { BCryptGenRandom(None, &mut seed, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|e| format!("the system's random generator: {e}"))?;
    Ok(seed)
}

fn run(args: &[String]) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["keygen"] => {
            let seed = random_seed()?;
            println!("AK820_UPDATE_KEY={}", manifest::hex(&seed));
            println!("public {}", manifest::public_of(&seed));
            Ok(())
        }
        ["public"] => {
            for seed in seeds_from_env()? {
                println!("{}", manifest::public_of(&seed));
            }
            Ok(())
        }
        ["manifest", out, rest @ ..] if !rest.is_empty() => {
            let (previous, packages) = match rest {
                [p, pk @ ..] if p.ends_with(".json") => (Some(*p), pk),
                pk => (None, pk),
            };
            let mut m = match previous {
                Some(p) => Manifest::parse(&std::fs::read(p).map_err(|e| format!("{p}: {e}"))?)?,
                None => Manifest { format: manifest::FORMAT, package_id: manifest::PACKAGE_ID.into(), channel: manifest::CHANNEL.into(), packages: Vec::new() },
            };
            for p in packages {
                let pkg = manifest::describe(Path::new(p))?;
                if let Some(existing) = m.package(&pkg.version) {
                    if *existing != pkg {
                        return Err(format!("version {} is already in the manifest with other bytes: a published package is never replaced", pkg.version));
                    }
                    continue;
                }
                m.packages.push(pkg);
            }
            m.packages.sort_by(|a, b| {
                semver::Version::parse(&b.version).ok().cmp(&semver::Version::parse(&a.version).ok())
            });
            m.validate()?;
            std::fs::write(out, m.to_bytes()).map_err(|e| format!("{out}: {e}"))?;
            println!("{out}: {} package(s), newest {}", m.packages.len(), m.packages.first().map(|p| p.version.as_str()).unwrap_or("-"));
            Ok(())
        }
        ["sign", file, sig, carry @ ..] if carry.len() <= 1 => {
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            Manifest::parse(&bytes)?;
            let seeds = seeds_from_env()?;
            let mut lines: Vec<String> = seeds.iter().map(|s| manifest::sign_line(&bytes, s)).collect();
            // each line verifies by its own key before anything is written
            for (seed, line) in seeds.iter().zip(&lines) {
                manifest::verify(&bytes, line, &manifest::trusted_keys(&manifest::public_of(seed)))?;
            }
            // The published manifest's own signatures, carried: the new
            // signature file goes up before the new manifest, so whichever of
            // the two a client meets mid-publication, a line verifies it
            // (codex, the code's verify, 6).
            if let [carry] = carry {
                let old = std::fs::read_to_string(carry).map_err(|e| format!("{carry}: {e}"))?;
                for l in old.lines().map(str::trim).filter(|l| l.starts_with("ed25519 ")) {
                    if !lines.iter().any(|x| x == l) {
                        lines.push(l.to_string());
                    }
                }
            }
            std::fs::write(sig, lines.join("\n") + "\n").map_err(|e| format!("{sig}: {e}"))?;
            println!("{sig}: signed by {} key(s), {} line(s) in all", seeds.len(), lines.len());
            Ok(())
        }
        ["verify", file, sig, key @ ..] => {
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let sig_text = std::fs::read_to_string(sig).map_err(|e| format!("{sig}: {e}"))?;
            let keys = match key {
                [k] => manifest::trusted_keys(k),
                _ => committed_keys(),
            };
            manifest::verify(&bytes, &sig_text, &keys)?;
            Manifest::parse(&bytes)?;
            println!("{file}: verified");
            Ok(())
        }
        _ => Err("usage: keygen | public | manifest OUT [PREVIOUS.json] PKG... | sign MANIFEST SIG | verify MANIFEST SIG [KEYHEX]".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ak820-release-tool: {e}");
            ExitCode::FAILURE
        }
    }
}
