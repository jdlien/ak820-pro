# The update-mode prompt worded by the keymap, on white (2026-12-10, 09:19)

The prompt for update mode (a build without the raw-HID jump waits for the
owner) is now worded by the firmware the keyboard runs, as before, and by
its keymap. The update's own backup is checked for `QK_BOOT` (`0x7C00`) at
row 0, column 0 of the Fn layers: 1 for the Win side of the switch, 3 for
the Mac side. If Fn+Esc is remapped on both, the prompt leads with the
menu. If it's remapped on one side, the prompt names the side that keeps it.
Every variant names Fn+Esc, and both apps' windows now show the agent's
words as they are. The variants are unit tests in `firmware/hw.rs`; the
keymap check is in `firmware/keymap.rs`.

On white, which runs v0.6.0's release build (no jump) with Fn+Esc on both
Fn layers (its backup: layer 1 and 3 `0x7c00`, layers 0 and 2 Esc `0x29`):
- A debug `ak820 firmware update` printed, after the backup:
  "Press Fn+Esc on the keyboard to continue. (Or press Fn and click the
  knob, then choose Diagnostics > Bootloader.)"
- `ak820 firmware cancel` came a second later. The command's own line in the
  log was overwritten by the update's output, which had the file open
  without appending.
- The update ended Cancelled at 09:19:42, after the wait's 15-second grace
  for a keyboard already on its way. Nothing was erased, and the keyboard
  never entered update mode (`0xd9f6c353` after).

The remapped variants weren't run on the keyboard. That would mean changing
JD's keymap; the unit tests cover them.
