# S1-W, part two: the installed agent's writer outlives its teardowns (2026-12-09)

This is part two of S1-W
([part one](../firmware-s1w-taskscheduler-20261209/README.md)), and the Windows
counterpart of the Mac's
[S1 part two](../firmware-s1-part2-20261209/README.md). The real agent, installed
by AK820 Agent and run by its own scheduled task, starts our fork's harmless
writer exactly as it starts a flash's writer. Then the agent is torn down
mid-run. Nothing touches the keyboard.

## Setup

- **The app** was `0.6.1-dev.12`, installed through its own updater from the
  local test feed. It was built from main at `841bd95` plus `3362b02`'s script
  fix, with the app crate's version bumped to 0.6.1 for the build only. It's
  signed by Azure Trusted Signing (7 executables, the flasher among them). The
  update refreshed the agent's copy and put the flasher beside it, outside
  Velopack's folder (`app-log.txt`: "the flasher copied beside the agent").
- **The flasher** is our fork's `2.0.8-ak820pro.12` (`9533cdd`), the hidapi
  build. Its `--test-writer 60` writes the same evidence a flash does, a line
  each second, and opens nothing.
- **The test** is the shared agent's writer test (`firmware::agent`,
  `writer_tests`). `requests\<id>.writer-test` asks for it, and it's honoured
  only while `firmware\writer-tests\allow` exists. The writer is started by
  `fw_hw::spawn_writer`, the flash's own spawn: `CREATE_NO_WINDOW |
  CREATE_NEW_PROCESS_GROUP`, the coordinator recorded, the job's limits
  recorded and checked, the exit reaped.
- **`s1w2.ps1`** asks for one test, tears the agent down five seconds in,
  starts its task again, and waits for the reconcile line. The verdicts are
  the agent's own log lines (`agent-log.txt`). `runs/<id>/` holds each test's
  evidence as the fork and the agent wrote it.

## Result

| Run | Teardown | The writer | The verdict (the agent's log) |
|---|---|---|---|
| control | none | 60 s, exit 0, done | reaped by its launcher (exit 0) |
| stop | `Stop-ScheduledTask`; the agent gone 1.3 s later | alive with no agent; seen by the restarted agent (PID 23628) | outlived it: no exit record, seen running after its launcher was gone |
| kill | `Stop-Process -Force` (TerminateProcess) on the agent | alive with no agent; seen by the restarted agent (PID 17560) | outlived it, as above |
| switch | the app's Off (JD), then On 21 s later | ran its last 10 s with no agent at all, and wrote its result (exit 0, done) at 07:51:44 | "survival not shown" (see below) |

**Every writer ran to its end, as the same process, with a complete result.**
The job's limits, recorded in each run's `job`, were `0x00000000`, as in part
one.

**The switch run.** The app's Off asked the agent to stop (its log: "stop
requested: exiting", 07:51:34), waited for it, and removed its task. The writer
ran on alone. At that moment `Get-Process` showed `sonixflasher` PID 17972 and
no `ak820-agent`. The writer finished at 07:51:44 with its result written
(`ended_sec` 1796824304). JD switched On at 07:51:55. The new agent (PID 9952)
found the result already there and the launcher gone, with no exit record. It
says "survival not shown" because its rule claims survival only from its own
sighting of the writer alive after the launcher was gone, and the writer had
ended before any agent started. Its outliving the Off rests on that process
list and on the result's time, ten seconds after the agent stopped.

## Two things Windows does its own way

- **`parent` in the result is the launcher's PID even when the launcher is
  dead.** Windows doesn't reparent an orphan, so a process snapshot keeps the
  original parent's PID. On the Mac it becomes launchd's PID 1. The agent
  judges nothing by it; it's informational.
- **A graceful stop and a termination are different teardowns here.** The
  app's Off sets the agent's stop event, and the agent exits on its own.
  `Stop-ScheduledTask` and a kill end the process from outside. All three
  leave the writer running.

## What this settles

The design from part one holds on the installed app: the flasher is a plain
child, the job is checked at each start, and the copy sits beside the agent.
Next, by the plan: black's first flash from the CLI and the agent (F2's gates
on Windows), which needs JD's go for each flash.
