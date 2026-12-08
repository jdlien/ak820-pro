# How the dashboard shows what's playing: a Music setting (plan, revision 4, 2026-12-07)

**Status: released in v0.6.0 on 12-08, from `b4e2960b4f`.** On the mainline
since 12-07 (`ak820pro-jdlien` fast-forwarded from `0d8da8b797` to `45ffe4f400`, revision 4, with the
dongle clock's `radio-clock` under it, then to `8e10d62e13`, the VIA keymap
regenerated with `Fn`+`M`). On 12-08 the dongle clock's tracking fix
(`clock-tracking`: main's agent sends dongle frames every 60 s, which only
that fix trims) was merged on top, `b4e2960b4f`, the release's source; its
G2 run 2 is deferred to after the release. The merge touches none of the
Music setting's files. Its builds: daily 26,720 B below the settings store
(heap gap 1,768 B), dev 356 B (heap gap 256 B).
Revision 4 passed on black (`history/music-black-20261207/`): the board
walk, Bootloader from Diagnostics, the flash round trip, the cable-out cases
and JD's eye; not run there, the same-pass stress with a track over an hour.
White has run it since 23:14 12-07 in `clock-tracking` (`db2499171c`); the
daemon's health read at 12:10 12-08: no stall >= 25 ms, the loop's widest
gap 10 ms. **The same-pass stress passed on white at ~12:20 12-08**: a DJ mix
over an hour with a two-line title, Elapsed in the small face from the start
(`0:mm:ss/1:mm:ss`, 15 characters against the big face's 12); `Fn`+`M` then
Caps Lock at the play time's second edges, twice around the four values (each
owner change and Elapsed to Remaining past an hour among them); `Fn`+`D`'s
`stall>25` 0 before and after (`stall>10` 4 before). Revision 3
answers
codex's review of revision 2, and its review of the code after
([`review-codex-music-plan-2026-12-07.md`](review-codex-music-plan-2026-12-07.md),
every finding of both dispositioned). It's built on `music-setting`
(qmk_firmware-ak820pro, from `radio-clock` `066ba5e215`) while the dongle
clock's accuracy gate runs
(`plans/RADIO-CLOCK-PLAN.md`, G2), which it then joined on the mainline.

**Revision 4** (after the page was seen on a board): the Music page shows
a preview under its options, the dashboard's song and band as the value
under the cursor would show them, the band's clock live in its own format;
**Title only is renamed Music+clock** (`Clock` on the 10px top level,
`Music+clock` from `Fn`+`M`); the 10px page drops its samples for the full
names. Dev's flash margin falls to 1,524 B. Codex reviewed it
(the review file's last sections).

**Revision 3** (codex's reviews): Music takes nodes 11 and 12 and Shortcuts
keeps 13; the host's restore strips Music's bits for an older firmware, as it
does the face's, and refuses a damaged backup record first; a staged repaint
of the song's lines draws no icon once they're hidden, and the icon's damage
is kept until it's repaired; the wake waits for the clock's own paint;
`build.sh` checks the image against the settings store; the board scripts name their rows and stop at the first
surprise; the fakes are the harnesses', not `menu_fixture.c`'s; the board list
gains codex's cases.

**Revision 2** (Dandelion, from the code at `066ba5e215`, after Hutch's
handover) added "The build", below, and changed four things in revision 1:
- **Help drops "Using the menu" and "Customizing"** (JD's decision, through
  Hutch): to reach the first you already have to know how to use the menu,
  and the people who flash this firmware don't need the second. Help keeps
  Shortcuts and More info. Their content isn't moved: the README and More
  info's QR code cover it. This frees the two menu nodes Music needs (see
  "The node limit").
- **Past an hour, Remaining stays 20 px.** The elapsed readout's rule is the
  string's width, not the hour: it drops to 13 px only past 12 characters,
  and `-1:02:03` is 8.
- **Title only's sample (Music+clock's since revision 4) is the clock's hours and minutes**, without seconds
  or AM/PM, because more doesn't fit beside the label (`Title only` and
  `10:45 PM` are 21 of the 8px face's 20 columns): `13:45` in 24 h, `1:45` in
  12 h, `Dec 7` for the date, and nothing when the clock is Off.
- **A downgrade costs more than the clock format.** An older firmware checks
  every field of a profile record, so a profile saved with Music other than
  Elapsed reads as invalid there and is shown as empty, and a Save new can
  overwrite it. (Revision 3: `flash.sh`'s restore strips the bits for it.)

## What it is

One setting, four values, for how the dashboard shows a song. While a track
plays, the play time already takes over the clock's band (`2:34/18:45`,
[docs/display.md](../docs/display.md), "Playback position"), so the setting
decides two things, the song's lines and that band:

| Value | The song's two lines | The clock's band while playing |
|---|---|---|
| **Elapsed** (the default: today's behaviour) | shown | `2:34/18:45` |
| **Remaining** | shown | `-16:11` |
| **Music+clock** | shown | the clock, as set on the Clock page |
| **Off** | hidden | the clock |

- **Remaining** is the duration less the position, with a leading minus, in
  the elapsed readout's face and rules: 20 px, and 13 px only when the string
  is too wide for it, which a single time never is (`-1:02:03` is 80 px of
  the panel's 128). A track without a duration (a stream, a browser that
  reports none) shows the elapsed position, as now.
- **Music+clock** never lets the play time take the band. The clock keeps
  whatever format the Clock page set, Off included, so the band can be empty.
- **Off** draws no host text and no play time. The board still takes what
  the host sends and keeps it, so switching back shows the song at once,
  without waiting for the agent's next send. A paused track, the media key's
  freeze and the 20 s expiry behave as now in every value. In Lights out, a
  new song lights the screen in every value but Off, where nothing shows.
- Firmware only: the board decides what to draw, so it works the same from
  the Mac and Windows, over USB, Bluetooth and the dongle, with no agent
  change. (Later, and optional: an agent that reads the setting could skip
  sending text while it's Off, sparing the radio and the lock lights.)

## The menu

**A Music row takes Bootloader's place on the top level, and Bootloader
moves into Diagnostics.** The top level stays at fourteen rows: two pages in
both faces, no third. Bootloader is the least-used row there, and `Fn`+`Esc`
does the same thing; whoever needs it often can bind it.

```
Lighting           ▶
Screen           52%
Connection      BT 1
Power       Balanced
Indicators         ▶
Clock            24h
Battery      Percent
Profiles      Gaming
Music        Elapsed      <- Bootloader's place
Font       10px bold
Reset settings     ▶
Diagnostics        ▶
Help               ▶
Exit
```

- The row's value is the value's name: `Elapsed`, `Remaining`,
  `Music+clock`, `Off` in the 8px face; in the 10px faces (15 columns, the
  icon and a space before the value: 7 cells) `Elapsed`, `Remain`, `Clock`,
  `Off`. Its icon is a pair of notes: in the 8px face Cozette's own
  (`nf-fa-music`, U+F001, two cells, `0xAE`-`0xAF`, through
  `scripts/gen_mono_font.py`'s ICONS); in the 10px faces FontAwesome Solid's
  `music` at 12 px, the set's 26th (`ICON12_MUSIC` 25), added to the template
  in `~/Documents/ak820pro-icons`, approved on the board 12-07.
- **The name Music+clock** (revision 4; Title only before): the value keeps
  the song's lines and leaves the band to the clock, which "Title only" didn't
  say. The 10px top level has 7 cells for it, so `Clock` there.
- **The label: "Music"** (settled 12-07), the plainest word for what most
  of it is. "Media" would be more exact for videos and podcasts, but less
  obvious at a glance.

**The Music page (title `Music`) shows what each value does** (revision 4).
In the 8px face each option ends in what the clock's band will show, as the
Clock page's options show their format. Under the options, a grey rule and
a preview: the dashboard's song and band as the value under the cursor would
show them (on Back, the saved value's). The cursor on Music+clock:

```
◀ Back
■ Elapsed  2:34/3:45
  Remaining    -1:11
  Music+clock  13:45
  Off
────────────────────
▶ Artist name
Song title
      13:45:01
```

On Off, the song's lines empty and the band the clock. In the 10px faces (15
columns) the options are the names alone, and the preview has room for the
title and the band:

```
◀ Back
■ Elapsed
  Remaining
  Music+clock
  Off
───────────────
▶ Song title
     -1:11
```

(the cursor on Remaining)

- The samples and the preview's readouts are fixed (`2:34/3:45`, `-1:11`).
  Music+clock's sample is the clock's hours and minutes (`13:45`, `1:45` in
  12 h, `Dec 7`; nothing when the clock is Off): more doesn't fit beside the
  name. The preview's band is the clock as the dashboard shows it in its
  format (`13:45:01`, `1:45:01 PM`, `Dec 7, 2026`; empty when the clock is
  Off; unset, the dashboard's midnight, `00:00:00` or `12:00:00 AM`, and
  the date's dashes), live, so Music+clock and Off read as the clock and not
  as a play time.
- The preview's song is a fixed `Artist name` and `Song title` with the
  dashboard's green play triangle; Off leaves those lines empty. The band is
  in the bold face (Terminus Bold, its rows 1-14 in the 8px face's 14-row
  row), set apart from the song as the dashboard's clock is; in 10px the
  title is bold too, in the regular face as well, as the dashboard keeps it.
- Selecting saves, as the Clock page does. The menu holds the whole panel,
  so the dashboard can't show through it: the preview draws its likeness.

**Diagnostics gains Bootloader**, after System info, with its page
unchanged (the question, the reserve's refusal), without the top level's
icon, as the page's other rows, and its title with Diagnostics' chip, as
System info's since it moved there:

```
◀ Back
System info        ▶
Bootloader         ▶
Health page        ▶
Reset counters     ▶
```

**Help keeps Shortcuts and More info:**

```
◀ Back
Shortcuts          ▶
More info          ▶
```

## `Fn`+`M`

Cycles the four values in the page's order (Elapsed, Remaining, Music+clock,
Off, Elapsed), and names the new one in the status band, as `Fn`+`C` does
for the clock: `Music time`, `Music left`, `Music+clock`, `Music off` (12
characters at most, the overlay's limit).
- **A new custom keycode,** `MUSIC_MODE`, appended to the
  `ak820pro_keycodes` enum after `PROF_PRV` and to `via.json`'s
  `customKeycodes[]` at index 25 (append only:
  `scripts/check_via_sync.py`), and bound to `Fn`+`M` on both Fn layers in
  `keymaps/via/keymap.c` and `keymaps/default/keymap.c` (`_______` on both
  today).
- ⚠️ **VIA's stored keymap overrides the firmware's default,** and
  `flash.sh` restores it, so an existing board keeps whatever its `Fn`+`M`
  held (transparent on ours) until it is bound: in VIA on both Fn layers, or
  in a copy of an `ak820keymap.py dump`, edited and restored (the tool has no
  bind of its own). A fresh board gets it. The release notes say so.
- **The VIA keymap is generated** (`scripts/keymap_to_c.py` from the board's
  dump, never edited by hand). `MUSIC_MODE` went in at `Fn`+`M` by hand until
  JD's call (12-07): `Fn`+`M` the default on both boards, and the file
  regenerated from white's dump of 12-07 23:22, which has it on both Fn
  layers (`8e10d62e13`). The regeneration carried white's two other changes
  too: Play/Pause where the file had F19 (the bench presser's key) on both
  base layers, and the profile keys on `Fn`+`A` and `Fn`+`S`. Black has
  `Fn`+`M` bound on layers 1 and 3 as well. The `default` keymap is the stock
  layout, with no `Fn`+`C` either, and is left alone.
- Help's Shortcuts gains the line (`Fn+M      music`; Large: `Fn+M    music`),
  and `Fn+Esc` stays listed there for the bootloader.

## Where it's saved

The profile record is full (27 bytes, every byte assigned:
`menu/profiles.h`), so the value goes into **spare bits of the clock
format's byte**, beside the clock it shares a band with:
- **The live setting:** `kb_eeconfig`'s `clock_mode_p1` byte keeps the clock
  plus one in bits 0-2 (1-6; 0 unset) and takes Music in bits 3-4 (0
  Elapsed, 1 Remaining, 2 Music+clock, 3 Off). Bits 5-7 stay 0. A zeroed or
  older byte reads Elapsed. A byte with any of bits 5-7 set, or a clock past
  6, is garbage as a whole: the default clock and Elapsed.
  `kb_eeconfig_set_clock_mode()` keeps the Music bits and the new
  `kb_eeconfig_set_music_mode()` keeps the clock's.
- **The profile record:** `PR_CLOCK` keeps the clock (0-5) in bits 0-2 and
  takes Music in bits 3-4. `body_ok()` takes a clock under 6 and nothing in
  bits 5-7. A capture packs both, a load applies both, and the `*` compares
  the byte, so a Music change stars the active profile as any setting does.
- In profiles like every other display setting: saved, loaded, the Win/Mac
  switch's last record, shown in `hostagent/ak820profiles.py` (`music
  elapsed` beside `clock 12h:ss`), restored by `flash.sh` through the live
  record. Reset settings puts Elapsed back (the defaults' clock byte has no
  Music bits).
- ⚠️ **A downgrade:** a firmware from before reads a live byte with Music's
  bits set as garbage and shows its default clock format until the clock is
  set again, as with the battery readout's Icon-only bit. **And it rejects a
  whole profile record with them set** (`body_ok()` checks the clock's
  range): such a profile reads as empty there, and a Save new can overwrite
  it; an upgrade back finds any it didn't overwrite. **`flash.sh`'s restore
  onto it** (`hostagent/ak820profiles.py`) is refused at the live record's
  apply, or the whole block's commit, by one record with the bits, so it
  sends each again with Music cleared (Elapsed), newest first, before Icon
  only's and the face's fallbacks. The release notes say so.

## The build

### The node limit

`N_COUNT` is exactly 64 at `066ba5e215` (`menu.c`'s
`_Static_assert(N_COUNT <= 64)`), because `row_sig()`'s `RK_ITEM` signature
keeps the node in bits 8-13, and only `N_FREE14` was free. Music needs two:
its page and top-level row (`N_MUSIC`), and its options (`N_MOPT`, the value
in `val`, as Font's `N_FOPT`).

Dropping Help's two topics frees nodes 11 and 12. **`N_MUSIC` is 11,
`N_MOPT` 12, and Shortcuts keeps 13 as `N_TOPIC0`, the one topic** (codex: so
its screen id, 29, doesn't move); `N_FREE14` stays free. No other node
renumbers. `N_COUNT` stays 64, so neither
the slot's 16-bit signature nor `row_sig()` changes. The alternatives, kept
for the record: widening every signature to 32 bits (`ms_slot_t` 4 B to 8 B,
96 B of RAM against the dev build's 272 B heap gap), or reusing `N_FOPT` with
Music's values offset in `val` (every Font code path would then have to ask
which page it is on).

What follows the topics:
- `scripts/gen_menu_text.py`: `TOPICS = ["Shortcuts"]` and
  `TOPICS_L = ["Shortcuts"]`, so `MENU_HELP_TOPICS` is 1; FACTS loses its two
  checks, whose numbers were in "Using the menu".
- `menu.c`: `MENU_HELP_TOPICS == 1` asserted, `help_rows = {N_BACK, N_TOPIC0,
  N_MORE}`, `is_topic()` and `label_of()` for the one node, titles `T_TOPIC0`
  alone (the title ids after it keep their numbers). `RK_TEXT`'s signature
  `(node - N_TOPIC0) << 11` is 0 for Shortcuts, still apart from More info's
  4 and the Font note's 7.
- `plans/MENU-TEXT.md`: the two topics' blocks in both faces removed, a note
  where they were.
- The board scripts: `scripts/menu_p1a_board.py` names Diagnostics' rows
  (System info 1, Bootloader 2, Health 3, Reset counters 4, the probe 5) and
  walks Help's Shortcuts and More info by node, and it **stops at the first
  step whose owner, screen or cursor isn't the one expected**, before any
  further click (codex: its old row 2 for Health would have opened
  Bootloader's question, and its next click confirmed it).
  `scripts/menu_boot_board.py` goes through Diagnostics, checking each
  screen.

### The menu (`menu/menu.c`)

- `top_rows[]`: `N_MUSIC` in `N_BOOT`'s place. `diag_rows[]` (both builds'):
  `N_BOOT` after `N_ABOUT`, so `DIAG_ROW_HEALTH` is 3.
- `N_BOOT` loses its row icon (`icon_of()`), so it lines up with Diagnostics'
  other rows; its page's title keeps the icon (`T_BOOT`'s, through
  `MT_I_BOOT` directly).
- `N_MUSIC`: a choice (`is_choice()`), its rows `Back` and four `N_MOPT`
  (`row_count()`, `row_node()`), `saved_row()` from the latched model,
  activate's choice branch commits `env_music_set()`, the top level's value
  from the latch. `T_MUSIC` appended to the titles (69), its text "Music",
  its icon the row's.
- **The latch:** `model_music` beside `model_clock`, read in `menu_open()`,
  `menu_return_from_diag()`, `sync_model()` and after a profile's Load, so
  `Fn`+`M` with the menu open moves the check and the top level's value as
  `Fn`+`C` does the Clock's.
- **Music+clock's live sample** (8px) reads the time through the Clock page's
  `clock_now()` (one RTC read an RTC second; the page-scoped `pg.clk`, which
  the two pages never need at once). Its signature uses `clock_sig()`'s
  space, the row field values 5 and 6 that no example uses: 5 a time
  (bit 9 set for 12 h, the minute of the day in the tick), 6 the date (the
  day in the tick) or, with bit 9 set, the clock Off (no tick). An unset
  clock takes the row field 7 with 5 in the row bits, apart from the Clock
  page's 0-4. `menu_tick()`'s jump repaint runs on the Music page too, from
  that row to the preview's band. Entering the page invalidates its rows, as
  the Clock's entry does, the preview's included.
- Small's rows: the check box, the name, the sample right-aligned
  (`Music+clock` and `Oct 24` are 20 of 20). Large's: the check box and the
  name, no sample.
- `l_first()`'s half-row repaint (the Clock's ticks) applies to
  Music+clock's row in the 8px face as it stands: a tick changes only bits
  2-8, the left half (`  Music+cl`) never changes with it, and the sample
  sits in the right half. A change of format moves bit 9 or the row field,
  so the row repaints whole.
- **The preview** (revision 4): `RK_NOTE` rows of `N_MUSIC` from row 5 to the
  last, not selectable, as Battery's note; `row_at()` puts the cursor's value
  in `val` (Back's: the latch's). `music_note()` composes a line: the play
  icon's two cells left blank and the artist (Small) or title (Large) from
  cell 2; Small's title; the band, `music_band()`'s text centred in the bold
  face's 15 cells (`clock_example()` for the clock, the readouts' fixed
  times). Line 0 is ruled (`row_ruled()`) and, with a song, split
  (`row_icon_colour()`: the dashboard's green), so it has five chunks, the
  rule after the icon's (`rule_chunk()`); `l_paint()` paints the icon's
  chunk as the dashboard's triangle (`play_row()`: 10 wide in Small, so the
  artist's first column stays clear; 12 in Large). `text_piece()`'s `band`
  draws a line in the bold face's cells with its glyph rows from 1 in
  Small's 14-row row.
- **The preview's signatures** are in 0xD000-0xDFFF, no other kind's: a
  song's line by its line and whether the song shows; the band by the
  format's row and its 7-bit tick (`clock_sig()`'s, consecutive ticks differ)
  or a fixed kind (the readouts, the clock Off, unset by its row). A set whose
  tick aliases is the jump above.

### The screen (`graphics/display.c`, `graphics/playback.c`)

- `display.c` holds `music_mode` beside `clock_mode`, loaded from
  kb_eeconfig at init, with `display_set_music_mode()`,
  `display_get_music_mode()` and `display_music_mode_next()`.
- **The band's owner:** `pb_owns()` is `pb.active` and Elapsed or Remaining.
  It replaces `pb.active` where the band is decided: `draw_clock()`,
  `display_wake_repainted()`'s `no_clock`. Every place that sets
  `clock_force_repaint` because playback started or ended asks whether
  `pb_owns()` changed instead, so a song starting or stopping under Title
  only or Off doesn't clear and redraw the clock (the flash the band's
  owner change costs). `pb_repaint` likewise only when the readout owns the
  band. `display_get_playback()` keeps reporting `pb.active` as set.
- **Remaining's text:** `playback_format()`, a pure function in
  `playback.c` (`pos/dur`, `-left`, or `pos` alone without a duration), so
  the host test covers it; `draw_playback()` calls it.
- **Off:** `text_shown()` is `text_present` and not Off. It replaces
  `text_present` where the slot is drawn (`text_line_step()`, the icon's
  choice, the staged layout, `band_mark_painted()`, the forced path), so
  Off also notes no message and Lights out stays dark. `text_present` keeps
  the expiry, `playback_title_gone()`, the icon's update, the lease the
  radio's playback words are checked against (`display_text_lease_left()`)
  and the getters.
- **A change of value:** `display_set_music_mode()` sets
  `clock_force_repaint` when `pb_owns()` changes, `pb_repaint` between
  Elapsed and Remaining while the readout owns the band, and `text_dirty`
  into or out of Off. All three paint through the paths a song's own changes
  use: the glyph queue, the staged text slot. A staged sequence under way
  runs on: its steps read `text_shown()` as they go, so its icon steps draw
  no icon once the lines are hidden (codex: they held the icon chosen when it
  began) and its clear removes the one up. Its icon clear records the icon as
  not drawn; `icon_clobbered` is kept until the icon is repainted or gone,
  not reset at a sequence's start. (Dropping the sequence, revision 3's
  first answer, could leave an old line's remains or a clipped icon: codex's
  review of the code.)
- **The wake:** `draw_clock()` records the RTC generation the deep sleep's
  hold waits on only when it paints the clock, so a readout that hands the
  band back during the wake (its end, or `Fn`+`M`) leaves the hold waiting
  for the clock; and the hold waits while a repaint of the band is still
  owed (`clock_force_repaint`, `clock_relayout`), whoever owns the band and
  whatever the clock's format: the generation can match from before the
  sleep or from a paint the readout covered since, and with the clock Off
  the band still owes the clear of the readout's digits (codex's verifies).

### The rest

- `menu_env.h`: `env_music_mode()` and `env_music_set()`; `menu_glue.c`
  calls display and kb_eeconfig. The host tests fake them in their own
  harnesses (`menu_s0_test.c`, `profiles_test.c`, which the side test
  includes, and the cut test, whose durable byte lands the clock and Music
  together); `menu_fixture.c` paints test screens and has none.
- `kb_eeconfig.h`: the byte's packing as pure inline functions
  (`kb_clock_byte()` and its two readers), shared by kb_eeconfig, profiles
  and the host tests.
- `profiles.c`: `body_ok()`, `capture_body()`, `prof_apply()` as above; and
  `menu.c`'s profile summary reads the clock's bits alone.
- `ak820pro.c`: `MUSIC_MODE` as `CLK_MODE`, with its overlay names.
- `hostagent/ak820profiles.py`: decodes and shows `music` (only where a
  record holds the clock byte; `show` decodes a backup's bytes afresh), its
  restore refuses a backup with a damaged record before writing anything
  (the fallbacks take a record's crc again), and falls back for an older
  firmware (above).
- `build.sh`: every loadable byte but the bootloader's flag must end below
  the settings store at 0x3F400 (the backing store's 2 KiB under the flash's
  last, omitted 1 KiB sector); it prints the margin.

## Tests and gates

- **Host tests**, all passing at revision 4 (the menu's also with
  `-DMENU_ENABLE`):
  - `scripts/playback_test.c`: `playback_format()`'s three shapes, an hour,
    a position at and past the duration (`-0:00`), the longest; the band's
    owner by value.
  - `scripts/profiles_test.c`: the byte's packing both ways, every pair;
    every clock with every Music value, the spare bits and clocks 6-7
    invalid; capture and apply carry Music; the `*` on a Music change; a
    record from before loads Elapsed; the live record's round trip, and a
    backup from before restores Elapsed; the Win/Mac switch's last record;
    Reset settings back to Elapsed.
  - `scripts/diag_sim/kbee.c` (`run.sh`; the real `kb_eeconfig.c`): every
    starting byte, each setter, both orders, a reboot, out-of-range
    arguments.
  - `scripts/menu_s0_test.c`: the top level's order; Diagnostics with
    Bootloader, its confirm and refusal from there, the Health page's return
    row, the probe's row; Help's two rows and Shortcuts' pages in both faces;
    the Music page in Small and Large: rows, samples, check, commit and pop,
    a hold's cancel, `Fn`+`M` with the page open (the latch), a change and
    the return before the first paint settles, Music+clock's sample across
    every clock format, unset, a set aliasing in 7 bits, About then Music
    within one RTC second; the preview (revision 4), drawn by the test's own
    reference: each value under the cursor and Back's the saved one's, the
    band's clock every second and in every format, the clock Off and unset
    (the dashboard's midnight), a set aliasing in 7 bits, `Fn`+`M` on Back,
    in Small, Large and Regular; a profile with Music's bits in its summary.
    The jump's band repaint, the band's tick in its signature, the bold
    title and the unset midnight were each removed once to see the tests
    fail.
  - `scripts/profiles_host_test.py`: the restore's Music fallback (live, one
    slot, the last record; this firmware, one from before Music, one from
    before the Font setting).
  - `scripts/profiles_cut_test/`, `scripts/profiles_side_test/`;
    `scripts/check_via_sync.py`; `gen_menu_text.py --check` and
    `gen_mono_font.py --check`.
- **Builds:** dev and daily clean, `build.sh`'s checks. Against
  `066ba5e215`'s: the dev heap gap unchanged at 272 B (daily 1,784 B); the
  image grows about 2.9 KB on dev and 2.5 KB on daily, the preview 1.3 KB of
  it (its signature 304 B, its text 204 B; `music_note()`,
  `music_note_sig()` and `clock_example()` kept out of line, 80 B). ⚠️ **The
  dev image ends 1,524 B below the settings store** (0x3EE0C against
  0x3F400; daily 27,912 B): the next dev-only feature may not fit, and
  `build.sh` fails a build that reaches it.
- **On a board, with a track playing** (CLAUDE.md's rule for display
  changes): black first, through Warren; white after G2, on JD's word.
  Each value across the clock formats (Off included); a track over an hour;
  a stream without a duration; pause and the media key's freeze; switching
  to Off and back mid-track, during an icon's move and a line's retirement,
  and with a forced restore (Fn+D's exit, the menu's close) under way;
  Lights out with a new song in Off and in Elapsed, after the "Music off"
  status's own lighting has passed; a seek over the radio while Off, then
  back on; an expired lease; a deep wake where playback arrives before the
  corrected clock paints, in Music+clock and Off; the 8px and both 10px
  faces; `Fn`+`M` from each value (bound first, with the board owner's OK);
  the Music page's preview in each face, the cursor on each value and on
  Back, its band's clock ticking, `Fn`+`C` under it;
  Help's two rows; Bootloader from its new place and its reserve refusal,
  last (its entry resets the board).
- `flash.sh` round trip: the value survives; a backup from before restores
  Elapsed.
- No stall ≥ 25 ms on the health page through all of it, with the worst
  pass recorded before Bootloader's entry, and the same-pass cases codex
  asked for: the band's owner change, and Elapsed to Remaining past an hour,
  each with a two-line title, a lock change and an RTC edge together.

## Docs

Done with the build: `plans/MENU-TEXT.md` (the top level, Music,
Diagnostics, Help's two rows and Shortcuts) and
[docs/display.md](../docs/display.md) ("The Music setting: who draws the
song", marked as the branch's).

**At the merge** (12-07): the README (the menu's list gains Music and
Diagnostics' bootloader, Help loses its controls; Profiles names the Music
setting; the shortcut table gains `Fn`+`M` and how to bind it), done;
`CLAUDE.md`'s "Stock Fn shortcuts" (`Fn`+`M`; Bootloader in Diagnostics;
Help's two rows), done on JD's word.

**v0.6.0's release notes**, pasted under the firmware's heading at the release:

> - **Music: how the dashboard shows a song.** A new **Music** row in the
>   menu, in Bootloader's old place (Bootloader moves into Diagnostics),
>   picks what the dashboard shows while a track plays: **Elapsed**, the time
>   into the song as before; **Remaining**, the time left; **Music+clock**,
>   the artist and title with the clock kept in its place; or **Off**, no
>   song at all, just the clock. A preview under the choices shows each one,
>   with the clock live in your format. `Fn`+`M` cycles them and names the
>   new one on screen. The choice is saved, kept through a flash, and kept in
>   profiles.
> - **Help** has two rows now, Shortcuts (with `Fn`+`M`) and More info.
>
> - **The default keymap** (a board flashed fresh, or with `--no-backup`):
>   Play/Pause on the top row's Delete key (it was F19, for the test bench),
>   and the previous and next settings profile on `Fn`+`A` and `Fn`+`S`.
>
> **Upgrading from v0.5.0:** `flash.sh` restores your own VIA keymap, which
> has nothing on `Fn`+`M` yet. Bind VIA's **Music** key on both Fn layers:
> load this release's `via.json` (Settings, Show Design tab, Load Draft
> Definition), then pick **Music** among the custom keycodes for `M` on
> layers 1 and 3 (and, if you want them, **Prof-** and **Prof+** for `A`
> and `S`). **Going back to v0.5.0:** an older firmware doesn't know
> the Music setting; `flash.sh` restores your settings and profiles onto it
> with Music back at Elapsed, and keeps your clock format.

(`via.json` changes in v0.6.0: the Music key. The screen's assets don't.)
