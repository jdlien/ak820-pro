# Firmware updates from AK820 Agent (2026-12-08)

**Status: a plan, not built.** The goal: the owner of a keyboard on an older
release updates its firmware from the app, without a clone, a terminal or
`flash.sh`, and loses nothing. Mac first; Windows on the same core, in
Warren's app, after.

Why now: v0.6.0's update guard says "this update needs keyboard firmware
v0.6.0", and then the only way to get it is `flash.sh` from a clone.

## What `flash.sh` does, which is the spec

1. **Backups, while QMK runs, each fatal on failure:** the VIA keymap with
   the encoders and the macros (`ak820keymap.py`); the lighting
   (`ak820lighting.py`); the settings profiles and the live settings
   (`ak820profiles.py`, `HC_PROFILES`), with `fits` refusing a backup of more
   profiles than the new firmware keeps.
2. **The battery log** (a dev feature: skipped by the app).
3. **Power:** refuses on battery once the RGB cut has fired (a pack that dies
   mid-write leaves the board erased; the ROM bootloader survives).
4. **The bootloader:** a dev build jumps on request (`HC_BOOTLOADER`,
   `ak820bootloader.py`); a release build answers "unhandled" and the owner
   presses `Fn`+`Esc`.
5. **The flash:** `sonixflasher --vidpid 0c45/7140`, detached so nothing
   interrupts it, and refused unless it prints "Flash Verification Checksum:
   OK".
6. **Back to QMK:** waits for `0C45:8009`, then restores the keymap (exit 3:
   the macros didn't fit, a warning), then the profiles and the live settings
   (the live record is the one RGB restore; the lighting's own only where
   there is none), with older-firmware fallbacks; the agent syncs the clock
   when the board re-enumerates.

## The design

**The agent does it, not the app.** It already owns the board's raw HID:
exclusively on the Mac, and as the one clock owner on both. A second process
flashing beside it would need it stopped first (launchd's KeepAlive restarts
it, and SIGSTOP keeps its handles). So the app asks, and the agent runs the
update as a mode of its own:
- **The request:** the app writes `firmware-request.json` in the agent's state
  folder (the tag, the panel's flavour, the asset's SHA-256), and the agent
  picks it up on its next tick. The agent checks everything itself: the app
  only asks.
- **The progress:** the agent writes `firmware_*` keys to its status file
  (step, percent, message, result), which the app already reads every 2 s.
- **A CLI for the same core**, `ak820 firmware status|backup|restore|update`,
  for testing and for a clone. It refuses beside a running agent, as
  `ak820 clock` does.
- **The steps run to the end once the flash starts:** the app quitting, or
  its window closing, changes nothing.

**The parts, in `ak820-agent/src/firmware/`:**
1. **Which build:** the running token (health page 6, over USB) through
   `firmware-releases.json` gives the release and the flavour (daily or fpb).
   An unknown token (a dev build) asks which panel. A firmware addition for
   later: the panel variant in a health page, so nobody has to know.
2. **The download:** `ak820pro-via.bin` or `ak820pro-via-fpb.bin` from the
   release, checked against its `firmware-sha256sums.txt`. Both come from
   the same GitHub release, so that checks integrity, not origin. **Decision
   F-A:** a signature on the release's `firmware-manifest.json`, made by
   `release-firmware.sh` with the update key, which the agent verifies with
   the public key it embeds. Sparkle's Ed25519 key is the natural one on the
   Mac; Windows has its own (`AK820_UPDATE_KEY`).
3. **The backups,** ported from the three Python tools to Rust, with their
   formats unchanged, so a backup either side makes restores on the other.
   Kept in the state folder, with the last good set kept too.
4. **The guards:** the USB cable in (the flash is over USB, and the backups
   need raw HID), not on the reserve, and every backup good. A refusal names
   its reason.
5. **The bootloader:** a dev build's jump when the build answers it.
   Otherwise the app asks: "Put the keyboard in update mode: press
   **Fn+Esc**, or press **Fn** and click the knob, then choose
   **Diagnostics › Bootloader**." The window then says the keyboard will look
   off until the update finishes. The agent waits for `0C45:7140` without
   enumerating HID: an IORegistry match on the Mac, matching vendor and
   product on the same node as `flash.sh` does (the bootloader can be in
   IOUSB with no IOHID service); the device tree on Windows (`flash.sh`'s
   `Get-PnpDevice` reason: `hid_enumerate` once wedged a UPS).
6. **The flasher.** **Decision F-B:**
   - **(a) Bundle `sonixflasher`:** proven on these boards, built with libusb
     on the Mac. It's GPLv3, so the app ships its licence and a source offer.
     As a separate program it's aggregation, and the agent's code is
     unaffected.
   - **(b) Our own, in Rust:** the protocol is small: feature reports
     `0x55AA`-framed for the version, the code-option check, erase, program
     in pages, checksum, and back to user mode. But the Mac side needs USB
     device access (IOUSBHost), not IOHID, for the case above.
   - **Recommended: (a) first**, since it's proven here, and (b) only if the
     licence or the bundle's size argues for it.
7. **Back to QMK:** wait for `0C45:8009`, restore in `flash.sh`'s order with
   its retries and fallbacks, read the new token, and say which release it
   is.

**The window (Mac).** The Firmware row reads "v0.5.0, update to v0.6.0" when
a newer release is known. Sparkle's firmware guard gains "Update Firmware…"
beside "Show the Update". The steps in order:
1. Backing up.
2. Update mode: the instruction above, the "looks off" warning, and Cancel
   until the bootloader appears.
3. Flashing: don't unplug, with a progress bar.
4. Restoring.
5. Done, naming the release. A failure says what happened and what to do:
   the backups are kept, and the board in the bootloader can be flashed
   again.

## Out of scope

The screen's assets (`flash_assets.bin`, unchanged since v0.2.0: a release
that changes them says so, and that flash stays `ak820ctl`'s); dev builds
and the bench; going back to an older release (possible later, with the
profiles' fallbacks); flashing over the dongle or Bluetooth.

## Phases and gates

- **F1, the core and the CLI:** release lookup, download and verification;
  the three backups and restores in Rust, checked against the Python tools
  byte for byte on white (dump with each, compare, restore each other's);
  the guards. No flashing yet.
- **F2, the flash:** the bootloader's detection and the flasher, through
  `ak820 firmware update` on white. Gates:
  - a release build through `Fn`+`Esc`, and a dev build through its jump;
  - the settings, the keymap and the lighting the same after as before;
  - the app quit mid-flash, and the cable pulled during the backups, each
    leaving a recoverable state.
- **F3, the Mac window:** the request, the progress and the Sparkle hook.
  Gate: JD updates white from the app.
- **F4, Windows:** Warren's app, on the same core.
- **Codex on the plan before F1, and on each phase's code.**
