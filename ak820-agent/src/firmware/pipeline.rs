//! An update from its request to the flasher's handoff: F1 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`.
//!
//! Claim, lock, verify (the feed's signature, the build, the staged image),
//! guard (one keyboard, power), back up (published, `fits`), wait for the
//! bootloader at the board's location, decide (Cancel or the erase, once),
//! then hand the verified image to the flasher. Every refusal is before the
//! handoff and leaves the flasher uncalled; the board's previous backup sets
//! are never touched. The parts that need hardware (the bootloader's
//! detection, the flasher, the power reading) come in as [`Hardware`], so
//! F1's gate runs on fakes and F2 brings the real ones.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::hid::exchange::Wire;

use super::backup;
use super::feed;
use super::profiles;
use super::txn::{self, Claim, Decision, Phase, Request, Txn};

/// The board's supply, read fresh.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Power {
    /// On USB power (the slider on the cable).
    Usb,
    /// On the battery: its level known or not, the RGB cut latched or not.
    Battery { level_known: bool, cut_latched: bool },
    /// Not readable.
    Unknown,
}

impl Power {
    /// Admitted only on fresh, positive evidence.
    pub fn admitted(self) -> Result<(), String> {
        match self {
            Power::Usb | Power::Battery { level_known: true, cut_latched: false } => Ok(()),
            Power::Battery { cut_latched: true, .. } => {
                Err("the battery is on its reserve: charge the keyboard, or move its slider to the cable".into())
            }
            Power::Battery { level_known: false, .. } | Power::Unknown => Err(
                "the keyboard's power can't be established: move its slider to the cable, or charge it until its level shows".into(),
            ),
        }
    }
}

/// What the update needs from the machine and the board, beyond raw HID.
pub trait Hardware {
    /// Health page 6's token, read fresh over USB.
    fn token(&self) -> Result<u32, String>;
    /// The board's USB location.
    fn location(&self) -> Result<String, String>;
    /// How many AK820s (`0C45:8009`) and Sonix bootloaders (`0C45:7140`)
    /// are on the bus.
    fn devices(&self) -> Result<(usize, usize), String>;
    fn power(&self) -> Power;
    /// Wait for the bootloader at `location`, reading the power each minute
    /// while the board is still in QMK. Returns the newest power reading's
    /// age when the bootloader appeared.
    fn await_bootloader(&self, location: &str, deadline: Instant) -> Result<Duration, String>;
    /// Start the flasher (its own process): the attempt's directory for its
    /// evidence, the location, the verified image, its length and SHA-256.
    fn start_flasher(&self, attempt: &Path, location: &str, image: &Path, length: u64, sha256: &str) -> Result<(), String>;
}

pub struct Inputs<'a> {
    pub root: &'a Path,
    pub lock: &'a Path,
    pub feed: &'a [u8],
    pub feed_sig: &'a str,
    pub key: &'a [u8; 32],
    pub now_unix: u64,
    pub saved: &'a str,
}

/// How the run ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The flasher started: F2's reconciliation takes it from here.
    HandedOff { attempt: PathBuf },
    /// This ID ran before: its recorded phase.
    Recorded(Phase),
    /// Refused or failed before anything was erased, with why.
    Stopped(Phase),
    /// Another client holds the board.
    Busy,
}

fn stop(t: &mut Txn, at: &str, why: String) -> Result<Outcome, String> {
    t.fail(at, why)?;
    Ok(Outcome::Stopped(t.journal.phase.clone()))
}

pub fn run(wire: &impl Wire, hw: &impl Hardware, req: Request, inp: &Inputs) -> Result<Outcome, String> {
    let Some(_lock) = txn::try_lock_board(inp.lock)? else { return Ok(Outcome::Busy) };
    let mut t = match txn::claim(inp.root, req, inp.now_unix)? {
        Claim::Existing(j) => return Ok(Outcome::Recorded(j.phase)),
        Claim::New(t) => t,
    };
    if t.journal.phase.finished() {
        return Ok(Outcome::Stopped(t.journal.phase.clone()));
    }

    // ---- verify: the feed, the build, the image, the board it was asked for ----
    let release = match feed::open(inp.feed, inp.feed_sig, inp.key) {
        Ok(r) => r,
        Err(e) => return stop(&mut t, "verified", e),
    };
    let r = t.journal.request.clone();
    if release.tag != r.tag {
        return stop(&mut t, "verified", format!("the feed is {}, the request {}", release.tag, r.tag));
    }
    let token = match hw.token() {
        Ok(x) => x,
        Err(e) => return stop(&mut t, "verified", format!("the keyboard's build: {e}")),
    };
    let location = match hw.location() {
        Ok(l) => l,
        Err(e) => return stop(&mut t, "verified", format!("the keyboard's USB location: {e}")),
    };
    if format!("0x{token:08x}") != r.source_token.to_ascii_lowercase() || location != r.location {
        return stop(&mut t, "verified", "the keyboard isn't the one the request named".into());
    }
    let source = feed::identify(&release, token);
    let build = match feed::select(&release, &source, &r.flavor, r.unknown_confirmed) {
        Ok(b) => b.clone(),
        Err(e) => return stop(&mut t, "verified", e),
    };
    let image = match std::fs::read(&r.image) {
        Ok(i) => i,
        Err(e) => return stop(&mut t, "verified", format!("the staged image: {e}")),
    };
    if let Err(e) = feed::check_image(&image, &build) {
        return stop(&mut t, "verified", e);
    }
    t.journal.length = Some(build.length);
    t.journal.sha256 = Some(build.sha256.clone());
    t.journal.target_token = Some(build.token.clone());
    t.set(Phase::Verified)?;

    // ---- guards ----
    match hw.devices() {
        Ok((1, 0)) => {}
        Ok((k, b)) => {
            return stop(&mut t, "verified", format!("{k} keyboard(s) and {b} in update mode on USB: exactly one keyboard, and none in update mode"))
        }
        Err(e) => return stop(&mut t, "verified", format!("the USB devices: {e}")),
    }
    if let Err(e) = hw.power().admitted() {
        return stop(&mut t, "verified", e);
    }

    // ---- the backup set ----
    let set = match backup::take(wire, inp.saved, token, &location) {
        Ok(s) => s,
        Err(e) => return stop(&mut t, "backed-up", e),
    };
    if let Some(p) = &set.profiles {
        if let Err(e) = profiles::fits(&p.block) {
            return stop(&mut t, "backed-up", e);
        }
    }
    let dir = t.dir.join("backup");
    if let Err(e) = backup::publish(&dir, &set) {
        return stop(&mut t, "backed-up", e);
    }
    t.journal.backup = Some(dir);
    t.set(Phase::BackedUp)?;

    // ---- the bootloader, at this location ----
    t.set(Phase::AwaitingBootloader)?;
    let age = match hw.await_bootloader(&location, Instant::now() + Duration::from_secs(600)) {
        Ok(a) => a,
        Err(e) => return stop(&mut t, "awaiting-bootloader", e),
    };
    if age > Duration::from_secs(60) {
        return stop(&mut t, "awaiting-bootloader", "the keyboard's power wasn't read in the last minute before update mode".into());
    }

    // ---- Cancel or the erase: once ----
    match txn::decide(&t.dir, Decision::Authorize)? {
        Decision::Cancel => {
            t.journal.notes.push("cancelled before the flash; the keyboard is left in update mode for --reboot-only".into());
            t.set(Phase::Cancelled)?;
            return Ok(Outcome::Stopped(Phase::Cancelled));
        }
        Decision::Authorize => {}
    }
    t.set(Phase::Authorized)?;

    // ---- the handoff ----
    t.journal.attempts += 1;
    let attempt = t.dir.join(format!("attempt-{}", t.journal.attempts));
    std::fs::create_dir_all(&attempt).map_err(|e| format!("{}: {e}", attempt.display()))?;
    t.set(Phase::Flashing)?;
    if let Err(e) = hw.start_flasher(&attempt, &location, &r.image, build.length, &build.sha256) {
        // Started or not is the writer's evidence's to say (F2): held, not
        // failed, so nothing reflashes on a guess.
        t.set(Phase::Held { why: format!("the flasher's start: {e}") })?;
        return Ok(Outcome::Stopped(t.journal.phase.clone()));
    }
    Ok(Outcome::HandedOff { attempt })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use super::*;
    use crate::firmware::feed::{test_key, tests::sample_release};
    use crate::firmware::keymap::fake::Board as KeymapBoard;
    use crate::firmware::lighting::{fake::Board as LightingBoard, Lighting};
    use crate::firmware::profiles::{board::Board as ProfilesBoard, Geometry, Side, MAGIC_V4, REC};
    use crate::firmware::txn::tests::{request, scratch};
    use crate::hid::exchange::Sent;
    use crate::hid::Error as HidError;

    /// A keyboard answering VIA's keymap and lighting and our HC_PROFILES,
    /// each from its own fake.
    struct Keyboard {
        km: KeymapBoard,
        light: LightingBoard,
        prof: ProfilesBoard,
    }

    impl Keyboard {
        fn new() -> Keyboard {
            Keyboard {
                km: KeymapBoard::new(4, 18),
                light: LightingBoard::new(Lighting { animation_index: 9, hue: 191, sat: 255, val: 125, speed: 60 }),
                prof: ProfilesBoard::new(Geometry { slots: 8, magic: MAGIC_V4, side: Some(Side::Mac), takes_side: false }),
            }
        }
    }

    impl Wire for Keyboard {
        fn write_report(&self, data: &[u8], t: Duration) -> Result<Sent, HidError> {
            match (data[1], data[2]) {
                (0x07, 0x13) => self.prof.write_report(data, t),
                (0x07 | 0x08 | 0x09, 3) => self.light.write_report(data, t),
                _ => self.km.write_report(data, t),
            }
        }
        fn read_report(&self, t: Duration) -> Result<Option<Vec<u8>>, HidError> {
            for w in [&self.km as &dyn WireDyn, &self.light, &self.prof] {
                if let Some(r) = w.read(t)? {
                    return Ok(Some(r));
                }
            }
            Ok(None)
        }
    }

    trait WireDyn {
        fn read(&self, t: Duration) -> Result<Option<Vec<u8>>, HidError>;
    }
    impl<W: Wire> WireDyn for W {
        fn read(&self, t: Duration) -> Result<Option<Vec<u8>>, HidError> {
            self.read_report(t)
        }
    }

    struct Hw {
        token: u32,
        devices: (usize, usize),
        power: Power,
        power_age: Duration,
        flashes: Cell<u32>,
        args: RefCell<Vec<(String, u64, String)>>,
        /// The app's Cancel, raced in just before the decision.
        cancel_in: Option<PathBuf>,
    }

    impl Hw {
        fn good() -> Hw {
            Hw {
                token: 0xD9F6C353,
                devices: (1, 0),
                power: Power::Usb,
                power_age: Duration::from_secs(5),
                flashes: Cell::new(0),
                args: RefCell::new(Vec::new()),
                cancel_in: None,
            }
        }
    }

    impl Hardware for Hw {
        fn token(&self) -> Result<u32, String> {
            Ok(self.token)
        }
        fn location(&self) -> Result<String, String> {
            Ok("0x01120000".into())
        }
        fn devices(&self) -> Result<(usize, usize), String> {
            Ok(self.devices)
        }
        fn power(&self) -> Power {
            self.power
        }
        fn await_bootloader(&self, _: &str, _: Instant) -> Result<Duration, String> {
            if let Some(d) = &self.cancel_in {
                txn::decide(d, Decision::Cancel).unwrap();
            }
            Ok(self.power_age)
        }
        fn start_flasher(&self, _: &Path, location: &str, _: &Path, length: u64, sha256: &str) -> Result<(), String> {
            self.flashes.set(self.flashes.get() + 1);
            self.args.borrow_mut().push((location.into(), length, sha256.into()));
            Ok(())
        }
    }

    struct Rig {
        root: PathBuf,
        image: Vec<u8>,
        feed: Vec<u8>,
        sig: String,
        key: [u8; 32],
    }

    impl Rig {
        fn new(name: &str) -> Rig {
            let root = scratch(name);
            std::fs::create_dir_all(&root).unwrap();
            let image: Vec<u8> = (0..4096u32).map(|i| (i * 7) as u8).collect();
            std::fs::write(root.join("image.bin"), &image).unwrap();
            let feed = sample_release(&image);
            let sig = test_key::sign_b64(&feed);
            Rig { root, image, feed, sig, key: test_key::public() }
        }
        fn req(&self, id: &str) -> Request {
            let mut r = request(id);
            r.image = self.root.join("image.bin");
            r
        }
        fn run(&self, kb: &Keyboard, hw: &Hw, id: &str) -> Outcome {
            let mut r = self.req(id);
            r.source_token = format!("0x{:08x}", hw.token);
            self.run_req(kb, hw, r)
        }
        fn run_req(&self, kb: &Keyboard, hw: &Hw, r: Request) -> Outcome {
            let lock = self.root.join("board.lock");
            let inp = Inputs {
                root: &self.root.join("txn"),
                lock: &lock,
                feed: &self.feed,
                feed_sig: &self.sig,
                key: &self.key,
                now_unix: 1_000,
                saved: "2026-12-08 16:00:00",
            };
            run(kb, hw, r, &inp).unwrap()
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// The valid control: without it, a zero count below could be a broken
    /// rig rather than a working guard.
    #[test]
    fn a_good_request_reaches_the_flasher_exactly_once() {
        let rig = Rig::new("control");
        let kb = Keyboard::new();
        let hw = Hw::good();
        match rig.run(&kb, &hw, "u1") {
            Outcome::HandedOff { attempt } => assert!(attempt.ends_with("attempt-1")),
            other => panic!("{other:?}"),
        }
        assert_eq!(hw.flashes.get(), 1);
        let (loc, len, sha) = hw.args.borrow()[0].clone();
        assert_eq!((loc.as_str(), len), ("0x01120000", rig.image.len() as u64));
        assert_eq!(sha, feed::sha256_hex(&rig.image));
        let j = txn::read_journal(&rig.root.join("txn/u1")).unwrap();
        assert_eq!(j.phase, Phase::Flashing);
        let set = backup::read(&rig.root.join("txn/u1/backup")).unwrap();
        assert_eq!(set.keymap.keymap, *kb.km.keymap.borrow());
        // The same ID again: the recorded result, no second flash.
        assert_eq!(rig.run(&kb, &hw, "u1"), Outcome::Recorded(Phase::Flashing));
        assert_eq!(hw.flashes.get(), 1);
    }

    /// Each refusal: zero flasher calls.
    fn refused(name: &str, kb: Keyboard, hw: Hw, tweak: impl FnOnce(&mut Rig)) -> String {
        let mut rig = Rig::new(name);
        tweak(&mut rig);
        let out = rig.run(&kb, &hw, "f1");
        assert_eq!(hw.flashes.get(), 0, "{name}: the flasher was called");
        match out {
            Outcome::Stopped(Phase::Failed { why, .. }) => why,
            Outcome::Stopped(p) => format!("{p:?}"),
            other => panic!("{name}: {other:?}"),
        }
    }

    #[test]
    fn every_refusal_leaves_the_flasher_uncalled() {
        // The board's own damaged profile record.
        let kb = Keyboard::new();
        {
            let mut b = kb.prof.block.borrow_mut();
            b[2] = 1; // slot 1 claims a record, its crc wrong
        }
        assert!(refused("damaged", kb, Hw::good(), |_| {}).contains("damaged"));

        // Eight occupied profiles (a 0xA2 board's), into a firmware of seven.
        let kb = Keyboard::new();
        {
            let mut b = kb.prof.block.borrow_mut();
            b[0] = profiles::MAGIC_V2;
            for s in 0..8 {
                let o = 2 + s * REC;
                b[o] = 1;
                b[o + 26] = profiles::crc8(&b[o + 1..o + 26]);
            }
        }
        let mut hw = Hw::good();
        hw.token = 0xD9F6C353;
        let why = refused("eight", kb, hw, |_| {});
        assert!(why.contains("profile"), "{why}");

        // A keymap that can't be read (all zero).
        let kb = Keyboard::new();
        kb.km.keymap.borrow_mut().fill(0);
        assert!(refused("keymap", kb, Hw::good(), |_| {}).contains("keymap"));

        // The reserve; an unknown level; no reading.
        let hw = Hw { power: Power::Battery { level_known: true, cut_latched: true }, ..Hw::good() };
        assert!(refused("reserve", Keyboard::new(), hw, |_| {}).contains("reserve"));
        for p in [Power::Battery { level_known: false, cut_latched: false }, Power::Unknown] {
            let hw = Hw { power: p, ..Hw::good() };
            assert!(refused("power", Keyboard::new(), hw, |_| {}).contains("can't be established"));
        }
        // A stale power reading when the bootloader appeared.
        let hw = Hw { power_age: Duration::from_secs(90), ..Hw::good() };
        assert!(refused("stale", Keyboard::new(), hw, |_| {}).contains("last minute"));

        // A bad signature; a bent feed; a replaced image of the same length.
        let sig = |w: &str| w.contains("signature");
        assert!(sig(&refused("sig", Keyboard::new(), Hw::good(), |r| r.sig = test_key::sign_b64(b"something else"))));
        assert!(sig(&refused("bent", Keyboard::new(), Hw::good(), |r| r.feed[30] ^= 1)));
        let why = refused("image", Keyboard::new(), Hw::good(), |r| {
            let mut i = r.image.clone();
            i[100] ^= 1;
            std::fs::write(r.root.join("image.bin"), i).unwrap();
        });
        assert!(why.contains("SHA-256"), "{why}");

        // A downgrade: the keyboard already on v0.7.0; the other panel's build.
        let why = refused("downgrade", Keyboard::new(), Hw { token: 0x77777777, ..Hw::good() }, |_| {});
        assert!(why.contains("no downgrades"), "{why}");
        let why = refused("panel", Keyboard::new(), Hw { token: 0x3F74B1D3, ..Hw::good() }, |_| {});
        assert!(why.contains("fpb"), "{why}");
        // Two keyboards on the bus; one already in update mode.
        let why = refused("two", Keyboard::new(), Hw { devices: (2, 0), ..Hw::good() }, |_| {});
        assert!(why.contains("exactly one keyboard"), "{why}");
        refused("boot", Keyboard::new(), Hw { devices: (1, 1), ..Hw::good() }, |_| {});
    }

    #[test]
    fn a_keyboard_other_than_the_one_named_is_refused() {
        let rig = Rig::new("named");
        let hw = Hw::good();
        let mut r = rig.req("n1");
        r.source_token = "0x3f74b1d3".into();
        match rig.run_req(&Keyboard::new(), &hw, r) {
            Outcome::Stopped(Phase::Failed { why, .. }) => assert!(why.contains("isn't the one"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(hw.flashes.get(), 0);
    }

    #[test]
    fn cancel_before_the_decision_wins_and_nothing_flashes() {
        let rig = Rig::new("cancel");
        let hw = Hw { cancel_in: Some(rig.root.join("txn/c1")), ..Hw::good() };
        assert_eq!(rig.run(&Keyboard::new(), &hw, "c1"), Outcome::Stopped(Phase::Cancelled));
        assert_eq!(hw.flashes.get(), 0);
    }

    #[test]
    fn a_held_board_lock_is_busy() {
        let rig = Rig::new("busy");
        let _held = txn::try_lock_board(&rig.root.join("board.lock")).unwrap().unwrap();
        let hw = Hw::good();
        assert_eq!(rig.run(&Keyboard::new(), &hw, "b1"), Outcome::Busy);
        assert_eq!(hw.flashes.get(), 0);
    }
}
