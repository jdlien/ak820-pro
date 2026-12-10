# The Mac's agent on the shared update code, installed (2026-12-10, 08:35-08:38)

The checks deferred on 12-09, when Warren moved the Mac's update code into
the shared core (`77c1742`) and later changes reached it (`c3c39c2`,
`d9879fd`, `737f377`, `3686a47`). The CLI was checked then. These go through
the installed app's agent. **Both passed.**

AK820 Agent built from `061be18` (0.6.2, the `.12` flasher bundled) was
installed for the test in place of JD's build from `83a1e49`, which was put
back afterward (a copy is in `~/Documents/ak820pro-app-83a1e49/`). A local
0.6.2 left installed would keep Sparkle from offering the release.

- **The writer test through a teardown** (`writer-test-kickstart.log`, the
  S1 part two procedure, `../firmware-s1-part2-20261209/s1.sh`):
  - Agent 45189 started writer PID 45613.
  - `kickstart -k` at 08:36:19. The writer was alive before and after.
  - The new agent 46069 logged that the launcher was gone and the same writer
    (PID and start time) was running on.
  - It reconciled exit 0 at `done`, complete: "it outlived it".
- **A request the agent must refuse** (`refused-request.log`): a feed signed
  with the tests' key, handed to the agent's inbox as the app writes it
  (`../firmware-f2-white-20261209/agent-request.sh`). The agent checks with
  the release key, so the transaction `ref062` stopped at `verified` ("the
  firmware feed's signature doesn't verify"): no attempt, no backup taken,
  and the keyboard still on USB.
