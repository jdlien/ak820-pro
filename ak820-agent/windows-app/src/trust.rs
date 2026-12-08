//! Authenticode: is an executable signed, by whom, and timestamped?
//! (plans/WINDOWS-INSTALLER-PLAN.md, "Updates": each marked executable's
//! signature, timestamp and signer, by subject, since Trusted Signing's
//! certificates rotate daily.)
//!
//! `WinVerifyTrust` with the generic Authenticode policy, no UI, and no
//! network for revocation (a check must work offline; the timestamp is what
//! keeps a signature valid past its short-lived certificate).

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
use windows::Win32::Security::WinTrust::{
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2,
    WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
};

/// The publisher the release signs as: Azure Trusted Signing's public-trust
/// profile, as Blaze Viewer's executables show it (gremlin, 12-07).
pub const EXPECTED_SIGNER: &str = "FullSpec Systems";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signature {
    /// Valid, with the leaf certificate's simple name and whether it carries
    /// a timestamp.
    Signed { subject: String, timestamped: bool },
    Unsigned,
    /// Signed but not valid (altered, untrusted, expired without a
    /// timestamp...): the HRESULT.
    Invalid(String),
}

const TRUST_E_NOSIGNATURE: i32 = 0x800B0100u32 as i32;
const TRUST_E_SUBJECT_FORM_UNKNOWN: i32 = 0x800B0003u32 as i32;
const TRUST_E_PROVIDER_UNKNOWN: i32 = 0x800B0001u32 as i32;

pub fn check(path: &Path) -> Signature {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action: GUID = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let r = unsafe { WinVerifyTrust(HWND(-1isize as *mut _), &mut action, &mut data as *mut _ as *mut _) };
    let result = if r == 0 {
        signer(data.hWVTStateData)
    } else if r == TRUST_E_NOSIGNATURE || r == TRUST_E_SUBJECT_FORM_UNKNOWN || r == TRUST_E_PROVIDER_UNKNOWN {
        Signature::Unsigned
    } else {
        Signature::Invalid(format!("0x{:08X}", r as u32))
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrust(HWND(-1isize as *mut _), &mut action, &mut data as *mut _ as *mut _) };
    result
}

fn signer(state: HANDLE) -> Signature {
    let prov = unsafe { WTHelperProvDataFromStateData(state) };
    if prov.is_null() {
        return Signature::Invalid("no provider data".into());
    }
    let sgnr = unsafe { WTHelperGetProvSignerFromChain(prov, 0, false, 0) };
    if sgnr.is_null() {
        return Signature::Invalid("no signer".into());
    }
    let sgnr = unsafe { &*sgnr };
    if sgnr.csCertChain == 0 || sgnr.pasCertChain.is_null() {
        return Signature::Invalid("no certificate chain".into());
    }
    let leaf = unsafe { (*sgnr.pasCertChain).pCert };
    let mut buf = vec![0u16; 256];
    let n = unsafe { CertGetNameStringW(leaf, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf)) } as usize;
    let subject = String::from_utf16_lossy(&buf[..n.saturating_sub(1)]);
    Signature::Signed { subject, timestamped: sgnr.csCounterSigners > 0 }
}

/// What an executable must be to be trusted as ours: signed by
/// [`EXPECTED_SIGNER`] with a timestamp when this app is signed; when this
/// app itself is unsigned (a development install), unsigned is accepted.
pub fn require_like_me(path: &Path) -> Result<(), String> {
    match (own(), check(path)) {
        (Own::Unsigned, Signature::Unsigned) => Ok(()),
        (Own::Unsigned, Signature::Signed { .. }) => Ok(()),
        (Own::Signed, Signature::Signed { subject, timestamped }) => {
            if subject != EXPECTED_SIGNER {
                Err(format!("{} is signed by {subject:?}, not {EXPECTED_SIGNER:?}", path.display()))
            } else if !timestamped {
                Err(format!("{}'s signature has no timestamp", path.display()))
            } else {
                Ok(())
            }
        }
        (Own::Signed, Signature::Unsigned) => Err(format!("{} isn't signed", path.display())),
        (_, Signature::Invalid(e)) => Err(format!("{}'s signature isn't valid ({e})", path.display())),
        (Own::Bad(e), _) => Err(format!("this app's own signature isn't ours ({e})")),
    }
}

#[derive(Clone, Debug)]
pub enum Own {
    Signed,
    Unsigned,
    Bad(String),
}

/// This app's own signature, once.
pub fn own() -> Own {
    static OWN: std::sync::OnceLock<Own> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        let Ok(me) = std::env::current_exe() else { return Own::Bad("no path".into()) };
        match check(&me) {
            Signature::Unsigned => Own::Unsigned,
            Signature::Signed { subject, timestamped } if subject == EXPECTED_SIGNER && timestamped => Own::Signed,
            Signature::Signed { subject, .. } => Own::Bad(format!("signed by {subject:?}")),
            Signature::Invalid(e) => Own::Bad(e),
        }
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_binary_is_unsigned() {
        assert_eq!(check(&std::env::current_exe().unwrap()), Signature::Unsigned);
    }

    #[test]
    fn a_windows_binary_is_signed_by_microsoft() {
        // notepad is catalog-signed on recent Windows, so use one with an
        // embedded signature
        let p = Path::new("C:\\Windows\\explorer.exe");
        match check(p) {
            Signature::Signed { subject, .. } => assert!(subject.contains("Microsoft"), "{subject}"),
            other => {
                // catalog-signed only on some builds: an embedded check then
                // reports it unsigned, which is still not Invalid
                assert!(matches!(other, Signature::Unsigned), "{other:?}");
            }
        }
    }

    #[test]
    fn a_text_file_is_not_signed() {
        let p = std::env::temp_dir().join(format!("ak820-trust-{}.txt", std::process::id()));
        std::fs::write(&p, b"hello").unwrap();
        assert!(matches!(check(&p), Signature::Unsigned | Signature::Invalid(_)));
        let _ = std::fs::remove_file(&p);
    }
}
