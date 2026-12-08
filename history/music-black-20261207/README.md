# The Music setting on black (2026-12-07, 20:48-22:25)

The board test for [`MUSIC-DISPLAY-PLAN.md`](../../plans/MUSIC-DISPLAY-PLAN.md)
on black (gremlin's board), from Dandelion's brief relayed by Hutch. Warren
ran the hands-free steps and JD did the by-hand ones at the board. White
was untouched.

## The builds

| | Revision 3 | Revision 4 |
|---|---|---|
| `music-setting` | `e816bf0ead` | `45ffe4f400` (the Music page's preview, Title only renamed Music+clock) |
| Artifact | `via-dev-e816bf0eadd-20261207-204827.bin` | `via-dev-45ffe4f400a-20261207-215902.bin` |
| Token | `0x2db14ccc` | `0x20834edd` |
| Heap gap | 272 B | 272 B |
| Below the settings store | 2,820 B (image ends `0x3E8FC`) | 1,516 B (`0x3EE14`) |
| Flashed | 20:48 | 21:59, then again at 22:08 (step 8) |

Both are `radio-clock` `066ba5e215` plus the Music commits, so the dongle
clock is under them. Every `flash.sh` run exited 0 with the keymap
(720 B) restored and verified and the profiles and live settings restored
and read back. The first build of revision 3 failed on gremlin at
`build.sh`'s new image check: MSYS2's mingw64 `python3` is a native Windows
Python, so it printed CRLF and bash's arithmetic stopped at the `\r`.
Dandelion fixed that in `79a33f3`.

`Fn`+`M`: VIA's stored keymap overrides the firmware's, so `MUSIC_MODE`
(`0x7E19`) was set at (4, 8) on layers 1 and 3. Both held `KC_TRNS`
before, and layer 0 there reads `KC_M`. The keymap backup was dumped again
with the new binding in it. This needed JD's OK.

## Hands-free

- **The menu walk** (`menu_p1a_board.py`):
  - On revision 3, 140 steps and one FAIL: "Lock lights: 11, not 1 + 25".
    The script expected 8% a fast detent, but the board's `MENU_FAST_PCT`
    has been 3 since 11-04, so this was not the Music change.
  - On revision 4, with the script reading the tier from `config.h`
    (`79a33f3`), the first run crashed opening `config.h` as cp1252.
    `1e64a85` opens it as UTF-8.
  - With that fixed: **PASS, 149 steps**, the slowest settle 427 ms, the
    longest pass 7.5 ms, none over 15 ms. The walk covered:
    - the Music page, across all four values, with Music+clock's preview
      ticking for 3 s, then cancelled;
    - Diagnostics, including System info;
    - Help's two rows, Shortcuts and More info, with their second pages.

  Outputs: `menu_p1a_board-r4.{txt,json}`, and revision 3's
  `menu_p1a_board.{txt,json}`.
- **Bootloader from Diagnostics, and the round trip** (`menu_boot_board.py`):
  "PASS: 0C45:7140 after 3.4 s". The backups were refreshed first, because
  `flash.sh` can't dump from a bootloader that's already entered. `flash.sh`
  of the same artifact brought the board back with "music music+clock" and
  the 8px face, both non-default values. Output: `menu_boot_board-r4.txt`.

## By hand (JD, a track playing; revision 4)

- **On USB:** the four values by `Fn`+`M` and by the menu, the fonts, and
  the preview. JD: "everything is looking fantastic".
- **Cable out**, slider on 2.4G, from 22:10:48:
  - **g, a seek while Off:** pass. The board kept the clock alone.
    `Fn`+`M` to Elapsed showed the new position at once, a couple of
    seconds behind the player, which isn't new.
  - **h, an expired lease:** pass. The daemon's task was ended at 22:12:42
    with no clear sent. The band went back to the clock after about 20 s.
  - **i, Lights out:** pass. In Off, "Music off" lit the screen, then a new
    song stayed dark. In Elapsed, "Music time" lit it, then a new song lit
    it again.
  - **j, a deep sleep's wake:** pass.
    - Elapsed: dark until the song came back about 2-3 s later. That is
      the radio re-qualifying ("silent -> qualified" at 22:17:06), then the
      play time with no stale clock.
    - Music+clock: the clock and the song, no play time.
    - Off: dark.
    - `Fn`+`M` right after the waking key: "Music time", then the play time
      at the next light-up.
    - In Lights out it's the song's return that lights the screen, not the
      waking key.
  - **k, the same-pass stress:** not run, because no track over an hour was
    to hand.

## Health

| | Before (rev 3) | Before (rev 4) | After JD on USB | After cable out (953 s since 22:08) |
|---|---|---|---|---|
| `count_ge_25ms_nonflash` | 0 | 0 | 0 | 0 |
| `count_ge_25ms` | 0 | 0 | 0 | 0 |
| `loop_gap_max_ms` | 5 | 5 | 7 | 22 (a flash write) |
| `blit_gap_max_ms` | 5 | 5 | 6 | 8 |

No blit faults and no watchdog event. The board slept and woke several
times with no reset in between.

JD gave the go for the merge, the dongle clock included, once these
passed. Not yet: pinning `deps.lock` and tagging, which wait for the dongle
clock's revision 3 to pass G2.
