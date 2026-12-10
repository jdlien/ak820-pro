# AK820 Agent for Windows v0.6.2: released (12-10)

The first Windows release with firmware updates from the app (F4). Tagged
`v0.6.2` at `94edcac` (JD, through Hutch), the Mac's release and the
firmware feed (`release-firmware-feed.sh v0.6.0 --to v0.6.2`, JD's Terminal)
already on the GitHub release when Windows went up. The upload went on
JD's own go, in chat.

## The build (08:48)

`pwsh scripts\release-windows.ps1` without `-Upload`, from the clean tree at
the tag:
- The tests (745 agent, 27 app) and the release builds: `ak820 0.6.2
  (v0.6.2)`.
- The flasher from a clean export of deps.lock's pin, `9533cdd`:
  `sonixflasher 2.0.8-ak820pro.12 (hidapi)`, hidapi 0.15.0-1.
- Every executable signed by FullSpec Systems and timestamped (7).
- The update manifest extended the published 0.6.0 one, verified first.
- Sums: `AK820Agent-win-Setup.exe` `2e998ade...0d60b`,
  `AK820Agent-0.6.2-full.nupkg` `1ffa694c...59c5a6`.

## The upload (08:52-08:53)

`-Upload -Resume`, the prepared set exactly.
- **The first try stopped at its first `put`, nothing sent.** Run from Git
  Bash, `sftp` was MSYS2's, which reads the batch file's backslashes as
  escapes: `stat C:Usersjdliencode...: No such file or directory`.
- From PowerShell (Windows' OpenSSH) it went through. Every file was staged
  under `.uploading`, checked as served, renamed in order (the index last),
  and fetched back identical. `published: https://downloads.jdlien.com/ak820-agent/win/`.
- The script now runs Windows' sftp by its full path, with forward slashes in
  the batch (on main after the tag).

## Checked after

- The index's highest Full version is 0.6.2; the installer served has the
  built installer's SHA-256 (`Content-Length` 11949432, `Last-Modified`
  14:53:39 GMT). The downloads page reads exactly those two.
- **The installed app on gremlin** (0.6.1-dev.13, a dev build, which trusts
  the release key too) was closed and its weekly check run against the real
  feed:
  - Declined once to log the offer: `weekly update check: 0.6.2 declined`.
  - Then installed: `update: 0.6.2 authenticated; handing it to Update.exe`;
    at the new version's start the agent refreshed (`0.6.2 (v0.6.2)`) and
    the flasher copied beside it, byte for byte the package's (`.12`, exit 1).
  - The app restarted at 08:55:55. Black present on its dev build
    (`0x265f9aef`); the clock synced at 08:56:13.
