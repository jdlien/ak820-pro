# AK820 Agent for Windows: a signed installer and a window (2026-12-07)

**Status:** revision 4, after codex's review and two verifies (revision 1
NOT READY; revision 2 NOT READY with a new P0; revision 3 NOT READY on nine
narrower findings, N1-N9), every finding taken
([`review-codex-windows-installer-2026-12-07.md`](review-codex-windows-installer-2026-12-07.md)).
Nothing built. The Windows half of [`MAC-APP-PLAN.md`](MAC-APP-PLAN.md)
(Hutch's, on Buzz), built on gremlin by Warren. Windows sources go in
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
  admin, built-in updates. Full packages only (`vpk pack --delta None`):
  about a megabyte each, and nothing is reconstructed on the client.
- **A window, no tray icon** (JD, 12-07), as the Mac app.
- **The icon:** the Jackrabbit bunny, white on the Mac's dark tile, with
  Windows 11's smaller corner radius, a faint light rim for a dark taskbar,
  and the bunny larger at 32 px and below. Candidates rendered 12-07; JD
  picks the radius.
- **Signing:** Azure Trusted Signing (endpoint
  `https://wus.codesigning.azure.net/`, account `jdlien-signing`, profile
  `jdlien-public-trust`) for every executable; and an Ed25519 key of JD's,
  as the Mac's Sparkle key, for the update manifest (below).
- **No automatic takeover of older agents** (the Mac review's P0 1-2).
- **The daemon and the CLI keep their one dependency;** Velopack's crate
  and the manifest's signature check go in the window app only.
- **Ownership is by verified executable identity,** never by a name another
  install shares.
- **Supported participants:** this release's daemon, CLI and app, and the
  Python timekeeper as revised here (it announces itself; it never shares
  a transaction). Every CLI already shipped, an unrevised timekeeper and a
  hand-run `ak820ctl` are legacy: detected and refused where they're
  running, and documented as "switch the agent off first" for a manual
  start.
- **The threat model** excludes a process running as the same user: it
  can already rewrite the user-writable install. Updates are defended
  against the network and the feed's host.
- **x64 only**, as the zip today.

## What exists

- **The agent:** `ak820-agent.exe` (windows subsystem) and `ak820.exe`,
  static CRT through `ak820-agent/.cargo/config.toml`. No icon, no version
  resource. The daemon rejects unknown arguments (`daemon.rs:106`).
- **`ak820 install`** copies both to `%LOCALAPPDATA%\ak820pro\bin` (or
  registers in place, `--in-place`, `cli.rs:754`), registers
  `\ak820pro\AK820Pro-agent` with default security (`task.rs:228`) at logon
  with 999 one-minute restarts (`task.rs:157`), and waits up to 20 s for a
  fresh `started` (`cli.rs:846`). A failure after it has stopped the old
  daemon propagates by `?` without restoring it (`cli.rs:788`).
  `ak820 uninstall` leaves the binaries, log, status file and history.
- **One daemon per machine:** it holds `Global\ak820pro-agent` and
  `Global\ak820pro-nowplaying` for its life (`instance.rs:34`, by
  `CreateMutexW`, refusing an existing name). Before claiming them it
  creates the machine-wide manual-reset stop event
  `Global\ak820pro-agent-stop` (`daemon.rs:116`, `:126`), which every CLI's
  `install` and `uninstall` signal (`cli.rs:986`). `process.rs` counts
  processes by image name; it opens none.
- **The clock:** with `--clock` the daemon refuses to start while the
  timekeeper's task is registered or any `ak820ctl.exe` runs
  (`daemon.rs:138`); `ak820 clock` refuses beside the CLI's daemon or the
  timekeeper's task (`cli.rs:622`). A sync is up to eight requests, each
  with its own budget (`transaction.rs:340`). A command that timed out is
  still answered later by the board, so a later transaction can take the
  stale reply (`exchange.rs:124`); the daemon's resync after its own
  failure (`agent.rs:932`, `:953`, `RESYNC_SETTLE` 250 ms) knows nothing of
  another process's. The timekeeper runs `ak820ctl` per sync
  (`ak820-timekeeper.py:139`) and locks only on macOS (`:302`); `ak820ctl`
  takes no lock (`ak820ctl.c:563`).
- **The status file** (Hutch's `a635bc5`): `pid`, `managed`
  (`Platform::managed()`), `board_changed_at`, `clock_last_offset_ms`,
  beside `started`, `updated`, `board`, `clock_last_sync`,
  `clock_last_line`, `lockchan_*`, `health_read_at`,
  `health_build_token`.
- **`ak820-agent/firmware-releases.json`** (Hutch's `17c66f7`): every
  released firmware build's token and tag, v0.2.0 on.
- **`release-firmware.sh`** (Hutch's, `ed9a6d9`): requires a clean parent
  checkout, validates each chosen build's record against the staged file
  (hash, `dirty` false, the pin, flavour, token), refuses to replace a
  published asset with different bytes, writes and uploads
  `firmware-manifest.json`, and **appends the release's rows to
  `firmware-releases.json` after the upload**, asking for a commit.
- **The PowerShell installer** queries tasks with errors suppressed
  (`install-agents-windows.ps1:69`), registers without coordination
  (`:157`), and its `-Uninstall` only unregisters (`:97`).
- **The release:** CI creates the release with the unsigned zip and its
  sums (`release.yml:31`, `:46`). The Mac's feed is `site/appcast.xml`, read
  from the repository (`raw.githubusercontent.com`, `7002138`).
- **`scripts/sandbox-6b.ps1`** prints mismatches and exit codes without
  failing on them.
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
  app.state                        the app's state machine (below)
  ak820-agent.log, .status, ak820-health.csv   as today, shared with a CLI install
```

- **Final paths, one form.** A path is resolved by opening it and calling
  `GetFinalPathNameByHandleW(FILE_NAME_NORMALIZED | VOLUME_NAME_DOS)`; the
  result's `\\?\` prefix is stripped, a `\\?\UNC\` result (a network
  profile) is refused, and two paths are compared component by component,
  case-insensitively (`CompareStringOrdinal`, ignore case).
- **The trusted root:** `SHGetKnownFolderPath(FOLDERID_LocalAppData)` plus
  `AK820Agent\current`, in that form. If any component from the profile
  down is a reparse point, the app refuses to operate and says so (W1
  confirms Velopack's own layout has none).
- **A process is ours** when it opens with
  `PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE | PROCESS_TERMINATE`, its
  token's user SID is the current user's, and its image's final path is
  under the root. That handle, with the process's creation time, is the
  identity used to wait and to terminate: a reused pid is never touched.
  A process with one of our names that can't be opened or identified is
  **unknown**, and unknown refuses; nothing is killed on a guess.
- **`managed`:** the daemon reports `app` when its own image is under the
  root, `cli` when it is provably not, and **refuses to start** if it
  can't establish which (never a fallback `cli`).
- **The tasks,** in the root folder (whose creation rights don't depend on
  who made `\ak820pro`; W1 checks both creation orders):
  - `\AK820Agent-app-<user SID>`: the interactive user, a limited token,
    at logon, the root's `ak820-agent.exe --clock --radio --lockchan` by
    absolute path, restarted on failure as today's task is.
  - `\AK820Agent-update-<user SID>`: the interactive user, a limited
    token, **weekly** (a fixed day and hour), run as soon as possible after
    a missed start, allowed on battery, a new instance ignored while one
    runs, **no execution time limit** (a consenting owner's install is
    never cut off; the app's own timeouts bound a check), no logon trigger
    and no restarts. It runs `AK820 Agent.exe --update-check`.
  Before controlling either, the app checks its principal is the user's
  SID and its action's path is ours. One user can neither replace nor
  delete another's (W1).
- **The managed daemon's stop event** is per generation,
  `Global\ak820pro-agent-stop-<user SID>-<pid>`, created after the instance
  mutexes, with a DACL for the user and SYSTEM; an existing name is
  refused. Controllers only open it, for a verified process. A `cli`
  daemon keeps today's shared event, for the CLIs already shipped.
- **An old CLI beside the app's daemon:** its `install` and `uninstall`
  signal the shared event, which the app's daemon doesn't have, and act
  on `AK820Pro-agent` by name. Its `install` can stop a registered
  `AK820Pro-agent` and then fail on the app's instance mutexes without
  putting it back (`cli.rs:788`): that task is left stopped. That is the
  promise: isolation, not rollback. W1 runs both cases (an
  `AK820Pro-agent` registered beforehand, and not).

## The lifecycle

**`app.state`** is a state machine, written atomically (a temporary file,
then `MoveFileExW` with replace) and only under the lifecycle mutex. It
holds:

- **The steady state:** `wanted` (on or off), and `eligible` (whether a
  managed daemon may run now).
- **An open operation,** when there is one: its kind (on, off, update,
  uninstall), its phase, the previous `wanted`, the task's previous
  registration and enabled state, **whether the daemon was running**, the
  installed version observed at the start, and the identities of the
  processes carrying it (the controller's pid and creation time, then the
  updater's once handed over), with the start time and an id.

**The managed daemon's startup rule:** it starts only if `app.state` reads,
parses, says `eligible`, and has no open operation. Missing, malformed,
`wanted` off, not eligible, or an open operation: it exits quietly, logging
why. That fences every start, by the task or by hand.

**Ending an operation is proven, never timed.** An open operation belongs
to its recorded processes; another controller may recover it only once
every recorded process is gone (by its handle or by pid and creation
time). Age only prompts a look: an operation over 10 min old with its
processes alive is reported in the window, not overridden.

**The locks,** in this order, never waited on while holding a later one:

1. The per-user single-instance mutex, taken **without waiting** by the
   window and `--update-check` (a second launch activates the window and
   exits). Hooks don't take it.
2. The per-user lifecycle mutex `Global\ak820pro-lifecycle-<user SID>`, the
   user's DACL, waited for at most 2 s, held only for short critical
   sections (read and write `app.state`; register, enable, disable or
   delete a task), **never** while waiting for a process.

**One operation, one monotonic deadline** (20 s for a hook until W1 finds
Velopack's real timeout):

1. **Begin** (locked): recover or refuse any open operation as above; write
   the operation with the previous state; set `eligible` false; disable our
   task. Release.
2. **Close the others:** other app processes of ours (a window, an update
   check), asked to exit by their single-instance window message, then
   waited for; the executing controller excluded by its own identity.
3. **Stop the daemon:** signal its generation's event, wait on its handle
   (6 s); else end the task (3 s); else terminate through the verified
   handle (2 s). Confirm the exit.
4. **Check `current\`:** nothing of ours runs there but the controller. A
   running `ak820.exe` is waited for within the budget; then an update or
   an off **refuses** (the old version stays, the owner is told to close
   the command), and an **uninstall terminates it** through its verified
   handle, since the owner is removing it. An unknown process refuses.
5. **Act:** register, delete, or hand over the update.
6. **Commit** (locked): `wanted`, the task's final state, `eligible`
   true only if `wanted` is on, the operation cleared. **Then**, unlocked,
   start the task if it should run; nothing waits for the daemon's
   heartbeat while holding a lock.

**Task Scheduler's calls are never abandoned:** each runs to completion,
however long. If the deadline passes during one, the controller stays
alive until it returns and only then stops, leaving the operation open. A
hook killed by Velopack's timeout leaves its operation open too. Recovery
then **reconciles by observation**: it reads each task's actual
registration, enabled state, principal and action, and the processes
actually running, and converges them on the recorded previous state (or
the operation's target, where its phase shows the act was complete). An
unverified replacement is never started, and a version observed to differ
from the record is checked before anything starts.

**The update handoff:** the window or `--update-check` downloads and
**authenticates** the package (below), runs Begin through Check, records
`Update.exe` as the operation's next process, launches it, and exits
holding nothing. The new version's `--veloapp-updated` hook, with the
lifecycle mutex now free, finds the operation, verifies the installed
executables against the authenticated manifest, commits `eligible` and the
previous `wanted`, and then starts the task if it was on. A failed apply
leaves the operation open with `Update.exe` gone: recovery observes which
version is actually installed (W1 establishes what Velopack leaves) and
converges.

**Velopack's hooks,** matched first in `main()`, before Velopack's startup
and the single-instance mutex, idempotent:

- `--veloapp-install`: `app.state` with `wanted` off and not eligible; the
  update task registered. Nothing starts before the owner switches it on.
- `--veloapp-updated`: as above.
- `--veloapp-uninstall`: an `uninstall` operation (steps 1-4 with the
  uninstall rules), then both tasks and `app.state` deleted. It exits 0
  even on overrun, since Velopack goes on regardless; the W1 gate is that
  an uninstall, a window open and a CLI running included, ends with no
  process of the app running and both tasks gone.
- `--veloapp-obsolete`: nothing.

## The window

Plain Win32 on the `windows` crate: one fixed-size window, the system font.
Each line says what it knows and how fresh:

- **The service:** our task registered and enabled, its state; **the
  daemon alive** when the status file's `pid` is a process of ours, its
  `started` is no older than our last start, and `updated` is within a
  minute. **On/Off** runs the lifecycle. An open operation shows as such,
  with its processes.
- **The keyboard:** on USB now (`board`), the last route media took and
  when.
- **The firmware:** the release, from `firmware-releases.json` compiled in,
  only when `board=present`, `health_read_at >= board_changed_at` (Hutch's
  rule, the Mac's `currentBuildToken`) and the sample is under 10 min old;
  otherwise "not known" and why.
- **Bluetooth:** "frames sent", unacknowledged by design.
- **The clock:** the last success's time and offset
  (`clock_last_offset_ms`); the last attempt's line, labelled as one.
- **Health:** the sample's stalls and watchdog resets as it says; "not
  known" when stale.
- **Open log**, **Check for updates**.
- **First run:** no keyboard with this firmware in sight gets its own
  screen first.
- **Legacy agents:** the shared preflight below; any finding keeps the
  switch off and shows `"%LOCALAPPDATA%\ak820pro\bin\ak820.exe" uninstall`
  and `powershell -File <repo>\hostagent\install-agents-windows.ps1 -Uninstall`.

## The clock

The hazards: a second learner, a foreign reply inside a transaction, and a
late reply to a command another participant gave up on.

- **The owner lock,** `Global\ak820pro-clock-owner`, held for life by a
  daemon with `--clock` and by the revised Python timekeeper on Windows.
  Taken with `CreateMutexW` as owner; an existing name, or access denied
  (another user's), **refuses**: the daemon won't start with `--clock` and
  the timekeeper exits saying who owns the clock. Neither waits on Windows
  (the timekeeper's macOS lock is Hutch's and unchanged). It's also the
  timekeeper's announcement: the preflight sees it across users, and its
  creation is atomic, so a daemon and a timekeeper starting together can't
  both win.
- **The transaction lock,** `Global\ak820pro-clock-txn`, for the
  participants that share the board between owners' syncs: the daemon and
  `ak820 clock`. Opened first with `OpenMutexW(SYNCHRONIZE |
  MUTEX_MODIFY_STATE)`; if absent, created not-owned with a DACL giving its
  creator full access and Authenticated Users `SYNCHRONIZE |
  MUTEX_MODIFY_STATE`; a create race is resolved by opening again. Taken
  with `WaitForSingleObject` (2 s for the daemon, which skips that sync
  and logs; 5 s for `ak820 clock`, which refuses), released by
  `ReleaseMutex` on the taking thread. These are acquisition limits, not
  transaction limits. Held across a sync's measure, SET and verify and
  around every separate RTC read. A timeout, access denied, a wrong object
  type or a failed wait means **no RTC I/O**; `--anyway` never bypasses it.
- **Every acquisition starts clean.** Whoever last held the lock may have
  given up on a command the board will still answer, released normally,
  died, or let the mutex vanish with its last handle. So each holder,
  before its first RTC command, drains its handle's pending input, waits
  `RESYNC_SETTLE` (250 ms), and drains again; input still arriving after
  that refuses the transaction. `WAIT_ABANDONED` is logged and treated the
  same way.
- **`ak820 clock`** refuses while the owner lock is held (any owner, any
  account) and on any legacy preflight finding, failing closed; `--anyway`
  covers only the owner lock, never the transaction lock or the preflight.
- **The Python timekeeper's children:** `ak820ctl` runs only under a
  timekeeper holding the owner lock, so no supported participant shares the
  board with it. An orphaned `ak820ctl.exe` is caught by the preflight.

## The legacy preflight

One fail-closed check, in the Rust agent, used by the daemon's startup, the
window's switch-on and its recovery, and `ak820 clock`:

- the CLI's task `\ak820pro\AK820Pro-agent` and the Python tasks (a
  scheduler error is a finding, not a pass);
- `Global\ak820pro-agent` held by a daemon not ours, and
  `Global\ak820pro-nowplaying` held with no daemon;
- the owner lock held by anyone but this daemon (a running timekeeper, of
  any account);
- any `ak820ctl.exe` process. Its ancestry is not used to excuse it: an
  orphan whose parent can't be proven blocks until it's gone, and is never
  killed by the agent.

An unrevised timekeeper, started by hand with no task, is invisible; that
and a hand-run `ak820ctl` beside a running agent are the documented
legacy boundary.

## The installers

- **The new CLI joins the lifecycle:** its `install` and `uninstall` take
  the user's lifecycle mutex for their checks and registrations (released
  while waiting for processes), refuse `install` (`--in-place` included)
  while an app install exists or when its own image is under an app root,
  and `uninstall` acts on `AK820Pro-agent` only. `ak820 status` lists the
  app's tasks.
- **The PowerShell installer** (`install-agents-windows.ps1`) takes the
  same mutex only around its checks and task changes, never around a wait:
  - **install refuses** while an app install exists
    (`%LOCALAPPDATA%\AK820Agent\`, an `AK820Agent-app-*` task of the
    user's, a managed daemon, or the owner lock held), rechecked under the
    mutex; a scheduler error refuses, and a missing task is told apart
    from a failed query. Across accounts, the owner lock's atomic creation
    settles a timekeeper and a daemon starting together.
  - **`-Uninstall` is always allowed** (it's the migration the window
    shows): disable the Python tasks, then outside the mutex stop the
    timekeeper and now-playing processes identified by their command
    lines (`Win32_Process`, the user's own), and their `ak820ctl.exe`
    children identified by parent pid **and** a creation time after the
    parent's, each held by handle while it's waited for and stopped;
    confirm them gone; then, under the mutex, unregister.
  - The revised timekeeper takes the owner lock on Windows (above).

## Changes to the Rust agent

Windows-only, under `src/platform/windows/` and `src/bin/`, unless in
"Shared seams":

1. The final-path and identity tests; `managed` by them, refusing when
   unknown; the per-generation stop event after the instance mutexes.
2. The owner lock, the transaction lock with its clean start, and
   `ak820 clock`'s refusals.
3. The legacy preflight.
4. The CLI's place in the lifecycle and its fence.
5. The icon and version resources in all three executables (`build.rs`,
   the Windows SDK's `rc.exe`; a development build without it warns, a
   release refuses a binary without them).

## Shared seams

- **`Platform::clock_txn()`** (Hutch's go, 12-07: "yours to write"),
  default `None`, macOS `None` (raw HID is exclusive there and its owner
  lock is the flock): a guard taken in `src/agent.rs` around each sync and
  each separate RTC read, its clean start inside the Windows guard.
  Written on Hutch's `a635bc5` and `952c518`; Hutch is told when it lands.
- **The status keys** are Hutch's (`a635bc5`); Windows' `managed` adds no
  new word (`app`, `cli`; refusal instead of a third).
- `Platform::nudge_updater` stays `None` on Windows: the weekly check is a
  task.

## Updates

- **`UpdateManager`** in the app, from a flat HTTPS directory
  (`releases.win.json`, full `.nupkg` packages); an `http:` feed or a
  redirect off the host is refused. The crate pinned exactly (`=0.0.70`,
  Blaze Viewer's, unless W2 finds a reason).
- **An authenticated manifest.** The release writes
  `releases.win.manifest.json`: the package id `AK820Agent`, the channel,
  and for each package its version, file name, size and SHA-256, plus each
  executable's name and SHA-256 inside it; signed with JD's Ed25519 key
  (`releases.win.manifest.sig`). The app carries the public key.
- **Authentication before any replacement code runs.** After the download
  and before the handoff, the running app: verifies the manifest's
  signature; requires the offered version to be in it, newer than its own,
  for this package id and channel; requires the downloaded file's size and
  hash to match; opens the package and requires its members to be exactly
  the manifest's (no extras, no duplicates, no path tricks) with matching
  hashes and its nuspec to name the same id and version; and checks every
  executable's Authenticode signature, timestamp and signer (by subject,
  since Trusted Signing's certificates rotate). Anything else stops the
  update and says why. Under the threat model a same-user process could
  change the file after this; the network and the feed's host can't.
  `--veloapp-updated` checks the installed executables against the same
  manifest before anything starts: a second layer.
- **No downgrades:** the offered version must be newer than the running
  one, by the signed manifest, whatever the feed says.
- **Asking first,** as Sparkle: the window shows the version and its notes
  and installs on a click.
- **Weekly while the window is closed:** the update task's
  `--update-check` takes the single-instance mutex (or exits), **recovers
  any recoverable operation first**, exits if one is still open, checks
  with a 30 s timeout, prompts only for an update (installing on a click
  through the same handoff), and exits on a decline, on its window's
  close, or when there's nothing new.
- **Continuity:** the feed URL compiled into an install keeps answering;
  moving it takes a release that knows both, published while the old one
  serves; nothing a feed references is deleted. O1 is settled before the
  first install ships.
- **The firmware guard** is the Mac's: the table compiled in, the online
  manifest for newer firmware; unknown, stale or wireless-only says so and
  the owner chooses. A warning, never a lock.

## The release

`scripts/release-windows.ps1`, after Blaze Viewer's, on gremlin. Every
native tool's exit code is checked; any failure stops the run before an
upload.

- **Two modes.** `-Dev` may be unsigned, writes only to `dist\dev\`, and
  cannot upload. A release requires every signature and the manifest's.
- **Credentials** (O2): `.env.release` at the root, its `.gitignore` rule
  added and checked with `git check-ignore` first; parsed as `KEY=VALUE`
  data, passed to `vpk` and the manifest signer by environment only, never
  on a command line or in a log, never staged or uploaded. The Ed25519
  private key is one of its values.
- **Provenance:** `HEAD` is the tag; `git status --porcelain` empty for the
  whole repository, untracked included; both `Cargo.lock` files committed
  and unchanged after `cargo metadata`; `--locked`; the tag and both
  crates' versions agree.

**Before the tag:** the release's firmware is built and chosen, and its
rows in `firmware-releases.json` are written, validated against the chosen
builds' records and committed, so the tag carries them (Hutch's
`release-firmware.sh` gains this as a step before tagging, and its upload
step then only checks the committed rows against the staged binaries and
writes nothing tracked; asked of Hutch). The app compiles in the table as
of the tag.

**Steps, after CI's release exists:**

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
6. The manifest, written from the final bytes and signed.
7. `sha256sums-windows-installer.txt` over the final bytes.
8. Upload, refusing to replace any published file with different bytes.
9. The feed last: the package, fetched back and hashed; the manifest and
   its signature; then `releases.win.json`.

**With the rest:** CI creates the release with the zip and its sums; once
JD has added the Azure secrets, `SIGNING_REQUIRED` makes a tag build sign
the zip's two executables before zipping, take the sums after, and fail
without the secrets (until then the zip ships unsigned and its notes say
so). The firmware's upload (Hutch's) and the Mac's disk image (Buzz) go
in their own time; the Windows steps above.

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
  build updated to the newer with the agent on (the new daemon's version
  and pid, the task kept), an agent left off staying off, a decline, and
  the W2 package attacks refused before anything runs.
- **Gremlin's own migration:** `ak820 uninstall`, then the app on.

## Spikes, before the window is built

Each case passes on a safe outcome, observed by the processes actually
running, the tasks actually registered and a fresh status file; not by an
API's return code.

| Spike | Acceptance |
|---|---|
| **W1, the lifecycle** | A minimal signed package of the real daemon and a stub app. The hooks: arguments, path, version, timing, timeout, a non-zero exit, an overrun. `current\` usable after an update; the updater as the operation's next process; an apply that fails, and the version actually left. An operation over 10 min with its processes alive is not overridden; one with them gone is recovered. A start (task or hand) during an operation, and with `app.state` missing, malformed or off, exits. A scheduler call that completes after the deadline, and a hook killed mid-call, reconciled. Uninstall with the window open and a CLI running: nothing left running. An update applied from the weekly task. The clock across a clock change and a reboot. Tasks: root-folder creation by two standard users in both orders beside a legacy `\ak820pro`; neither able to replace or delete the other's. The stop event: precreated, signalled, wrong type, denied. An old CLI's `install` and `uninstall`, with and without `AK820Pro-agent` registered. The new CLI and the PowerShell installer at once, and across two users. A clock handoff after a normal timed-out release, an abandonment and a vanished mutex: the next holder's clean start takes no stale reply. |
| **W2, trust** | The first signed `Setup.exe` through a browser on a clean standard-user machine: SmartScreen and UAC as seen; every signature. What Velopack itself checks; then the app's checks on the real apply path against: altered manifest, feed or package bytes; another package id or channel; an older JD-signed package relabelled as newer; a package mixing two releases' files; an extra or renamed member; another signer; an expired or rotated certificate; an older version; a redirect; a cut download. **Accepted only if no replacement code runs unauthenticated.** |
| **W3, the resources** | Builds from the documented directories on gremlin and CI, macOS untouched; all three PEs inspected; a resource change triggers a rebuild. |

## Order

1. The icon (`scripts/build-windows-icons.ps1`; JD's radius) and W3.
2. W1 and W2.
3. Rust: identity, `managed`, the stop event, the clock locks and the
   `clock_txn` seam, the preflight, the CLI's fence and lifecycle, the
   resources; the PowerShell installer and the timekeeper's owner lock.
   With tests.
4. The window app and the lifecycle.
5. The release script; a signed test build; the gates.
6. The feed (O1), the first release; `INSTALL.txt` and the README's
   Windows section rewritten.

## What stays on disk

Uninstalling the app removes its two tasks, `app.state` and Velopack's
directory. It leaves what a CLI install shares, as `ak820 uninstall` does:
`ak820-agent.log`, `ak820-agent.status`, `ak820-health.csv`, the clock's
calibration cache (`%USERPROFILE%\.ak820ctl-cap`, `cache.rs:305`) and an
old CLI's binaries in `%LOCALAPPDATA%\ak820pro\bin`. INSTALL.txt lists them.

## Open

- **O1, the update feed's host:** the repository read through
  `raw.githubusercontent.com`, as the Mac's `site/appcast.xml` now is (the
  packages then live in the repository, about a megabyte a release), the
  release's own assets if Velopack's feed can name absolute URLs (W2), or
  a server JD owns, as Blaze Viewer's. Whichever, it must keep answering.
- **O2, the signing credentials:** Blaze Viewer's `.env.release` read in
  place for the Azure values, or copied here; the Ed25519 key is new either
  way.

## JD's steps

- O1 and O2; the icon's radius.
- The Ed25519 update key (the release script makes it on request; its
  private half into `.env.release`, its public half committed).
- The three Azure secrets in GitHub, and `SIGNING_REQUIRED` once they work.
- Windows Sandbox on gremlin, or a yes for another clean VM.
