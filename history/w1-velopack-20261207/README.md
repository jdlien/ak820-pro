# W1, first pass: Velopack's lifecycle on gremlin (2026-12-07)

The first measurements for [`WINDOWS-INSTALLER-PLAN.md`](../../plans/WINDOWS-INSTALLER-PLAN.md)'s
spike W1, with the stub in `ak820-agent/spikes/w1-velopack/` (`pack.ps1`
builds it at a version, stages it as `AK820 Agent.exe` beside the real
`ak820-agent.exe` and `ak820.exe`, and packs it unsigned with vpk 1.2.161;
the stub carries the velopack crate 0.0.70, as Blaze Viewer does). Pack id
`AK820AgentW1`, so nothing here collides with the real app. Installed,
updated and uninstalled on gremlin; nothing of it remains.

## What vpk makes

- `AK820AgentW1-<v>-full.nupkg` **3,153,040 B** (the stub with velopack, and
  the agent's two executables; the plan's "about a megabyte" was a guess),
  `AK820AgentW1-win-Setup.exe` **10.7 MB**, a portable zip, `RELEASES`,
  `assets.win.json`, and `releases.win.json`: for each version its
  `FileName` (relative), `SHA1`, `SHA256` and `Size`, newest first.

## Install (`Setup.exe --silent`)

- 1.2 s. `--veloapp-install 0.0.1` run from `current\` (the version is the
  argument after the hook's name), cwd `current\`.
- **With `--silent` the app is not started afterwards.** The plan's
  first-launch On needs the interactive install's launch (not yet tried).
- Layout: `%LOCALAPPDATA%\AK820AgentW1\` holds `Update.exe` (4.0 MB), a
  launcher named after the title (`AK820 Agent W1 spike.exe`), `current\`
  (the three executables and `sq.version`), `packages\` (the installed
  package and `.velopack_lock`).
- The uninstall entry `HKCU\...\Uninstall\AK820AgentW1`: `UninstallString`
  `Update.exe --uninstall`, `QuietUninstallString` with `--silent`,
  publisher and icon. **Shortcuts on the Desktop and in the Start menu**
  (the real app should limit them to the Start menu).
- Velopack's own log: `%LOCALAPPDATA%\velopack\velopack_<packId>.log`.

## Update (0.0.1 to 0.0.2, the stub's `--check-update` from a local feed)

The stub handed the exact package to `Update.exe apply --waitPid <pid>
--package <path> --norestart`, as Blaze Viewer does, and exited. Then,
from Velopack's log and the stub's:

1. `Update.exe` failed to open the waited-for pid ("Access is denied") and
   went on; harmless here, since the stub had exited.
2. The package extracted to `packages\VelopackTemp\`.
3. `--veloapp-obsolete 0.0.1` on the **old** version (a 15 s timeout).
4. **Every process running from the install root is force-stopped**
   ("Checking for running processes in ...AK820AgentW1"; only itself was
   spared). This is why the plan's daemon runs from its own copy outside
   Velopack's folder: inside it, every update would kill it.
5. `current\` backed up and the extracted folder renamed into place; the
   uninstall entry **rewritten in place**.
6. `--veloapp-updated 0.0.2` on the **new** version (15 s timeout).
7. Shortcuts updated; old packages pruned (only 0.0.2's kept).

**A watcher** (the stub's `--watch`, run from a copy in the scratchpad,
polling every 20 ms plus a `reg query` each time) saw **no moment** when
`current\AK820 Agent.exe` or the uninstall entry was missing during the
apply. The swap is a directory rename; a gap shorter than the poll can't
be ruled out by this, but the entry is never deleted on this path.

## Uninstall (`Update.exe --uninstall --silent`, the hook told to sleep 40 s)

- `--veloapp-uninstall 0.0.2` from `current\`, **a 60 s timeout**; the 40 s
  sleep (47.6 s with the logging's own cost) finished.
- Then, in order: the shortcuts removed, the install root, Velopack's temp
  folder, and **last the uninstall entry**.
- Afterwards nothing remained: root, entry, both shortcuts gone.

## For the plan

- The daemon outside Velopack's folder is confirmed necessary (step 4).
- **The installation-presence fact:** the uninstall entry. It is rewritten,
  not removed, by an update, and removed only at the very end of an
  uninstall, after the hook.
- Hook budgets: install not yet measured; obsolete and updated 15 s;
  uninstall 60 s, enough for the plan's Off (6 + 3 + 2 s of stopping).
- `Update.exe apply` takes the exact package path, which the plan's
  authentication relies on.

## Still to measure in W1

The interactive install's launch; the install hook's timeout; a hook that
overruns (killed or waited for); a running `ak820.exe` at apply and
uninstall (force-stopped, by step 4); a Task Scheduler request after its
caller is killed; tasks by two standard users (a second account on gremlin
needs JD's yes); the stop event cases; the old CLI beside the app; the
clock cases; the PowerShell installer racing an install; an update from the
weekly task.
