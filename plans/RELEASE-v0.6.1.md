# v0.6.1: the release checklist (draft, 12-08 night)

The app release that updates keyboards' firmware from the app
([`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md)), plus 0.6.0's
follow-ups: the version in the window's header, an outdated agent restarted
at launch, and the older-agent check. Mac only; Windows' updater is F4.

## Decisions for JD

1. **No new firmware (recommended).** `deps.lock` stays at v0.6.0's
   `b4e2960b4f`. A rebuild of the same commit would carry new tokens for the
   same code, and owners on v0.6.0 would be offered a pointless reflash. The
   feed v0.6.1 carries names v0.6.0's firmware instead
   (`scripts/release-firmware-feed.sh v0.6.0 --to v0.6.1`); the app downloads
   v0.6.0's own files.
2. **`<ak820:minimumFirmware>` for 0.6.1:** lower than v0.6.0, so an owner on
   older firmware gets the app without the guard's warning, then the
   firmware from it (the plan's "Reaching the updater app"). G3 (v0.5.0 under
   the new agent: text fine, the clock off with its reason) is what makes an
   older floor safe. Proposed: v0.2.0, the first release with a token.
3. **The first flashes of the new path, on white,** each with JD's go:
   - the CLI: white's own dev build again, through backup, the jump, the
     flash and the restore (`ak820 firmware update`, a debug build's test
     key);
   - a coordinator killed mid-flash, then `ak820 firmware resume` (the
     flasher outlives it and the update finishes from its evidence);
   - the app end to end with the real signed feed (below), which puts white
     on v0.6.0's daily build: no raw-HID jump after it, so the next dev
     flash needs `Fn`+`Esc` once.

## Before the tag

- **The real feed, early:** `scripts/release-firmware-feed.sh v0.6.0 --to
  v0.6.0` in JD's Terminal (Sparkle's key). v0.6.0 is the latest release
  today, so the feed goes live at `releases/latest/download/` at once.
  The installed 0.6.0 app doesn't read it. A 0.6.1 build installed from the
  tree does, which allows the app's end-to-end test before the tag.
- The F2 gate's flashes (decision 3), and codex on F2's and F3's code.
- The version: 0.6.1 in `ak820-agent/Cargo.toml` (and `Cargo.lock`), and in
  the Windows app's crate if Warren's release script requires agreement.
- The release notes: `ak820-agent/macos-app/release-notes/0.6.1.html`
  (drafted).
- **Owed by the GPL, before the DMG ships:** libusb's own source release
  (1.0.30) published beside the DMG with the fork's source archive at its
  pin. Downloading libusb's tarball needs JD's OK. Building libusb from that
  source for macOS 15 would also replace Homebrew's static library, which
  is built for macOS 27 (every symbol it imports is an old one, and the
  agent runs the flasher once before claiming an update).

## The day

1. The tag on main; CI builds the release and the CLI zip.
2. `scripts/release-firmware-feed.sh v0.6.0 --to v0.6.1` (JD's Terminal).
3. `scripts/release-macos.sh v0.6.1` (JD's Terminal), then `site/appcast.xml`
   on main, `--check-feed`.
4. Windows: Warren's, if the Windows app moves to 0.6.1 at all.
