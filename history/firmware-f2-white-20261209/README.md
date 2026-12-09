# F2 on white, from the CLI and the agent (2026-12-09, 04:29-05:36)

The first real flashes by the firmware updater
([`plans/FIRMWARE-UPDATE-PLAN.md`](../../plans/FIRMWARE-UPDATE-PLAN.md), "F2"),
run hands-free with JD's go while he was away. **Every case passed.** One
finding, in the CLI's wording, was fixed and run again.

## Setup

- White on its cable to Buzz, starting on `db2499171c` dev (token
  `0x6536cbc3`), JD not typing.
- `ak820` built as debug from `0c4fff9`. A debug build takes `--test-key`,
  the tests' own signing key (RFC 8032's first vector, refused by a release
  build), so these runs need no release signature. The flasher is the fork
  at `ak820pro.10` (libusb), `SonixFlasherC/sonixflasher`.
- Two test feeds, each naming one provenance-named dev artifact, so every
  flash goes in through the dev build's raw-HID jump and needs no `Fn`+`Esc`:
  - `feed-a`: `via-dev-b4e2960b4f` (v0.6.0's source with the jump, token
    `0xf14ac342`), as `v0.6.99`;
  - `feed-b`: `via-dev-db2499171c` (white's own build, `0x6536cbc3`), as
    `v0.6.100`.

  Each feed's history is the bundled table plus its one test row. The source
  build is never in it, so every run is the dev-board path with
  `--confirm-unknown`.
- AK820 Agent's job paused (`SIGSTOP`) for each run, with `--anyway`.
- The battery log was saved first, as `flash.sh` does:
  `~/Documents/ak820pro-battlogs/battlog-white-pre-f2-20261209-042944.json`.
- `reset-white.sh` restarts the MCU with no hands: the jump, then the fork's
  `--reboot-only`. The settings then come back from the emulated EEPROM in
  flash, as after a power cut.
- Each restart is followed by `ak820 firmware backup`, compared with the
  update's own backup set, ignoring the `saved` stamps. The read-backs are
  in `~/Documents/ak820pro-f2-white-20261209/readbacks/`, outside the repo.
- `timed-update.sh` runs one update and fires a test action at a set
  moment. Every log here is stamped with the wall clock.

## The runs

| | Case | Result |
|---|---|---|
| A | dev to dev through the jump (`feed-a`) | **Done in 18 s**: jump, flash, checksum OK, QMK back, keymap and profiles restored and read back. After a restart, keymap, lighting and profiles were identical to the backup. |
| B | Forced checksum failure (`--test-flip`, `feed-b`) | Attempt 1 flipped byte 4096 in transit: the board's checksum read `0x1058`, `0x1057` expected (`cause` board). The update flashed again from the same verified image without restoring, and attempt 2 passed. **Done**, token `0x6536cbc3` (attempt 2 wrote it), identical after a restart. |
| D | Replaced image, same length | `image.bin` replaced by the other dev build the moment the jump was sent. The flasher refused: exit 2, stage `refused`, `erase_started` false ("the file's SHA-256 isn't --sha256: nothing opened, nothing erased"). The keyboard was sent back, still `0x6536cbc3`. |
| E | Cancel just after the jump | `too late to cancel: the authorize decision stands`. With the jump, the decision comes within a second. The flash went on and finished (**Done**). |
| F | Cancel while waiting for update mode | Recorded before the decision. The keyboard still entered update mode, then was sent back by `--reboot-only`: no attempt, nothing erased, still `0xf14ac342`. |
| G | Restore killed (`SIGKILL` at "restoring the keymap"), then `ak820 firmware retry` | The journal stood at `restoring`. The retry's recovery resumed it from the journal's set and it read back **Done**, identical after a restart. Finding below. |
| H | Short image (131,072 bytes) | Refused before the open: exit 2, `refused`, "the file is shorter than --length". Keyboard sent back, still `0x6536cbc3`. |
| I | G again, with the fix | `Done (finished by the recovery above; nothing left to retry)`, exit 0. Identical after a restart. |

After the last restart, white's keymap, lighting and profiles were identical
to the 04:29 backup taken before run A.

D and H ran with the jump, not on a build without it as the plan proposes:
the swap landed in the second between the jump and the flasher's start. The
flasher's refusal proves it landed first.

## The finding (fixed)

After an interrupted restore, `ak820 firmware retry ID` ran recovery first,
which finished that very update. The retry then said `error: done (from
None): nothing the owner can retry` and exited 1, so a success read as a
failure. It now notices that recovery finished the update it was asked to
retry, says so, and exits 0 (run I).

## The agent's own path (05:33-05:36)

These cases go through the installed AK820 Agent, built from `0c4fff9`
(`../firmware-s1-part2-20261209/`). The app writes its request into the
agent's inbox; here `agent-request.sh` writes it by hand. The feeds are
`feed-dev-*.json`, the same JSON as `feed-a` and `feed-b`, signed by JD
with the release key at 05:32. The signatures were checked with the
installed `ak820 firmware check-feed` and deleted after the runs.
`agent-teardown.sh` runs a case. `agent-readback.sh` restarts the MCU and
reads back, with the agent paused only for that. The times below are epoch
seconds, from `flasher.log`'s lines and the journal's note.

| | Case | Before the teardown | The replacement's observation | After it | Result |
|---|---|---|---|---|---|
| J | `kickstart -k` mid-programming (`f2kick1`, to `0x6536cbc3`) | writer PID 29282 (start 1796816026.964655); `Flashing device`, then `programming 16384 of 262144` at 34.799; teardown at 34.856 | "the writer (PID 29282, ...) runs on, its result not yet written, after its coordinator (PID 55482) is gone; seen by PID 30002 at 1796816035341190000 ns" | `programming 114688` at 35.416 through `245760` at 36.257 | One attempt. The writer's result matches its record (PID, start time), exit 0 at `done`. `restoring by process PID 30002`, and the status file's PID is 30002. Identical after a restart. |
| K | The app's unregister and register mid-programming (`f2rereg1`, to `0xf14ac342`) | writer PID 31400 (start 1796816079.224787); `programming 16384` at 87.085; teardown at 87.138 ("before: 1; unregistered; registered; after: 1") | the same note: coordinator PID 30002 gone, seen by PID 32115 at 1796816087567515000 ns | `programming 98304` at 87.609 through `245760` at 88.531 | One attempt, the result matching, exit 0. `restoring by process PID 32115`, which the status file agrees with. Identical after a restart. |
| L | `kickstart -k` with QMK back, before the restore (`f2prerestore1`, to `0x6536cbc3`) | QMK at location 51589632 at 05:35:33.327, the journal at `flashed`; teardown at 05:35:33.338 | the new agent's log: `resuming at flashed` | `restoring by process PID 34504` (the status file's PID) | Done. Identical after a restart. |

Programming takes about 1.6 s (16 KiB every 0.1 s). So the teardown
fires at the first progress line past 0, and the replacement saw the writer
within about 0.5 s of it.

## Through the window, and a release build through `Fn`+`Esc` (06:14-06:21, JD at the board)

JD put v0.6.0's own signed feed on the v0.6.0 release
(`scripts/release-firmware-feed.sh v0.6.0 --to v0.6.0`). The released v0.6.0
app has no updater, so no one else sees it. The app was switched on with
`FirmwareUpdatesEnabled` and relaunched to read the feed.

| | Case | Result |
|---|---|---|
| N | JD's update from the window (F3's core): white's dev build to the v0.6.0 release (`app-1796818462-1658727561`) | The window offered v0.6.0 for a development build. JD kept the usual panel, confirmed, and clicked Update. The jump, one attempt, checksum OK, restored and read back. **Done in 18 s**; white ran `0xd9f6c353`, the release binary. |
| M | From that release build, which has no jump, back to `db2499171c` dev through `Fn`+`Esc` (CLI, `feed-b`) | The update asked for `Fn`+`Esc` at 06:15:44 and waited. JD pressed it about five minutes later, and the flash began at 06:20:48. **Done**, `0x6536cbc3`, identical to the 04:29 backup after a restart. |

JD's notes on the window: it can't be moved (it opens as a sheet over the
main window), two lines are cut off, and the text needs serious copy
editing; the finished screen shows the agent's log notes. Taken in the next
commit.

**White ends on `db2499171c` dev (`0x6536cbc3`), where it started**, its
keymap, lighting and profiles identical to the 04:29 backup.

## Not covered here

- **QMK late to return, and a second keyboard in update mode:** can't be
  arranged with no hands or a second board.
- **F3's other cases:** quitting and reopening the app mid-update, a
  duplicate request, Cancel at the handoff, the stale repair and a Sparkle
  update arriving mid-update.
