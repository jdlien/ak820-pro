# F4 on black, from the CLI on gremlin (2026-12-09, from 07:59)

The firmware updater's first flashes on Windows
([`plans/FIRMWARE-UPDATE-PLAN.md`](../../plans/FIRMWARE-UPDATE-PLAN.md), "F4";
[`plans/FIRMWARE-UPDATE-WINDOWS-HANDOFF.md`](../../plans/FIRMWARE-UPDATE-WINDOWS-HANDOFF.md)).
They are the Mac's F2 runs on white
([`../firmware-f2-white-20261209/`](../firmware-f2-white-20261209/README.md)),
repeated on black at gremlin with JD's go for each.

## Setup

- **Black** was on its cable to gremlin, slider on 2.4G. It started on
  `music-setting` rev 4, `45ffe4f400` dev (token `0x20834edd`;
  `../music-black-20261207/`).
- **`ak820`** was built as debug from main at `3686a47`, the shared update
  code on Windows' own calls. A debug build takes `--test-key`.
- **The flasher** was our fork at `ak820pro.12` (`9533cdd`), the hidapi
  build, `SonixFlasherC\sonixflasher.exe`.
- **The image** is v0.6.0's firmware source (deps.lock's pin `b4e2960b4f`,
  which holds black's Music commits and 7 more) built on gremlin as dev, so
  it keeps the raw-HID jump: `via-dev-b4e2960b4f0-20261209-075741.bin`,
  token `0x265f9aef`, 262,144 bytes, SHA-256 `25dff34c...b395`.
- **The test feed** `feed-c-b4e2960b4f0-dev.json` is Hutch's `feed-b` with
  its one test row replaced by this image, as `v0.6.102`. It's signed by the
  tests' key (`ak820 firmware test-sign`) and checked by `check-feed
  --test-key`. Black's own token isn't in it, so every run takes the dev-board
  path with `--confirm-unknown`.
- **The agent** was paused for each run (`Stop-ScheduledTask` on its task)
  and started again after it.
- **The battery log** was saved first, as `flash.sh` does:
  `~/Documents/ak820pro-battlogs/log-black-pre-f4-20261209-075916.csv`,
  135 entries.
- **The reference backup** was `ak820 firmware backup` before the first run.
  Each run's read-back is compared with it, ignoring `saved`. The read-backs
  are in `~/Documents/ak820pro-f4-black-20261209/`, outside the repository.
- **`reset-black.ps1`** restarts black's MCU with no hands, as
  `reset-white.sh` does: the dev jump, then the fork's `--reboot-only` at the
  location and arrival `ak820 usb` reports.

## The runs

| | Case | Result |
|---|---|---|
| A | dev to dev through the jump (`feed-c`), from the CLI | **Done in 42 s**: the jump at 07:59:33, the flasher started (PID 27512), its checksum OK at 08:00:08, QMK back at 08:00:11, the keymap, profiles and live settings restored and read back by 08:00:12, exit 0. Black ran `0x265f9aef`. The read-back was identical to the backup at once (keymap, lighting, profiles), and again after a cold restart. The agent synced the clock at its restart (+53.2 ms before, +0.2 ms after). |
| B | A forced checksum failure (`--test-flip`, to `0x20834edd` by `feed-d`) | Attempt 1 flipped byte `0x1000` in transit. The board's checksum read `0x96f1` against `0x96f0` expected (exit 1 at verify). The update flashed again from the same verified image without restoring between, and attempt 2's checksum was OK. **Done** in 74 s. Identical to its own backup after a cold restart. |
| D | A replaced image, same length (`feed-c`) | The transaction's `image.bin` was swapped for black's other build 0.4 s before the flasher started. The flasher refused: exit 2 at `refused`, `erase_started` false, "the file's SHA-256 isn't --sha256: nothing opened, nothing erased". Black was sent back with `--reboot-only`, still `0x20834edd`, its settings unchanged. |
| E | Cancel when the jump is logged (`feed-c`) | **Cancel won**: "cancelled before the flash; nothing was written". Black was sent back with nothing erased. The Mac's E was too late; here it wasn't, because update mode appears about 3.5 s after the jump on Windows, and the decision waits for it. |
| F | Cancel at the journal's `awaiting-bootloader` (`feed-c`) | Cancel won, as in E. The jump had already gone out: its log line comes after its reply wait (up to 2.5 s; the board resets without a reply), and the `ak820 firmware cancel` process takes longer to start than the jump takes to send. Black was sent back, nothing erased. So E and F both test a Cancel between the jump and the decision, like the Mac's F. |
| E2 | Cancel once the flasher has started (`feed-c`) | "too late to cancel: the authorize decision stands". The flash went on: **Done**, `0x265f9aef`, identical to its own backup after a cold restart. This is the Mac's E. |
| G | The CLI killed at "restoring the keymap" (`feed-d`) | The kill landed 0.8 s into the restore. The journal stood at `restoring`, unfinished. |
| I | `ak820 firmware retry` on G's update | Its recovery found the update at `restoring`, waited for the keyboard and restored from the journal's own set, without flashing: "Done (finished by the recovery above; nothing left to retry)", exit 0. That's the Mac's run I wording. Identical to the update's own backup after a cold restart, `0x20834edd`. |
| H | A short image (131,072 bytes) swapped in after the jump (`feed-c`) | Refused: exit 2 at `refused`, `erase_started` false, "the file is shorter than --length". Black was sent back, still `0x20834edd`. |
| Z | The closing flash, back to `0x265f9aef` (`feed-c`) | **Done**. Identical to its own backup after a cold restart. |

Every run's read-back after B is compared with **that update's own backup
set**, which is what it restored, as the Mac's runs were. The reference
backup taken before run A differs from the end state in one value only:
saturation 208 there, 204 since. Run B's own backup, taken at 08:26 before
its flash, already had 204, and the read-back after run A's cold restart
(08:02) still had 208. So the change came between the runs, not from an
update. The firmware's saturation step is 4 (`RGB_MATRIX_SAT_STEP`), which
is one press of saturation-down on black. Every update restored exactly what
it backed up.

**Black ends on `0x265f9aef`**, v0.6.0's source as dev, where run A put it.
Its keymap, lighting and profiles are as they were before run A, but for that
one saturation step. The agent was restarted at 08:33:20 and synced the
clock (+14.2 ms before, -2.5 ms after).

## The scripts

- `timed-update.sh`: one CLI update with an action at a set moment. The
  actions are a swap of the image, Cancel (when the jump is logged, at
  `awaiting-bootloader`, or once the flasher has started), and a kill at the
  restore. It's the Windows twin of white's.
- `readback.sh`: the cold restart (`reset-black.ps1`), then a backup
  compared with the newest update's own set. Its first version called Windows
  PowerShell 5, which refuses scripts on gremlin by policy, so B's first
  read-back wasn't cold. It now runs PowerShell 7 (`pwsh`), and B was read
  back cold after that (`after-b-cold`).
- `reset-black.ps1`: the restart, by `ak820 usb`'s exact location and arrival.

**Programming is slower on Windows: 16 KiB every 1.54 s, about 25 s for the
image**, against about 1.6 s on the Mac. That's 6 ms for each 64-byte feature
report through Windows' HID class driver, upstream's own path. Nothing is
wrong. But the board is erased for longer, so a mid-programming teardown is
easy to aim, and the window's words for that step should allow for it.

The flasher's first init answers "Updating Code Option Table from 0x0000 to
0xFFFF" and retries after 3 s. That's upstream's protocol learning the chip's
code option, and white's logs show the same.

## A finding in this folder's own script (fixed)

`reset-black.ps1` first read the bootloader's arrival time with
`Get-PnpDeviceProperty`. PowerShell's `DateTime` keeps microseconds and
dropped the FILETIME's last digit (`...748890` for `...748899`), so the
fork's `--reboot-only` refused: "the device at the location isn't the one
the agent authorized", exit 2. That's the check doing its job. Black waited
about 30 s in update mode, then went back by hand with the exact value
(08:01:46). Nothing was erased. The script now reads the location and
arrival from **`ak820 usb`** (new, Windows CLI), which lists the keyboard
and its update mode from the device tree exactly as the fork does and
opens nothing (`a-reset-2.log`: 5 s in update mode, QMK back).
