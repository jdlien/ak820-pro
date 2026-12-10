# AK820 Agent.app: a notarized Mac app for the agent (2026-12-07)

**Status:** planned 12-07, revised after Astra's review the same day
([`review-codex-mac-app-2026-12-07.md`](review-codex-mac-app-2026-12-07.md));
the icon done, nothing else built. Built in this repository: the earlier
plan to move the agent to its own repo first (`BACKLOG.md`, "The agent in
its own repo") is dropped. The agent and the firmware release together, the
agent's fixtures come from this repo (`scripts/gen_ascii_fold.py` against
`hostagent/ak820text.py`, `scripts/clock_oracle.c`), and one release page is
simpler for owners. The app's sources go in `ak820-agent/macos-app/`.

## The goal

An AK820 Pro owner with no developer tools downloads a disk image from the
GitHub release, drags **AK820 Agent** to Applications, opens it and switches
it on. Now playing then works over USB, Bluetooth and the 2.4G dongle, and
the clock over USB and Bluetooth (the dongle path carries media only,
`raw81/link.rs`). Uninstalling is switching it off and dragging the app to
the Trash. Gatekeeper opens it without a warning: notarized and stapled,
valid offline (beyond macOS's usual "downloaded from the internet" question).

## Decided

- **A window app, no menu bar icon** (12-07): there's nothing to do with one
  often enough to earn the space.
- **The icon:** the Jackrabbit bunny, white on a dark tile
  (`ak820-agent/macos-app/icons/`, `scripts/build-macos-icons.sh`, `b2c3beb`).
- **Sparkle updates from the first release,** asking before installing.
- **No automatic takeover of older agents** (after the review's P0 1-2): the
  app refuses to switch on while any older agent is installed and shows the
  command that removes them. Only a Mac set up from this repo by hand has
  them; JD's is migrated once, by hand.
- **Apple silicon, macOS 15 or later** (09-16).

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
  it beside its executable (`media/mod.rs:85`), or through
  `AK820_MEDIAREMOTE_DYLIB` where `install` writes it. The fallback asks
  Music and Spotify over AppleScript through `/usr/bin/osascript`.
- **`ak820 install --clock [--radio] [--lockchan]`** copies the three files
  to `~/Library/Application Support/ak820pro/bin`, writes
  `~/Library/LaunchAgents/com.jdlien.ak820pro.agent.plist`, retires the old
  bash now-playing agent and the Python timekeeper, and waits for the
  now-playing lock. The daemon refuses `--clock` beside the timekeeper or an
  `ak820ctl` (`daemon.rs:110`, `:137`). Its log and status paths default
  from `HOME` (`daemon.rs:35`).
- **The status file** (`key=value`): the version, `board` (USB presence),
  `transport` (the last media route: `usb`, `radio` or `none`),
  `media_last_text` and `clock_last_line` (the last operations, not live
  state), the health counters, the channels' state and last errors.
  `lockchan_granted` is the scheduler's permission to send, not TCC's.
- **`scripts/package-macos.sh`** builds, signs and makes a `.dmg`;
  `--submit` notarizes it (profile `NowPlayingNotary`), staples and
  verifies. Its checks carry forward: the helper's build, the licence
  notice, arm64 and the deployment target, every extended attribute
  stripped before signing, explicit identifiers.
- **The template:** `../blazeviewer/scripts/release-macos.sh`, a Rust core
  under a SwiftUI app with Sparkle, released from the Mac.

## The app

```
AK820 Agent.app/Contents/
  Info.plist                     com.jdlien.ak820pro.app, LSMinimumSystemVersion 15.0,
                                 CFBundleIconName AppIcon, CFBundleIconFile AK820Agent,
                                 NSAppleEventsUsageDescription
  MacOS/AK820 Agent              the SwiftUI app
  MacOS/ak820-agent, MacOS/ak820 the Rust daemon and CLI
  Frameworks/nowplaying-mediaremote.dylib, Frameworks/Sparkle.framework
  Resources/Assets.car, Resources/AK820Agent.icns
  Library/LaunchAgents/com.jdlien.ak820pro.app.agent.plist
```

- **The job's label is new:** `com.jdlien.ak820pro.app.agent`, so the CLI's
  `install` and `uninstall`, which act on `com.jdlien.ak820pro.agent` by
  label, never touch it (review P0 2).
- **Its plist:** `BundleProgram` `Contents/MacOS/ak820-agent`;
  `ProgramArguments` with an explicit argv[0] then `--clock`, `--radio`,
  `--lockchan` (Rust skips argv[0]; no `--log`, the defaults come from
  `HOME`); `RunAtLoad`, `KeepAlive`, the existing restart throttle and
  stdio log. No `~` anywhere: plist values aren't expanded.
- **One window**, opened when wanted; the agent runs whether it's open or
  not. Each line says what it knows and how fresh:
  - **The service:** registered or not, and SMAppService's state
    (`.notRegistered`, `.requiresApproval` with a button to Login Items,
    `.enabled`, `.notFound`, errors); **the daemon alive**, by the status
    file's `updated=` within a minute, not by `.enabled`.
  - **The keyboard:** on USB now (`board`), the last route media took and
    when.
  - **Bluetooth:** the Input Monitoring grant (asked for from this window
    only, never at night by the daemon), and whether frames are going.
  - **The clock:** the last successful sync and its offset.
  - **Health:** no stall over 25 ms, no watchdog reset, in one line.
  - **Open log**, **Check for updates**.
- **First run:** no keyboard with this firmware in sight gets a screen of
  its own before any permission is asked: it needs this repository's
  firmware, flashed and provisioned (README, with the two panel variants),
  and links there.
- **Older agents:** if `~/Library/LaunchAgents/com.jdlien.ak820pro.agent.plist`,
  the bash now-playing agent or the Python timekeeper is installed, the
  switch stays off and the window shows `ak820 uninstall`. The old two are
  retired (12-08): their installer is deleted, and the bundled CLI's
  `uninstall` (the app's `Contents/MacOS/ak820`) removes a leftover of
  either. An older installed CLI's `uninstall` would start them again.
- **Fences** (review P0 2): the bundled CLI's `install` refuses while the
  app's job is registered; the daemon takes a machine-wide clock lock, so a
  second user's agent, or the Python timekeeper started by
  `install-agents.sh`, can't become a second clock owner.

## Changes to the Rust agent

1. **The helper from the bundle:** the resolver also looks in
   `../Frameworks/` beside the executable, and loads the signed copy there
   by its absolute path; `ak820 probe` uses the same resolver. Copying it
   out to a user-writable place is the fallback only if S2 shows the
   in-bundle copy hanging perl; a copy opens a race between checking the
   signature and perl loading the file (review P1).
2. **The machine-wide clock lock,** and **`radio_lock.rs`'s permissions
   fixed first** (review P0 5): today it opens an existing path under
   `/Users/Shared` and sets mode 0666 on it without checking it's the file
   it means to; validate the directory and the file without following
   symlinks, and set permissions only on a file it created. The clock lock
   uses the same, corrected, code.
3. **The CLI's fence:** `install` refuses while
   `com.jdlien.ak820pro.app.agent` is registered.
4. **The board's identity in the status file:** the health page 6 build
   token (v7 and later), with the time it was read and over which route,
   for the update guard.

## S1's results (12-07, Buzz, macOS 27.2)

`ak820-agent/spikes/macapp/`: the real daemon, CLI and helper in a signed
`/Applications/AK820 Agent.app`, its job registered through SMAppService.
- **Registration:** `register()` gives `.enabled` at once, no approval step.
  Before the first registration the status reads `.notFound`, after an
  `unregister()` `.notRegistered`: both mean off.
- **The job runs as planned:** `BundleProgram` plus `ProgramArguments` with
  argv[0], `AssociatedBundleIdentifiers` naming the app, no `--log`. The clock
  synced over USB and now playing worked, perl loading the helper in place
  from `Contents/Frameworks/` (not quarantined here; S2 is the quarantined
  case).
- **The CLI's fence holds:** `ak820 install` refuses while the app's job is
  loaded.
- **Input Monitoring is the app's:** granted to the app (its own
  `IOHIDRequestAccess`, then JD's switch), it covers the agent, which macOS
  attributes to the app. A running agent doesn't see a new grant: the one
  started before the grant read `unknown` after it, the next one `granted` at
  once. The hand-installed agent's old grant doesn't carry over. So the app
  asks in its own process and then restarts its agent; the daemon still
  never asks.
- **Login Items:** "AK820 Agent.app" with the bunny icon under Background
  App Activity, "Running in background", with its own switch: a second way
  to turn it off that the app must notice.
- **Moving the app breaks the agent:** once it exits, launchd can't find its
  program (exit 78, `EX_CONFIG`, retried for ever). `register()` alone then
  answers "enabled" and fixes nothing; `unregister()` then `register()` from
  the new place does. The grant survives the move. So the app checks at each
  launch that its agent is alive (`updated=` fresh) and re-registers if not.
- **Trashing the app while on:** the agent runs until it exits, then the
  registration is left dead (`EX_CONFIG`, no process, nothing in the way).
  The window's "switch off" is the way to uninstall; the README says so.
  Whether macOS clears the dead one at the next login: the gate's relogin.
- **Automation:** with the helper unloadable, the agent asked Music over
  AppleScript, macOS showed its consent dialog, and after JD's OK the read
  worked. It also found a bug: the track script no longer compiled on
  macOS 27 (`st` as a variable, -2741), fixed in `0011742` with a test that
  compiles it against Music's dictionary.
- **Still to see:** logging out and in (the gate).

## S2's result (12-07)

`ak820-agent/spikes/macapp/s2-package.sh`: S1's app notarized and stapled,
then a disk image of it signed, notarized and stapled (profile
`photoblaze-notary`: `NowPlayingNotary` isn't on Buzz; either serves, an
app-specific password belongs to the Apple ID). Both read "Notarized
Developer ID". The image quarantined as Safari does, mounted, the app copied
out with `ditto`: every file in `/Applications/AK820 Agent.app` carried
`com.apple.quarantine`, the helper included. Opened: macOS's downloaded-app
question (JD's Open), then registration; **perl loaded the quarantined,
notarized helper in place, no dialog, no hang**, and now playing came
through MediaRemote (no fallback in the log). Input Monitoring carried over.
So the helper stays in `Contents/Frameworks/`; no copy-out (change 1's
fallback isn't needed).

## The clean-Mac gate (12-07, Parallels, macOS 15.6.1)

A fresh VM (Apple's 15.6.1 restore image, user `test`, Parallels Tools only;
no developer tools), reset to its "clean" snapshot between runs; the
notarized disk image from `release-macos.sh --no-upload`, downloaded in the
VM's Safari from the Mac over Parallels' private network.
- **First run** (`02194a5` and before): the download carried Safari's
  quarantine; macOS's downloaded-app question; the Finder drag put it in
  `/Applications` (not translocated); "Notarized Developer ID". But the
  switch was off at first launch: JD, "a slider nobody thinks to click is a
  support ticket". Hence `84b77dd` (switched on at the first launch) and,
  after the "you should know" plugin's catch, `6db1915`/`02194a5` (never
  from the disk image or a translocated copy; the LetsMove question).
- **Second run, from the clean snapshot:** opened straight from the disk
  image → "Move AK820 Agent to Applications?" → moved, opened from
  `/Applications`, switched on by itself; the helper loaded from
  `/Applications`; the image ejected and the agent killed: launchd restarted
  it from `/Applications`. A reboot: the agent started at login. Switched
  off: the job and its process gone.
- **On JD's Mac with the keyboard** (the app's agent, 13:44-13:47): the
  cable out on BT, the agent went to the lock lights in ~15 s (7 frames, no
  retries or failures: the title, the transport, the next track); on 2.4G
  the radio qualified in 3 s and carried the track, the lock lights standing
  down. The Bluetooth clock frame didn't get its turn (the switch to 2.4G
  came inside the 10-minute hold-off after a USB sync); the same agent held
  the clock within ~20 ms over Bluetooth on 10-21.
- **Still owed:** an update end to end with a release candidate.

## The window's look (12-07)

Small and light: a compact window of menu-like rows, an icon, a label and
a short value each (the agent's switch; the keyboard and how it's connected;
what's playing; the clock; Bluetooth's permission; updates), the text
display small. Icons from **SF Symbols**: they come with macOS, cost the app
nothing in size, follow dark mode, accent colours and text size, and carry no
licence question in a public repo (the Font Awesome Pro set in
`~/Documents/FontAwesome` can't be committed here, as the menu icons
couldn't). The app quits when its window closes: nothing of it stays
resident but the agent.

## Spikes, before the app is built

- **S1, Service Management and TCC with the real process chain.** A
  minimal signed app registering the real daemon: every SMAppService state;
  moving the app, trashing it while on, logging out and in, reinstalling;
  whether macOS removes the Login Items row. Input Monitoring: the daemon
  checks ListenEvent in its own process (`lock_lights.rs:74`); does
  macOS grant it to the daemon or to the app, and from which process must
  the request come? Automation: through `/usr/bin/osascript`, per target,
  Music and Spotify each; grant, deny, revoke, restart; the
  `NSAppleEventsUsageDescription` and any entitlement the signed chain
  needs. Terminal's consent and S3's bare-binary result settle none of it.
- **S2, the helper in a downloaded app.** A notarized test build, the
  disk image quarantined as Safari would; dragged out, opened, switched on;
  a browser track playing (so the AppleScript fallback can't hide a
  failure): does perl load `Contents/Frameworks/`'s helper without a
  dialog?

## Updates: Sparkle

- **Sparkle 2** through SwiftPM, as in Blaze Viewer; asks before
  installing. `CFBundleVersion` increases with every release.
- **The feed is published last and stays put:** `site/appcast.xml` on
  main, read through JD's own domain
  (`https://downloads.jdlien.com/ak820-agent/mac/appcast.xml`, the URL
  compiled into every copy from v0.6.0: a Caddy reverse proxy on JD's
  droplet to `raw.githubusercontent.com/jdlien/ak820-pro/main/site/appcast.xml`,
  byte for byte, set up 12-08; if the repository ever moves, that one line is
  re-pointed, never redirected), committed only after the release's disk image is uploaded, so it never
  points at a missing file; `release-macos.sh --check-feed` then waits until
  it offers the new version at the signed length. Not the Pages site
  (12-07): its one workflow gates on the power page's checks, so a failing
  power check would hold every update back. Not GitHub's
  `releases/latest/download` redirect: the release workflow publishes the
  Windows zip before any Mac asset exists. It keeps the last few items.
- **The EdDSA key is JD's to make:** `generate_keys --account ak820-agent`
  in JD's keychain; its public key in `Info.plist`.
- **The firmware guard asks, it doesn't decide** (review P0 4). The board
  has no release number: the build token identifies a build, the RTC and
  health versions are protocol and schema versions. So each release ships
  a manifest of its firmware's tokens (daily and fpb), and each feed item
  names the oldest firmware release it needs. The app maps the board's
  token, read fresh over USB, to a release; when it can't (an unknown
  token, a stale or wireless-only reading, missing metadata) it says so and
  lets the user choose. Sparkle never installs unasked, so the guard is a
  warning with the facts, not a lock. The agent's own refusals stay the
  backstop: the RTC transaction refuses an unknown protocol before any SET
  (`transaction.rs:374`).
  **Retired from 0.6.3 (12-10):** since 0.6.2 the app updates the
  keyboard's firmware itself, so a warning before the app update put owners
  off the very update that brings the firmware's. The app no longer stops
  for `<ak820:minimumFirmware>`; its Firmware row offers the keyboard's
  update after the app update. Feed items still carry the element for the
  apps before 0.6.3, which still warn.
- **Checks while the window is closed** (decided 12-07): Sparkle runs only
  in the app, and the agent, not the app, starts at login. So once a week
  the daemon opens the app hidden for a background check (`open -g -j` with
  a flag); the app shows Sparkle's prompt if there's an update and quits
  otherwise. Nothing new in the daemon but a timer and that call.
- **Its cost:** Sparkle is ~3 MB on disk (Blaze Viewer's build; its headers
  dropped from the release), loaded only while the app runs. The agent's
  footprint is unchanged.
- **Tested for real:** an older build offered the newer, the update
  installed with the agent running (the new daemon's version and pid, the
  approval kept, an agent left off stays off), and a declined item.

## The release

`scripts/release-macos.sh`, after Blaze Viewer's, replacing
`package-macos.sh`:

1. Preflight: a clean tree; the tag, `Cargo.toml` and the app's version
   agree; `CFBundleVersion` above the last release's.
2. `cargo test`, `cargo build --release` (aarch64), the helper, the Swift
   build; arm64 and the deployment target checked.
3. Assemble the bundle (the licence notice included); strip extended
   attributes.
4. Sign inside-out: the helper, the Rust binaries (their identifiers),
   Sparkle's nested code with its own entitlements kept, then the app;
   hardened runtime, timestamp; `codesign --verify --deep --strict`.
5. **Notarize the app and staple it** (review P1: a ticket stapled to the
   disk image alone doesn't travel with the app once it's dragged out).
6. The disk image (the stapled app and an `/Applications` link); sign,
   notarize and staple it; `stapler validate` and `spctl` on both.
7. SHA-256; upload to the release beside the Windows zip and the firmware;
   then the feed item and the firmware manifest to the Pages site.

Notarization uses the keychain profile `NowPlayingNotary` by default.

## The gates

- **A clean macOS virtual machine** (Tart or UTM; the image download is
  JD's yes): the disk image downloaded with Safari; the network off before
  the first assessment; dragged out, ejected, opened; no Gatekeeper warning
  beyond the usual question; switched on; uninstalled cleanly (nothing
  running, the Login Items row gone). Plus S1's move, trash and relogin.
- **A physical Mac with the keyboard** for the hardware: USB (the track,
  the clock), Bluetooth (the Input Monitoring flow, the track and the
  clock over the lock lights), the dongle with the cable out (the track).
  A VM is only enough for Bluetooth if it demonstrably sees the keyboard's
  BLE collection.
- **The update path** as above.
- **JD's Mac:** the hand migration (`ak820 uninstall`, then the app on),
  with one clock owner throughout.

## Order

1. Rust: `radio_lock.rs`'s permissions, the machine-wide clock lock, the
   helper resolver, the CLI's fence, the token in status. With tests.
2. S1 and S2.
3. The app.
4. The release script; a notarized test build; the gates.
5. JD's Sparkle key, the feed, the first release; `INSTALL-macos.txt` and
   the README's Mac section rewritten.

## Open

- **O1:** S1's answers.

## JD's steps

- The Sparkle EdDSA key.
- A yes for the VM image's download.
- If the `NowPlayingNotary` profile is gone:
  `xcrun notarytool store-credentials` (it asks for the app-specific
  password itself).
