# Releasing

What stays the same from one release to the next. The order of a release
day, who runs which script, and what each one refuses are in the newest
`plans/RELEASE-v*.md` ([`plans/RELEASE-v0.6.0.md`](../plans/RELEASE-v0.6.0.md),
the first with both apps) and in `CLAUDE.md`, "Releasing". In short:

- **The firmware and the agent move together.** `scripts/release-firmware.sh
  --prepare vX.Y.Z` writes the firmware's rows into
  `ak820-agent/firmware-releases.json` before the tag, with `deps.lock`'s pin
  moved first; it reads `qmk_firmware-ak820pro`, which must sit clean at the
  pin. Each row carries its release's assets CRC.
- **The firmware's upload signs the update feed** (`scripts/release-firmware.sh
  vX.Y.Z` from the tag). It writes `firmware-release.json`, the feed AK820
  Agent updates keyboards from, and signs it with Sparkle's key (`sign_update
  --account ak820-agent`). `ak820 firmware check-feed` then checks it with the
  agent's own pinned key before anything is uploaded. So it runs on the Mac,
  in JD's own Terminal, as `release-macos.sh` does.
- **The tag's CI** builds the GitHub release and the CLI zip.
- **Windows:** `pwsh scripts\release-windows.ps1 -Upload` on gremlin, from a
  clean checkout at the tag (Warren's). `-FirstRelease` was v0.6.0's only: it
  starts the update history and is refused once a manifest is published.
  Needs `.env.release` at the repository's root (the Azure signing values and
  `AK820_UPDATE_KEY`, JD's update key, also in his password manager) and
  `~/.ssh/ak820_release_ed25519` for the upload. A run cut off during the
  upload is finished with `-Resume -Upload`, never by building again: the
  package's bytes aren't reproducible, and a published package is never
  replaced. The script refuses unless the tree is clean and `HEAD` is the tag
  `v` + the app's version, and both crates' versions agree.
- **macOS:** `scripts/release-macos.sh vX.Y.Z` from a clean checkout at the
  tag, in a Terminal that can read the notarization profile
  (`photoblaze-notary`) and Sparkle's key from the login keychain (a sandboxed
  agent shell can't); then commit `site/appcast.xml` on main, push, and
  `--check-feed`. Beside the disk image it uploads the bundled flasher's
  sources, as their licences ask: our fork at `deps.lock`'s pin, and the
  libusb source release linked into it (Homebrew's, checked by `brew
  fetch`).

## The downloads page

A release never edits or deploys the page. `https://downloads.jdlien.com/` is
a single static HTML file. Its script reads the two update feeds in the
visitor's browser on every load, so each row turns into a download button as
soon as its feed offers a version. The installed apps read the same two
feeds. (Written with Rachel, who runs the server, 12-08.)

### What it reads

- **Windows:** `/ak820-agent/win/releases.win.json` (Velopack's index), then
  a HEAD request for `/ak820-agent/win/AK820Agent-win-Setup.exe`.
  - The version is the highest `Version` among the `Assets` with `Type`
    `"Full"`.
  - The date and size come from the installer's `Last-Modified` and
    `Content-Length`. The button links to the installer.
- **macOS:** `/ak820-agent/mac/appcast.xml`, a byte-for-byte proxy to
  `site/appcast.xml` on this repository's `main`.
  - The page takes the item with the highest `<sparkle:shortVersionString>`.
  - The button is that item's enclosure URL, and the file name shown is the
    URL's last segment.
  - It also shows the enclosure's `length`, the `<pubDate>`, and
    `<sparkle:minimumSystemVersion>` (as "macOS 15 or later").
- Versions compare numerically. A release outranks its own prerelease.

### What a release must keep

Windows (`release-windows.ps1` does all of this but the index's history,
below):
- The installer keeps its fixed name, `AK820Agent-win-Setup.exe`, and each
  release overwrites it. The page links to that name, and so does the CLI
  zip's `INSTALL.txt`.
- Upload everything before `releases.win.json`. The page takes the version
  from the index but serves whatever installer is there; index first would
  show the new version on the old installer until the upload finished.
- Never delete a `.nupkg` from the server: installed apps update from them,
  and the upload account can't delete anyway.
- The signed update manifest is extended from the published one, verified
  first. The index is not: `vpk` writes it from the packages in gremlin's
  `ak820-agent\windows-app\dist\release\feed\`, so keep that folder between
  releases. Lost, the next index would list only the new package; updates
  and the page still work (both take the newest full package), but the
  older entries drop out of it.

macOS (`release-macos.sh` writes the item this way):
- `<sparkle:shortVersionString>` is an element of the item, not an
  attribute on the enclosure. The page reads the element, and so does
  `--check-feed`. An item without it is skipped, and so is an item with a
  non-https enclosure.
- The enclosure stays
  `https://github.com/jdlien/ak820-pro/releases/download/vX.Y.Z/AK820Agent-X.Y.Z.dmg`.
- The DMG is on the published GitHub release (not a draft) before the
  appcast is pushed, or the button and Sparkle both get a 404. The script
  uploads first; keep that order.
- The enclosure's `length`, the `<pubDate>` and
  `<sparkle:minimumSystemVersion>` are optional for the page; it leaves out
  whatever is missing.
- Push to `main`: the proxy reads main, not the tag or a branch.
- The Mac row can lag up to 5 minutes after the push (GitHub's raw CDN,
  `max-age=300`; the proxy adds no caching). `--check-feed` waits it out.

### If a feed is down or empty

The rows are independent: one feed failing never affects the other.
- **Windows "[ soon ] The first Windows release is on its way."**: the index
  is a 404, has no `Full` asset, or the installer's HEAD fails.
- **Windows "[ error ] Couldn't check for a release"** (with a link to
  GitHub's releases): any other failure, a 5xx or JSON that doesn't parse.
- **macOS "soon"**: the appcast has no usable item. **macOS "error"**: it
  can't be reached (GitHub raw down gives a 502) or isn't valid XML.
- The "soon" wording assumes nothing has shipped. A row saying "soon" after
  a release means something is broken: usually a missing installer or an
  emptied appcast.
- Without JavaScript, the Windows row links straight to the installer and
  the Mac row to GitHub's releases.

### What needs Rachel or JD, not a release session

The page, its proxy and the Windows feed's folder are on JD's server. A
release's upload account can only add files to the Windows feed's folder, so
anything else is a change on the server:
- **The page:** its wording, its layout, or a new product or platform row
  (its source is in Rachel's workspace, deployed by hand).
- **Any feed URL.** `/ak820-agent/win/` and `/ak820-agent/mac/appcast.xml`
  are compiled into installed apps: never moved, deleted or redirected. If
  `site/appcast.xml` moves in this repository, or the repository is renamed
  or made private, the proxy has to change the same day, or every installed
  Mac app stops seeing updates.
- **Hosting the DMGs on downloads.jdlien.com** instead of GitHub (a folder
  and a publisher for it).
- **The upload account's keys**, disk space, DNS and TLS.
- **Pruning the Windows feed's folder:** don't. The signed manifest keeps
  every published package, and a `.nupkg` missing from the index can still
  be listed there (the index is rebuilt from gremlin's feed folder, the
  manifest extended). If disk space ever forces it, JD decides, from the
  manifest's list, not the index's.
