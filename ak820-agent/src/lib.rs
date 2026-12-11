//! ak820-agent -- clock sync and now-playing for the AJAZZ AK820 Pro LCD.
//!
//! Everything outside [`platform`] is platform-neutral and compiles and tests
//! on every OS; everything OS-specific sits behind the traits the seam defines
//! there. Windows is the shipped platform; macOS is being built
//! (plans/AK820-AGENT-CROSSPLATFORM-PLAN.md). The Python agents and the pinned
//! C utility remain the clock's reference implementations on both.
pub mod agent;
pub mod clock;
pub mod firmware;
pub mod flash;
pub mod health;
pub mod hid;
pub mod history;
pub mod input;
pub mod lockchan;
pub mod logfile;
pub mod media;
pub mod platform;
pub mod proto;
pub mod radio;
pub mod raw81;
pub mod rowdiag;
pub mod settings;
pub mod settings_model;
pub mod sleepdiag;
pub mod smtc;
pub mod status;
pub mod text;
pub mod via;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub mod studio;

/// `git describe` of the tree this was built from, baked in by `build.rs`.
/// A Releases build says its tag; a development build says
/// `<tag>-<n>-g<hash>[-dirty]`; a tree without git says `unknown`.
pub const GIT_DESCRIBE: &str = env!("AK820_GIT_DESCRIBE");

/// The one line that identifies a binary and what it speaks — printed by
/// `ak820 --version`, and the daemon's first log line. The protocol versions
/// are here because the wire protocol is firmware-versioned: a bug report
/// needs both halves.
pub fn version_line(binary: &str) -> String {
    format!(
        "{binary} {} ({GIT_DESCRIBE}); speaks RTC protocol {}, text channel 0x{:02X}, health channel 0x{:02X}",
        env!("CARGO_PKG_VERSION"),
        clock::PROTO_VERSION,
        proto::Channel::Text.id(),
        proto::Channel::Health.id(),
    )
}
