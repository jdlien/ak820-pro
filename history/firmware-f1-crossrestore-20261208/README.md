# F1's cross-restore with the Python tools, on white (2026-12-08)

The hardware half of F1's gate in
[`plans/FIRMWARE-UPDATE-PLAN.md`](../../plans/FIRMWARE-UPDATE-PLAN.md):
`ak820 firmware backup|import|restore` against `ak820keymap.py`,
`ak820lighting.py` and `ak820profiles.py`, each tool reading what the other
wrote. **Passed**, with one finding shared by both tools (the macros, below)
and one part not covered (the Windows side's profile).

## Setup

- White on the cable, build `0x6536cbc3` (`clock-tracking`, dev).
- `ak820` built in release from `d42516d`; the Python tools from the same tree.
- AK820 Agent's job paused (`launchctl kill SIGSTOP`) from 18:52:41 to
  18:54:43; `--anyway` on every `ak820 firmware` command. JD wasn't typing.
- The board's state: 4 layers, the knob mapped on all four (layer 2 its own),
  no macros (0 of 18 bytes), three profiles (slot 1 loaded on the Mac side,
  nothing on the Windows side), the live settings.
- The backups are in `~/Documents/ak820pro-f1-crossrestore-20261208/`, outside
  the repo. The comparisons skip `saved`, `_comment` and Python's `decoded`:
  both tools stamp the time, and only Python writes the decoded copy.

## What ran

1. **Read parity.** Python's three dumps (`py0`) and `ak820 firmware backup`
   (`rs0`): identical in every other field.
2. **Rust writes, Python reads.** A changed copy of `py0` (`p1`):
   - layer 1, row 0, column 5: `KC_TRNS` to `KC_F24`;
   - layer 1's knob reversed;
   - one macro, "a" (bound to no key);
   - profile 3 renamed "F1 test", its CRC recomputed;
   - the live brightness 33 to 40 (and `lighting.json` to match).

   `ak820 firmware import`, then `restore`: "keymap restored and read back
   (2 macro bytes)", "profiles and live settings restored and read back".
   Python's dumps of the board (`py1`) are identical to `p1` and differ from
   `py0` in all six places, so a restore that wrote nothing would have failed.
3. **Rust's lighting restore alone.** A set with no profiles (as from a
   firmware before them), the brightness 50: "lighting restored and read
   back", and Python reads 50.
4. **Python writes, Rust reads.** `ak820keymap.py restore` and
   `ak820profiles.py restore` from the Rust backup's own files (`rs0`), in
   `flash.sh`'s order. `ak820 firmware backup` (`rs2`) is identical to `rs0`
   but for the macro, below.
5. After clearing the macro by hand, both tools read the starting state
   exactly (`py3` = `py0`, `rs3` = `rs0`, `py3` = `rs3`).

## The finding: a restore keeps the board's macros when the backup has none

Both keymap restores skip the macro write when the backup's macros are empty.
The Rust port matches the Python tool here, so parity holds. Restoring a
backup with no macros onto a board that has some (step 4) leaves those
macros. After a flash it can't matter, because the flash erases the EEPROM.
It matters for a plain restore of an older backup. The test macro was cleared
with one `SET_MACRO_BUFFER` of two zero bytes, and read back empty.

**Fixed the same evening in both tools:** when the backup carries a macro
buffer with no macros (a backup from before P5a has no buffer, and leaves the
board's alone) and the board's buffer has macros, the restore clears them, in
QMK's order, and reads the buffer back. On white at 20:37, a test macro set
by hand was cleared by `ak820 firmware restore` and by `ak820keymap.py
restore`.

## Not covered: the Windows side's profile

The gate asks for both sides of the Win/Mac switch. This board had a profile
loaded on the Mac side only (`W` none). The switch's record (`mac`) and the
Mac side's slot round-tripped. A Windows-side slot needs one chosen on the
board, with the switch on Windows.

## Seen after

When the agent resumed (18:54:43), its first sync read the board 106 ms
ahead. Its sync 5.5 minutes earlier, before the restores, read it 12.5 ms
behind (and `ak820 clock --raw --anyway` agreed 12 s later). That is about
350 ppm fast while on the cable. Unexplained. The cause may be the restores'
EEPROM writes or the live settings' apply. Or it may be the board's move from
the radio's frame trim to USB's discipline, which takes a few minutes to
settle. The agent sets the clock at its next sync, so the restore's result
doesn't depend on it.
