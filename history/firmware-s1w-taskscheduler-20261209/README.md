# S1-W, part one: a writer outlives the agent's scheduled task (2026-12-09)

The Windows counterpart of the Mac's S1
([`../firmware-s1-launchd-20261208/`](../firmware-s1-launchd-20261208/README.md)),
for F4 of [`plans/FIRMWARE-UPDATE-PLAN.md`](../../plans/FIRMWARE-UPDATE-PLAN.md)
([`plans/FIRMWARE-UPDATE-WINDOWS-HANDOFF.md`](../../plans/FIRMWARE-UPDATE-WINDOWS-HANDOFF.md)).
Does a process that the agent's scheduled task starts survive the task being
torn down? The handoff expected the task's job object to kill its children.
On gremlin it doesn't.

## Method

The spike is `ak820-agent/examples/s1w_writer.rs` (Windows 11 Pro
10.0.26300.10248). `drive` registers a scratch task, `\AK820-S1W-probe`. It
uses the agent task's own definition (`task::task_xml`: InteractiveToken, no
time limit, IgnoreNew, restart on failure), with its action changed to the
spike's `parent`.

The parent records its job, then starts the harmless writer (`child`) and
idles as the agent does. The job record says whether the process is in a job
(`IsProcessInJob`) and gives the job's limit flags (`QueryInformationJobObject`
on the calling process's own job). The child records its own job, ticks once a
second for 12 to 15 s, then writes its result. Nothing is opened except files
in the run's directory.

Two seconds after the child's first tick, the task was torn down one of three
ways:

- **stop:** `IRegisteredTask::Stop`, what an End does, and what the app's Off
  does after asking the agent.
- **kill:** `TerminateProcess` on the parent, which is a crash, or the Off's
  last resort.
- **reregister:** Stop, delete, register and start, which is the app's Off
  then On.

A survival counts only if all three of these hold: the parent is gone; the
child is still alive a second later (the same PID, held by a handle and checked
by its creation time); and it ticked again after the teardown and wrote its
result. The scratch task is deleted at the end of each run.

## Result

| Spawn flags | stop | kill | reregister |
|---|---|---|---|
| none | survived | survived | survived |
| `DETACHED_PROCESS \| CREATE_NEW_PROCESS_GROUP` | survived | survived | survived |
| `CREATE_NO_WINDOW \| CREATE_NEW_PROCESS_GROUP` | survived | survived | survived |
| `CREATE_BREAKAWAY_FROM_JOB` | **spawn refused** (access denied) | | |

**The task's process is in a job with no limits** (`limit_flags 0x00000000`).
It has no `KILL_ON_JOB_CLOSE`, and no `BREAKAWAY_OK` or `SILENT_BREAKAWAY_OK`
either. The child is in the same job, in session 1. Task Scheduler's Stop ends
the process it started and not the job, so every child outlived all three
teardowns. Breakaway isn't needed, and isn't allowed: asking for it fails the
spawn.

`runs/<flags>-<teardown>/` holds each run's records as written: `parent.json`,
`spawned.json`, `child.json`, `ticks.log` and `child-result.json`. `created` is
the process creation time as a FILETIME.

One aside: the spike's parent is a console program, so each run showed a
console window on JD's desktop for about 15 s. The agent is
windows-subsystem, so it has no console of its own.

## What this settles for the design

- **The agent starts the flasher as a plain child, with `CREATE_NO_WINDOW |
  CREATE_NEW_PROCESS_GROUP`.** It doesn't use breakaway. Without
  `CREATE_NO_WINDOW`, the console flasher would open a window from the
  windowless agent.
- **The job is checked when the flash starts, not assumed.** Before it starts a
  writer, the agent reads its own job's limits and records them in the
  attempt's evidence. Under `KILL_ON_JOB_CLOSE` it refuses to start the writer,
  so nothing is erased. Under `BREAKAWAY_OK` it could break away, but no
  Windows seen so far needs that. A later Windows, or a task changed by hand,
  then fails safe.
- **What can still end a writer, and how the design answers each:**
  - **Logoff or shutdown.** The writer lives in the user's session. This is
    the Mac's case too (logout), and it's out of the spike's scope.
  - **The app's Off and uninstall.** These end only `ak820-agent.exe` and
    `ak820.exe`, by name (`lifecycle.rs`: `stop_managed` and
    `end_bundled_cli`), so a separate flasher executable is untouched. The
    plan's hands-off rule refuses the switch mid-update anyway.
  - **A Velopack update.** Velopack ends processes running from its install
    folder when it applies an update. That's believed, not yet measured
    here. So the flasher runs from a copy outside Velopack's folder, beside
    the agent's own copy in `%LOCALAPPDATA%\ak820pro\app\`, and the app holds
    an update until a transaction ends (the hands-off rule).

## Owed: part two, on the installed app

As on the Mac, the real agent starts the fork's `--test-writer` exactly as it
starts a flash's writer, and the same three teardowns follow. On Windows the
fork can't do this yet. Its `own_start_time` is macOS-only, and returns 0
elsewhere, so `--test-writer` refuses ("no evidence without it"). Its Windows
start time (`GetProcessTimes`, as the agent reads it) comes first, with the
Windows open by device path.
