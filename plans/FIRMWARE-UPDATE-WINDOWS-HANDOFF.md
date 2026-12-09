# Firmware updates on Windows: the handoff to Warren (12-09)

F4 of [`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md): the update the Mac
app shipped in v0.6.1, in the Windows app, on gremlin with black. Most of the
work carries over. What doesn't is the platform layer and the app's window.

## What carries over as it is

`ak820-agent/src/firmware/`, about 8,000 lines and 767 tests, already
compiles for Windows:
- the signed feed and the image's checks (`feed`);
- the backups and restores of the keymap, lighting and profiles (`backup`,
  `keymap`, `lighting`, `profiles`, `restore`, `via_rw`);
- the transaction: journal, recovery, the busy rule, the run log (`txn`);
- the pipeline from the claim to the handoff (`pipeline`);
- the judgment of a flash by its evidence (`finish`, `evidence`).

All of it is reviewed (seventeen codex verifies) and proven on white
([`history/firmware-f2-white-20261209/`](../history/firmware-f2-white-20261209/README.md)).
It reaches the hardware only through traits: `Board` and `Hardware` in
`pipeline.rs`, and `Finish` in `finish.rs`. So Windows implements those and
leaves the core alone.

## What needs a Windows twin

The Mac versions are the reference, in `src/platform/macos/`:

- **`fw_hw.rs`, the hardware:**
  - The keyboard and its bootloader found by USB location, never by HID
    enumeration. Windows already has the device-tree way in
    `platform/windows/device.rs`.
  - The raw-HID jump.
  - The power reading before the erase.
  - **The flasher started so it outlives the agent.** On the Mac that's
    `setsid`, proven by S1. On Windows the scheduled task's job object kills
    its children, so the writer must leave the job (`CREATE_BREAKAWAY_FROM_JOB`,
    if the task's job allows it) or be started some other way that survives.
    Prove it first, with the fork's harmless `--test-writer`, as S1 did
    ([`history/firmware-s1-launchd-20261208/`](../history/firmware-s1-launchd-20261208/README.md),
    [`history/firmware-s1-part2-20261209/`](../history/firmware-s1-part2-20261209/README.md)).
  - Liveness by PID and start time.
  - `--reboot-only` to send back an unerased board.
- **`fw_agent.rs`:** the request inbox, the worker, recovery at the agent's
  start.
- **`radio_lock.rs`:** the board lock and the record of a flash that other
  accounts can see (the Mac's is in `/Users/Shared/ak820pro/`).
- **The flasher:** the fork `jdlien/SonixFlasherC` (`ak820pro` branch, pinned
  in `deps.lock`). On Windows the bootloader is plain HID, with no libusb
  (CLAUDE.md). Its `--location` and `--registry-id` are macOS ideas, and
  need a Windows equivalent (the device instance path) that opens only the
  board found.
- **The window:** the text JD settled on 12-09 is in the Mac's
  `macos-app/Sources/AK820Agent/FirmwareView.swift`. The request the app
  writes is `AppRequest` in `fw_agent.rs` (see `Firmware.swift`'s
  `start()`).

## The gates

They're F4 in the plan. Every Mac test ran hands-free on a dev build, which
has the raw-HID jump; black runs one. Things worth knowing from the Mac's
runs:

- **A debug `ak820` takes `--test-key`**, so test feeds need no release
  signature. A release build refuses the test key.
- **Programming takes about 1.6 s** (16 KiB every 0.1 s). A mid-programming
  teardown fires at the first progress line in `flasher.log`.
- **The scripts are in the evidence folder:** `timed-update.sh`,
  `agent-teardown.sh` and `reset-white.sh` in
  `history/firmware-f2-white-20261209/`, Mac shell, to adapt.

## How to work

- **Keep changes to the shared core off main until v0.6.1 is tagged** (Hutch
  is preparing it). After that, the usual: path-limited commits, nothing left
  staged.
- **Codex:** review the Windows platform layer, but stop after two to four
  rounds, once a round finds no path to wrong bytes, a wrong device or a
  lost backup. The Mac went seventeen, and JD rightly called that too many.
  Hardware runs prove more.
- **One hands-on action per message for JD.** `Fn`+`Esc` is only needed for
  a release build.
