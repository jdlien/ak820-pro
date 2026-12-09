# F2 on white, from the CLI (2026-12-09, 04:29-04:42)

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
to the 04:29 backup taken before run A. **White ends on `b4e2960b4f` dev
(`0xf14ac342`): v0.6.0's own source, with the jump.**

D and H ran with the jump, not on a build without it as the plan proposes:
the swap landed in the second between the jump and the flasher's start. The
flasher's refusal proves it landed first.

## The finding (fixed)

After an interrupted restore, `ak820 firmware retry ID` ran recovery first,
which finished that very update. The retry then said `error: done (from
None): nothing the owner can retry` and exited 1, so a success read as a
failure. It now notices that recovery finished the update it was asked to
retry, says so, and exits 0 (run I).

## Not covered here

- **The agent's own path:**
  - its job torn down mid-flash (`kickstart -k`, and unregister and register);
  - the agent killed after QMK returns and before the restore.

  The installed agent takes only feeds signed with the release key, which
  stays in JD's keychain. The two feeds for it are ready in
  `~/Documents/ak820pro-f2-white-20261209/`. S1 part two, the same teardowns
  with a harmless writer, passed the same morning
  (`../firmware-s1-part2-20261209/`).
- **A release build through `Fn`+`Esc`:** needs JD's hand.
- **QMK late to return, and a second keyboard in update mode:** can't be
  arranged with no hands or a second board.
