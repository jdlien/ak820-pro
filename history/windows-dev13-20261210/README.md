# The Windows app's dev.13: the release script and the app's own update (12-10, ~00:05)

A signed development build of main at `0781491`, tomorrow's release candidate
but for its version. It was built to test `scripts/release-windows.ps1` as
the release will run it (all but the upload), and installed on gremlin
through the app's own update path.

## The build

`pwsh scripts/release-windows.ps1 -Dev -Sign -DevVersion 0.6.1-dev.13`.
- The app's crate was bumped to 0.6.1 locally for the build, then reverted:
  the script refuses crates whose versions disagree. That's why the agent's
  version line says `-dirty`.
- **The flasher:**
  - It was built from a clean `git archive` of the fork's commit `9533cdd`
    (`.12`) in a fresh folder, with `make -f Makefile`.
  - The dev build was allowed off `deps.lock`'s pin `5902336`, and said so.
  - It answered exactly `sonixflasher 2.0.8-ak820pro.12 (hidapi)`, exit 1.
  - It's linked with MSYS2's `mingw-w64-x86_64-hidapi 0.15.0-1`.
- **Staged:**
  - the four executables;
  - the flasher's GPL and hidapi's BSD licence;
  - `sonixflasher-SOURCE.txt`, naming the fork's commit, the build command
    and the hidapi package.
- **Signed:** every executable by FullSpec Systems, timestamped (7). The
  signed manifest was extended (10 lines).

## The install, through the app's own path

1. The installed 0.6.1-dev.12 app was restarted on the dev feed
   (`AK820_UPDATE_FEED`).
2. Its weekly check (`--update-check`) offered "AK820 Agent 0.6.1-dev.13 is
   ready to install", and Install and restart was pressed (TDM_CLICK_BUTTON).
3. The app's log:
   - `update: 0.6.1-dev.13 authenticated; handing it to Update.exe`: the
     handoff now under the board lock, as in `65aaa89` and `260fe30`.
   - Then the new version at its start: "this version's agent differs from
     the running copy: refreshing it", the new agent copied and checked, the
     old one stopped, the task registered, the agent running, the flasher
     copied beside the agent.
   - `the firmware feed: firmware-release.json: HTTP 404`. That's expected:
     the latest release (v0.6.1) has no feed yet.
4. **After:**
   - The agent is the new build (`ak820-agent 0.6.1
     (v0.6.1-31-g07814915-dirty)`), and the board is present at
     `0xd9f6c353`.
   - The clock synced within 15 s of the restart.
   - The flasher beside the agent is byte for byte the package's.

One thing didn't work: PrintWindow captured the installed app's window
blank. That's why the weekly check's dialog was used to install, instead of
the window's Install button.
