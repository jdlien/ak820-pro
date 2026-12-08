# v0.6.0: the release checklist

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

- `warren/windows-app` on main: codex's checks, gremlin's keyboard on the
  app, and whichever of the plan's pre-release checks JD wants (W1's timing,
  W2's SmartScreen on a clean machine, the first-run screen, the firmware
  guard, Force for a stuck holder).
- **JD's call:** the CLI zip's `INSTALL.txt` still describes `ak820 install`;
  if the app is how Windows installs, it should say so. It only changes with a
  tag.

## Release day, in order

1. Warren's branch lands on main.
2. **Hutch: one version commit to 0.6.0**: `ak820-agent/Cargo.toml` and
   `Cargo.lock`, `ak820-agent/windows-app/Cargo.toml` and `Cargo.lock` (a
   `cargo build` in each folder updates the lock), the Mac app's versions.
   `scripts/release-windows.ps1` refuses when the agent's and the app's
   versions differ.
3. **Hutch:** `scripts/release-firmware.sh --prepare` (the firmware rows,
   committed before the tag).
4. **JD's go, then the tag** `v0.6.0`; CI builds the CLI zip as before.
5. **Warren, on gremlin, from a clean checkout at the tag:**
   `pwsh scripts\release-windows.ps1 -FirstRelease -Upload` (Azure signing,
   the update manifest signed with JD's key, SFTP to
   `downloads.jdlien.com/ak820-agent/win/`, the installer before the index).
6. **Hutch, any order after the tag:** `scripts/release-firmware.sh v0.6.0`
   (the firmware upload), `scripts/release-macos.sh` (the notarized DMG), the
   appcast committed, `--check-feed`, the release notes, `deps.lock` pinned to
   `b4e2960b4f`.
