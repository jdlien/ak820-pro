//! The flasher's own evidence for one attempt (F2 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): `writer.json`, written by our fork of
//! `sonixflasher` before it opens the device, and `writer-result.json`, after
//! it closes it, each by write-then-rename (`--evidence`, the fork's README).
//! Read as regular files only, never through a link or a FIFO.

use std::io::ErrorKind;
use std::path::Path;

use serde::Deserialize;

use super::txn::read_regular;

pub const WRITER: &str = "writer.json";
pub const RESULT: &str = "writer-result.json";
/// The flasher's log, beside its evidence.
pub const LOG: &str = "flasher.log";
/// The flasher's exit status as the agent that reaped it saw it.
pub const EXIT: &str = "exit-status";
/// The process that started the flasher: its PID and start time.
pub const COORDINATOR: &str = "coordinator";

/// Who opened (or was about to open) the device, with which image.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Writer {
    pub pid: i32,
    pub start_sec: i64,
    pub start_usec: i64,
    #[serde(default)]
    pub mode: String,
    pub sha256: String,
    #[serde(default)]
    pub length: u64,
    #[serde(default)]
    pub location: String,
    /// The update-mode device's registry entry ID it was given, checked
    /// before and after its open (0: none, an older fork).
    #[serde(default)]
    pub registry_id: u64,
    /// `--test-flip-byte`'s offset, or -1: a test attempt, never a flash.
    #[serde(default = "minus_one")]
    pub test_flip: i64,
    /// Its parent at the start: the process that will reap it.
    #[serde(default)]
    pub launcher: i32,
}

fn minus_one() -> i64 {
    -1
}

/// The marker a coordinator leaves when its flasher provably never started
/// (the spawn failed): the attempt changed nothing.
pub const NOT_STARTED: &str = "not-started";

/// How it ended.
#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WriterResult {
    pub pid: i32,
    /// The same process's start time as its `writer.json`'s.
    #[serde(default)]
    pub start_sec: i64,
    #[serde(default)]
    pub start_usec: i64,
    #[serde(default)]
    pub mode: String,
    /// 0 done, 1 failed after the device was opened, 2 refused before it.
    pub exit: i32,
    /// The last stage reached: refused, open, init, code-security, erase,
    /// program, verify, reboot, done.
    pub stage: String,
    /// Why that stage failed: "board" (the bootloader answered no), or
    /// "transport" (a transfer that didn't complete), or "none".
    #[serde(default)]
    pub cause: String,
    /// The board may have been changed (from the code security's reset or
    /// the erase on).
    pub erase_started: bool,
    pub programmed: bool,
    /// "ok", "failed" or "none": the board's checksum against the image's.
    pub checksum: String,
    pub rebooted: bool,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub detail: String,
    /// Its parent when the result was written: its launcher still (which
    /// then reaps the exit), or launchd's PID 1 (it outlived its launcher).
    #[serde(default)]
    pub parent: i32,
}

impl WriterResult {
    /// A flash the board confirmed, of this image: exit 0, the checksum
    /// line's OK, and the digest the flasher checked.
    pub fn verified(&self, sha256: &str) -> bool {
        self.exit == 0 && self.checksum == "ok" && self.programmed && self.sha256.eq_ignore_ascii_case(sha256)
    }
    pub fn summary(&self) -> String {
        let mut s = format!("the flasher exited {} at its {} stage", self.exit, self.stage);
        if self.checksum != "none" {
            s.push_str(&format!(", checksum {}", self.checksum));
        }
        if !self.detail.is_empty() {
            s.push_str(&format!(": {}", self.detail));
        }
        s
    }
}

fn read<T: for<'de> Deserialize<'de>>(p: &Path) -> Result<Option<T>, String> {
    match read_regular(p) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

pub fn writer(attempt: &Path) -> Result<Option<Writer>, String> {
    read(&attempt.join(WRITER))
}

pub fn result(attempt: &Path) -> Result<Option<WriterResult>, String> {
    read(&attempt.join(RESULT))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What the fork writes, as the fork writes it.
    /// A failure (exit 1) is the board's own unless a test says otherwise.
    pub fn result_json(exit: i32, stage: &str, erase: bool, programmed: bool, checksum: &str, sha: &str) -> String {
        let cause = if exit == 1 { "board" } else { "none" };
        format!(
            "{{\n  \"pid\": 4242,\n  \"start_sec\": 1796784142,\n  \"start_usec\": 108886,\n  \"mode\": \"flash\",\n  \"exit\": {exit},\n  \"stage\": \"{stage}\",\n  \"cause\": \"{cause}\",\n  \"erase_started\": {erase},\n  \"programmed\": {programmed},\n  \"checksum\": \"{checksum}\",\n  \"rebooted\": {programmed},\n  \"sha256\": \"{sha}\",\n  \"detail\": \"\",\n  \"ended_sec\": 1796784200\n}}\n"
        )
    }

    pub fn writer_json(pid: i32, sha: &str, length: u64) -> String {
        format!(
            "{{\n  \"tool\": \"sonixflasher 2.0.8-ak820pro.1\",\n  \"mode\": \"flash\",\n  \"pid\": {pid},\n  \"start_sec\": 1796784142,\n  \"start_usec\": 108886,\n  \"sha256\": \"{sha}\",\n  \"length\": {length},\n  \"location\": \"0x01120000\",\n  \"registry_id\": 7,\n  \"file\": \"/x/image.bin\"\n}}\n"
        )
    }

    #[test]
    fn the_forks_files_parse_and_only_a_confirmed_flash_of_this_image_is_verified() {
        let d = crate::firmware::txn::tests::scratch("evidence");
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(result(&d).unwrap(), None);
        std::fs::write(d.join(WRITER), writer_json(4242, "ab", 262144)).unwrap();
        let w = writer(&d).unwrap().unwrap();
        assert_eq!((w.pid, w.start_sec, w.length), (4242, 1796784142, 262144));
        std::fs::write(d.join(RESULT), result_json(0, "done", true, true, "ok", "AB")).unwrap();
        let r = result(&d).unwrap().unwrap();
        assert!(r.verified("ab"), "the digest compared without case");
        assert!(!r.verified("cd"), "another image's");
        for (exit, checksum, programmed) in [(1, "ok", true), (0, "failed", true), (0, "ok", false), (0, "none", true)] {
            std::fs::write(d.join(RESULT), result_json(exit, "verify", true, programmed, checksum, "ab")).unwrap();
            assert!(!result(&d).unwrap().unwrap().verified("ab"), "{exit} {checksum} {programmed}");
        }
        std::fs::write(d.join(RESULT), "{").unwrap();
        assert!(result(&d).is_err(), "a torn file is an error, not an absence");
    }
}
