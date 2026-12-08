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

## Gremlin's migration (12-08, 12:43) and the keyboard on the app

Codex's second verify: the migration READY. The CLI agent's `ak820 uninstall`
(the installed 0.5.0 build: "stopped and removed \ak820pro\AK820Pro-agent";
its binaries stay in `%LOCALAPPDATA%\ak820pro\bin`), then JD started the
installed app and it switched On at its first launch:

- 12:43:09 the copy checked (no kept manifest for a Setup.exe install: the
  signature alone), the task registered; 12:43:12 "the agent is running"
  (pid 200152, `managed=app`).
- **USB:** the clock synced at 12:43:12 (before -14.3 ms, rtt 2.9 ms); the
  track on the screen within a second of playing.
- **Bluetooth** (cable out, slider BT, 12:44:46): the lock-light channel
  granted; the title sent at 12:45:05, the transport at 12:45:08; on the
  screen (JD: "it shows Testarossa and the play time"), a track change a few
  seconds late, as the channel is.
- **The 2.4G dongle** (cable out, slider 2.4G, 12:49:42): qualified at
  12:49:45, the title at 12:49:56; the clock's first frame at 13:00:29, 735 s
  after the last USB set as the owner floor then required, finding the board
  -1211 ms off after the unplug's reset (to Hutch, who removed the floor
  for the dongle: main `78c7576`).
- JD on the window: "Not in use" with the cable in read as broken, and
  "waiting" as stuck; both reworded in `b18f786`.

## The in-app update with the agent on (12-08, 13:34)

Codex's third and fourth verifies: READY for a supervised update. `0.5.1-dev.7`
(`8e0df06` plus W1's parameter; signed, six of six) in the local dev feed,
the installed `0.5.1-dev.6` started with `AK820_UPDATE_FEED`, JD clicked
Install:

- 13:34:56 "update: 0.5.1-dev.7 authenticated; handing it to Update.exe".
- Velopack applied it and restarted the app (13:34:57). The new app found its
  agent differing from the running copy and refreshed it in under a second:
  copied and checked against the kept manifest (no "signature alone" line),
  the old agent stopped (200152 gone), the task registered, the new agent
  proven: pid 203396, its `pid_created` (13:34:57.765) the process's own
  creation time; the copy's hash the bundled one; the app task Running and
  enabled, the update task Ready; the proof `0.5.1-dev.7.json/.sig` kept.
- On the dongle: qualified 3 s after the start, the paused track pushed, the
  clock's first frame at 13:35:01 (-148 ms after a stretch held idle).

## W1's completion boundary, measured (12-08, 13:05-13:20)

`ak820-agent/examples/w1_boundary.rs`: a child process makes one Task
Scheduler request on a scratch task (register, disable, delete), the parent
kills it at a random moment after its `go`, waits for it to be gone, makes the
opposite request and watches the task for two seconds for the child's to land
on top of it.

| Run | Operation | Rounds | Child finished | Killed first | Committed anyway | Landed after the parent's |
|---|---|---|---|---|---|---|
| 0-40 ms | register | 60 | 53 | 7 | 7 | 0 |
| | disable | 60 | 53 | 7 | 6 | 0 |
| | delete | 60 | 55 | 5 | 4 | 0 |
| 0-6 ms | register | 100 | 12 | 88 | 71 | 0 |
| | disable | 100 | 35 | 65 | 34 | 0 |
| | delete | 100 | 55 | 45 | 28 | 0 |

480 rounds, 217 callers killed before they finished, 143 of those requests
committed anyway, **none landed after a later request**. Bounded evidence
that a killed caller's request is settled once the caller is gone, not a
proof of it (codex, the fifth verify). Codex's
caveats (the fourth verify): "committed anyway" doesn't time the commit, some
kills land in the connection's setup rather than the request, and this is
bounded evidence of three operations, not a proof; Run, Stop and dispatched
starts aren't measured.

## W2's update attacks (12-08, 14:00)

`scripts/w2-update-attacks.ps1` against the installed `0.5.1-dev.7` (signed),
with `0.5.1-dev.8` (signed, never installed) as the feed's newest: each case
a copy of the dev feed altered one way, run through the installed app's
`--update-probe` (its real `check()` and `download()`), required to be refused
at its intended stage for its intended reason with nothing left behind.

**All 20 as expected:**

- check: a manifest byte and every signature line altered ("doesn't verify");
  the signature file missing; empty, and by another key ("isn't signed by a
  key this build trusts"); the index's version not in the manifest, its size
  wrong, a delta listed; another package id and another channel, validly
  signed (`examples/w2_sign_raw.rs`, past the release tool's own refusal:
  "the update manifest is for SomeoneElse/win").
- download: a package byte altered and another release's package under the
  name ("isn't the one the manifest lists"); an older package relabelled newer
  with a consistent signed entry ("the package says it is AK820Agent
  0.5.1-dev.7"); a member added, renamed, doubled by case, and mixed from the
  older release; `ak820-agent.exe` unsigned and signed by another publisher
  ("is signed by \"Johannes Schindelin\", not \"FullSpec Systems\"").
- the control, untouched: accepted, its package and proof then removed.

Not covered (codex, the fourth verify): redirects and cut downloads over
HTTPS, Velopack's own checks, the apply and the last rehash, expired or
rotated certificates, a client skipping a key's introduction. The apply and
restart path itself ran once, for real, at 13:34 above.

## The focused set before v0.6.0 (12-08, 14:15-14:27)

JD's scope after codex's fifth verify: "Focused set, then ship". Each on
gremlin with the agent running JD's keyboard, one click of JD's each:

1. **A failed switch rolled back** (14:19). `0.5.1-dev.9` built, then broken
   on purpose: its `lib/app/ak820-agent.exe` replaced by the package's own
   signed `ak820.exe` (which exits at once on the agent's arguments), its
   manifest entry made from those bytes and signed with the dev key, so every
   check before the start passes. JD installed it from the window. The new
   app refreshed its agent: copied and checked, the old agent stopped, the
   copy replaced, the task registered and run; 20 s with no report, then
   "switching on failed ... putting back what was there" and "the agent is
   back as it was": the copy byte for byte dev.7's agent, no `.old` or
   `.new` left, the task's definition back (Running, enabled, the same
   program and arguments), the old agent restarted as a new process (172092)
   and proven by its `pid_created`.
2. **Off stays Off through an update** (14:24). JD switched Off: the agent
   stopped, its task removed. The weekly check (`AK820 Agent.exe
   --update-check`, as the update task runs it, on the test feed) offered
   `0.5.1-dev.10`; JD clicked "Install and restart": installed, and no agent
   task, no agent process afterwards; the update task Ready.
3. **A deleted proof** (14:26). `manifests\0.5.1-dev.10.*` removed; JD
   switched On: "no kept manifest for this version: the agent's signature
   alone", then the agent running (194188, `pid_created` its own creation
   time, the copy dev.10's bundled agent, signed by FullSpec Systems).
4. **Replays** (`scripts/w2-update-attacks.ps1`, now 22 cases, all as
   expected): the feed as it was before the newest, signed, and the current
   manifest with an index stopped at the installed version: both
   "up-to-date", never a downgrade.

An aside: iCloud's desktop app started as JD switched On. iCloudDrive's
process began at 14:26:49.065, AK820 Agent's window at 14:26:49.579, so not
the app's doing.

Deferred past v0.6.0 (JD): the rest of W1's and W2's tables (other accounts,
interrupted hooks, HTTPS redirects and cut downloads, certificate expiry and
key rotation, Run/Stop timing), and a clean-Windows install.

## v0.6.0 published (12-08, ~14:50)

JD's go ("You have my go ahead. Let's launch."), Hutch's annotated tag
`v0.6.0` (`a58479a0dd`) on `112c2bb`. From a clean checkout at the tag on
gremlin, `pwsh scripts\release-windows.ps1 -FirstRelease -Upload`: 604 agent
and 13 app tests; six of six executables signed by FullSpec Systems and
timestamped; no manifest published, so a new history (`-FirstRelease`),
signed with JD's update key; staged, checked as served, renamed in order,
read back.

Checked independently afterwards: all six files served (200):
`releases.win.json` (one asset, 0.6.0, Full), the manifest and its
signature, `AK820Agent-win-Setup.exe` (11,134,840 B), the package and the
sums; every hash matching the sums; the manifest verified by the committed
key; the served Setup.exe validly signed by FullSpec Systems, timestamped.

A nit: the sums file was written with CRLF, which `sha256sum -c` rejects
until the CRs are stripped; the script writes LF from the next release.
