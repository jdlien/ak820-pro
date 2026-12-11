//! Bakes `git describe` into the binaries as `AK820_GIT_DESCRIBE`, so that
//! `ak820 --version` and the daemon's first log line name the exact tree they
//! were built from. A Releases zip is built from a tag, so its describe *is*
//! the tag; a development build says `<tag>-<n>-g<hash>[-dirty]`.
//!
//! Falls back to `unknown` when there is no git — a source tarball, say —
//! rather than failing the build over a version string.
//!
//! On Windows it also gives each executable the bunny icon and a version
//! resource (plans/WINDOWS-INSTALLER-PLAN.md, W3), so Explorer, Task Manager,
//! the signature dialog and Apps say what they are. The resource compiler is
//! the Windows SDK's `rc.exe`, found here rather than through a crate (the
//! agent's one-dependency rule). Without it a build warns and goes on with no
//! resources; `AK820_REQUIRE_RESOURCES=1` (the release) makes that an error.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // Re-run when the checkout moves — and when a source file does, or an
    // edit after a clean build would keep a clean describe without `-dirty`
    // (the phase-3a/4a audit's P3).
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../.git/refs");
    println!("cargo:rerun-if-changed=../.git/packed-refs");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=linux-app/src");
    println!("cargo:rerun-if-changed=Cargo.toml");

    let describe = Command::new("git")
        .args(["describe", "--always", "--dirty", "--tags"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=AK820_GIT_DESCRIBE={describe}");

    // The target's OS, not the host's: a macOS build never reaches this.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources(&describe);
    }
}

/// Each binary and the line Explorer shows for it.
const BINARIES: [(&str, &str); 2] = [
    ("ak820-agent", "AK820 Agent (background)"),
    ("ak820", "AK820 Agent command line"),
];

fn windows_resources(describe: &str) {
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/windows/AK820Agent.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=AK820_RC");
    println!("cargo:rerun-if-env-changed=AK820_REQUIRE_RESOURCES");
    let required = std::env::var("AK820_REQUIRE_RESOURCES").as_deref() == Ok("1");

    let missing = |why: String| {
        if required {
            panic!("AK820_REQUIRE_RESOURCES=1 but {why}");
        }
        println!("cargo:warning=building without the icon and version resources: {why}");
    };
    let Some(rc) = find_rc() else {
        return missing("no rc.exe (the Windows SDK's; or set AK820_RC)".into());
    };
    if !icon.is_file() {
        return missing(format!("{} is missing (scripts/build-windows-icons.ps1)", icon.display()));
    }

    let version = env!("CARGO_PKG_VERSION");
    let mut numeric: Vec<u16> = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|p| p.parse().ok())
        .take(3)
        .collect();
    numeric.resize(4, 0);
    let numeric = numeric.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    for (bin, description) in BINARIES {
        let script = out.join(format!("{bin}.rc"));
        let res = out.join(format!("{bin}.res"));
        std::fs::write(&script, rc_script(&icon, bin, description, version, &numeric, describe))
            .unwrap_or_else(|e| panic!("writing {}: {e}", script.display()));
        let status = Command::new(&rc)
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg(&script)
            .status();
        match status {
            Ok(s) if s.success() => println!("cargo:rustc-link-arg-bin={bin}={}", res.display()),
            Ok(s) => return missing(format!("{} failed on {bin}.rc ({s})", rc.display())),
            Err(e) => return missing(format!("running {}: {e}", rc.display())),
        }
    }
}

/// `AK820_RC`, else the newest x64 `rc.exe` in the Windows 10/11 SDK.
fn find_rc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("AK820_RC") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    let x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from)?;
    let bin = x86.join("Windows Kits").join("10").join("bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&bin)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("x64").join("rc.exe").is_file())
        .collect();
    // Directory names are `10.0.<build>.0`; compare them numerically.
    versions.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>())
            .unwrap_or_default()
    });
    versions.pop().map(|p| p.join("x64").join("rc.exe"))
}

/// The resource script: icon 1 (Explorer shows the lowest id), and the version
/// block. Strings are quoted for rc, which doubles `"` and takes `\\`.
fn rc_script(icon: &Path, bin: &str, description: &str, version: &str, numeric: &str, describe: &str) -> String {
    let q = |s: &str| s.replace('"', "\"\"");
    let icon = icon.display().to_string().replace('\\', "\\\\");
    format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "JD Lien"
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "{bin}"
      VALUE "OriginalFilename", "{bin}.exe"
      VALUE "ProductName", "AK820 Agent"
      VALUE "ProductVersion", "{describe}"
      VALUE "LegalCopyright", "JD Lien"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        description = q(description),
        describe = q(describe),
    )
}
