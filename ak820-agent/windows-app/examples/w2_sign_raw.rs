//! W2's forger of the key holder's mistakes (scripts/w2-update-attacks.ps1):
//! a signature file over a file's bytes as they are, with the seed in
//! `AK820_UPDATE_KEY` (the development key), **without** parsing or checking
//! them as the release tool does first. So a manifest the release tool would
//! refuse to sign (another package id, another channel) can still reach the
//! app with a valid signature, and the app's own checks behind the signature
//! are what refuse it. A test tool: never built into a release.
//!
//! ```text
//! cargo run --example w2_sign_raw -- FILE SIG
//! ```
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let [_, file, sig] = args.as_slice() else {
        eprintln!("usage: w2_sign_raw FILE SIG");
        return std::process::ExitCode::from(2);
    };
    let seed = match std::env::var("AK820_UPDATE_KEY")
        .map_err(|_| "AK820_UPDATE_KEY isn't set".to_string())
        .and_then(|s| ak820_agent_app::manifest::unhex(s.trim()))
        .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).map_err(|_| "not 32 bytes".to_string()))
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::from(1);
        }
    };
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{file}: {e}");
            return std::process::ExitCode::from(1);
        }
    };
    let line = ak820_agent_app::manifest::sign_line(&bytes, &seed);
    if let Err(e) = std::fs::write(sig, line + "\n") {
        eprintln!("{sig}: {e}");
        return std::process::ExitCode::from(1);
    }
    std::process::ExitCode::SUCCESS
}
