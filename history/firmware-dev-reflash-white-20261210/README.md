# White back to a dev build (2026-12-10, 14:40)

White ran v0.6.0's release build (`0xd9f6c353`, no raw-HID jump) after JD's
update from the 0.6.2 app. For the settings-window work it needs a dev
build again, so the next flashes need no hands. JD put it in update mode
(Fn+Esc) himself, so there was no backup taken just before.

- The bundled `.12` flasher, in its strict mode (`flash.log`, `evidence/`):
  the image checked by SHA-256 and length before the open, only the update
  mode at 51589632 with its registry ID, and a two-minute `--not-after`.
  `via-dev-b4e2960b4f-20261208-121033.bin` (`0xf14ac342`): checksum OK,
  QMK back at 14:40:45.
- The settings were restored from the newest backup, the 09:19 one
  (`cli-1796915965-021771000`, taken by the prompt test), with `ak820
  firmware restore`. They read back identical to it (`restore.log`).
  Anything changed on the keyboard between 09:19 and 14:40 went back.
