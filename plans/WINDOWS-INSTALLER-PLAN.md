# AK820 Agent for Windows: a signed installer and a window (2026-12-07)

**On gremlin's keyboard since 12:43 12-08; for v0.6.0 (branch
`warren/windows-app`).** Since the build below, 12-08:
- **Codex:** five verifies of the code after its review, every finding
  dispositioned ([`review-codex-windows-app-code-2026-12-07.md`](review-codex-windows-app-code-2026-12-07.md)).
- **On the keyboard:** the migration (`ak820 uninstall`, then the app's On);
  USB, Bluetooth and the dongle; the in-app update with the agent on
  (dev.6 to dev.7, the agent handed over in under a second).
- **W1:** 480 Task Scheduler rounds, no request landing after a later one.
  **W2:** SmartScreen quiet for a signed Setup.exe with a browser's mark;
  all 20 update attacks refused at their intended stage for their intended
  reason. Both in `history/windows-app-first-install-20261207/`.
- **JD's decisions:** no clean-Windows check for v0.6.0 (Windows Sandbox
  stays off); the CLI zip kept, its `INSTALL.txt` pointing to the app; the
  first-run screen, the firmware warning and Force after the release.
- **Release day:** `plans/RELEASE-v0.6.0.md`, step 5.

**Built, 12-07 evening.**
- **The pieces:**
  - the library's lifecycle (`identity.rs`, `clock_lock.rs`, `lifecycle.rs`,
    and the daemon's and CLI's fences);
  - the window app (`ak820-agent/windows-app/`);
  - `scripts/release-windows.ps1`.
- **Tested on gremlin:** an unsigned dev package installed, updated from a
  local signed feed, and uninstalled cleanly
  (`history/windows-app-first-install-20261207/`).
- **Deviations, each put to codex** (`plans/review-prompt-windows-app-code.txt`):
  - the CLI keeps its own install procedure; the app's On is new code
    sharing the fences and the mutex;
  - the app reads Velopack's feed itself (0.0.70's `Manifest` type is
    private, so no custom source can be written);
  - one signature file with a line per key;
  - the signer is "FullSpec Systems", Blaze's Trusted Signing identity;
  - the completion boundary waits on W1.
- **The Python agents are retired on Windows (JD, 12-08):** "no one should
  ever use them". Their PowerShell installer and `nowplaying-windows.py` are
  deleted, and `ak820-timekeeper.py` refuses to start on Windows. So this
  plan's revised timekeeper and its PowerShell installer under the lifecycle
  mutex are moot. The app refuses On beside a leftover task of either, the
  daemon refuses to take the clock beside a leftover timekeeper task, and
  `ak820 install` removes one after checking it is the Python agent's own
  (this user's, one action, a Python running the script), disabled first.
- **Next (12-07; all done 12-08, above):** codex's review; gremlin's
  migration; W2.

**Status:** revision 6, the baseline for the spikes. Codex reviewed
revision 1 and verified revisions 2 to 5, every finding taken
([`review-codex-windows-installer-2026-12-07.md`](review-codex-windows-installer-2026-12-07.md)).
Its fourth verify (F1-F9) kept revision 5's design (the daemon from its own
copy, one clock lock) and asked for contracts this revision writes; the
questions only a machine can answer (whether a Task Scheduler request can
land after its caller dies, whether Velopack's apply ever leaves no app,
how long a hook may run) are W1's pass conditions, not the plan's
guesses. **JD, 12-07:** "six rounds with codex is probably fine by now
unless you're thinking we still have serious unresolved issues"; none is
open that a spike isn't built to settle, so the spikes start, and codex
reviews again with their data and before any build reaches a keyboard.
The Windows half of [`MAC-APP-PLAN.md`](MAC-APP-PLAN.md) (Hutch's, on
Buzz), built on gremlin by Warren. Windows sources go in
`ak820-agent/windows-app/` and `ak820-agent/packaging/windows/`; shared Rust
only as "Shared seams" says. The template is Blaze Viewer's Windows release
(`../blazeviewer/scripts/release-windows.ps1`, the `mod win` of
`../blazeviewer/crates/pb-app/src/update.rs`).

## The goal

An AK820 Pro owner on Windows with no developer tools downloads
`AK820Agent-win-Setup.exe` from the GitHub release and runs it: no UAC
prompt, and the installer and every executable in it verifiably signed by
JD's public-trust identity. (SmartScreen judges a new file by reputation as
well as its signature; what a first download meets is recorded in W2, not
promised.) **AK820 Agent** opens; the owner switches it on. Now playing then
works over USB, Bluetooth and the 2.4G dongle, and the clock over USB and
Bluetooth, as the Mac's does. Updates are offered and installed on a click.
Uninstalling is Settings, Apps, AK820 Agent, Uninstall, and leaves nothing
of the app running.

## Decided

- **Velopack** (JD, 12-07), as Blaze Viewer: a per-user `Setup.exe`, no
  admin, built-in updates; full packages only (`vpk pack --delta None`,
  about a megabyte each, nothing reconstructed on the client).
- **A window, no tray icon** (JD, 12-07), as the Mac app.
- **The icon:** the Jackrabbit bunny, white on the Mac's dark tile, on a
  rounded tile with corners at 20% of its width (JD, 12-07: option B, "more
  consistent with other icons I have that use rounded corners"), a faint
  light rim for a dark taskbar, and the bunny larger at 32 px and below.
- **The update feed:** `https://downloads.jdlien.com/ak820-agent/win/` (JD,
  12-07), a static folder on JD's droplet, built by Rachel Sysadmin the
  same day: Caddy, its own Let's Encrypt certificate, no listing (a missing
  file and the folder are 404s), files served directly, never redirected;
  `*.nupkg` cached a year as immutable, everything else `no-cache` with
  ETags (`Setup.exe` too: its name doesn't change). **Publishing** is
  `ak820-release@jdlien.com:/win/`, an SFTP-only account jailed to the
  folder that **can't delete** (overwrites and renames work), reachable
  from Canadian addresses only, so from gremlin and never from CI; its key
  is gremlin's `~/.ssh/ak820_release_ed25519` (no passphrase, JD's yes),
  used with `-i`. If the bytes ever move, a `reverse_proxy` keeps this URL,
  never a redirect. **Dry run passed 12-07** with Win32-OpenSSH's
  `sftp.exe -b`: a put to a temporary name, a plain `rename` into place,
  and a second put and `rename` over the existing file, served at once
  over HTTPS (`no-cache`, an ETag; the index and the folder 404).
- **The first launch switches the agent on** (the Mac's `84b77dd`; JD: "a
  slider nobody thinks to click is a support ticket"), if the preflight
  passes; after that the switch is the owner's.
- **No On from anywhere but the installed root** (the Mac's `6db1915`): a
  development build or an executable run from a package or a download
  folder offers no On and says why.
- **Signing:** Azure Trusted Signing (endpoint
  `https://wus.codesigning.azure.net/`, account `jdlien-signing`, profile
  `jdlien-public-trust`) for every executable; an Ed25519 key of JD's, as
  the Mac's Sparkle key, for the update manifest.
- **The daemon runs from its own copy,** `%LOCALAPPDATA%\ak820pro\app\`,
  never from Velopack's `current\`.
- **No automatic takeover of older agents** (the Mac review's P0 1-2).
- **The daemon and the CLI keep their one dependency;** Velopack's crate
  and the manifest check go in the window app only.
- **Ownership is by verified executable identity,** never by a name another
  install shares.
- **What is detected, and what isn't:** this release's daemon, CLI and app
  and the revised Python timekeeper take part. Older agents are refused
  wherever their presence is visible (their tasks, the locks they hold, a
  recognisable timekeeper or `ak820ctl` process). An older CLI command or
  an unrevised timekeeper started by hand beside a running agent can't be
  seen from every place that would need to, and is documented as "switch
  the agent off first".
- **The threat model** excludes a process running as the same user, which
  can already rewrite a per-user install. Updates are defended against the
  network and the feed's host.
- **x64 only**, as the zip today.

## What exists

- **The agent:** `ak820-agent.exe` (windows subsystem) and `ak820.exe`,
  static CRT through `ak820-agent/.cargo/config.toml`; no icon or version
  resource; the daemon rejects unknown arguments (`daemon.rs:106`).
- **`ak820 install`** (`cli.rs:712`) stages copies beside their
  destinations, stops the running daemon and waits for its task and mutex,
  renames the copies into place, registers the task (default security,
  `task.rs:228`; at logon, 999 one-minute restarts, `task.rs:157`), starts
  it and waits up to 20 s for a fresh `started` (`cli.rs:846`); a failure
  after the stop restarts the previous registration (`cli.rs:774`), though
  some early errors return by `?` without it (`cli.rs:788`). Audited in
  phases 3a and 4a. `ak820 uninstall` leaves the binaries, log, status file
  and history.
- **One daemon per machine:** it holds `Global\ak820pro-agent` and
  `Global\ak820pro-nowplaying` (`instance.rs:34`), after creating the
  machine-wide stop event `Global\ak820pro-agent-stop` (`daemon.rs:116`,
  `:126`) that every CLI signals (`cli.rs:986`).
- **The clock:** with `--clock` the daemon refuses to start while the
  timekeeper's task is registered or any `ak820ctl.exe` runs
  (`daemon.rs:138`); `ak820 clock` refuses beside the CLI's daemon or the
  timekeeper's task (`cli.rs:622`). A command that timed out is still
  answered later (`exchange.rs:124`); the daemon's clock loop resyncs
  (drain, `RESYNC_SETTLE` 250 ms, drain) on an open after its own
  unanswered command (`agent.rs:913`, `unresolved`, false at start). The
  timekeeper runs `ak820ctl` per sync (`ak820-timekeeper.py:139`), locking
  on macOS only (`:302`); `ak820ctl` takes no lock (`ak820ctl.c:563`).
- **The status file** (Hutch's `a635bc5`): `pid`, `managed`,
  `board_changed_at`, `clock_last_offset_ms`, beside `started`, `updated`,
  `board`, `clock_last_sync`, `clock_last_line`, `lockchan_*`,
  `health_read_at`, `health_build_token`.
- **`ak820-agent/firmware-releases.json`** (Hutch's `17c66f7`): every
  released firmware build's token and tag, v0.2.0 on.
- **`release-firmware.sh`** (Hutch's, `ed9a6d9`, `bc7d9df`): `--prepare
  <tag>` before tagging validates the chosen builds' records (hash, `dirty`
  false, the pin, flavour, token), writes the tag's rows into the table and
  stops for a commit, refusing differing existing rows; the upload from the
  tag checks the committed rows against the staged builds, writes nothing
  tracked, and compares any already-published asset before `--clobber`.
- **The PowerShell installer** queries tasks with errors suppressed
  (`install-agents-windows.ps1:69`), registers without coordination
  (`:157`), and its `-Uninstall` only unregisters (`:97`).
- **The release:** CI creates the release with the unsigned zip and its
  sums (`release.yml:31`, `:46`). The Mac's feed is `site/appcast.xml`, read
  through `raw.githubusercontent.com` (`7002138`).
- **`scripts/sandbox-6b.ps1`** prints mismatches and exit codes without
  failing on them.
- **On gremlin:** `vpk`, the .NET SDKs, `signtool`, ImageMagick, Blaze
  Viewer's `.env.release`; no `rc.exe` on `PATH`; no `.gitignore` rule for
  a credentials file here.

## The layout

```
%LOCALAPPDATA%\AK820Agent\                 Velopack's, replaced by updates
  Update.exe
  current\AK820 Agent.exe                  the window app, --mainExe
  current\ak820-agent.exe, ak820.exe       the daemon's source, and a diagnostic CLI
%LOCALAPPDATA%\ak820pro\app\
  ak820-agent.exe                          the running daemon's own copy
%LOCALAPPDATA%\ak820pro\
  ak820-agent.log, .status, ak820-health.csv   as today, shared with a CLI install
```

- **Tasks,** in the root folder (whose creation rights don't depend on who
  made `\ak820pro`; W1 checks both orders):
  - `\AK820Agent-app-<user SID>`: the interactive user, a limited token, at
    logon, `%LOCALAPPDATA%\ak820pro\app\ak820-agent.exe --clock --radio
    --lockchan` by absolute path, restarts as today's task. **Its existence
    is the wanted state:** on means registered.
  - `\AK820Agent-update-<user SID>`: the interactive user, a limited token,
    weekly at a fixed hour, run as soon as possible after a missed start,
    allowed on battery, a new instance ignored while one runs, no time
    limit (a consenting owner's install is never cut off; the app's own
    timeouts bound a check), no logon trigger, no restarts:
    `current\AK820 Agent.exe --update-check`.
  Before acting on either, the app checks its principal is the user's SID
  and its action's path is the one it would write. One user can neither
  replace nor delete another's (W1).
- **The bundled `ak820.exe` is a diagnostic:** when its own image is under
  `%LOCALAPPDATA%\AK820Agent\`, its `install` and `uninstall` refuse and
  point to the window. It never owns a task change, so it can be ended.

## Identity

- **Final paths, one form:** opened and resolved by
  `GetFinalPathNameByHandleW(FILE_NAME_NORMALIZED | VOLUME_NAME_DOS)`, the
  `\\?\` prefix stripped, a `\\?\UNC\` result refused, compared component by
  component, case-insensitively (`CompareStringOrdinal`).
- **The roots:** `SHGetKnownFolderPath(FOLDERID_LocalAppData)` plus
  `ak820pro\app` (the daemon's) and `AK820Agent` (Velopack's), in that form.
  A reparse point in any component from the profile down refuses (W1
  confirms the real layout has none).
- **A process is ours** when it opens with
  `PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE | PROCESS_TERMINATE`, its
  token's user is the current user, and its image's final path is under
  one of the roots. That handle is what is waited on and terminated, so a
  reused pid is never touched. One of our names that can't be opened or
  identified is **unknown**, and unknown refuses; nothing is killed on a
  guess.
- **`managed`:** `app` when the daemon's own image is under
  `ak820pro\app`, `cli` when it is provably elsewhere, and the daemon
  **refuses to start** when it can't tell.
- **The managed daemon's stop event** is per generation,
  `Global\ak820pro-agent-stop-<user SID>-<pid>`, created after the instance
  mutexes with a DACL for the user and SYSTEM; an existing name is refused.
  Controllers only open it, for a verified process. A `cli` daemon keeps
  today's shared event.
- **An old CLI beside the app's daemon:** it signals the shared event,
  which the app's daemon doesn't have, and acts on `AK820Pro-agent` by
  name; its `install` can stop a registered `AK820Pro-agent` and fail on
  the app's instance mutexes without restoring it (`cli.rs:788`). The
  promise is isolation, not rollback (W1 runs both cases).

## Operations

**One procedure, two policies.** The CLI's install and uninstall (`cli.rs:712`)
become a library procedure taking, explicitly: the source files (the CLI:
`ak820-agent.exe` and its own `ak820.exe`; the app: `current\ak820-agent.exe`
only), the destination directory, the data directory (always
`%LOCALAPPDATA%\ak820pro\`), the task's folder and name (the CLI:
`\ak820pro\AK820Pro-agent`; the app: the root's `AK820Agent-app-<SID>`), how
to stop a daemon (the CLI: the shared event, as today; the app: the
verified process), and the migration policy (the CLI retires the Python
agents, as today; the app refuses beside them). The CLI's behaviour stays
as it is; the app's path differs where codex's verify said the CLI's
can't be borrowed (`cli.rs:734`, `:760`, `:812`, `:986`).

**The app's On** (also **Repair**), under the user's lifecycle mutex
`Global\ak820pro-lifecycle-<user SID>` (the user's DACL; another controller
waits 2 s, then shows "busy" with the holder):

1. The preflight (below). Verify the source: its Authenticode signer, and
   its hash against the authenticated manifest kept for the installed
   version (below), or the signature alone for a first install.
2. **Fence:** disable the app's task if registered, so no logon or
   restart starts a daemon mid-way. The daemon never takes the lifecycle
   mutex, for anything.
3. **Stop** a daemon of ours: its generation's event, then the task, then
   its verified handle; confirm the exit.
4. **Keep the old:** the copy renamed to `ak820-agent.exe.old`, the task's
   definition saved as XML in memory.
5. **Replace:** the staged new copy renamed into place; the task registered
   (or re-enabled) with the new definition.
6. **Start and prove:** start the task and wait (20 s) for a fresh status
   from a process of ours with the new version. **No fresh status is a
   failure.**
7. **On failure** at 5 or 6: stop what started, put back the `.old` copy
   and the saved definition (or delete the task if there was none), start
   it if it ran before, and say what failed; if putting back fails too,
   leave the task disabled and the window shows **Repair needed** with the
   reason. On success, delete `.old`.

**Off:** the same lock, fence and stop, then delete the app's task; the
copy stays.

**What "from observation" covers, and what W1 must prove.** Each operation
reads the tasks, processes and copy as they are before it acts, and checks
its post-condition after (the task as written, the daemon fresh or gone).
That leaves one hazard: a Task Scheduler request from a controller that
died mid-call landing **after** a later operation succeeded. W1 measures
whether a request can complete after its caller's death; if it can, a
registration change gets a completion boundary (each request tagged with
the operation's id in the task's description, a later operation refusing
to report success until it has seen its own id stable across a settle)
before anything ships. A live controller stuck holding the lifecycle
mutex is shown with its pid, and **Force** ends it (a verified process of
ours, after a confirmation), after which the next operation starts from
observation.

**After an update:** Velopack restarts the app. If the app's task is
registered and the copy's version differs, the app runs On. Until then the
old daemon keeps running, untouched by the update; the window shows the
mixed versions, tolerating an older status file's missing keys, and offers
Repair if the refresh failed.

**Velopack's hooks,** matched first in `main()`, before Velopack's own
startup and the single-instance mutex:

- `--veloapp-install`: register the update task. The first normal launch
  then switches the agent on (above).
- `--veloapp-updated`, `--veloapp-obsolete`: nothing.
- `--veloapp-uninstall`, in this order, so a hook cut short leaves least:
  delete the update task; fence and delete the app's task; close every
  other app process of ours (the window, an update check: their
  single-instance window message, then their verified handles after a
  short wait; the executing hook excluded); stop the daemon; end a
  running bundled `ak820.exe`; delete the copy. It exits 0 regardless.

**Cleanup without the app:** a hook cut short can leave a running daemon,
or an app task, or the update task. Two backstops, whichever runs first:

- **The daemon:** a managed daemon checks, at start and hourly, the
  **installation-presence fact** W1 proves survives an update but not an
  uninstall (the candidate: Velopack's own uninstall entry under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\AK820Agent`,
  checked twice a minute apart, an inspection error counting as present).
  If the app is gone, it takes the lifecycle mutex, checks again, deletes
  its own two tasks (verified as ours) and exits.
- **No daemon:** an update task left behind runs an executable that no
  longer exists and does nothing; an app task left without a copy fails
  to start and does nothing. Both are inert, are listed by `ak820 status`,
  and are removed by `ak820 uninstall --app-leftovers` (a CLI command that
  deletes only tasks named `AK820Agent-*-<the user's SID>` whose action is
  missing). W1 measures how often a hook is cut short at all.

**Other app processes:** the window and an update check share a per-user
single-instance mutex, taken without waiting (a second launch activates
the window and exits). An update leaves a running bundled `ak820.exe`, and
Velopack's apply waits for or fails on it (W1).

## The window

Plain Win32 on the `windows` crate: one fixed-size window, the system font.
Each line says what it knows and how fresh:

- **The agent:** the app's task registered and its state; **the daemon
  alive** when the status file's `pid` is a process of ours, `started` is
  no older than the last start, and `updated` within a minute; the copy's
  version against the app's. **On/Off**, and **Repair** whenever what it
  observes isn't one of the two clean states.
- **The keyboard:** on USB now (`board`), the last route media took and
  when.
- **The firmware:** the release, from `firmware-releases.json` compiled in,
  only when `board=present`, `health_read_at >= board_changed_at` (Hutch's
  rule, the Mac's `currentBuildToken`) and the sample is under 10 min old;
  otherwise "not known", and why.
- **Bluetooth:** "frames sent", unacknowledged by design.
- **The clock:** the last success's time and offset
  (`clock_last_offset_ms`); the last attempt's line, labelled as one.
- **Health:** the sample's stalls and watchdog resets; "not known" when
  stale.
- **Open log**, **Check for updates**.
- **First run:** no keyboard with this firmware in sight gets its own
  screen first.
- **Older agents:** the switch-on preflight's findings, with
  `"%LOCALAPPDATA%\ak820pro\bin\ak820.exe" uninstall` and
  `powershell -File <repo>\hostagent\install-agents-windows.ps1 -Uninstall`.

## The clock

The hazards: two learners, and a reply (foreign or late) inside a
transaction. **One lock,** `Global\ak820pro-clock-owner`, taken **without
waiting** by every supported participant, held for:

- the life of a daemon with `--clock`;
- the life of the revised Python timekeeper on Windows (its `ak820ctl`
  children run under it);
- the whole of an `ak820 clock` read.

**Refusal:** an existing name, or access denied (another account's), means
another participant. The daemon exits with status 2, which its task's
restart policy retries a minute later (999 times, `task.rs:177`: finite,
and the window says "waiting for the clock: held by another program" from
the status file's last line, not "running"). The timekeeper exits non-zero
with the same words (its own task, if registered, retries; by hand, it's
printed). `ak820 clock` refuses. On Windows `--anyway` is gone. Every
claimant that fails closes its handle at once. The lock's creation is
atomic, so two participants starting together can't both proceed, and it
announces a sleeping revised timekeeper to every account.

**At the protected boundary,** after taking the lock and before any RTC
command: the legacy checks for this caller (the preflight, below), then a
clean start. The daemon's clock loop starts `unresolved` (Hutch's
`6483520`), so its first open drains, waits `RESYNC_SETTLE` and drains. An
`ak820 clock` read does the same on its own handle. The revised timekeeper
waits `RESYNC_SETTLE` after taking the lock and before its first
`ak820ctl` run: a late reply to the previous holder reaches only the
handles open when it arrives, and its child's handle isn't open yet (W1
checks this with Python as the next holder). A lock whose holder died is
simply free; the clean start covers what it left.

Legacy, outside this: an unrevised timekeeper or an older CLI's `ak820
clock` started by hand **while an agent is running**. What is already
running when a supported participant starts is checked (below). INSTALL.txt
says it plainly: before using an older tool by hand, switch the agent off
and keep it off (its task disabled) until you're done.

## The preflight, by caller

| Caller | Refuses on |
|---|---|
| **A managed daemon's start** | the clock lock not taken (with `--clock`); then the clock-entry checks; the CLI's `\ak820pro\AK820Pro-agent` registered (another install); its own task not registered or not pointing at its own image |
| **A CLI daemon's start** | as today, plus the clock lock not taken, the clock-entry checks, and the user's `\AK820Agent-app-<SID>` registered (its own `AK820Pro-agent` is expected) |
| **The window's On** | the CLI's task or the Python tasks registered; `Global\ak820pro-agent` held with no daemon of ours; the clock lock held while no daemon of ours runs; `Global\ak820pro-nowplaying` held with no daemon; the clock-entry checks |
| **`ak820 clock`** | the clock lock not taken; then the clock-entry checks; the timekeeper's task registered |

**The clock-entry checks,** run after taking the clock lock by every
caller: an `ak820ctl.exe` running; a Python process whose command line
names `ak820-timekeeper.py`; an `ak820.exe` other than the caller whose
command line is a `clock` read. Command lines come from
`ProcessCommandLineInformation` for the user's own processes; another
account's processes are covered by the clock lock (revised) and not at all
(legacy, documented). **Process inspection fails closed:** the snapshot's
walk tells `ERROR_NO_MORE_FILES` apart from an error (today's helper
doesn't, `process.rs:28`), and a process that can't be inspected counts as
a finding. A scheduler query that fails is a finding too.

## The installers

- **The CLI** calls the shared procedure with its own task and directory,
  under the same lifecycle mutex; its `install` (`--in-place` included)
  refuses while the user's app task is registered or a managed daemon runs;
  `uninstall` acts on `AK820Pro-agent` only. `ak820 status` lists the app's
  tasks.
- **The PowerShell installer** takes the lifecycle mutex for each whole
  operation, as the app does:
  - **install refuses** while an app install exists (the user's app task,
    `%LOCALAPPDATA%\AK820Agent\`, a managed daemon, or the clock lock
    held), rechecked under the mutex; a scheduler error refuses, and a
    missing task is told apart from a failed query.
  - **`-Uninstall` is always allowed** (the window's migration), all under
    the mutex: disable the Python tasks; stop the timekeeper and now-playing
    processes identified by their command lines and their `ak820ctl.exe`
    children by parent pid and a creation time after the parent's, each
    held by handle; confirm them gone; unregister.
  - The revised timekeeper takes the clock lock on Windows.

## Changes to the Rust agent

Windows-only, under `src/platform/windows/` and `src/bin/`, unless in
"Shared seams":

1. The install and uninstall procedure moved into the library, given a
   task name and directory; the CLI's behaviour unchanged.
2. Identity: final paths, roots, processes; `managed`; the per-generation
   stop event.
3. The clock lock for the daemon and `ak820 clock`, the `ak820ctl` check
   at the boundary, `--anyway` removed on Windows.
4. The preflight by caller, with a process walk that fails closed; the
   daemon's own cleanup; `ak820 uninstall --app-leftovers`.
5. The CLI's fence and its diagnostic-only mode under the app's root.
6. The icon and version resources in all three executables (`build.rs`,
   the Windows SDK's `rc.exe`; a development build without it warns, a
   release refuses a binary without them).

## Shared seams

- **`ClockLoop` starts `unresolved`** (Hutch's `6483520`): the daemon's
  first clock open after start, and so after taking the clock lock,
  resyncs. On macOS it costs one 250 ms wait at the first open.
- **No `Platform::clock_txn()`:** the transaction lock is gone, so that
  seam isn't needed (Hutch had handed it over; handed back).
- **The status keys** are Hutch's (`a635bc5`); Windows adds no word to
  `managed`.
- `Platform::nudge_updater` stays `None` on Windows.

## Updates

- **`UpdateManager`** in the app, from a flat HTTPS directory
  (`releases.win.json`, full packages); an `http:` feed or a redirect off
  the host is refused; any delta entry is refused. The crate pinned
  exactly (`=0.0.70`, Blaze Viewer's, unless W2 finds a reason).
- **The signed manifest,** `releases.win.manifest.json` and its detached
  `releases.win.manifest.sig` (Ed25519 over the file's exact bytes): the
  package id `AK820Agent`, the channel, and for each package its version
  (strict semantic versioning), file name, size and SHA-256, and **every
  member** of the archive by normalised relative path (forward slashes, no
  `..`, no absolute or drive paths, no two equal ignoring case) with its
  size and SHA-256, the executables marked.
- **Authentication before any replacement code runs.** After the download,
  the running app: verifies the signature over the bytes before parsing;
  parses strictly (duplicate keys refused); requires the offered version
  in the manifest, newer than its own, for this id and channel; requires
  the downloaded file's size and hash; opens the archive and requires its
  member set to equal the manifest's exactly, each member's hash, and the
  nuspec's id and version to match; checks each marked executable's
  Authenticode signature, timestamp and signer (by subject: Trusted
  Signing's certificates rotate). It then **keeps the proof:** the manifest and its
  signature, written to `%LOCALAPPDATA%\ak820pro\app\manifests\` under the
  target version (a temporary name, then a rename) **before** the handoff;
  then hands **that file** to `Update.exe`, rechecking its hash immediately
  before, with nothing re-selected from the feed (W2 confirms Velopack
  applies the file it was given). Anything else stops the update and says
  why. After the restart, On re-verifies the kept manifest's signature and
  checks the daemon's source against it before copying: a second layer.
  With the copy at version A and the app at B, On uses B's proof; **if B's
  proof is missing** (a crash before it was written can't happen, since it
  is written first; a deleted file can), On falls back to the first-install
  rule (the Authenticode signer alone), logs it, and the window shows it.
- **No downgrades:** newer than the running version, by the signed
  manifest, whatever the feed says.
- **The key:** the release refuses to run without the private key, checks
  that it derives the committed public key and that the signature it
  makes verifies, and never generates one implicitly (only
  `-NewUpdateKey`, on JD's request). JD keeps the private key backed up in
  their password manager. The app accepts a short list of public keys. A new
  key K2 arrives in a release whose app knows both; from then on **every
  manifest is signed by both keys** (two signature files), so a client
  that skipped that release still verifies with K1; K1's signature is
  dropped only after a year with no K1-only client expected, and never
  without JD's word.
- **Asking first,** as Sparkle: the window shows the version and its notes
  and installs on a click.
- **Weekly while the window is closed:** the update task's
  `--update-check` takes the single-instance mutex (or exits), checks with
  a 30 s timeout, prompts only for an update (installing on a click), and
  exits on a decline, its window's close, or nothing new.
- **Continuity:** the feed URL compiled into an install keeps answering;
  moving it takes a release that knows both, published while the old one
  serves; nothing a feed references is deleted. The URL is
  `https://downloads.jdlien.com/ak820-agent/win/` (JD, 12-07).
- **The firmware guard** is the Mac's: the table compiled in, the online
  `firmware-manifest.json` for newer firmware; unknown, stale or
  wireless-only says so and the owner chooses. A warning, never a lock.

## The release

`scripts/release-windows.ps1`, after Blaze Viewer's, on gremlin. Every
native tool's exit code is checked; any failure stops the run before an
upload.

- **Two modes.** `-Dev` may be unsigned, writes only to `dist\dev\`, and
  cannot upload. A release requires every signature and the manifest's.
- **Credentials** (O2): `.env.release` at the root, its `.gitignore` rule
  added and checked with `git check-ignore` first; parsed as `KEY=VALUE`
  data, passed to `vpk` and the manifest signer by environment only, never
  on a command line or in a log, never staged or uploaded.
- **Provenance:** `HEAD` is the tag; no tracked change anywhere, and no
  untracked file in the release's inputs (`ak820-agent/`, `scripts/`,
  `.github/`, `site/`, `deps.lock`); both `Cargo.lock` files committed and
  unchanged after `cargo metadata`; `--locked`; the tag and both crates'
  versions agree. The firmware table is as `release-firmware.sh --prepare`
  committed it before the tag.

Steps, once CI's release exists:

1. Preflight as above.
2. `cargo test`; `cargo build --release --locked` for the agent and the
   app, each from its own directory (the app's own `Cargo.lock` and
   `.cargo/config.toml`).
3. All three PEs: x64, the subsystem, the icon and version resources, no
   `vcruntime` import.
4. `vpk pack` (`--packId AK820Agent`, `--mainExe "AK820 Agent.exe"`,
   `--icon`, `--delta None`, `--azureTrustedSignFile`).
5. The signing inventory: `signtool verify /pa`, a timestamp and the
   expected subject on `Setup.exe`, `Update.exe` and every executable in
   the package; one missing stops it.
6. The manifest from the final bytes, signed, and verified with the
   committed public key.
7. `sha256sums-windows-installer.txt` over the final bytes.
8. Upload with `sftp -F none -i <the release key> -o IdentitiesOnly=yes -o
   User=ak820-release -b` (no rsync; nothing that assumes deletes). `-F
   none` keeps gremlin's `~/.ssh/config`, whose `jdlien.com` block names
   JD's own keys, out of it: the dry run offered JD's everyday key first
   (Rachel's log, 12-07), which the publisher must never be handed; with
   `-F none` only the release key is offered (checked 12-07). Never
   replacing a published file with different bytes, and telling a
   confirmed absence from a failed query (a failed check stops, it never
   falls through to an overwrite). In this order: the packages and
   `Setup.exe`; then `releases.win.manifest.json` and its `.sig` under fixed
   temporary names (`*.uploading`, so a failed run's leftovers are
   overwritten by the next, the account being unable to delete them) and
   **plain** `rename` into place (posix-rename; `rename -l` fails over an
   existing file); then `releases.win.json` the same way, last. The
   manifest is cumulative, so a client holding the old index still
   verifies. A failed command ends the batch, so the index never goes up
   over a missing file; no line is prefixed with `-`.
9. Each published file fetched back over HTTPS and hashed.

**With the rest** (Hutch's order): `release-firmware.sh --prepare`, commit,
tag and push (CI builds the zip and creates the release), the firmware's
upload, then the Mac's disk image from Buzz and these Windows steps, in
either order. Once JD has added the Azure secrets, `SIGNING_REQUIRED` makes
a tag build sign the zip's two executables before zipping, take the sums
after, and fail without the secrets; until then the zip ships unsigned and
its notes say so. Hutch's `6483520` gave `release-firmware.sh` the same
absence-versus-failure rule before `--clobber` and counts untracked files
under the release's inputs.

## The gates

- **A clean Windows, two modes,** `sandbox-6b.ps1` as `-Zip` and `-Setup`,
  every check failing the run: the hashes, every exit code, an advancing
  heartbeat, the task's principal and path, an uninstall with nothing left
  running and both tasks gone. Logon and reboot in a VM that survives them.
- **SmartScreen:** the signed `Setup.exe` from a browser on a clean
  standard-user machine; what it shows, recorded.
- **Gremlin with the keyboard:** USB, Bluetooth and the dongle; every
  window line against `ak820 status`.
- **The update path:** from the window and from the weekly task, an older
  build updated to the newer with the agent on (the old daemon running
  through the apply, then refreshed: the new version and pid, the task
  kept), an agent left off staying off, a decline, and the W2 attacks
  refused before anything runs.
- **Gremlin's own migration:** `ak820 uninstall`, then the app on.

## Spikes, before the window is built

Each case passes on a safe **and usable** outcome, observed by the processes
actually running, the tasks actually registered and a fresh status file;
not by an API's return code.

| Spike | Acceptance |
|---|---|
| **W1, the lifecycle** | A minimal package of the real daemon and a stub app (signed when O2 is settled; the lifecycle doesn't need it). The hooks: arguments, path, version, timing, timeout, a non-zero exit, an overrun; Velopack restarting the app after an apply; what it does with a running bundled `ak820.exe` at apply and uninstall. **Whether `current\` or the uninstall entry is ever missing during an apply**, with the updater suspended mid-way: the presence fact chosen from what survives. **Whether a Task Scheduler request completes after its caller is killed**, and whether it can land after a later operation succeeded: if so, the completion boundary goes in before anything ships. On failing after each of copy, register and start, with a restart during the replacement: the old copy and task back, or Repair needed, never a silent half. Repair from: a task without a copy, a copy without a task, a stopped task, an old copy, a killed controller (mid-call included), an abandoned lifecycle mutex, a live stuck controller (Force). Uninstall: never switched on; with the daemon already stopped; with the window and an update check open and a diagnostic running; cut short after each step, then the daemon's cleanup or the inert leftovers and `--app-leftovers`; the daemon's cleanup during an update and a reinstall (it must not fire). An update applied from the weekly task with the agent on; a refresh that fails, leaving mixed versions with a working Repair. Tasks: root-folder creation by two standard users in both orders beside a legacy `\ak820pro`; neither able to replace or delete the other's. The stop event: precreated, signalled, wrong type, denied. An old CLI's `install` and `uninstall`, with and without `AK820Pro-agent` registered. The new CLI and the PowerShell installer at once and across two users; a PowerShell removal racing an installation. The clock: a revised timekeeper starting during an `ak820 clock` read and the reverse; the daemon's retries while a read holds the lock; a timekeeper killed with its `ak820ctl` child surviving; a late reply after another participant's timed-out read, with the daemon and with Python as the next holder. |
| **W2, trust** | The first signed `Setup.exe` through a browser on a clean standard-user machine: SmartScreen and UAC as seen; every signature. What Velopack itself checks; then the app's checks on the real apply path against: an altered manifest, signature, feed or package; a missing or wrong key; another id or channel; an older JD-signed package relabelled as newer; a package mixing two releases' members; an extra, renamed or duplicate member; a delta entry; the kept proof deleted before the restart; a client that skipped the release introducing a new key; another signer; an expired or rotated certificate; an older version; a redirect; a cut download; the feed changing between authentication and apply. **Accepted only if no replacement code runs unauthenticated.** |
| **W3, the resources** | Builds from the documented directories on gremlin and CI, macOS untouched; all three PEs inspected; a resource change triggers a rebuild. |

## Order

1. The icon (`scripts/build-windows-icons.ps1`, option B) and W3.
2. W1 and W2.
3. Rust: the procedure moved into the library, identity, `managed`, the
   stop event, the clock lock and the `unresolved` start, the preflight,
   the daemon's cleanup, the CLI's fence, the resources; the PowerShell
   installer and the timekeeper's clock lock. With tests.
4. The window app.
5. The release script; a signed test build; the gates.
6. The feed (Rachel's folder), the first release; `INSTALL.txt` and the README's
   Windows section rewritten.

## What stays on disk

Uninstalling removes the two tasks, the daemon's copy and Velopack's
directory (the copy stays if the uninstall hook was cut short and the
daemon cleaned up after itself). It leaves what a CLI install shares, as `ak820 uninstall` does:
`ak820-agent.log`, `ak820-agent.status`, `ak820-health.csv`, the clock's
calibration cache (`%USERPROFILE%\.ak820ctl-cap`, `cache.rs:305`) and an
old CLI's binaries in `%LOCALAPPDATA%\ak820pro\bin`. INSTALL.txt lists them.

## Open

- **O2, the signing credentials:** Blaze Viewer's `.env.release` read in
  place for the Azure values, or copied here; the Ed25519 key is new.
  Needed for W2, not for W1 or W3.

## JD's steps

- O2.
- The Ed25519 update key (`release-windows.ps1 -NewUpdateKey`; the private
  half into `.env.release` and the password manager, the public half
  committed).
- The three Azure secrets in GitHub, and `SIGNING_REQUIRED` once they work.
- Windows Sandbox on gremlin, or a yes for another clean VM.
