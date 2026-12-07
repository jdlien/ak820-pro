# AK820 Agent for Windows: a signed installer and a window (2026-12-07)

**Status:** planned 12-07, nothing built. The Windows half of
[`MAC-APP-PLAN.md`](MAC-APP-PLAN.md) (Hutch's, on Buzz), built on gremlin
by Warren. Its sources go in `ak820-agent/windows-app/` and
`ak820-agent/packaging/windows/`, so the two plans never edit the same
files. The template is Blaze Viewer's Windows release
(`../blazeviewer/scripts/release-windows.ps1`,
`../blazeviewer/crates/pb-app/src/update.rs`'s `mod win`).

## The goal

An AK820 Pro owner on Windows with no developer tools downloads
`AK820Agent-win-Setup.exe` from the GitHub release and runs it. No UAC
prompt, no SmartScreen block: the installer and every executable in it
carry a public-trust signature. **AK820 Agent** opens; the owner switches
it on. Now playing then works over USB, Bluetooth and the 2.4G dongle, and
the clock over USB and Bluetooth, as the Mac's does. Updates arrive by
themselves, asking first. Uninstalling is Settings, Apps, AK820 Agent,
Uninstall, and leaves nothing running.

## Decided

- **Velopack** (JD, 12-07), as Blaze Viewer: a per-user `Setup.exe`, about
  5 s, no admin, built-in updates. It matches the Mac's Sparkle.
- **A window, no tray icon** (JD, 12-07), matching the Mac app: one
  window, opened from the Start menu; the agent runs whether it is open or
  not.
- **The icon:** the Jackrabbit bunny, white on the Mac's dark tile, from
  `ak820-agent/macos-app/icons/AppIcon.icon` (Hutch, 12-07: the master is
  `bunny-white.svg` at scale 1 on a gradient from `#222529`, lighter toward
  the top). Windows 11's smaller corner radius, not the Mac's squircle;
  at 16 and 32 px the bunny alone, a little larger, so the ears survive.
- **Signing:** Azure Trusted Signing on the account Blaze Viewer and secrt
  use: endpoint `https://wus.codesigning.azure.net/`, account
  `jdlien-signing`, profile `jdlien-public-trust`. No certificate files.
- **No automatic takeover of older agents** (the Mac's review P0 1-2): the
  window refuses to switch on while the CLI's task or a Python agent is
  installed, and shows the command that removes it.
- **The daemon and the CLI keep their one dependency.** Velopack's crate
  goes in the window app only (it pulls in an HTTP and TLS stack). The
  lifecycle hooks are command-line arguments that need no crate, as Blaze
  Viewer handles them.
- **x64 only**, as the zip today; Windows on ARM later, if anyone asks.

## What exists

- **The agent** (`ak820-agent/`): the daemon `ak820-agent.exe` (windows
  subsystem, so it can never flash a console) and the CLI `ak820.exe`,
  static CRT, so no VC++ redistributable. No icon, no version resource.
- **`ak820 install --clock --radio --lockchan`** copies both to
  `%LOCALAPPDATA%\ak820pro\bin`, registers the Scheduled Task
  `\ak820pro\AK820Pro-agent` at logon and starts it. It retires the Python
  agents' tasks. Log and status file in `%LOCALAPPDATA%\ak820pro\`.
- **One daemon per machine already:** it holds `Global\ak820pro-agent`
  (and the Python now-playing agent's `Global\ak820pro-nowplaying`) for
  its life (`instance.rs`), so a second logon can't start a second copy.
  The Python timekeeper has no such guard.
- **The release:** a `v*` tag makes CI (`.github/workflows/release.yml`,
  `windows-latest`) build an unsigned zip with its sha256 sums; the
  firmware is uploaded after by `scripts/release-firmware.sh`; the Mac's
  disk image after that, from Buzz.
- **`scripts/sandbox-6b.ps1`** installs the zip on a clean Windows in
  Windows Sandbox; owed since v0.3.0, because gremlin's Sandbox is off
  (JD's call).
- **On gremlin:** `vpk` (a dotnet global tool), the .NET SDKs, `signtool`,
  ImageMagick, and Blaze Viewer's gitignored `.env.release` with the
  signing service principal. No `rc.exe` on `PATH`.

## The package

```
%LOCALAPPDATA%\AK820Agent\
  Update.exe                       Velopack's
  current\
    AK820 Agent.exe                the window app, Velopack's --mainExe
    ak820-agent.exe, ak820.exe     the Rust daemon and CLI
```

- **The packId `AK820Agent`;** the install directory's `current\` keeps
  its path across updates, so the task can point into it.
- **The app's task is new:** `\ak820pro\AK820Agent-app`, running
  `current\ak820-agent.exe --clock --radio --lockchan` at logon (the
  defaults for log and status, `%LOCALAPPDATA%\ak820pro\`, unchanged, so
  `ak820 status` still reads them). The CLI's `install` and `uninstall`
  act on `AK820Pro-agent` by name and never touch it.
- **Velopack's hooks,** handled first thing in the app's `main()`:
  - `--veloapp-install`: nothing. The owner switches the agent on in the
    window, as on the Mac; nothing registers before they do.
  - `--veloapp-updated`: if the app's task is registered, start it again
    (the daemon was stopped before the update, below).
  - `--veloapp-uninstall`: signal the daemon to stop (`ak820pro-agent-stop`,
    as `ak820 uninstall` does), wait for its mutex, delete the task. The
    log and status file stay, as `ak820 uninstall` leaves them.
  - `--veloapp-obsolete`: nothing.
- **Start menu and Apps entries** come from Velopack, with the icon.

## The window

Plain Win32 on the `windows` crate the agent already uses: one fixed-size
window, the system font, no framework. It reads the same status file the
Mac app does, and says how fresh each line is:

- **The service:** the app's task registered or not, and its state;
  **the daemon alive** by the status file's `updated=` within a minute,
  not by the task's state. **On/Off** registers and starts, or stops and
  deletes, the task.
- **The keyboard:** on USB now (`board`), the last route media took and
  when, the board's build token (`health_build_token`).
- **Bluetooth:** whether lock-light frames are going (`lockchan`). Windows
  has no Input Monitoring grant to ask for.
- **The clock:** the last successful sync and its offset.
- **Health:** no stall over 25 ms, no watchdog reset, in one line.
- **Open log**, **Check for updates**.
- **First run:** no keyboard with this firmware in sight gets its own
  screen first: it needs this repository's firmware, flashed and
  provisioned, and links to the README.
- **Older agents:** while `\ak820pro\AK820Pro-agent`,
  `AK820Pro-timekeeper` or `AK820Pro-nowplaying` is registered, the switch
  stays off and the window shows `ak820 uninstall` (and
  `hostagent\install-agents-windows.ps1 -Uninstall` for the Python two).

## Changes to the Rust agent

1. **The clock lock:** with `--clock` the daemon also holds
   `Global\ak820pro-clock` for its life, and the Python timekeeper waits
   on the same name, so the timekeeper started by the PowerShell installer
   can't become a second clock owner beside the app's daemon. The
   daemon's own mutex already keeps it to one per machine. Measured 12-07:
   an unelevated process without `SeCreateGlobalPrivilege` creates a
   `Global\` mutex (that privilege is for file mappings, not mutexes).
2. **The CLI's fence:** `ak820 install` refuses while
   `\ak820pro\AK820Agent-app` is registered, and says to use the window.
3. **The icon and a version resource** in `ak820-agent.exe`, `ak820.exe`
   and the app: the product name, the version from `Cargo.toml` and the
   description, so Task Manager, the signature dialog and Apps show what
   they are. `build.rs` compiles one `.rc` with the Windows SDK's `rc.exe`,
   found under `Windows Kits\10\bin`, and links the `.res`; no crate (W3).
4. **Stopping for an update:** the app stops the daemon before handing an
   update to Velopack, so no file in `current\` is held open (W1).

## Spikes, before the window is built

- **W1, Velopack's lifecycle with a daemon running from `current\`.** A
  minimal signed package of the real daemon and a stub app: install (no
  UAC; does Velopack start the app after setup?), the hooks' arguments and
  timing, an update applied with the daemon stopped first, and one with it
  running (does `Update.exe` fail, wait or kill?), uninstall from Settings
  (the task gone, nothing running), a reinstall. And the task's path
  across an update: `current\` is meant to stay put.
- **W2, SmartScreen and the signature.** A Trusted Signing signature has
  the publisher's name but builds reputation by downloads; Blaze Viewer's
  experience says how a first `Setup.exe` from a browser is treated. Check
  `signtool verify /pa` on every executable in the package, not only
  `Setup.exe`.
- **W3, the resource compiler** on gremlin and on the `windows-latest`
  runner: where `rc.exe` lives, and that `build.rs` finds it or builds
  without the icon with a warning, never a failure (a macOS build must
  not need it).

## Updates

- **Velopack's `UpdateManager`** in the app, from a flat HTTP directory
  (`releases.win.json` and the `.nupkg` packages): the Rust binding has no
  GitHub source, and a release's assets aren't laid out flat. **Where it
  lives is O1.** Its URL is compiled into every install and can never move.
- **Asking first,** as Sparkle does: the window shows the update with its
  release notes and installs on a click. The daemon is stopped, the update
  applied, the app restarted, which starts the task again.
- **Checks while the window is closed,** as the Mac decided (`d4676c5`):
  once a week the daemon starts the app hidden with a flag; the app checks,
  and shows its prompt only if there's an update.
- **The firmware guard** is the Mac's: each feed item names the oldest
  firmware release it needs, from the release's manifest of tokens; the
  app says what it found and lets the owner choose.

## The release

`scripts/release-windows.ps1`, after Blaze Viewer's, run on gremlin:

1. Preflight: a clean tree (after `cargo metadata` settles `Cargo.lock`, as
   Blaze Viewer learned at 0.2.1); the tag and `Cargo.toml` agree.
2. `cargo test`, `cargo build --release --locked` for the agent and the app.
3. Stage the three executables; `vpk pack` with `--packId AK820Agent`,
   `--mainExe "AK820 Agent.exe"`, `--icon`, `--azureTrustedSignFile` (vpk
   signs every executable in the pack, `Setup.exe` and `Update.exe`). No
   `--framework`: static CRT. Signing skips cleanly, with a warning, when
   no credentials are present.
4. `signtool verify /pa` on each; SHA-256.
5. Upload `Setup.exe` to the release beside the zip, the firmware and the
   disk image; then the feed to its host (O1).

**The zip stays** for owners who want the CLI: CI signs its two
executables between `cargo build --release --locked` and the zip when the
Azure secrets are set, takes the sums after signing, and skips signing
when they're absent (Hutch's backlog note). The secrets are the three
Blaze Viewer's CI uses: `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`,
`AZURE_CLIENT_SECRET`.

## The gates

- **A clean Windows:** `scripts/sandbox-6b.ps1` reworked for the
  `Setup.exe` (no Python, no MSYS2, no VC++ redistributable): installed,
  opened, switched on as far as a VM with no keyboard allows, uninstalled
  with nothing left running and the task gone. Needs Windows Sandbox on
  gremlin (JD's call) or another clean VM.
- **Gremlin with the keyboard:** USB (the track, the clock), Bluetooth
  (the track and the clock over the lock lights), the dongle with the
  cable out (the track); the window's every line against `ak820 status`.
- **The update path:** an older build offered the newer and installed with
  the agent on (the new daemon's version and pid, the task kept, an agent
  left off stays off), and a declined update.
- **Gremlin's own migration:** `ak820 uninstall`, then the app on, with
  one clock owner throughout.

## Order

1. The icon (`scripts/build-windows-icons.ps1`, ImageMagick) and W3.
2. W1 and W2.
3. Rust: the clock lock, the CLI's fence, the version resource. With tests.
4. The window app.
5. The release script; a signed test build; the gates.
6. The feed (O1), the first release; `INSTALL.txt` and the README's
   Windows section rewritten.

## Open

- **O1, the update feed's host:** a flat directory on the project's GitHub
  Pages site beside the Sparkle feed (free; the packages in the Pages
  branch, ~1 MB each), or a server JD owns, as Blaze Viewer's
  `downloads.blazeviewer.app`. Either way, a URL that never moves.
- **O2, the signing credentials:** the release script reads Blaze Viewer's
  `.env.release` in place, or JD copies the three values into a gitignored
  `.env.release` here.

## JD's steps

- O1 and O2.
- The three Azure secrets in this repository's GitHub settings, if CI
  should sign the zip.
- Windows Sandbox on gremlin for the clean-install gate, or a yes for
  another clean VM.
