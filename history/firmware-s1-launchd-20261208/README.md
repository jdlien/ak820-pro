# S1, part one: a writer outlives its launchd job (2026-12-08)

Spike S1 of [`plans/FIRMWARE-UPDATE-PLAN.md`](../../plans/FIRMWARE-UPDATE-PLAN.md):
does a process the agent starts survive the agent's job being torn down? This
part answers it for launchd itself, with a throwaway LaunchAgent. The same
check on the installed app, with the real agent and the real flasher, is part
two. It needs an app build that carries F2's code.

## Method

`job.pl`, a LaunchAgent (`job.plist`, `KeepAlive`, `RunAtLoad`, label
`com.jdlien.ak820pro.s1spike`), stands in for the agent. On its first run it
starts three writers. Each logs a line a second for 90 seconds, then "done":

- **A**, no `setsid`: in the job's process group, the control.
- **B**, `setsid`: its own session and process group.
- **C**, `setsid`, and SIGHUP, SIGINT and SIGTERM ignored: the flasher's mode
  with `--evidence`.

Then the job was torn down twice, as the plan asks:

1. `launchctl kickstart -k` (launchd restarts the job; the agent's own
   restart path).
2. `launchctl bootout` (the job removed; what SMAppService's unregister does).

## Result

| Writer | After `kickstart -k` | After `bootout` | End |
|---|---|---|---|
| A, no `setsid` | **killed**: SIGTERM, 7 s in | | |
| B, `setsid` | alive | alive | "done", all 90 lines |
| C, `setsid`, signals ignored | alive | alive | "done", all 90 lines |

launchd signals the job's process group, not the processes the job started.
A writer in its own session survives both teardowns, and one left in the
job's group dies with it. So the agent must start the flasher with `setsid`,
as the plan has it. The flasher's ignored signals are a second guard.

One aside: the 90 one-second sleeps took 103 seconds. macOS coalesces the
timers of background processes. The flasher's own waits (1 to 3 s between
steps) stretch the same way. That changes nothing for the flash itself.

`writers.txt` and `job.log` are the logs, `job.pl` and `job.plist` the
spike (`SPIKE_DIR` was a scratch directory).

## Owed: part two, on the installed app

The real job runs the agent from the app bundle (`BundleProgram`,
`AssociatedBundleIdentifiers`, `ProcessType` Standard), registered by
SMAppService. Part two runs before any real flash's teardown, with a writer
that touches nothing: our fork's `--test-writer 60` (fork `f80b640`), the
same evidence and signal handling as a flash, a line a second, nothing
opened. The agent starts it exactly as it starts a flash's writer
(`spawn_writer`: `setsid`, the log, the reaper, the exit's record), from
`requests/<id>.writer-test`, and only while
`~/Library/Application Support/ak820pro/firmware/writer-tests/allow` exists.
It records the launching agent's PID and start time beside the evidence,
and the agent that reconciles the result says which it is: survival is
claimed only when there's no exit record and the launcher is gone.
It isn't an update, so the app's hands-off rule doesn't hold the switch or a
restart, which is what the test needs; the rule for real updates is
unchanged.

1. An app build carrying F2 runs the job (it replaces JD's running agent,
   so JD's yes first).
2. `mkdir -p` the state directory's `firmware/writer-tests` and
   `firmware/requests` (a fresh install has neither); `touch`
   `firmware/writer-tests/allow`; write `firmware/requests/s1a.writer-test`.
   The log says `writer test s1a: started PID N ... by agent PID A`.
3. About 10 s in: `launchctl kickstart -k gui/$UID/com.jdlien.ak820pro.app.agent`.
   PID N must still run (`ps -p N`), and the new agent (PID B) logs within a
   second or two, by observation, `writer test s1a: its launcher (agent PID
   A) is gone and the writer (PID N, started S) runs on, seen by agent PID
   B`: the launcher dead (not unknown) and the same writer, by PID and start
   time, alive.
4. At 60 s the result lands. Agent B logs `writer test s1a: launched by
   agent PID A, reconciled by agent PID B; writer.json PID N ...; result
   exit 0 at done (the same process), complete; no exit record; it was seen
   running after its launcher (agent PID A) was gone: it outlived it`.
5. Again with `s1b`, torn down by the app's switch: off (unregister), then
   on (register). The test writer isn't an update, so the switch isn't held.
6. Remove `writer-tests/allow`.

A flasher aimed at an absent device no longer serves: the fork's strict open
refuses at once (codex, F2's first verify).
