# S1, part two: the writer outlives the installed app's job (2026-12-09)

Part two of spike S1 ([part one](../firmware-s1-launchd-20261208/README.md),
whose "Owed" section is the procedure followed here). **Both teardowns
passed.**

## Setup

- AK820 Agent built from `0c4fff9` with `scripts/build-macos-app.sh`
  (signed with Developer ID, not notarized). It was installed at 04:37 in
  place of v0.6.0, with JD's go. A copy of v0.6.0 is in
  `~/Documents/ak820pro-app-v0.6.0/`.
- The app at launch didn't restart the running 0.6.0 agent: it compares
  versions, and both say 0.6.0. `launchctl kickstart -k` did it, and the
  agent reported `0.6.0 (v0.6.0-69-g0c4fff9)`.
- `s1.sh` is the procedure as a script: the allow file, the request, the
  teardown 10 s in, and the agent log's lines.

## Result

| | Teardown | Writer | The new agent saw | Reconciled |
|---|---|---|---|---|
| s1a | `launchctl kickstart -k` at 04:37:57 | PID 53540, alive before and after | 04:37:57: launcher (agent 52437) gone, the same writer (PID and start time) running on, seen by agent 53734 | exit 0 at `done`, the same process, complete, no exit record: **it outlived it** |
| s1b | The app's own `SMAppService` unregister and register (`--test-reregister`: "before: 1; unregistered; registered; after: 1") at 04:39:05 | PID 55185, alive before and after | 04:39:06: launcher (agent 53734) gone, the writer running on, seen by agent 55482 | exit 0 at `done`, the same process, complete: **it outlived it** |

Afterward `writer-tests/allow` was removed, and the agent ran normally:
now-playing, the board present, the clock synced.

`s1a.log` and `s1b.log` are the runs. `evidence-s1a/` and `evidence-s1b/`
are the writer tests' directories. `agent-log-excerpt.txt` is the agent's
lines.
