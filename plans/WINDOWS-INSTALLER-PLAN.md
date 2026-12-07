# AK820 Agent for Windows: a signed installer and a window (2026-12-07)

**Status:** revision 2, after codex's review the same day (NOT READY: two P0s,
eight P1s; every finding taken,
[`review-codex-windows-installer-2026-12-07.md`](review-codex-windows-installer-2026-12-07.md)).
Nothing built. The Windows half of [`MAC-APP-PLAN.md`](MAC-APP-PLAN.md)
(Hutch's, on Buzz), built on gremlin by Warren. Its sources go in
`ak820-agent/windows-app/` and `ak820-agent/packaging/windows/`, so the two
plans never edit the same files; shared Rust (`src/status.rs`,
`src/agent.rs`, `src/platform/mod.rs`) only after a word with Hutch. The
template is Blaze Viewer's Windows release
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
  admin, built-in updates. It matches the Mac's Sparkle.
- **A window, no tray icon** (JD, 12-07), as the Mac app: one window from
  the Start menu; the agent runs whether it is open or not.
- **The icon:** the Jackrabbit bunny, white on the Mac's dark tile
  (`ak820-agent/macos-app/icons/`; the master `bunny-white.svg` at scale 1
  on a gradient from `#222529`, lighter toward the top; Icon Composer's
  renders in `reference/`). Windows 11's smaller corner radius, a faint
  light rim so the tile reads on a dark taskbar, and the bunny larger at
  32 px and below. Candidates rendered 12-07; JD picks the radius.
- **Signing:** Azure Trusted Signing on the account Blaze Viewer and secrt
  use: endpoint `https://wus.codesigning.azure.net/`, account
  `jdlien-signing`, profile `jdlien-public-trust`. No certificate files.
- **No automatic takeover of older agents** (the Mac review's P0 1-2): the
  window refuses to switch on while an older agent is installed or running,
  and shows the commands that remove it, with their full paths.
- **The daemon and the CLI keep their one dependency.** Velopack's crate
  goes in the window app only; the lifecycle hooks are command-line
  arguments matched before Velopack's own startup, as Blaze Viewer does.
- **Ownership is by executable path,** never by a name another install
  shares (below).
- **x64 only**, as the zip today.

## What exists

- **The agent** (`ak820-agent/`): the daemon `ak820-agent.exe` (windows
  subsystem) and the CLI `ak820.exe`, static CRT through
  `ak820-agent/.cargo/config.toml`, so no VC++ redistributable. No icon, no
  version resource. The daemon rejects unknown arguments (`daemon.rs:106`).
- **`ak820 install --clock --radio --lockchan`** copies both to
  `%LOCALAPPDATA%\ak820pro\bin`, registers `\ak820pro\AK820Pro-agent` for
  the interactive user at logon, retires the Python agents' tasks, and
  waits for the new daemon's `started` stamp. `ak820 uninstall` leaves the
  binaries, log, status file and health history.
- **One daemon per machine:** the daemon holds `Global\ak820pro-agent` and
  the Python now-playing agent's `Global\ak820pro-nowplaying` for its life
  (`instance.rs:34`), refusing to start if either exists. Before that it
  creates **one machine-wide stop event**, `Global\ak820pro-agent-stop`
  (`instance.rs:94`, `daemon.rs:114`), which every CLI's `install` and
  `uninstall` signal (`cli.rs:986`). Default security on all three.
- **The clock's guards:** with `--clock` the daemon refuses to start while
  the Python timekeeper's task is registered or any `ak820ctl.exe` runs
  (`daemon.rs:138`). `ak820 clock` refuses beside the CLI's daemon or the
  Python task (`cli.rs:622`). The Python timekeeper's lifetime clock lock
  exists on macOS only (`ak820-timekeeper.py:302`). `ak820ctl` takes no lock
  (`time-util-ak820pro/ak820ctl.c:558`).
- **The status file** carries `started`, `updated`, `board`, `transport`,
  `clock_last_sync` (the last success), `clock_last_line` (the last
  attempt), `clock_lead_ms` (calibration, not offset), `lockchan_*`
  (frames sent, unacknowledged), and the health sample with
  `health_read_at` and `health_build_token` (`status.rs:200`); a failed
  health read keeps the previous sample while `updated` advances
  (`agent.rs:513`, `:591`).
- **The release:** a `v*` tag makes CI (`release.yml`, `windows-latest`)
  build the unsigned zip and **create** the GitHub release with it and
  `sha256sums.txt`; `scripts/release-firmware.sh` waits for that release
  and uploads the firmware; the Mac's disk image follows from Buzz.
- **`scripts/sandbox-6b.ps1`** installs the zip in Windows Sandbox; it
  prints a checksum mismatch and native exit codes without failing on
  them. Owed since v0.3.0 (gremlin's Sandbox is off, JD's call).
- **On gremlin:** `vpk`, the .NET SDKs, `signtool`, ImageMagick, and Blaze
  Viewer's `.env.release`. No `rc.exe` on `PATH`. This repository's
  `.gitignore` has no rule for a credentials file yet.

## The package

```
%LOCALAPPDATA%\AK820Agent\
  Update.exe                       Velopack's
  current\
    AK820 Agent.exe                the window app, Velopack's --mainExe
    ak820-agent.exe, ak820.exe     the Rust daemon and CLI
%LOCALAPPDATA%\ak820pro\
  app.state                        the app's wanted state (on/off), last update check
  ak820-agent.log, .status, ak820-health.csv   as today, shared with a CLI install
```

- **The packId `AK820Agent`.** `current\` keeps its path across updates (W1
  confirms when it is usable after one).
- **The task is per user:** `\ak820pro\AK820Agent-app-<user SID>`, the
  interactive user's principal, limited privilege, running the absolute
  path `...\current\ak820-agent.exe --managed --clock --radio --lockchan`.
  Never an elevated task, never another user's task. Two users on one
  machine each have their own; only one daemon runs at a time (the machine
  mutex), so the second user's window says another account's agent is
  running, and what happens at the first's logoff is W1's to measure.
- **`--managed`** (a parser change in `daemon.rs`): the daemon was started
  by the app. It then creates its stop event as
  `Global\ak820pro-agent-stop-<user SID>`, with a DACL for that user and
  SYSTEM only, and refuses to start if the name exists with another owner.
  It does **not** create the shared `Global\ak820pro-agent-stop`, so no
  CLI, already shipped or not, can signal it. It writes `managed=1` and
  `pid=` to the status file, and runs the weekly update check (below).
- **Ours** means a running `ak820-agent.exe` or `ak820.exe` whose image path
  (`QueryFullProcessImageNameW`, through `process.rs`'s snapshot) is under
  this user's `%LOCALAPPDATA%\AK820Agent\current\`. The app and its hooks
  stop only those, by our own event, the task, or the process handle; never
  through the shared event.

## The lifecycle

One procedure, used by the window's switch, the update path, the hooks and
the new CLI's fence, so none of them races another:

1. Take `Global\ak820pro-lifecycle-<user SID>` (the user's DACL), waiting
   up to 10 s; otherwise refuse with "busy". A second window takes the same
   mutex and also holds a per-user single-instance mutex of its own.
2. Write the wanted state to `app.state` (not under `current\`).
3. Disable the task, so neither a logon nor a failure restart starts it
   mid-way.
4. Stop ours: signal our event and wait on the process handle up to 8 s;
   then end the task and wait 2 s; then terminate the path-verified pid.
   Confirm the process has exited.
5. Confirm nothing of ours runs from `current\`. A running `ak820.exe`
   there refuses the step ("close the ak820 command") rather than kill a
   user's command.
6. Act: register, delete, or hand over the update.
7. On any failure, put back the recorded state (re-enable and start if it
   was on) and say what failed; never report success after an unconfirmed
   stop.

The whole is bounded at 20 s, inside Velopack's hook timeout (W1 measures
the real limit).

**Velopack's hooks**, matched first in the app's `main()`, before
Velopack's startup and the single-instance check, each idempotent:

- `--veloapp-install`: write `app.state` off. Nothing registers before the
  owner switches it on, as on the Mac.
- `--veloapp-updated`: in the new version. Verify the new
  `ak820-agent.exe`'s signature and publisher (below); if it passes and the
  wanted state is on, re-enable and start the task; if not, leave it off and
  say why in the window.
- `--veloapp-uninstall`: steps 1-4, then delete our task and `app.state`;
  the log, status file, health history and calibration cache stay, shared
  with any CLI install. It logs its outcome; it never touches another
  install's task or process.
- `--veloapp-obsolete`: nothing.

**Before an update**, the app runs steps 1-5 with the wanted state kept,
then hands the update to `Update.exe`, which applies it and runs the new
version's `--veloapp-updated`.

## The window

Plain Win32 on the `windows` crate: one fixed-size window, the system font.
Each line says what it knows and how fresh:

- **The service:** our task registered, enabled, and its state; **the
  daemon alive** when the status file's `pid` is ours by path, its
  `started` is no older than our last start, and `updated` is within a
  minute. A status file from a stopped predecessor is not alive.
  **On/Off** runs the lifecycle.
- **The keyboard:** on USB now (`board`), the last route media took and
  when.
- **The firmware:** the board's build token only when it was read over USB
  after the board's last arrival (`board_changed_at`, new) and within
  10 min; otherwise "not known", with why.
- **Bluetooth:** "frames sent", unacknowledged by design, never "working".
- **The clock:** the last successful sync's time and offset
  (`clock_last_offset_ms`, new); the last attempt's line, labelled as an
  attempt.
- **Health:** no stall over 25 ms in the current sample, and the watchdog's
  consecutive resets, as the sample says; "not known" when the sample is
  stale.
- **Open log**, **Check for updates**.
- **First run:** no keyboard with this firmware in sight gets its own
  screen first, linking the README.
- **Older agents,** checked live as well as registered: the CLI's task
  (`AK820Pro-agent`), the Python tasks, an `ak820-agent.exe` not ours, the
  held `Global\ak820pro-nowplaying` or clock owner mutex with no daemon of
  ours, an `ak820ctl.exe` process. Any of them keeps the switch off and
  shows `"%LOCALAPPDATA%\ak820pro\bin\ak820.exe" uninstall` and
  `powershell -File <repo>\hostagent\install-agents-windows.ps1 -Uninstall`.

## The clock's ownership

Two locks, because the hazard is two: a second learner, and a foreign reply
inside a transaction.

- **The owner lock,** `Global\ak820pro-clock-owner`, held for life by a
  daemon with `--clock` and, on Windows too, by the Python timekeeper (its
  macOS lock extended). Acquired with `CreateMutexW` as owner: an existing
  name, or access denied (another user's), means another owner. The daemon
  then refuses `--clock`, as it refuses today; the timekeeper waits for it,
  as on the Mac. The existing startup refusals stay. A local user squatting
  the name can deny the clock; that is reported plainly, and accepted.
- **The transaction lock,** `Global\ak820pro-clock-txn`, taken around each
  RTC transaction (wait up to 2 s, `WAIT_ABANDONED` counted as acquired) by
  the daemon and by `ak820 clock`. `ak820 clock` also refuses while the
  owner lock is held or any `AK820Agent-app-*` task is registered, failing
  closed on a scheduler error.
- **Not participating, and said so:** `ak820ctl` (the pinned oracle, not
  changed) and every CLI already shipped. INSTALL.txt and the window say to
  switch the agent off before using them; the daemon's `ak820ctl.exe` check
  stays, and the window flags a running one. A surviving `ak820ctl` child
  of a dead timekeeper (`process.rs:4`) is caught by the same check.
- **W1's cases:** a precreated mutex or event, an already signalled event,
  a wrong object type at the name, access denied, an owner's death.

## Changes to the Rust agent

All Windows-only, under `src/platform/windows/` and `src/bin/`, except the
status keys (shared, after a word with Hutch: the Mac's window wants them
too).

1. `--managed`, its per-user stop event and its refusal to share the old
   one; ownership by image path.
2. The two clock locks; `ak820 clock`'s wider refusal.
3. The CLI's fence: `ak820 install` refuses while any `AK820Agent-app-*`
   task is registered or a daemon of an app install runs; `uninstall` acts
   on `AK820Pro-agent` only, as today. `ak820 status` lists the app's task.
4. Status keys: `pid`, `managed`, `board_changed_at`,
   `clock_last_offset_ms`.
5. The icon and a version resource in all three executables (product name,
   version from `Cargo.toml`, description): `build.rs` compiles one `.rc`
   with the Windows SDK's `rc.exe`; a development build without it warns,
   a release refuses a binary without its resources (W3).
6. The PowerShell installer: fenced against `AK820Agent-app-*` as it is
   against `AK820Pro-agent`, failing closed on a scheduler error; its
   `-Uninstall` stops the Python agents and any `ak820ctl` child before
   unregistering; the timekeeper takes the owner lock on Windows.

## Updates

- **Velopack's `UpdateManager`** in the app, from a flat HTTPS directory
  (`releases.win.json` and the `.nupkg` packages); an `http:` feed is
  refused in code. The crate pinned exactly (`=0.0.70`, Blaze Viewer's,
  unless W2 finds a reason). Only newer versions are offered; a malformed
  feed means no update, logged.
- **What is trusted:** the feed over HTTPS on a host JD controls, the
  package hashes it lists, and, before the new daemon ever starts, an
  Authenticode check of the new `ak820-agent.exe` with the expected
  publisher (`--veloapp-updated`). W2 establishes what Velopack itself
  verifies, and what it does with altered metadata or packages, a
  different signer, an older version, an interrupted download.
- **Asking first,** as Sparkle: the window shows the version and its notes
  and installs on a click (the lifecycle, then `Update.exe`).
- **Checks while the window is closed** (as the Mac, `d4676c5`): a
  `--managed` daemon, at most once a week by `app.state`'s last check,
  starts `current\AK820 Agent.exe --update-check` by absolute path, not
  waiting on it. The app takes its single-instance mutex (or exits),
  checks with a 30 s timeout, shows its prompt only if there's an update,
  and exits otherwise. Only managed daemons do this.
- **Continuity, not "never moves":** the feed URL compiled into an install
  must keep answering. Moving it later takes a release that knows both,
  published while the old one still serves. Old packages stay on the feed
  (the last few), and nothing an existing feed references is deleted.
  O1 is settled before the first install is distributed.
- **The firmware guard** is the Mac's (its review's P0 4): each feed item
  names the oldest firmware release it needs, from the release's token
  manifest; an unknown token, a missing manifest, firmware too old to
  report a token, a stale reading or a wireless-only board each say so,
  and the owner chooses. A warning with the facts, never a lock.

## The release

`scripts/release-windows.ps1`, after Blaze Viewer's, run on gremlin.

- **Two modes.** `-Dev` may be unsigned, writes only to `dist\dev\`, and
  cannot upload. A release requires signing: any signing or verification
  failure stops it before anything is uploaded.
- **Credentials** (O2): a `.env.release` at the repository root, its
  `.gitignore` rule added and checked with `git check-ignore` before any
  credential exists. Parsed as `KEY=VALUE` data, never executed; handed to
  `vpk` through the process environment, never on a command line or in a
  log; never staged or uploaded.
- **Provenance:** `HEAD` is the tag; the tree clean (staged, unstaged, and
  untracked under `ak820-agent/`); both `Cargo.lock` files committed and
  unchanged after `cargo metadata` (a change stops the release for a
  committed fix); `--locked` builds; the tag, the agent's and the app's
  versions agree.

Steps:

1. Preflight as above.
2. `cargo test`; `cargo build --release --locked` for the agent and the
   app, each from its own directory with the static-CRT configuration
   (the app gets its own `.cargo/config.toml`, its own `Cargo.lock`).
3. Check all three PEs: x64, the right subsystem, the icon and version
   resources, no `vcruntime` import.
4. Stage; `vpk pack` (`--packId AK820Agent`, `--mainExe "AK820 Agent.exe"`,
   `--icon`, `--azureTrustedSignFile`; no `--framework`).
5. `signtool verify /pa` with the timestamp on `Setup.exe`, `Update.exe`
   and every executable in the package; the publisher checked.
6. `sha256sums-windows-installer.txt`: the final `Setup.exe`, the packages,
   and each executable inside them. CI's `sha256sums.txt` stays the zip's;
   a separately signed `ak820.exe` has different bytes.

**The order,** one contract with the Mac's:

1. CI creates the tagged release with the zip and its sums. Once JD has
   added the Azure secrets to the repository, a tag build signs the zip's
   two executables between the build and the zip, takes the sums after
   signing, and fails without the secrets (a repository variable turns
   that on); until then the zip ships unsigned and the notes say so.
2. `release-firmware.sh` uploads the firmware and a token manifest built
   from the uploaded binaries' own `.json` (a rebuild draws a new random
   token). The Mac plan needs the same manifest: one file, one writer,
   agreed with Hutch.
3. Windows: `Setup.exe`, the packages, the installer sums. (The Mac's disk
   image goes up from Buzz in its own time.)
4. The feed last: packages first, then `releases.win.json`. If O1 is the
   Pages site, a deploy that keeps the Sparkle feed and the Mac's files.

## The gates

- **A clean Windows, two modes,** `scripts/sandbox-6b.ps1` reworked into
  `-Zip` and `-Setup`, each with assertions that fail the run: the hashes,
  every exit code, a heartbeat that advances, the task's owner and path,
  an uninstall with nothing left running and the task gone. Logon and
  reboot need a VM that survives them (Sandbox doesn't).
- **SmartScreen:** the signed `Setup.exe` downloaded with a browser on a
  clean standard-user machine; what it shows, recorded.
- **Gremlin with the keyboard:** USB (the track, the clock), Bluetooth (the
  track and the clock over the lock lights), the dongle with the cable out;
  every window line against `ak820 status`.
- **The update path:** an older build offered the newer and installed with
  the agent on (the new daemon's version and pid, the task kept), an agent
  left off staying off, a declined update, and a tampered package refused.
- **Gremlin's own migration:** `ak820 uninstall`, then the app on, one
  clock owner throughout.

## Spikes, before the window is built

| Spike | What settles it |
|---|---|
| **W1, the lifecycle** | A minimal signed package of the real daemon and a stub app. Record each hook's arguments, the exe's path and version, its timing and timeout, what a non-zero exit does. When `current\` is usable after an update and when a restart is safe. With the daemon running and off, and with `ak820.exe` running from `current\`; a CLI install and the window at once; startup races; a failed replacement; an interrupted uninstall; a reinstall; two standard users. Check the task's XML and principal, the processes actually gone, the fresh status, not the APIs' return codes. Include the old CLI, the Python agents and an orphaned `ak820ctl`, and the mutex and event cases above. |
| **W2, trust** | The first signed `Setup.exe` through a browser on a clean standard-user machine: SmartScreen and UAC as seen; the publisher, timestamp and signature on `Setup.exe`, `Update.exe` and every packaged executable. Then what the installed updater rejects: altered feed or package bytes, another signer, another product, an older version, a cut download. |
| **W3, the resources** | Builds from the documented directories on gremlin and on CI, and a macOS build untouched. All three PEs inspected: resources, version, subsystem, architecture, runtime imports. A resource change triggers a rebuild. |

## Order

1. The icon (`scripts/build-windows-icons.ps1`, ImageMagick; JD's radius)
   and W3.
2. W1 and W2.
3. Rust: `--managed` and ownership by path, the clock locks, the CLI's
   fence, the status keys, the resources; the PowerShell installer. With
   tests.
4. The window app and the lifecycle.
5. The release script; a signed test build; the gates.
6. The feed (O1), the first release; `INSTALL.txt` and the README's
   Windows section rewritten.

## What stays on disk

Uninstalling the app removes its task, `app.state` and Velopack's
directory. It leaves, as `ak820 uninstall` does, what a CLI install shares:
`ak820-agent.log`, `ak820-agent.status`, `ak820-health.csv`, the clock's
calibration cache (`%USERPROFILE%\.ak820ctl-cap`, `cache.rs:305`), and an
old CLI's binaries in `%LOCALAPPDATA%\ak820pro\bin`. INSTALL.txt lists them
for anyone who wants them gone.

## Open

- **O1, the update feed's host:** the project's GitHub Pages site beside
  the Sparkle feed (free; the packages in the Pages branch, ~1 MB each), or
  a server JD owns, as Blaze Viewer's `downloads.blazeviewer.app`. Either
  must keep answering for every install that knows it.
- **O2, the signing credentials:** the release script reads Blaze Viewer's
  `.env.release` in place, or JD copies the three values into this
  repository's (gitignored) `.env.release`.
- **O3, the token manifest's writer,** with Hutch: one file, from the
  uploaded binaries.

## JD's steps

- O1 and O2; the icon's radius.
- The three Azure secrets in this repository's GitHub settings, for the
  signed zip.
- Windows Sandbox on gremlin, or a yes for another clean VM, for the gates.
