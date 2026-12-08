# Firmware updates from AK820 Agent (2026-12-08)

**Status: a plan, revision 2 (after codex's review,
[`review-codex-firmware-update-plan-2026-12-08.md`](review-codex-firmware-update-plan-2026-12-08.md)); not built.**
The goal: the owner of a keyboard on an older release updates its firmware
from the app, without a clone, a terminal or `flash.sh`. Mac first; Windows
on the same core, in Warren's app, after.

Why now: v0.6.0's update guard says "this update needs keyboard firmware
v0.6.0", and then the only way to get it is `flash.sh` from a clone.

**Decided (JD, 12-08):** the firmware is signed (F-A); `sonixflasher` is
bundled, not rewritten (F-B), the repository being GPLv3 since `dbf4982`.

## What `flash.sh` does, which is the spec

1. **Backups, while QMK runs, each fatal on failure:** the VIA keymap with
   the encoders and the macros (`ak820keymap.py`); the lighting
   (`ak820lighting.py`); the settings profiles and the live settings
   (`ak820profiles.py`, `HC_PROFILES`), with `fits` refusing a backup of more
   profiles than the new firmware keeps. A board already in the bootloader
   falls back to the last backup, with its age shown, and a missing keymap
   backup refuses.
2. **The battery log** (RAM, erased by a flash): dumped, fatal.
3. **Power:** refuses on battery once the RGB cut has fired (a pack that dies
   mid-write leaves the board erased; the ROM bootloader survives).
4. **The bootloader:** a dev build jumps on request (`HC_BOOTLOADER`,
   `ak820bootloader.py`, with a bounded retry while the board answers BUSY: a
   key in the last 2 s, or Bluetooth key releases not yet delivered); a
   release build answers "unhandled" and the owner presses `Fn`+`Esc`.
5. **The flash:** `sonixflasher --vidpid 0c45/7140`, detached, and refused
   unless it prints "Flash Verification Checksum: OK".
6. **Back to QMK:** waits for `0C45:8009`, then restores the keymap (retried;
   exit 3, the macros didn't fit, a warning), then the profiles and the live
   settings (the live record the one RGB restore; the lighting's own only
   where there is none or it failed), with older-firmware fallbacks; the
   agent syncs the clock when the board re-enumerates.

## What an update can't keep

Said before the owner starts, as `flash.sh`'s notes say it: the Bluetooth
slot in use, the saved battery level (shown as "Charge" on USB until a full
charge or 30 min unplugged), the clock's learned rate (back within minutes
on USB), and the battery log, which the app doesn't keep (a diagnostic for
the bench; `flash.sh` still dumps it). The keymap, the knob, the macros, the
lighting, the profiles and the live settings are kept.

## The design

### Who does it

**The agent, on the app's request.** It owns the board's raw HID
(exclusively on the Mac) and is the one clock owner, so no second process
flashes beside it. The CLI (`ak820 firmware status|backup|restore|update`)
runs the same core for testing and for a clone, and refuses beside a running
agent, as `ak820 clock` does, through the same lock.

**One transaction, journaled.** Every update is a transaction with an ID,
recorded in the agent's state folder (`firmware/<id>/journal.json`, written
by write-then-rename at each phase): the request, the source board (its
token and USB location), the target (tag, flavour, token, image digest), the
backup set, the phase, and the result. The phases: `requested`, `verified`,
`backed-up`, `awaiting-bootloader`, `flashing`, `flashed`, `restoring`, `done`
or `failed:<phase>`. **A restarted agent reads the journal first** and
resumes: a transaction before `flashing` is cancelled safely (nothing
erased); one in `flashing` waits for the flasher (below) or, if it's gone,
finds the board in the bootloader and flashes the verified image again; one
in `flashed` or `restoring` restores from the journal's backup set. It never
backs up again after `awaiting-bootloader`, so factory defaults can't
replace the owner's snapshot.

**The flasher outlives the agent.** It runs as its own process in a new
session (`setsid`), so a restart of the agent's launchd job doesn't take it
down, holding the transaction's lock file with its PID, its output to
`firmware/<id>/flasher.log`, and its exit status written there. A gate (F2)
kills the agent's job mid-flash, by `launchctl kickstart -k`, and requires
the flash to finish and the restarted agent to restore.

**Nothing else touches the board during it.** From `verified` to `done` the
agent sends no clock, media, health, radio or lock-light traffic, holds the
clock's owner lock (no other owner can start), and refuses a CLI that wants
the board. It resumes all of them after, and the clock syncs as the board
re-enumerates. Its status file keeps its heartbeat throughout, so the app
never takes it for stale.

**The app stays out of the way.** While the status file shows a transaction
past `requested`, the app doesn't repair or restart the agent, doesn't let
the switch turn it off (it says why), and holds a Sparkle installation until
the transaction ends (the update's own window waits; a background check
doesn't terminate the app mid-update).

### The request

The app publishes `firmware/requests/<id>.json` by write-then-rename: the ID,
the source board as the app saw it (token and USB location), the target tag
and flavour, the signed manifest's bytes and signature, an expiry (10 min),
and the staged image's path. The agent **claims** a request by renaming it
into its transaction folder; a second request while one runs gets a `busy`
result, an expired or mismatched one a `refused` result, and a retried ID
gets the recorded result, never a second run. **Cancel** is
`firmware/requests/<id>.cancel`, honoured until the flasher starts: the agent
checks it before authorizing the erase, never after.

### Which build, and the firmware feed

- **The running build:** health page 6's token over USB, read fresh, through
  the signed manifests (below) and the bundled `firmware-releases.json`. It
  gives the release and the flavour. An unknown token (a dev build, or a
  release newer than the app's table that the feed doesn't name) asks which
  panel, with how to tell (the screen upside down or colour-inverted on the
  wrong one). A firmware addition for later: the panel variant in a health
  page.
- **The feed:** the latest release's `firmware-manifest.json` and its
  signature (`releases/latest/download/`), so an older app learns of a newer
  firmware without an app update. Each release's manifest binds the tag, each
  flavour's file name, token and SHA-256, and the assets' CRC.
- **What it refuses:** a manifest with a bad or missing signature, a row that
  doesn't match, a target older than the running release (no downgrades
  here), a flavour the release doesn't ship (fpb is optional at release), and
  a release whose assets differ from the board's (that flash stays
  `ak820ctl`'s; the app points to the release notes). The app only offers
  signed manifests. v0.6.0's can be signed after the fact (its manifest is on
  the release; the signature is uploaded beside it), so it becomes a target
  too; older releases stay `flash.sh`'s.

### The signature (F-A)

`release-firmware.sh` signs the exact bytes of `firmware-manifest.json` with
the same Ed25519 key that signs the Mac app's updates (Sparkle's
`sign_update`, account `ak820-agent`, in JD's keychain, so the step runs in
JD's Terminal as `release-macos.sh` does), and uploads
`firmware-manifest.json.sig`. The apps verify it with the public key they
already embed (`SUPublicEDKey`; CryptoKit's Curve25519 on the Mac, Warren's
Ed25519 verifier on Windows), so one key authorizes both the app and the
firmware. The app downloads the image to the agent's staging folder, checks
its length and SHA-256 against the verified manifest, and hands the agent the
manifest and its signature; **the agent checks the staged image's SHA-256
(CommonCrypto on the Mac, CNG on Windows) right before it starts the
flasher**, so what is flashed is what was signed, even if the file changed
in between.

### The backups

- **Ported to Rust from the three Python tools, formats unchanged,** so a set
  either side makes restores on the other.
- **One set per transaction**, in `firmware/<id>/backup/`: the keymap with
  the encoders and macros, the lighting, the profiles block and the live
  record, and a `set.json` naming the source token, the USB location, the
  time and each component's result. **Published (renamed into place) only
  when every part is written and read back,** and the agent proceeds only
  past a published set. A failed backup keeps the previous set and refuses
  the erase. The last three sets are kept.
- **Validated before the erase:** each profile record's CRC, and the
  profiles against the target's geometry (`fits`: seven profiles since
  10-27), so nothing that can't be restored is found out after the erase.
- **The rules,** testable one by one: an `HC_PROFILES` "unhandled" (a
  correlated reply) means a firmware before profiles, and the lighting is
  backed up the old way; a timeout is a failure, never "unhandled"; an
  unhandled geometry request (sub 7) means a four-slot P5a board, not a
  failure.

### The guards

- **The USB cable in,** the board answering on USB, and one AK820 on the bus.
- **Power:** read fresh from the board just before the request is accepted.
  Refused when it runs on battery with the RGB cut latched, or with the level
  unknown below the cut's threshold; refused when the power state can't be
  read, unless the slider is on the cable position (the board then runs from
  USB). The message says how to fix it: charge it, or move the slider to the
  cable.
- **The same keyboard, end to end:** the USB location (`locationID` on the
  Mac, the device tree's location path on Windows) is recorded at the backup.
  The bootloader must appear at that location, and the agent refuses when two
  `0C45:7140` or two `0C45:8009` devices are present. Our fork of
  `sonixflasher` gains a `--location` option and opens only that device (no
  first-match), and the board must come back as `0C45:8009` at the same
  location **with the manifest's token, read before the first restore
  write**, or the restore doesn't start.
- **Detection without enumerating HID:** an IORegistry match on the Mac, with
  the vendor and product on the same node (the bootloader can be in IOUSB with
  no IOHID service on Tahoe, which is why `sonixflasher` uses libusb there);
  the device tree on Windows (`flash.sh`'s reason: `hid_enumerate` once
  wedged a UPS).

### The bootloader

A dev build's jump when the board answers it, with `ak820bootloader.py`'s
BUSY retry. Otherwise the app asks, worded for the firmware the board runs:
- v0.6.0 and later: "Put the keyboard in update mode: press **Fn+Esc**, or
  press **Fn** and click the knob, then choose **Diagnostics › Bootloader**."
- v0.2.0 to v0.5.0: the same with **Bootloader** on the menu's first page.
- Before the menu, or unknown: **Fn+Esc** alone.

Then the window says the keyboard will look off until the update finishes.
It waits ten minutes for the bootloader at the recorded location, Cancel
open throughout; a silent jump request still needs the bootloader seen.

### The flasher (F-B: bundled)

`sonixflasher` from our fork of the pinned `fpb/SonixFlasherC`
(`fix_for_macos_tahoe`), with two changes: `--location`, and the image
opened, size-checked and aligned **before** the erase (the pinned code
erases first, so a vanished or short file leaves the board blank). Built with
libusb on the Mac; **libusb's dylib bundled and signed with it**, never
Homebrew's; checked by running the notarized app on a Mac without Homebrew.
Success is all three of: its "Flash Verification Checksum: OK", its exit
status, and the board back on QMK with the expected token (it ignores its own
reboot call's result). **GPL:** the app ships `sonixflasher`'s and libusb's
licences, and each release publishes their exact source and the build script
beside the DMG (GPLv3 §6(d)); a release gate in `release-macos.sh`.

### Back to QMK, and the restore

Waits up to 45 s for `0C45:8009` at the location, lets it settle, opens a
fresh raw-HID handle, checks the token, then:
1. **The keymap,** with retries, read back (the keys and the encoders);
   oversized macros skipped with a visible warning, the rest restored.
2. **The live settings:** applied, flushed and read back.
3. **The profiles:** the pages staged, then committed with the saved Win/Mac
   side, and read back. If the live settings landed and the profiles didn't
   (the Python's exit 4), the profile set is kept for a retry and the second
   RGB restore suppressed.
4. **The lighting's own restore** only where the live record is absent or
   its restore failed.

Every step's result goes to the journal and the window. A partial restore
says what landed and offers **Restore Again** from the same set, without
flashing.

### The window (Mac)

- **The Firmware row** reads "v0.6.1, update to v0.6.2" when the feed names
  a newer signed release, with an **Update Firmware…** button. Sparkle's
  firmware guard gains the same button.
- **The steps:**
  1. Checking: the download, its signature and its hash.
  2. Backing up.
  3. Update mode: the instruction for this firmware, the "looks off"
     warning, and Cancel.
  4. Flashing: don't unplug; a progress bar.
  5. Restoring.
  6. Done, naming the release. A failure says what happened and what to do:
     the backups are kept, and the board in the bootloader can be flashed
     again.
- **Reopened mid-transaction,** the window finds the same transaction in the
  status file and shows its phase or its result.
- **A board found in the bootloader with no transaction** (one the owner put
  there by hand) gets a plain "the keyboard is in update mode" with two ways
  out: flash the newest signed release onto it (the backups then the last
  set, with its age, or none, said plainly), or a cold power-off to leave it
  (`cable` and unplug ~10 s).

## Out of scope

The screen's assets (refused, above); dev builds and the bench (`flash.sh`
stays); going back to an older release; flashing over the dongle or
Bluetooth.

## Phases and gates (each must be able to fail)

- **F1, the core and the CLI:** the feed, the signature and the image's
  checks; the three backups and restores in Rust; the guards; the journal.
  No flashing.
  - Cross-restore with the Python tools on white, comparing the decoded
    payloads (both stamp `saved`, so not the files), with non-default
    layers, knob mappings, macros and both profile sides.
  - Injected failures, each requiring **zero bootloader requests and zero
    erases**, and the previous backup set intact: a corrupt profile record,
    eight occupied profiles, a failed keymap read, the reserve, an
    unreadable power state, a bad signature, a wrong image hash, two
    keyboards on the bus.
- **F2, the flash, from the CLI and the agent on white:**
  - A release build through `Fn`+`Esc`, and a dev build through its jump.
  - The agent's job killed while a test flasher runs (`kickstart -k`): the
    flash completes, and the restarted agent restores from the journal's set.
  - A forced checksum failure: no restore, and the board flashed again from
    the same verified image.
  - QMK late to return; a second `0C45:7140` device present (a refusal); the
    restore interrupted, then Restore Again.
  - After each, a cold restart, then the non-default settings read back from
    the board.
- **F3, the Mac window, in a signed and installed app under SMAppService:**
  JD updates white. Also quit and reopen mid-update, a duplicate request,
  Cancel at the handoff, the app's stale repair and a Sparkle update arriving
  mid-transaction (both held), and the reopened window naming the same
  transaction and its result.
- **F4, Windows:** a clean standard-user install, the bootloader through the
  device tree with no HID enumeration, the helper opening only the target,
  foreign replies rejected, and F2's interruption and read-back checks.
- **Codex on this revision before F1, and on each phase's code.**
