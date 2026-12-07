# AK820 Agent.app: a notarized Mac app for the agent (2026-12-07)

**Status:** planned 12-07, not started. Built in this repository: the
earlier plan to move the agent to its own repo first (`BACKLOG.md`, "The
agent in its own repo") is dropped for now. The agent and the firmware
release together, the agent's fixtures come from this repo
(`scripts/gen_ascii_fold.py` against `hostagent/ak820text.py`,
`scripts/clock_oracle.c`), and one release page is simpler for owners.

## The goal

An AK820 Pro owner with no developer tools downloads a disk image from the
GitHub release, drags **AK820 Agent** to Applications, opens it and switches
it on. Now playing and the clock then work over USB, Bluetooth and the 2.4G
dongle. Uninstalling is switching it off and dragging the app to the Trash.
Gatekeeper opens it without a warning: notarized, stapled, valid offline.

## What exists

- **The agent** (`ak820-agent/`): the daemon `ak820-agent` and the CLI
  `ak820`, Rust, no dependencies on macOS. Signed by
  `scripts/sign-agent-macos.sh` with the Developer ID Application identity
  (team `A93Q7MKECL`), hardened runtime, secure timestamp, explicit
  identifiers (`com.jdlien.ak820pro.agent`, `.cli`, `.mediaremote`), no
  entitlements (S3 in `AK820-AGENT-CROSSPLATFORM-PLAN.md`).
- **Now playing** goes through MediaRemote, which since macOS 15.4 only
  Apple-signed processes may use: the helper `nowplaying-mediaremote.dylib`
  (`ak820-agent/helper/`) is loaded into `/usr/bin/perl`. The daemon finds
  it through `AK820_MEDIAREMOTE_DYLIB`, set in the LaunchAgent plist.
- **`ak820 install --clock [--radio] [--lockchan]`** copies the three files
  to `~/Library/Application Support/ak820pro/bin`, writes
  `~/Library/LaunchAgents/com.jdlien.ak820pro.agent.plist`, retires the old
  bash now-playing agent and the Python timekeeper, and waits for the
  now-playing lock. The daemon holds a lock of its own, so two never run.
- **The status file** (`~/Library/Application Support/ak820pro/ak820-agent.status`,
  `key=value`): the version, `board`, `transport`, `media_last_text`,
  `clock_last_line`, the health counters, the radio and lock-light
  channels' state and last errors. The log is `~/Library/Logs/ak820pro/`.
- **`scripts/package-macos.sh`** builds, signs and makes a `.dmg`;
  `--submit` notarizes it with the notarytool keychain profile
  `NowPlayingNotary` (the Stream Deck plugin's), staples and verifies. Its
  three findings stand: strip every extended attribute before signing (a
  stray quarantine on the helper hangs perl behind a Gatekeeper dialog);
  explicit identifiers (TCC keys consent on them); a bare Mach-O can't hold
  a ticket, a disk image can.
- **The template:** `../blazeviewer/scripts/release-macos.sh`, a Rust core
  under a SwiftUI app: sign inside-out, `hdiutil` with an `/Applications`
  link, sign the image, notarize with a keychain profile, staple, SHA-256,
  and a Sparkle appcast (`generate-mac-appcast.sh`). It runs on the Mac, no
  CI.

## The app

```
AK820 Agent.app/Contents/
  Info.plist                     com.jdlien.ak820pro.app, LSMinimumSystemVersion 15.0
  MacOS/AK820 Agent              the SwiftUI app
  MacOS/ak820-agent, MacOS/ak820 the Rust daemon and CLI, as today
  Resources/nowplaying-mediaremote.dylib
  Library/LaunchAgents/com.jdlien.ak820pro.agent.plist
  Frameworks/Sparkle.framework
```

- **One window**, opened when wanted; the agent runs whether the app is
  open or not:
  - **Status**, read from the status file every couple of seconds: running
    or not, the keyboard (USB, Bluetooth, 2.4G, absent), what's playing,
    the clock's last sync and offset, the health counters in one line
    (no stall over 25 ms, no watchdog reset), the last error in words.
  - **An on/off switch:** `SMAppService.agent(plistName:)` register and
    unregister. `.requiresApproval` shows a button to
    `SMAppService.openSystemSettingsLoginItems()`.
  - **Permissions:** Input Monitoring for the Bluetooth channel (what it is
    for, whether it is granted, a button that asks), and a note on the
    Automation prompt for Music and Spotify.
  - **Open log**, **Check for updates**.
- **The LaunchAgent plist** in the bundle: `BundleProgram`
  `Contents/MacOS/ak820-agent`, the arguments `--clock --radio --lockchan`
  and `--log`, `RunAtLoad`, `KeepAlive`. Every release since v0.4.0 speaks
  all three channels. Its label stays `com.jdlien.ak820pro.agent`.
- **A menu bar icon:** later, if missed.

## Changes to the Rust agent

1. **The helper out of the bundle.** With `AK820_MEDIAREMOTE_DYLIB` unset
   and the executable inside an `.app`, the daemon copies
   `Resources/nowplaying-mediaremote.dylib` to
   `~/Library/Application Support/ak820pro/helper/` (named by its hash,
   written atomically, no extended attributes, its signature checked) and
   loads that copy. A static plist can't name a per-user path, and the
   bundle's own copy may carry quarantine (S2 decides whether it must).
2. **The log path** likewise: the plist can't hold `~`, so `--log` takes a
   default under `~/Library/Logs/ak820pro/` when omitted (check what it
   does today).
3. **The firmware's identity in the status file,** for the update guard
   below: whatever the board already reports (the protocol versions, the
   health version) plus, if the firmware has one, its release.
4. **The takeover from a hand-installed agent** (JD's Mac): before
   registering, the app runs the bundled `ak820 uninstall --keep-bash-off
   --keep-timekeeper-off` when `~/Library/LaunchAgents/com.jdlien.ak820pro.agent.plist`
   exists, and waits for the old daemon's lock to go. One clock owner, no
   overlap and no gap longer than the restart.

## Spikes, before the app is built

- **S1, who TCC grants.** The Bluetooth channel needs Input Monitoring
  (ListenEvent) for the process that opens the keyboard
  (`lock_lights.rs`); the daemon never asks by itself. Under
  `SMAppService`, is the grant the daemon's (its own signature) or the
  app's (the responsible process)? A minimal signed bundle with a
  registered agent answers it, and with it, which process the
  Permissions button calls `IOHIDRequestAccess` in. The Automation prompt
  the same.
- **S2, the helper from a quarantined bundle.** Quarantine a notarized test
  image (`xattr -w com.apple.quarantine`, as a browser would), drag the app
  out, open it, register: does perl load the bundle's dylib without a
  dialog, or is change 1 required? One notarization round.

## Updates: Sparkle, from the first release

- **Sparkle 2** through SwiftPM, as in Blaze Viewer. A daily check that
  asks before installing: notify, then update on request (`BACKLOG.md`'s
  rule). A release without an updater would strand its users.
- **The appcast** is a release asset, fetched from
  `https://github.com/jdlien/ak820-pro/releases/latest/download/appcast.xml`
  (GitHub's stable redirect to the newest release). One item, EdDSA-signed.
- **The EdDSA key is JD's to make:** `generate_keys --account ak820-agent`
  in JD's keychain; its public key goes in `Info.plist`. Claude doesn't
  create credentials.
- **The firmware guard:** the agent and the firmware move together, and an
  agent ahead of its firmware breaks the clock or a channel quietly. Each
  item names the firmware it needs (a custom element); the app's
  `SPUUpdaterDelegate` declines an item the connected keyboard can't meet
  and says so ("flash v0.x first").

## The release

`scripts/release-macos.sh`, after Blaze Viewer's, replacing
`package-macos.sh`:

1. Preflight: a clean tree; the tag, `Cargo.toml` and the app's
   `CFBundleShortVersionString` agree.
2. `cargo test`, `cargo build --release` (aarch64), the Swift build.
3. Assemble the bundle; strip extended attributes.
4. Sign inside-out: the dylib, the two Rust binaries (their identifiers),
   Sparkle's nested helpers, then the app; hardened runtime, timestamp;
   `codesign --verify --deep --strict`.
5. The disk image (the app and an `/Applications` link); sign it.
6. Notarize (`--keychain-profile`, `NowPlayingNotary` by default), staple;
   `stapler validate`, `spctl -a -t open --context context:primary-signature`.
7. SHA-256; the appcast item.
8. `gh release upload` beside the Windows zip and the firmware.

One version for the app and the agent, released with the firmware's tag as
now.

## The gate

A clean macOS virtual machine (Tart or UTM; the image download is JD's
yes), no developer tools:
- the disk image downloaded with Safari, opened, the app dragged out and
  opened: no Gatekeeper warning;
- switched on: the agent runs, the keyboard on USB shows the track, the
  clock syncs;
- Bluetooth: the Permissions flow grants Input Monitoring, the lock-light
  channel carries the track;
- switched off and trashed: nothing left running, the Login Items entry
  gone;
- the update path: an older build offered the newer one, and declining an
  item the firmware can't meet.

And on JD's Mac: the takeover from the hand-installed agent with one clock
owner throughout.

## Order

1. S1 and S2.
2. The Rust changes, with tests.
3. The app.
4. The release script; a notarized test build; the VM gate.
5. JD's Sparkle key, the appcast, the first release; `INSTALL-macos.txt`
   and the README's Mac section rewritten.

## Open

- **O1:** S1's answer.
- **O2:** what the firmware reports about itself today, for the guard.
- **O3:** the app's icon (JD's call).
- **O4:** Apple silicon and macOS 15 or later only (decided 09-16); kept.

## JD's steps

- The Sparkle EdDSA key.
- A yes for the VM image's download.
- If the `NowPlayingNotary` profile is gone:
  `xcrun notarytool store-credentials` (it asks for the app-specific
  password itself).
- The icon.
