//! The app's resources (plans/WINDOWS-INSTALLER-PLAN.md, W3): the bunny icon,
//! the version block, and the application manifest (per-monitor DPI
//! awareness, Common Controls 6 for the task dialogs, Windows 10 and 11), all
//! through the Windows SDK's `rc.exe` as the agent's `build.rs` does. Without
//! `rc.exe` a development build warns and goes on;
//! `AK820_REQUIRE_RESOURCES=1` (the release) makes that an error.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=app.manifest");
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
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        resources(&describe);
    }
}

fn resources(describe: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let icon = dir.join("../packaging/windows/AK820Agent.ico");
    let manifest = dir.join("app.manifest");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=AK820_RC");
    println!("cargo:rerun-if-env-changed=AK820_REQUIRE_RESOURCES");
    let required = std::env::var("AK820_REQUIRE_RESOURCES").as_deref() == Ok("1");
    let missing = |why: String| {
        if required {
            panic!("AK820_REQUIRE_RESOURCES=1 but {why}");
        }
        println!("cargo:warning=building without the icon, version and manifest resources: {why}");
    };
    let Some(rc) = find_rc() else {
        return missing("no rc.exe (the Windows SDK's; or set AK820_RC)".into());
    };
    let version = env!("CARGO_PKG_VERSION");
    let mut numeric: Vec<u16> = version.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).take(3).collect();
    numeric.resize(4, 0);
    let numeric = numeric.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let esc = |p: &Path| p.display().to_string().replace('\\', "\\\\");
    let q = |s: &str| s.replace('"', "\"\"");
    for (bin, description, with_manifest) in [
        ("ak820-agent-app", "AK820 Agent", true),
        ("ak820-release-tool", "AK820 Agent release tool", false),
    ] {
        let script = out.join(format!("{bin}.rc"));
        let res = out.join(format!("{bin}.res"));
        let manifest_line = if with_manifest { format!("1 24 \"{}\"\n", esc(&manifest)) } else { String::new() };
        let text = format!(
            r#"#pragma code_page(65001)
1 ICON "{icon}"
{manifest_line}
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
      VALUE "LegalCopyright", "JD Lien"
      VALUE "OriginalFilename", "{bin}.exe"
      VALUE "ProductName", "AK820 Agent"
      VALUE "ProductVersion", "{describe}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
            icon = esc(&icon),
            description = q(description),
            version = q(version),
            describe = q(describe),
        );
        std::fs::write(&script, text).unwrap_or_else(|e| panic!("writing {}: {e}", script.display()));
        match Command::new(&rc).args(["/nologo", "/fo"]).arg(&res).arg(&script).status() {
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
    versions.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>())
            .unwrap_or_default()
    });
    versions.pop().map(|p| p.join("x64").join("rc.exe"))
}
