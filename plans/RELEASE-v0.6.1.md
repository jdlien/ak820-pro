# v0.6.1: the release checklist (12-09)

The app release that updates keyboards' firmware from the app
([`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md)), plus 0.6.0's
follow-ups: the version in the window's header, an outdated agent restarted
at launch, and the older-agent check. Mac only; Windows' updater is F4, with
Warren on gremlin ([`FIRMWARE-UPDATE-WINDOWS-HANDOFF.md`](FIRMWARE-UPDATE-WINDOWS-HANDOFF.md)).

## Done

- **The hardware gates passed on white, 12-09**
  ([`history/firmware-f2-white-20261209/`](../history/firmware-f2-white-20261209/README.md),
  [`history/firmware-s1-part2-20261209/`](../history/firmware-s1-part2-20261209/README.md)):
  - every CLI case;
  - the agent torn down mid-flash, both ways;
  - JD's two updates from the window;
  - a release build through `Fn`+`Esc`.
- **Updates are on by default** (`FirmwareUpdatesEnabled` now only switches
  them off).
- **The window:** its own movable window, its text cut down (JD's review),
  Details in a popover. The README has "Updating the firmware from the app".
- **The real feed is live:** v0.6.0's own feed is on the v0.6.0 release
  (JD, 12-09). The 0.6.0 app doesn't read it.
- **The version is 0.6.1** in `ak820-agent/Cargo.toml` and both lockfiles.
  The Windows app's crate stays 0.6.0: no Windows release.
- **The release notes:** `ak820-agent/macos-app/release-notes/0.6.1.html`,
  pruned.

## Decisions for JD

1. **No new firmware (recommended).** `deps.lock` stays at v0.6.0's
   `b4e2960b4f`. A rebuild of the same commit would carry new tokens for the
   same code, and owners on v0.6.0 would be offered a pointless reflash. The
   feed v0.6.1 carries names v0.6.0's firmware; the app downloads v0.6.0's
   own files.
2. **`--min-firmware v0.6.0` (recommended).** It's the same floor as 0.6.0,
   and every Sparkle user came through 0.6.0's guard, so it blocks no one.
   An owner on older firmware who installs the DMG (no guard) gets the app,
   then the firmware from it.
   - A lower floor (v0.2.0) would want G3 first: v0.5.0 under the new agent
     over the dongle, with text fine and the clock off with its reason.
   - **Without the flag, `release-macos.sh` uses the tag itself, v0.6.1, a
     firmware that doesn't exist.** Pass it.
3. **libusb's source beside the DMG (owed by the LGPL).** The bundled flasher
   links libusb 1.0.30 statically. Its source release should be published
   with the DMG, beside the fork's source at its pin. Downloading libusb's
   tarball from its GitHub release needs JD's OK.
4. **Optional, about five minutes of JD at the board: the owner's own path.**
   This is a released older build updated from the window. Every app update
   so far started from a dev build.
   1. White gets v0.5.0's published daily binary with `flash.sh` (a
      download from v0.5.0's release, and `Fn`+`Esc`).
   2. The app then offers "Update to v0.6.0…" with no screen question, and
      asks for `Fn`+`Esc`.

## The day

1. The tag `v0.6.1` on main; CI builds the release and the CLI zip.
2. `scripts/release-firmware-feed.sh v0.6.0 --to v0.6.1` (JD's Terminal).
   From the moment v0.6.1 is the latest release, the app reads the feed from
   it, so this step comes right after the tag.
3. `scripts/release-macos.sh v0.6.1 --min-firmware v0.6.0` (JD's Terminal),
   then commit `site/appcast.xml` on main, push, and `--check-feed`.
4. Windows: none for 0.6.1.
