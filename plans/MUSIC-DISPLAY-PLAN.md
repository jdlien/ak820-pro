# How the dashboard shows what's playing: a Music setting (plan, revision 1, 2026-12-07)

**Status: planned, not started.** It waits until the clock over the 2.4G
dongle has passed its accuracy gate (`plans/RADIO-CLOCK-PLAN.md`, G2), and
goes in a release after it.

## What it is

One setting, four values, for how the dashboard shows a song. While a track
plays, the play time already takes over the clock's band (`2:34/18:45`,
[docs/display.md](../docs/display.md), "Playback position"), so the setting
decides two things, the song's lines and that band:

| Value | The song's two lines | The clock's band while playing |
|---|---|---|
| **Elapsed** (the default: today's behaviour) | shown | `2:34/18:45` |
| **Remaining** | shown | `-16:11` |
| **Title only** | shown | the clock, as set on the Clock page |
| **Off** | hidden | the clock |

- **Remaining** is the duration less the position, with a leading minus, in
  the elapsed readout's face and rules: 20 px, dropping to 13 px past an hour
  (`-1:02:03`). A track without a duration (a stream, a browser that reports
  none) shows the elapsed position, as now.
- **Title only** never lets the play time take the band. The clock keeps
  whatever format the Clock page set, Off included, so the band can be empty.
- **Off** draws no host text and no play time. The board still takes what
  the host sends and keeps it, so switching back shows the song at once,
  without waiting for the agent's next send. A paused track, the media key's
  freeze and the 20 s expiry behave as now in every value.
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

- The row's value is the value's name: `Elapsed`, `Remaining`, `Title only`,
  `Off` (each fits the 18 columns beside the label). Its icon is a music
  note, made in the 12 px set (`~/Documents/ak820pro-icons`, the template and
  importer there) for the 10px faces, and drawn for the 8px face's set.
- **The label:** "Music" (the plainest word for what most of it is), with
  "Media" the alternative: it is more exact for videos and podcasts, less
  obvious at a glance. Decide when the icon is made.

**The Music page (title `Music`) describes each value by showing it**, as
the Clock page does (`13:45:01`, `1:45 PM` beside its names): the right-hand
column is what the band will show.

```
◀ Back
■ Elapsed  2:34/3:45
  Remaining    -1:11
  Title only   13:45
  Off
```

- The samples are fixed (`2:34/3:45`, `-1:11`), so they always fit. The
  `13:45` beside Title only is the clock in its current format, as the Clock
  page renders it, cut to fit.
- In the 10px faces (15 columns) the names shorten to `Elapsed`, `Remain`,
  `Title` and `Off`, and the samples to the time alone (`2:34`, `-1:11`,
  `13:45`).
- Selecting saves, as the Clock page does. A 0.3 s rest on a value could
  preview it on the dashboard, as Font and Profiles do; worth it only if the
  dashboard can show through the menu, so decide during the build.

**Diagnostics gains Bootloader**, after System info, with its page
unchanged (the question, the reserve's refusal):

```
◀ Back
System info        ▶
Bootloader         ▶
Health page        ▶
Reset counters     ▶
```

## `Fn`+`M`

Cycles the four values in the page's order (Elapsed, Remaining, Title only,
Off, Elapsed), and names the new one in the status band, as `Fn`+`C` does
for the clock: `Music time`, `Music left`, `Music title`, `Music off` (12
characters at most, the overlay's limit).
- **A new custom keycode,** `MUSIC_MODE`, appended to the
  `ak820pro_keycodes` enum and to `via.json`'s `customKeycodes[]` (append
  only: `scripts/check_via_sync.py`), and bound to `Fn`+`M` on both Fn
  layers in `keymap.c` (free on both today: transparent).
- ⚠️ **VIA's stored keymap overrides the firmware's default,** and
  `flash.sh` restores it, so an existing board keeps `Fn`+`M` transparent
  until it is bound in VIA (or with `hostagent/ak820keymap.py`). A fresh
  board gets it. The release notes say so.
- Help's Shortcuts pages gain the line (`Fn+M      music`; Large:
  `Fn+M    music`), and `Fn+Esc` stays listed there for the bootloader.

## Where it's saved

The profile record is full (27 bytes, every byte assigned:
`menu/profiles.h`), so the value goes into **spare bits of the clock
format's byte**, beside the clock it shares a band with:
- `kb_eeconfig`'s `clock_mode_p1` byte and the profile record's `PR_CLOCK`
  byte: two bits above the clock's (which use 0-6), 0 = Elapsed, so a
  zeroed or older block reads today's behaviour.
- ⚠️ A firmware from before reads a byte with those bits set as garbage and
  falls back to its default clock format: a downgrade costs the clock format
  once, as the battery readout's Icon-only bit does. Check
  `kb_eeconfig_get_clock_mode()` and the profiles' own check at build time.
- In profiles like every other display setting: saved, loaded, previewed,
  shown in `hostagent/ak820profiles.py` (`music elapsed` beside `clock
  12h:ss`), restored by `flash.sh`. Reset settings puts Elapsed back.

## Tests and gates

- Host tests: the clock byte's packing both ways, an older byte, garbage;
  the profile record's round trip; the keycode sync check.
- On the board, **with a track playing** (`CLAUDE.md`'s rule for display
  changes), each value across the clock formats (Off included); a track over
  an hour; a stream without a duration; pause and the media key's freeze;
  switching to Off and back mid-track; the 8px and both 10px faces; `Fn`+`M`
  from each value; Bootloader from its new place, and its reserve refusal.
- `flash.sh` round trip: the value survives; a backup from before restores
  Elapsed.
- No stall ≥ 25 ms on the health page through all of it (the band's repaint
  goes through the glyph queue, as the readout's does).

## Docs to update at build

`plans/MENU-TEXT.md` (the top level, Music, Diagnostics, Help's Shortcuts),
[docs/display.md](../docs/display.md) (the band's owners), the README's
shortcuts, `CLAUDE.md`'s "Stock Fn shortcuts", and the release notes (the
`Fn`+`M` binding for existing boards).
