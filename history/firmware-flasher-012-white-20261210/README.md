# The flasher's `.12` on white, before its pin moves (2026-12-10, 08:33-08:35)

v0.6.2 moves `deps.lock`'s SonixFlasherC pin from `ak820pro.10` (`5902336`)
to `ak820pro.12` (`9533cdd`), the fork with Windows. On the Mac, two
changes reach the code: the version string, and `.12`'s stricter parse of
`--not-after` and `--registry-id`, which must start with a digit (a `-`
wrapped to a huge number before). Everything else is behind `_WIN32`.

**Passed.** The Mac app's flasher was built from the pin by
`scripts/build-macos-app.sh`, which checks it against `macos/fw_hw.rs`'s
`FLASHER_VERSION`, now `.12`. A debug `ak820` used it on white, which ran
v0.6.0's release build (`0xd9f6c353`, no raw-HID jump), going to
`via-dev-b4e2960b4f` (the test feed `feed-a`, `--test-key`):

- The update asked for `Fn`+`Esc` at 08:33:50. JD pressed it, and the
  flasher started at 08:34:25 (`writer.json`: `sonixflasher
  2.0.8-ak820pro.12`).
- Image checked, programmed, checksum OK. QMK was back, and the keymap and
  profiles were restored and read back. Done at 08:34:40.
- After a hands-free restart (`reset-white.sh` in
  `../firmware-f2-white-20261209/`), the keymap, lighting and profiles were
  identical to the update's backup. White runs `0xf14ac342`.
- The `.12` flasher refuses `--registry-id -5` ("invalid registry ID").

`update.log` is the run; `reset.log` the restart.
