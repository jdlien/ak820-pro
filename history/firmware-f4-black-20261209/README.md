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
