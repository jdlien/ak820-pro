# v0.6.0: the release checklist

**RELEASED 12-08** ([v0.6.0](https://github.com/jdlien/ak820-pro/releases/tag/v0.6.0),
tag on `112c2bb`): the firmware `b4e2960b4f` (daily `0xd9f6c353`, fpb
`0x3f74b1d3`) and the CLI zip on GitHub; the Windows app on
`downloads.jdlien.com` (Warren, from gremlin, every file read back); the Mac
app's notarized `AK820Agent-0.6.0.dmg` on GitHub and its feed item live
(`32c7e89`, `--check-feed` passed). The Mac release ran from JD's Terminal:
this session's sandboxed shell can't read the notarization profile. What
stays the same from one release to the next, the downloads page included:
[`docs/releasing.md`](../docs/releasing.md).

The order and who does each step, agreed 12-08 between Hutch (Mac, firmware,
the tag), Warren (Windows) and Dandelion (Music). JD decided v0.6.0 waits
for the Windows app.

## Ready

- **Firmware:** `ak820pro-jdlien` at `b4e2960b4f`, the Music setting and the
  default keymap (`8e10d62e13`) plus clock-tracking (revision 3 of
  [`RADIO-CLOCK-PLAN.md`](RADIO-CLOCK-PLAN.md)), merged and pushed. Daily
  `0xd9f6c353` (26,720 B below the settings store, heap gap 1,768 B), fpb
  `0x3f74b1d3`. Music's checks are all met (k on white at 12:20 12-08). The
  radio clock's G2 run 2 (its accuracy off the cable) comes after the release.
- **Mac app:** its Sparkle feed is `https://downloads.jdlien.com/ak820-agent/mac/appcast.xml`
  (`19d769e`; Rachel's proxy to `site/appcast.xml` on main). Its first public
  release; the update end to end comes with the next one.
- **Release notes, firmware:** [`MUSIC-DISPLAY-PLAN.md`](MUSIC-DISPLAY-PLAN.md),
  "For v0.6.0's release notes", with its "Upgrading from v0.5.0" paragraph,
  plus the dongle clock's line.

## Waiting on

- `warren/windows-app` on main: codex's fifth check (a merge and release
  verdict), then JD's go to land it. Done on it (`1096bbc`): gremlin's
  keyboard on the app since 12:43 12-08 (USB, Bluetooth and the dongle all
  passed), the in-app update with the agent on (dev.6 to dev.7, the handover
  under a second), W1 (480 Task Scheduler rounds, none late), W2 (20 update
  attacks, each refused for its reason), main merged with `78c7576`.
- **Decided for v0.6.0 (12-08):**
  - No clean-Windows check: Windows Sandbox stays off; gremlin's tests and
    the release script's inventory stand instead.
  - The CLI zip stays. Its `INSTALL.txt` sends most people to AK820 Agent at
    `https://downloads.jdlien.com/` and says not to use both (`074a66b`, on
    Warren's branch, so it lands before the tag).
  - The first-run screen, the firmware warning and Force for a stuck holder
    follow the release (codex: none blocking).
- **After the release:** the dongle's first frame at qualification
  (`78c7576`) checked on black, on the first build with it there.

## Release day, in order

1. Warren's branch lands on main.
2. **Hutch: one version commit to 0.6.0**: `ak820-agent/Cargo.toml` and
   `Cargo.lock`, `ak820-agent/windows-app/Cargo.toml` and `Cargo.lock` (a
   `cargo build` in each folder updates the lock; the Mac app's
   `CFBundleShortVersionString` and `CFBundleVersion`, 600, come from
   Cargo's version at the app's build), and **`deps.lock` pinned to
   `b4e2960b4f`**: `release-firmware.sh` refuses a firmware clone off the
   pin, and the tag must carry it. `scripts/release-windows.ps1` refuses
   when the agent's and the app's versions differ.
3. **The shared firmware clone at `b4e2960b4f`** (Dandelion's, on
   `music-setting` until then): `release-firmware.sh` reads
   `qmk_firmware-ak820pro`, clean and at the pin.
4. **Hutch:** `scripts/release-firmware.sh --prepare v0.6.0`, and commit
   `ak820-agent/firmware-releases.json` (the firmware rows, before the tag).
5. **JD's go, then the tag** `v0.6.0` on that commit, pushed; CI builds the
   CLI zip as before.
6. **Warren, on gremlin, from a clean checkout at the tag:**
   `pwsh scripts\release-windows.ps1 -FirstRelease -Upload` (Azure signing,
   the update manifest signed with JD's key, SFTP to
   `downloads.jdlien.com/ak820-agent/win/`, the installer before the index).
7. **Hutch, any order after the tag:** `scripts/release-firmware.sh v0.6.0`
   (the firmware upload), `scripts/release-macos.sh v0.6.0` (the notarized
   DMG and its feed item), `site/appcast.xml` committed and pushed, then
   `--check-feed`; the release notes.
