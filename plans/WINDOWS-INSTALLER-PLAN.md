# AK820 Agent for Windows: a signed installer and a window (2026-12-07)

**Status:** revision 5, after codex's review and three verifies, every
finding taken
([`review-codex-windows-installer-2026-12-07.md`](review-codex-windows-installer-2026-12-07.md)).
Revisions 2 to 4 built an ever finer protocol around a daemon running from
Velopack's own directory; the third verify (R1-R6) showed it still had
states it couldn't leave. **Revision 5 removes the cause instead:** the
daemon runs from its own copy, installed by the CLI's existing, audited
install procedure, so an update never touches a running daemon and every
state is repaired by switching the agent on again; and the clock has one
lock, which every supported participant takes, the diagnostic included.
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
  admin, built-in updates; full packages only (`vpk pack --delta None`,
  about a megabyte each, nothing reconstructed on the client).
- **A window, no tray icon** (JD, 12-07), as the Mac app.
- **The icon:** the Jackrabbit bunny, white on the Mac's dark tile, with
  Windows 11's smaller corner radius, a faint light rim for a dark taskbar,
  and the bunny larger at 32 px and below. Candidates rendered 12-07; JD
  picks the radius.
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

Every operation is the CLI's install or uninstall procedure, moved into the
library and given a task name and a directory (the CLI keeps calling it
with its own), under the user's **lifecycle mutex**
`Global\ak820pro-lifecycle-<user SID>` (the user's DACL). The window and
hooks hold it for the whole operation; another controller waits up to 2 s
and then shows "busy" with the holder. **Every operation is idempotent and
starts from what it observes** (the tasks actually registered, their
principals and actions, the processes actually running, the copy actually
there), never from a record, so a crash, a killed hook or a late Task
Scheduler request leaves nothing that the next operation doesn't see and
converge. A mutex left by a crashed holder comes back `WAIT_ABANDONED`,
which is safe for the same reason.

- **On** (the switch; also **Repair**): the preflight (below); verify
  `current\ak820-agent.exe`'s Authenticode signer, and its hash against
  the manifest the app authenticated for this version (kept beside the
  copy after an update; a first install from `Setup.exe` has only the
  signature); stage it beside the copy, stop a daemon of ours (its
  event, its task, then its verified handle), rename it into place,
  register the app's task, start it, wait for a fresh status. A failure
  after the stop restarts what ran before. This is the repair for every
  state the window can show: a task without a copy, a copy without a
  task, a stopped task, a daemon older than the app.
- **Off:** stop a daemon of ours, delete the app's task, leave the copy
  (Repair finds it).
- **After an update:** Velopack restarts the app. On start, if the app's
  task is registered and the copy's version (its version resource) differs
  from the app's, the app runs On. Until it does, the old daemon keeps
  running from its copy, untouched by the update. If the refresh fails, the
  window says so and offers Repair.
- **Velopack's hooks,** matched first in `main()`, before Velopack's own
  startup and the single-instance mutex:
  - `--veloapp-install`: register the update task. The agent stays off
    until the owner switches it on.
  - `--veloapp-updated`, `--veloapp-obsolete`: nothing (the restarted app
    refreshes the copy).
  - `--veloapp-uninstall`: Off, then delete the update task and the copy.
    It exits 0 regardless, since Velopack goes on; so the daemon also
    cleans up after itself (next).
- **The daemon's own cleanup:** a managed daemon checks, at start and
  hourly, that `current\AK820 Agent.exe` exists. If the app is gone, it
  deletes its own two tasks (by their SID names, verified as ours) and
  exits; its copy, which nothing runs any more, stays on disk (listed
  below). An uninstall hook killed half-way therefore ends, at the latest,
  an hour later or at the next logon, with nothing running and both tasks
  gone. (Windows only, in `daemon.rs`.)
- **Other app processes:** the window and an update check share a per-user
  single-instance mutex, taken without waiting (a second launch activates
  the window and exits). An uninstall terminates a running bundled
  diagnostic `ak820.exe` through its verified handle after a short wait;
  an update leaves it, and Velopack's apply waits for or fails on it (W1).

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

An existing name, or access denied (another account's), means another
participant: the daemon doesn't start with `--clock` (its task retries a
minute later, as today), the timekeeper exits saying who has the clock, and
`ak820 clock` refuses. On Windows `--anyway` is gone: to read the clock by
hand, switch the agent off. Its creation is atomic, so any two
participants starting together can't both proceed. It also announces a
sleeping revised timekeeper to every account.

**At the protected boundary,** after taking the lock and before any RTC
command: refuse if any `ak820ctl.exe` runs (an orphan of a dead timekeeper,
or a hand-run one; never killed by the agent), then start clean: drain,
`RESYNC_SETTLE`, drain, refusing if input is still arriving. For the daemon
that's its clock loop starting `unresolved` (a one-line change, "Shared
seams"); for `ak820 clock`, its own open. `WAIT_ABANDONED` doesn't arise
(nothing waits), and a lock whose holder died is simply free, with the
clean start covering what it left.

Legacy, outside this: an unrevised timekeeper or an older CLI's `ak820
clock`, started by hand beside a running agent. The daemon's startup
refusals stay (`daemon.rs:138`); INSTALL.txt says to switch the agent off
before using them.

## The preflight, by caller

| Caller | Refuses on |
|---|---|
| **A managed daemon's start** | the clock lock not taken (with `--clock`); an `ak820ctl.exe` after taking it; the Python timekeeper's task registered; the CLI's `\ak820pro\AK820Pro-agent` registered (another install); its own task not registered or not pointing at its own image |
| **A CLI daemon's start** | as today, plus the clock lock not taken, an `ak820ctl.exe` after it, and the user's `\AK820Agent-app-<SID>` registered (its own `AK820Pro-agent` is expected) |
| **The window's On** | the CLI's task or the Python tasks registered; `Global\ak820pro-agent` held with no daemon of ours; the clock lock held while no daemon of ours runs; `Global\ak820pro-nowplaying` held with no daemon; an `ak820ctl.exe`; a timekeeper process recognised by its command line (`ProcessCommandLineInformation`, the user's own); an `ak820.exe` running from outside our roots |
| **`ak820 clock`** | the clock lock not taken; an `ak820ctl.exe` after it; the timekeeper's task registered |

A scheduler query that fails is a finding, never a pass. Every finding is
named in the refusal.

## The installers

- **The CLI** calls the shared procedure with its own task and directory,
  under the same lifecycle mutex; its `install` (`--in-place` included)
  refuses while the user's app task is registered or a managed daemon runs;
  `uninstall` acts on `AK820Pro-agent` only. `ak820 status` lists the app's
  tasks.
- **The PowerShell installer** takes the lifecycle mutex only around its
  checks and task changes:
  - **install refuses** while an app install exists (the user's app task,
    `%LOCALAPPDATA%\AK820Agent\`, a managed daemon, or the clock lock
    held), rechecked under the mutex; a scheduler error refuses, and a
    missing task is told apart from a failed query.
  - **`-Uninstall` is always allowed** (the window's migration): disable
    the Python tasks; outside the mutex, stop the timekeeper and now-playing
    processes identified by their command lines and their `ak820ctl.exe`
    children by parent pid and a creation time after the parent's, each
    held by handle; confirm them gone; then, under the mutex, unregister.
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
4. The preflight by caller; the daemon's own cleanup.
5. The CLI's fence and its diagnostic-only mode under the app's root.
6. The icon and version resources in all three executables (`build.rs`,
   the Windows SDK's `rc.exe`; a development build without it warns, a
   release refuses a binary without them).

## Shared seams

- **`ClockLoop` starts `unresolved`** (`agent.rs:929`): the daemon's first
  clock open after start, and so after taking the clock lock, resyncs. On
  macOS it costs one 250 ms wait at the first open. One line, after a word
  with Hutch.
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
  Signing's certificates rotate). It then hands **that file** to
  `Update.exe`, rechecking its hash immediately before, with nothing
  re-selected from the feed (W2 confirms Velopack applies the file it was
  given). Anything else stops the update and says why. On the next start,
  On checks the daemon's source against the same manifest before copying
  it: a second layer.
- **No downgrades:** newer than the running version, by the signed
  manifest, whatever the feed says.
- **The key:** the release refuses to run without the private key, checks
  that it derives the committed public key and that the signature it
  makes verifies, and never generates one implicitly (only
  `-NewUpdateKey`, on JD's request). JD keeps the private key backed up in
  his password manager. The app accepts a short list of public keys, so a
  new key is introduced by a release signed with the old one that carries
  both, before the old one is dropped.
- **Asking first,** as Sparkle: the window shows the version and its notes
  and installs on a click.
- **Weekly while the window is closed:** the update task's
  `--update-check` takes the single-instance mutex (or exits), checks with
  a 30 s timeout, prompts only for an update (installing on a click), and
  exits on a decline, its window's close, or nothing new.
- **Continuity:** the feed URL compiled into an install keeps answering;
  moving it takes a release that knows both, published while the old one
  serves; nothing a feed references is deleted. O1 is settled before the
  first install ships.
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
8. Upload, never replacing a published file with different bytes, and
   telling a confirmed absence from a failed query (a failed check stops,
   it never falls through to an overwrite).
9. The feed last: the package fetched back and hashed, the manifest and
   its signature, then `releases.win.json`.

**With the rest** (Hutch's order): `release-firmware.sh --prepare`, commit,
tag and push (CI builds the zip and creates the release), the firmware's
upload, then the Mac's disk image from Buzz and these Windows steps, in
either order. Once JD has added the Azure secrets, `SIGNING_REQUIRED` makes
a tag build sign the zip's two executables before zipping, take the sums
after, and fail without the secrets; until then the zip ships unsigned and
its notes say so. Asked of Hutch for `release-firmware.sh`: the same
absence-versus-failure rule before `--clobber` (a failed download currently
falls through to it), and untracked files in its inputs counted.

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
| **W1, the lifecycle** | A minimal signed package of the real daemon and a stub app. The hooks: arguments, path, version, timing, timeout, a non-zero exit, an overrun; Velopack restarting the app after an apply; what it does with a running bundled `ak820.exe` at apply and uninstall. Repair reaching a clean state from each of: a task without a copy, a copy without a task, a stopped task, an old copy, a hook or window killed mid-operation (mid Task Scheduler call included, its late effect observed), an abandoned lifecycle mutex. Uninstall with the window open and a diagnostic running; uninstall with its hook killed, then the daemon's own cleanup. An update applied from the weekly task with the agent on. Tasks: root-folder creation by two standard users in both orders beside a legacy `\ak820pro`; neither able to replace or delete the other's. The stop event: precreated, signalled, wrong type, denied. An old CLI's `install` and `uninstall`, with and without `AK820Pro-agent` registered. The new CLI and the PowerShell installer at once, and across two users. The clock: a revised timekeeper starting during an `ak820 clock` read and the reverse; a timekeeper killed with its `ak820ctl` child surviving; the daemon's first sync after another participant's timed-out read takes no stale reply. If Velopack's hooks can't hold an Off, the fallback is the daemon's own cleanup, measured here. |
| **W2, trust** | The first signed `Setup.exe` through a browser on a clean standard-user machine: SmartScreen and UAC as seen; every signature. What Velopack itself checks; then the app's checks on the real apply path against: an altered manifest, signature, feed or package; a missing or wrong key; another id or channel; an older JD-signed package relabelled as newer; a package mixing two releases' members; an extra, renamed or duplicate member; a delta entry; another signer; an expired or rotated certificate; an older version; a redirect; a cut download; the feed changing between authentication and apply. **Accepted only if no replacement code runs unauthenticated.** |
| **W3, the resources** | Builds from the documented directories on gremlin and CI, macOS untouched; all three PEs inspected; a resource change triggers a rebuild. |

## Order

1. The icon (`scripts/build-windows-icons.ps1`; JD's radius) and W3.
2. W1 and W2.
3. Rust: the procedure moved into the library, identity, `managed`, the
   stop event, the clock lock and the `unresolved` start, the preflight,
   the daemon's cleanup, the CLI's fence, the resources; the PowerShell
   installer and the timekeeper's clock lock. With tests.
4. The window app.
5. The release script; a signed test build; the gates.
6. The feed (O1), the first release; `INSTALL.txt` and the README's
   Windows section rewritten.

## What stays on disk

Uninstalling removes the two tasks, the daemon's copy and Velopack's
directory (the copy stays if the uninstall hook was cut short and the
daemon cleaned up after itself). It leaves what a CLI install shares, as `ak820 uninstall` does:
`ak820-agent.log`, `ak820-agent.status`, `ak820-health.csv`, the clock's
calibration cache (`%USERPROFILE%\.ak820ctl-cap`, `cache.rs:305`) and an
old CLI's binaries in `%LOCALAPPDATA%\ak820pro\bin`. INSTALL.txt lists them.

## Open

- **O1, the update feed's host:** the repository read through
  `raw.githubusercontent.com`, as the Mac's `site/appcast.xml` is (the
  packages then live in the repository, about a megabyte a release), the
  release's own assets if Velopack's feed can name absolute URLs (W2), or
  a server JD owns, as Blaze Viewer's. It must keep answering.
- **O2, the signing credentials:** Blaze Viewer's `.env.release` read in
  place for the Azure values, or copied here; the Ed25519 key is new.

## JD's steps

- O1 and O2; the icon's radius.
- The Ed25519 update key (`release-windows.ps1 -NewUpdateKey`; the private
  half into `.env.release` and the password manager, the public half
  committed).
- The three Azure secrets in GitHub, and `SIGNING_REQUIRED` once they work.
- Windows Sandbox on gremlin, or a yes for another clean VM.
