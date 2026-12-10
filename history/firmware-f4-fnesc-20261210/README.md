# F4: the morning's two `Fn`+`Esc` presses on black (12-10)

Gremlin's keyboard (black), JD at the board, one press at a time. Each step
passes only on its own evidence (codex, F4's fourth round). `run.sh 1|2`
ran them; `run.log` and `update.log` are their records, `step1.out` and
`step2.out` their whole output.

"J" is last night's test case J: the window's first real run, which
updated black from its dev build to v0.6.0's daily build with the agent's
task stopped and restarted mid-programming
(`../firmware-f4-window-20261209/`, transaction
`app-1796879505-3798120714`).

## Step 1: J's cold read-back (08:18-08:20)

Black on v0.6.0's daily build (`0xd9f6c353`, no raw-HID jump) at J's port.

- 08:18:50 the agent's task stopped; the run asked for the press.
- 08:20:14 update mode at the keyboard's own location (JD's `Fn`+`Esc`).
- `send-back.ps1`: the fork's `--reboot-only` at that location and
  arrival. Nothing erased: a cold start of the MCU.
- 08:20:19 the keyboard back on its firmware, at its location.
- 08:20:24 a fresh backup (`after-j-cold-082023`, build `0xd9f6c353`):
  keymap, lighting and profiles identical to J's own backup, but for their
  `saved` stamps. **PASSED.**

## Step 2: a release build through `Fn`+`Esc` on Windows (08:20-08:22)

The debug CLI updated black to its dev build (`0x265f9aef`) from feed C
(v0.6.102, the tests' key), from the daily build, which has no raw-HID jump,
so the update has to ask for `Fn`+`Esc`.

- 08:20:39 `cli-1796912439-268487000`: the backup, then the prompt
  ("Put the keyboard in update mode: press Fn+Esc, ...").
- 08:20:59 update mode seen (JD's press); the flasher started (PID 9984).
- 08:21:34 the flasher's checksum OK (programming ~34 s, including its
  waits).
- 08:21:37-38 the keymap, profiles and live settings restored and read
  back. Exit 0.
- 08:21:42 the dev build's jump, then `--reboot-only`: a hands-free cold
  restart. QMK back at 08:21:47.
- 08:21:51 a fresh backup (`after-fnesc-cold-082150`, build `0x265f9aef`):
  identical to the update's own backup. **PASSED.**
- 08:21:54 the agent's first clock sync on the new build: before +32.0 ms,
  after -0.1 ms.

Both send-backs print the fork's "Updating Code Option Table" line and one
retry. That's the flasher updating its own expected value, not a write to
the keyboard (`SonixFlasherC/sonixflasher.c`, ~line 699); every reset in
`../firmware-f2-white-20261209/` and `../firmware-f4-black-20261209/`
shows it too.

The backups are in `~/Documents/ak820pro-f4-black-20261209/`.
