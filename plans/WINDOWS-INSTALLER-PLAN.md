# AK820 Agent for Windows: a signed installer and a window (2026-12-07)

**Status:** revision 3, after codex's review (NOT READY: two P0s, eight P1s)
and its verify of revision 2 (NOT READY: six resolved, eight partly, one new
P0), every finding taken
([`review-codex-windows-installer-2026-12-07.md`](review-codex-windows-installer-2026-12-07.md)).
Revision 3 simplifies more than it adds: the legacy Python agents and
`ak820ctl` leave the protocol (detected and refused, not half-joined), the
clock has one lock, the weekly update check is its own scheduled task, and
the lifecycle hands off through a persisted record instead of a held lock.
Nothing built. The Windows half of [`MAC-APP-PLAN.md`](MAC-APP-PLAN.md)
(Hutch's, on Buzz), built on gremlin by Warren. Windows sources go in
`ak820-agent/windows-app/` and `ak820-agent/packaging/windows/`; shared Rust
only after a word with Hutch (below, "Shared seams"). The template is Blaze
Viewer's Windows release (`../blazeviewer/scripts/release-windows.ps1`, the
`mod win` of `../blazeviewer/crates/pb-app/src/update.rs`).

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
  admin, built-in updates. It matches the Mac's Sparkle.
- **A window, no tray icon** (JD, 12-07), as the Mac app.
- **The icon:** the Jackrabbit bunny, white on the Mac's dark tile
  (`ak820-agent/macos-app/icons/`, the master `bunny-white.svg`; Icon
  Composer's renders in `reference/`), with Windows 11's smaller corner
  radius, a faint light rim for a dark taskbar, and the bunny larger at
  32 px and below. Candidates rendered 12-07; JD picks the radius.
- **Signing:** Azure Trusted Signing, endpoint
  `https://wus.codesigning.azure.net/`, account `jdlien-signing`, profile
  `jdlien-public-trust`, as Blaze Viewer and secrt.
- **No automatic takeover of older agents** (the Mac review's P0 1-2).
- **The daemon and the CLI keep their one dependency;** Velopack's crate
  goes in the window app only.
- **Ownership is by verified executable identity,** never by a name another
  install shares.
- **Supported participants are this release's daemon and CLI and the app.**
  The Python agents, `ak820ctl` and every CLI already shipped are legacy:
  detected and refused where they can be, and documented as "switch the
  agent off before using them" where they can't (a manual start).
- **x64 only**, as the zip today.

## What exists

- **The agent:** `ak820-agent.exe` (windows subsystem) and `ak820.exe`,
  static CRT through `ak820-agent/.cargo/config.toml`. No icon, no version
  resource. The daemon rejects unknown arguments (`daemon.rs:106`).
- **`ak820 install --clock --radio --lockchan`** copies both to
  `%LOCALAPPDATA%\ak820pro\bin` (or registers them in place with
  `--in-place`, `cli.rs:754`), registers `\ak820pro\AK820Pro-agent` with
  default security (`task.rs:228`), and waits up to 20 s for a fresh
  `started` stamp (`cli.rs:846`). `ak820 uninstall` leaves the binaries,
  log, status file and health history.
- **One daemon per machine:** it holds `Global\ak820pro-agent` and
  `Global\ak820pro-nowplaying` for its life, refusing if either exists
  (`instance.rs:34`). **Before** claiming them it creates the machine-wide
  manual-reset stop event `Global\ak820pro-agent-stop` (`daemon.rs:116`,
  `:126`), which every CLI's `install` and `uninstall` signal
  (`cli.rs:986`). Default security throughout. `process.rs` counts
  processes by image name; it opens none.
- **The clock's guards:** with `--clock` the daemon refuses to start while
  the Python timekeeper's task is registered or any `ak820ctl.exe` runs
  (`daemon.rs:138`). `ak820 clock` refuses beside the CLI's daemon or the
  Python task (`cli.rs:622`), then opens the board (`cli.rs:217`). The
  daemon's RTC operations (`agent.rs:1055`, `:1124`) take no lock; its
  resync after a failed operation is its own (`agent.rs:932`). The Python
  timekeeper runs `ak820ctl` per sync (`ak820-timekeeper.py:139`) and takes
  a clock lock on macOS only (`:302`); `ak820ctl` takes none (`ak820ctl.c:563`).
- **The status file** (Hutch's `a635bc5`): `pid`, `managed` (`app` or
  `cli`, from `Platform::managed()`, default none), `board_changed_at`,
  `clock_last_offset_ms` (the last success's residual), beside `started`,
  `updated`, `board`, `clock_last_sync`, `clock_last_line` (the last
  attempt), `lockchan_*` (unacknowledged), and the health sample with
  `health_read_at` and `health_build_token`.
- **`ak820-agent/firmware-releases.json`** (Hutch's `17c66f7`): every
  released firmware build's token and tag, v0.2.0 on, appended by
  `release-firmware.sh`, which also uploads `firmware-manifest.json`.
- **The PowerShell installer** queries tasks with errors suppressed
  (`install-agents-windows.ps1:69`), registers and starts without
  coordination (`:157`), and its `-Uninstall` only unregisters (`:97`).
- **The release:** CI creates the GitHub release with the unsigned zip and
  `sha256sums.txt` (`release.yml:31`, `:46`); `release-firmware.sh` checks
  the firmware checkout and tag, selects artifacts by name and uploads with
  `--clobber` (`:43`, `:55`, `:118`); the Mac's disk image follows from Buzz.
- **`scripts/sandbox-6b.ps1`** prints mismatches and exit codes without
  failing on them (`:74`, `:82`, `:97`).
- **On gremlin:** `vpk`, the .NET SDKs, `signtool`, ImageMagick, Blaze
  Viewer's `.env.release`; no `rc.exe` on `PATH`; no `.gitignore` rule for
  a credentials file here.

## The package and its identity

```
%LOCALAPPDATA%\AK820Agent\
  Update.exe                       Velopack's
  current\
    AK820 Agent.exe                the window app, Velopack's --mainExe
    ak820-agent.exe, ak820.exe     the Rust daemon and CLI
%LOCALAPPDATA%\ak820pro\
  app.state                        the app's record (below); written only by the app's controllers
  ak820-agent.log, .status, ak820-health.csv   as today, shared with a CLI install
```

- **The trusted root:** `SHGetKnownFolderPath(FOLDERID_LocalAppData)` plus
  `AK820Agent\current`, opened and resolved with
  `GetFinalPathNameByHandleW`. If any component from the profile down is a
  reparse point (a junction or symlink), the app refuses to operate and
  says so: an unexpected layout is not ours to guess at.
- **A process is ours** when it can be opened with
  `PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE | PROCESS_TERMINATE`, its
  token's user SID is the current user's, and its image, opened and
  resolved the same way, is under the root on a component boundary
  (case-insensitive, after the final-path resolution, which also removes
  short names and `\\?\` forms). The same handle is used to wait and to
  terminate, so a reused pid is never touched. A process with one of our
  names that can't be opened or identified is **unknown**: the operation
  refuses, and nothing is killed on a guess.
- **`managed`:** the daemon reports `app` when its own image passes the
  same test, else `cli` (Hutch's `Platform::managed()`). No new flag.
- **The tasks,** in the root folder, not `\ak820pro` (whose ACL belongs to
  whoever created it first; W1 checks both orders, a legacy-created
  `\ak820pro` included):
  - `\AK820Agent-app-<user SID>`: the interactive user's principal, limited
    privilege, at logon, running the root's `ak820-agent.exe --clock
    --radio --lockchan` by absolute path.
  - `\AK820Agent-update-<user SID>`: weekly, running the root's
    `AK820 Agent.exe --update-check`.
  Before controlling either, the app checks its principal is the user's
  SID and its action's path is ours. One user can neither replace nor
  delete another's (W1).
- **The managed daemon's stop event** is per generation:
  `Global\ak820pro-agent-stop-<user SID>-<pid>`, created by the daemon
  **after** it has claimed its instance mutexes, with a DACL for the user
  and SYSTEM. A name that already exists is refused and logged (nothing
  legitimate can have made it). Controllers only ever `OpenEventW` it, for
  a verified process's pid, so they never create a persistent endpoint. A
  `cli` daemon keeps today's shared event, for the CLIs already shipped.
- **What an old CLI does to the app's daemon:** its `install` and
  `uninstall` signal the shared event, which the app's daemon doesn't
  have, and act on `AK820Pro-agent` by name; its `install` then times out
  waiting for the instance mutexes the app's daemon holds (`cli.rs:788`,
  `:884`) and puts its previous state back. Tested in W1, documented in
  INSTALL.txt.

## The lifecycle

**The record,** `app.state`: the wanted state (on or off) and, while an
operation runs, its record: kind (on, off, update, uninstall), phase, the
previous wanted state, the task's previous enabled state and registration,
the start time and an id. Written atomically (a temporary file, then
`MoveFileExW` with replace) and only under the lifecycle mutex. The daemon
never writes it; the managed daemon reads it once at startup and exits
quietly if an operation younger than 10 min is in progress, which fences
any start, by the task or by hand, during maintenance.

**The locks,** in this order, and never waited on while holding a later
one:

1. The per-user single-instance mutex, taken **without waiting** by the
   window and by `--update-check` (a second launch activates the window and
   exits). Hooks don't take it.
2. The per-user lifecycle mutex `Global\ak820pro-lifecycle-<user SID>`, the
   user's DACL, waited for at most 2 s and held only for short critical
   sections (read and write the record, enable, disable, register or delete
   a task), **never** while waiting for a process.

**One operation, one monotonic deadline** (20 s for a hook until W1 finds
Velopack's real timeout; longer for the window), each step given what
remains:

1. **Begin** (under the lifecycle mutex): refuse if another operation's
   record is younger than 10 min; write the record with the previous state;
   disable our task. Release.
2. **Stop ours:** signal the generation's event and wait on the process
   handle (up to 6 s); else end the task (3 s); else terminate through the
   verified handle (2 s). Confirm the exit.
3. **Check `current\`:** nothing of ours runs there. A running `ak820.exe`
   is waited for within the budget, never killed; an unknown process
   refuses.
4. **Act:** register, delete, or hand over the update.
5. **Commit** (under the lifecycle mutex): the final state, the record
   cleared.

Task Scheduler calls run on a worker thread joined against the remaining
time. **On overrun or failure**, the step stops, the record stays, and
recovery is by phase: before Act, put back the previous task state and
wanted state and start the daemon again only if it ran before; after a
failed update, the old version is still in place, so the same. **An
unverified replacement is never started.** A record left behind (a crash,
a hook killed by its timeout) is recovered the same way by the next
controller to start, once it is older than 10 min or its operation's
process is gone.

**The update handoff:** the window (or `--update-check`) downloads,
**authenticates the package** (below), runs Begin, Stop and Check with the
record's kind `update`, phase `handoff`, then launches `Update.exe` to apply
and exits, holding nothing. The new version's `--veloapp-updated` hook
takes the lifecycle mutex (free), finds the record, verifies the new
executables again, restores the wanted state (starting the task only if it
was on), and clears the record. If `Update.exe` fails, the old version
stays and the stale record is recovered as above.

**Velopack's hooks,** matched first in `main()`, before Velopack's startup
and the single-instance mutex, idempotent:

- `--veloapp-install`: write the record off; register the update task.
  Nothing starts before the owner switches it on.
- `--veloapp-updated`: as above.
- `--veloapp-uninstall`: an operation of kind `uninstall` (the same steps,
  the same checks of `current\`), then delete both tasks and `app.state`.
  It logs its outcome and exits 0 even on overrun, since Velopack goes on
  regardless (W1 records what Velopack then does with a running process).
- `--veloapp-obsolete`: nothing.

## The window

Plain Win32 on the `windows` crate: one fixed-size window, the system font.
Each line says what it knows and how fresh:

- **The service:** our task registered and enabled, its state; **the
  daemon alive** when the status file's `pid` is a process of ours (by the
  identity test), its `started` is no older than our last start, and
  `updated` is within a minute. **On/Off** runs the lifecycle.
- **The keyboard:** on USB now (`board`), the last route media took and
  when.
- **The firmware:** the release, from `firmware-releases.json` compiled
  into the app, only when `board=present` and `health_read_at >=
  board_changed_at` (Hutch's rule, the Mac's `currentBuildToken`) and the
  sample is under 10 min old. Otherwise "not known", with why: no board on
  USB, a stale reading, firmware too old to report a token, a token not in
  the table (newer than this app, or a development build).
- **Bluetooth:** "frames sent", unacknowledged by design.
- **The clock:** the last success's time (`clock_last_sync`) and offset
  (`clock_last_offset_ms`); the last attempt's line, labelled as one.
- **Health:** the sample's stalls over 25 ms and consecutive watchdog
  resets as the sample says; "not known" when stale.
- **Open log**, **Check for updates**.
- **First run:** no keyboard with this firmware in sight gets its own
  screen first, linking the README.
- **Legacy agents,** checked live and registered: the CLI's
  `\ak820pro\AK820Pro-agent`, the Python tasks, a daemon not ours (the
  held `Global\ak820pro-agent` with no process of ours), a held
  `Global\ak820pro-nowplaying` with no daemon, an `ak820ctl.exe` or a
  timekeeper process. Any keeps the switch off and shows
  `"%LOCALAPPDATA%\ak820pro\bin\ak820.exe" uninstall` and
  `powershell -File <repo>\hostagent\install-agents-windows.ps1 -Uninstall`.

## The clock

The hazard is a foreign reply inside a transaction (CLAUDE.md: Windows
delivers every HID input report to every open handle). Supported
participants serialise on one lock; legacy ones are kept out.

- **The lock,** `Global\ak820pro-clock-txn`: opened or created not-owned,
  with a DACL giving the creator full access and Authenticated Users
  `SYNCHRONIZE | MUTEX_MODIFY_STATE`, so the participants of any account
  can take it; a local user who holds it forever delays syncs and is
  reported, not obeyed. Taken with `WaitForSingleObject` (2 s for the
  daemon, which skips that sync and logs on timeout; 5 s for `ak820 clock`,
  which refuses), released with `ReleaseMutex` on the taking thread, the
  handle kept for the process's life.
- **Held** across the whole measure, SET and verify of a sync and around
  every separate RTC read (`agent.rs:1055`, `:1124`) by the daemon, and
  around `ak820 clock`'s transaction.
- **`WAIT_ABANDONED`** gives the lock but proves nothing about the board:
  the taker drains its handle's pending input and does the daemon's
  failed-operation resync (`agent.rs:932`) before any RTC I/O, and logs the
  abandonment.
- **`ak820 clock`** also still refuses beside a running daemon of any
  version (the held `Global\ak820pro-agent`, access denied included) and
  beside the Python timekeeper's task, failing closed on a scheduler
  error, unless `--anyway`.
- **Legacy, kept out:** the Python timekeeper and `ak820ctl` join nothing
  on Windows. The daemon's startup refusals stay (`daemon.rs:138`); the
  window refuses to switch on beside them; the PowerShell installer
  refuses beside the app. A manual start of either beside a running agent
  is unsupported, and INSTALL.txt says so. The Python's macOS lock is
  unchanged.

## The PowerShell installer

`hostagent/install-agents-windows.ps1` takes the same per-user lifecycle
mutex (`[System.Threading.Mutex]`) around its checks and changes, and:

- **refuses** while an app install exists (`%LOCALAPPDATA%\AK820Agent\`, an
  `AK820Agent-app-*` task of the user's, or a live daemon), rechecked under
  the mutex; a scheduler error refuses (no more suppressed errors), and a
  missing task is told apart from a failed query;
- **`-Uninstall`:** disables the Python tasks first, then stops the
  timekeeper and now-playing processes identified by their command lines
  (`Win32_Process`, the user's own), and their `ak820ctl.exe` children by
  parent process id, confirms them gone, then unregisters.

## Changes to the Rust agent

Windows-only, under `src/platform/windows/` and `src/bin/`, unless listed
in "Shared seams":

1. `Platform::managed()` on Windows by the identity test; the managed
   daemon's per-generation stop event, created after the instance mutexes;
   a `cli` daemon unchanged.
2. The identity test (trusted root, final paths, token SID, handles).
3. The clock lock, its abandonment handling, and `ak820 clock`'s refusals.
4. The CLI's fence: `install` (`--in-place` included) refuses when its own
   image is under an app root, and while the user's `AK820Agent-app-*` task
   is registered or a managed daemon runs; `uninstall` acts on
   `AK820Pro-agent` only; `ak820 status` lists the app's tasks.
5. The icon and version resources in all three executables (`build.rs`,
   the Windows SDK's `rc.exe`; a development build without it warns, a
   release refuses a binary without them).

## Shared seams

The clock lock wraps operations in the shared loop, so it needs a
`Platform` method (a guard, no-op by default) called from `src/agent.rs`
around each RTC operation: agreed with Hutch before it's written. The
status keys are Hutch's (`a635bc5`). Nothing else in the shared code
changes; the weekly check needs no daemon seam (its own task).

## Updates

- **`UpdateManager`** in the app, from a flat HTTPS directory
  (`releases.win.json`, the `.nupkg` packages); an `http:` feed or a
  redirect to another host is refused. The crate pinned exactly (`=0.0.70`,
  Blaze Viewer's, unless W2 finds a reason). Only newer versions are
  offered; a malformed feed means no update, logged.
- **Authentication before any replacement code runs.** After the download
  and before the handoff, the running (trusted) app opens the downloaded
  package itself: the package id is `AK820Agent` and its version the one
  offered and newer than its own; every executable in it passes
  `WinVerifyTrust` with a timestamp, and its signer is JD's identity by the
  certificate's subject, not its thumbprint (Trusted Signing's certificates
  are short-lived and rotate). Anything else stops the update and says why.
  The new daemon's check in `--veloapp-updated` is a second layer, not the
  authentication. W2's acceptance: replacement code never runs unless the
  old app authenticated it, whatever Velopack itself checks.
- **Asking first,** as Sparkle: the window shows the version and its notes
  and installs on a click.
- **Checks while the window is closed:** `\AK820Agent-update-<SID>` runs
  `--update-check` weekly. It takes the single-instance mutex (or exits),
  exits at once if an operation's record is open, checks with a 30 s
  timeout, shows its prompt only for an update (installing on a click, as
  the window does), and exits on a decline, on its window's close, or when
  there's nothing new. Task Scheduler keeps the cadence, so nothing is
  written between checks, and the daemon has no part in it (the Mac's
  daemon opens its app instead; a scheduled task is Windows' own way, and
  keeps the check off the daemon's process tree).
- **Continuity:** the feed URL compiled into an install must keep
  answering; moving it takes a release that knows both, published while
  the old one serves. Old packages stay on the feed, and nothing a feed
  references is deleted. O1 is settled before the first install ships.
- **The firmware guard** is the Mac's: the table compiled in, the online
  `firmware-manifest.json` for firmware newer than the app; unknown, stale
  or wireless-only says so and the owner chooses. A warning, never a lock.

## The release

`scripts/release-windows.ps1`, after Blaze Viewer's, run on gremlin. Every
native tool's exit code is checked; any failure stops the run before
anything is uploaded.

- **Two modes.** `-Dev` may be unsigned, writes only to `dist\dev\`, and
  cannot upload. A release requires signing and verification.
- **Credentials** (O2): `.env.release` at the root, its `.gitignore` rule
  added and checked with `git check-ignore` before any credential exists;
  parsed as `KEY=VALUE` data, passed to `vpk` by environment only, never on
  a command line or in a log, never staged or uploaded.
- **Provenance:** `HEAD` is the tag; `git status --porcelain` empty for the
  whole repository (untracked included); both `Cargo.lock` files
  committed and unchanged after `cargo metadata`; `--locked` builds; the
  tag, the agent's and the app's versions agree.

Steps:

1. Preflight as above.
2. `cargo test`; `cargo build --release --locked` for the agent and for the
   app, each from its own directory (the app's own `Cargo.lock` and
   `.cargo/config.toml` for the static CRT).
3. All three PEs: x64, the right subsystem, the icon and version resources,
   no `vcruntime` import.
4. `vpk pack` (`--packId AK820Agent`, `--mainExe "AK820 Agent.exe"`,
   `--icon`, `--azureTrustedSignFile`; no `--framework`).
5. The signing inventory: `signtool verify /pa` with a timestamp and the
   expected subject on `Setup.exe`, `Update.exe` and every executable in
   every package; a missing or unsigned one stops the release.
6. `sha256sums-windows-installer.txt` over the final bytes.
7. Upload, refusing to replace any published file with different bytes
   under the same version.
8. The feed last: the packages first, each fetched back and its hash
   checked; then `releases.win.json`.

**The order with the rest:** CI creates the release with the zip and its
sums. Once JD has added the Azure secrets, a repository variable
(`SIGNING_REQUIRED`) makes a tag build sign the zip's two executables
between the build and the zip, take the sums after signing, and fail
without the secrets; until then the zip ships unsigned and its notes say
so. Then `release-firmware.sh` (Hutch's): asked of Hutch, that it checks
the parent checkout is clean, validates each chosen build's `.json`
(`bin_sha256` against the file uploaded, `dirty` false, `git_head` the
pin, the flavour) before writing the manifest, and stops replacing
published bytes with `--clobber`. Then Windows, as above; the Mac's disk
image from Buzz in its own time. If O1 is the Pages site, a deploy that
keeps the Sparkle feed.

## The gates

- **A clean Windows, two modes,** `sandbox-6b.ps1` reworked into `-Zip` and
  `-Setup`, every check failing the run: the hashes, every exit code, a
  heartbeat that advances, the task's principal and path, an uninstall
  with nothing left running and both tasks gone. Logon and reboot in a VM
  that survives them.
- **SmartScreen:** the signed `Setup.exe` downloaded with a browser on a
  clean standard-user machine; what it shows, recorded.
- **Gremlin with the keyboard:** USB, Bluetooth and the dongle, every
  window line against `ak820 status`.
- **The update path:** an older build offered the newer and installed with
  the agent on (the new daemon's version and pid, the task kept), an agent
  left off staying off, a declined update, a tampered or foreign-signed
  package refused before it runs.
- **Gremlin's own migration:** `ak820 uninstall`, then the app on.

## Spikes, before the window is built

| Spike | What settles it |
|---|---|
| **W1, the lifecycle** | A minimal signed package of the real daemon and a stub app. Each hook's arguments, path, version, timing, timeout and what a non-zero exit or an overrun does; when `current\` is usable after an update; what Velopack does with a process still running at uninstall. With the daemon on and off and `ak820.exe` running from `current\`; a window and an `--update-check` at once; a start during maintenance; a failed apply; a killed hook and the record's recovery; a reinstall. Tasks: root-folder creation by two standard users in both orders, beside a legacy-created `\ak820pro`; the descriptors and principals recorded; neither user able to replace or delete the other's. The stop event: precreated, already signalled, wrong object type, access denied. An old CLI's `install` and `uninstall` beside the app's daemon. Checked by the processes actually gone and fresh status, not the APIs' return codes. |
| **W2, trust** | The first signed `Setup.exe` through a browser on a clean standard-user machine: SmartScreen and UAC as seen; the signatures on everything. What Velopack itself checks, then the app's own check against altered feed and package bytes, another product id, another signer, an expired or rotated certificate, an older version, a redirect, a cut download, on the real apply path. **Accepted only if no replacement code runs unauthenticated.** |
| **W3, the resources** | Builds from the documented directories on gremlin and CI, macOS untouched; all three PEs inspected; a resource change triggers a rebuild. |

## Order

1. The icon (`scripts/build-windows-icons.ps1`; JD's radius) and W3.
2. W1 and W2.
3. Rust: the identity test, `managed`, the stop event, the clock lock (the
   seam agreed with Hutch), the CLI's fence, the resources; the PowerShell
   installer. With tests.
4. The window app and the lifecycle.
5. The release script; a signed test build; the gates.
6. The feed (O1), the first release; `INSTALL.txt` and the README's
   Windows section rewritten.

## What stays on disk

Uninstalling the app removes its two tasks, `app.state` and Velopack's
directory. It leaves what a CLI install shares, as `ak820 uninstall` does:
`ak820-agent.log`, `ak820-agent.status`, `ak820-health.csv`, the clock's
calibration cache (`%USERPROFILE%\.ak820ctl-cap`, `cache.rs:305`) and an old
CLI's binaries in `%LOCALAPPDATA%\ak820pro\bin`. INSTALL.txt lists them.

## Open

- **O1, the update feed's host:** the project's GitHub Pages site beside
  the Sparkle feed, or a server JD owns, as Blaze Viewer's. Either must
  keep answering for every install that knows it.
- **O2, the signing credentials:** Blaze Viewer's `.env.release` read in
  place, or the three values copied into this repository's.

## JD's steps

- O1 and O2; the icon's radius.
- The three Azure secrets in this repository's GitHub settings, and the
  `SIGNING_REQUIRED` variable once they work.
- Windows Sandbox on gremlin, or a yes for another clean VM.
