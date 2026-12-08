# AK820 Agent for Windows: the first install, update and uninstall (gremlin, 2026-12-07)

The app built from [`WINDOWS-INSTALLER-PLAN.md`](../../plans/WINDOWS-INSTALLER-PLAN.md)
(branch `warren/windows-app`: the library's lifecycle `90a78e5`, the window
app and the release script `48c8d1a`, this test's fixes `0437582`) was packed
unsigned with `scripts/release-windows.ps1 -Dev`. It was installed, updated
and uninstalled on gremlin, where the keyboard's agent is still the CLI's
(`\ak820pro\AK820Pro-agent`, `ak820 install --clock --radio --lockchan`).
The new daemon didn't run: the app's On is refused beside the CLI's agent,
by design. Codex reviews the code before gremlin's migration.

## Install (0.5.1-dev.1, `AK820Agent-win-Setup.exe --silent`)

- `%LOCALAPPDATA%\AK820Agent\` holds `Update.exe`, the launcher, and
  `current\` with `AK820 Agent.exe`, `ak820-agent.exe`, `ak820.exe` and
  `sq.version`. The package was 3.46 MB and Setup.exe 11.0 MB.
- The install hook registered `\AK820Agent-update-<SID>` (Ready, weekly,
  Sundays at noon) and logged it in `ak820-app.log`.
- The only shortcut is the Start menu's (`--shortcuts StartMenuRoot`).
- The window, opened from the installed copy, showed one warning (the CLI
  agent is registered, with the command that removes it) and a greyed-out
  switch. Its first launch didn't switch anything on.
- The update check against the real feed got a 404 for `releases.win.json`
  (nothing published yet). It now reads that as up to date.

## Update (0.5.1-dev.1 to dev.2, from a local feed)

`-Dev` builds the app with a local test key and reads `AK820_UPDATE_FEED`.
dev.2 was packed into the same feed and the installed dev.1 opened with the
variable set:

- The Updates row offered "Version 0.5.1-dev.2 is ready" and an Install
  button. The manifest's signature had verified, the version was listed in
  it and newer, and the package's name and size matched it.
- JD clicked Install, then "Install and restart". The app copied the
  package in and checked it against the manifest: its size and hash, the
  exact member set, each member, and the nuspec's id and version. It
  extracted the five executables and checked each one's signature (unsigned
  is accepted for an unsigned app). It kept the proof
  (`ak820pro\app\manifests\0.5.1-dev.2.json` and `.sig`), then handed the
  file to `Update.exe apply --waitPid --package`.
- Velopack's log: hooks run, the force-stop check, the Start menu shortcut
  updated, "Package version 0.5.1-dev.2 applied successfully", the app
  launched again at 23:04:13. `sq.version` read 0.5.1-dev.2. The update task
  was intact, next run 12/13 12:00.
- JD saw the window disappear. The new version had started, behind his
  other windows. The old version now calls `AllowSetForegroundWindow(ASFW_ANY)`
  before the handoff.
- vpk clears `releases.win.*` from its output folder, so the dev feed's
  running manifest is kept beside it.

## Uninstall (`Update.exe --uninstall --silent`)

4 s. The hook closed the window, removed the update task and the app task
(not registered), and logged each step. Velopack removed the root, the
uninstall entry and the shortcut. Afterwards nothing was left: no root, no
`ak820pro\app`, no tasks, no uninstall entry, no settings key, no app
process, no shortcut. The CLI agent was still Running.

## W2's SmartScreen half (12-08, 12:27)

A signed `-Dev -Sign` build of the merge of main (`0.5.1-dev.6`, HEAD
`805b794`): every executable and `Setup.exe` signed by FullSpec Systems
(Azure Trusted Signing) and timestamped, six of six. Copied into JD's
Downloads with the mark a browser adds (`Zone.Identifier`: `ZoneId=3`,
`HostUrl` the feed's Setup URL), then started by JD with a double-click in
Explorer.

- **No SmartScreen warning and no UAC prompt** (JD: "it opened no sweat,
  no warnings, just with a double click"). The publisher's reputation from
  Blaze Viewer carries over to a new file.
- The interactive install's own launch: the install splash, then the window,
  showing the preflight's refusal beside the CLI agent ("An agent installed
  with ak820 install is registered (\ak820pro\AK820Pro-agent). Remove it
  first"). The keyboard untouched: `AK820Pro-agent` still Running.
- Afterwards: `%LOCALAPPDATA%\AK820Agent\current` holds the three
  executables and `sq.version` (`0.5.1-dev.6`, channel `win`); the uninstall
  entry (DisplayVersion `0.5.1`, Publisher `JD Lien`, from vpk's authors);
  the Start menu shortcut; the update task `\AK820Agent-update-<SID>`
  Ready; the app's process running; the log's "installed: the weekly update
  check is registered".

What this doesn't cover: a machine without gremlin's developer tools. The
release script's inventory already checks every PE's signature and that
nothing needs the VC++ runtime.

JD's update key is in his password manager (12-08).

## Not yet

- The new daemon on a keyboard: gremlin's migration (`ak820 uninstall`,
  then the app's On), after codex.
- W1's remaining cases, and W2's update attacks on the real apply path.
