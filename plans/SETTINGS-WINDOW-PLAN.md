# A settings window in AK820 Agent, and the screen's orientation (2026-12-10)

**Draft 3, after codex's two reviews** (each NOT READY; every finding taken,
listed at the end). The plan's reviews are done; the rest are on the code,
W2 and W3, two to four rounds each. The backlog's two entries, together: "A settings window in
AK820 Agent" and "One firmware for both screens" (`plans/BACKLOG.md`).

## Released: v0.7.0 (12-11)

Tag `c2c4fe5`, firmware `ebabf5f4cf` (daily `0xc444ffde`, fpb `0x45d6b4b7`),
both apps 0.7.0; Windows published by Warren, the firmware upload and the
Mac release by JD; both feeds verified. What the release went without is in
the Owed line below.

## Status (12-10, evening)

- **Built:** W1 (`1b9ca4d`), W4a (`2ef12da`), W2 on the firmware branch
  `settings-window` (`b87163dde4` to `fc6f70f819`), W3 (`2d4f44e`,
  `f93fba5`, `36741b1`). The window edits every setting live; the
  orientation is in its Troubleshooting section and in the menu's
  Diagnostics.
- **Codex on the code:** three rounds, every finding taken (six, five,
  three; the last round's were a stale change across a pause and a keyboard
  swapped in under the window). No more rounds before JD's use: the app and
  agent on JD's Mac are from `2e1bf56`.
- **The dev build has no room** (358 B spare before W2's ~1.3 KB), so white
  runs `build.sh jump`: daily plus the bootloader jump alone. On white since
  16:06: `fc6f70f819`'s (`0xdd1bd7a1`), the app and agent from `36741b1`
  (`history/settings-window-w2-white-20261210/`).
- **Checked on white:** set, flush and refusals through the agent; the
  orientation flipped both ways, the health counters unchanged; a stale
  change refused.
- **Windows (Warren, 12-10 night): built and checked live on black.** The
  agent's named pipe (`7efdf2f`: per user and status folder, the user's
  alone, the client checking its owner) and `ak820 settings` on Windows; the
  window (`51e3f29`, `3c5fcb2`): Settings.swift's model and P2's protocol,
  drawn with Direct2D as the main window is, Profiles with every write.
  Black on `ebabf5f4cf`'s jump build (`0xfdfbc1f7`); a slider dragged, the
  switch, a menu's choice, a rename and back, a Delete cancelled and a
  Reload, each read back through the CLI and put back
  (`history/settings-window-black-20261210/`). Codex: two rounds, READY
  (`plans/review-codex-settings-window-windows-r1-raw.md`, `-r2-raw.md`):
  round one's three must-fixes taken in `7019d94` (a profile write's side
  taken at the click, which the Mac shared and Hutch fixed in `592ddac`; a
  failed save's warning holding the quit; the pipe's client refusing one
  below medium integrity). Not yet in JD's hands (the installed app is
  0.6.2).
- **JD's eye on the flip (12-10):** the window's Screen orientation flips
  the screen upside down and inverted and back, "as advertised".
- **JD's use of the Mac window (12-11):** "fantastic, profile management
  appears to work very well".
- **Owed:** JD's use of the Windows window (a build of the app first); the menu's Orientation row both ways; the W2
  gates that need hands (a flip of the Win/Mac switch during a change, an
  animation flipped, a hue change from the window with the knob's
  saturation editor open); S0; the release.

## The goal

The keyboard's settings in a window on the computer: each one named in full
and explained, changed with ordinary controls, the effect live on the
keyboard. The board's own menu stays as it is. Among the settings is a new
one, the screen's orientation. An owner whose screen comes up upside down
and inverted (the other panel's build) fixes it there with one plain
choice, instead of in a menu read upside down.

Mac first (this repository's app), then Windows (Warren's app) on the same
agent API and the same field table.

## Version 1's scope

- **The live settings**, all of them, as the keyboard's live record has
  them (`firmware/profiles.rs`, 27 bytes, `HC_PROFILES` subs 4-6):
  - Lighting: on or off, the effect, brightness, hue, saturation, and the
    speed or the second colour (Alphas/Mods).
  - The screen's level.
  - Indicators: the lock lights and the charging light.
  - The clock's format, and Music.
  - The battery readout.
  - The font.
  - The power mode.
  - New: the screen's orientation (below).
- **Over USB.** The agent owns the board's raw HID. Over Bluetooth there's
  no channel; over the 2.4G dongle it would need raw81 commands, later.
- **Not in version 1:** editing profiles (the menu keeps them), the keymap
  (VIA's), the Bluetooth slot, Diagnostics.

## How it works

### The agent serves the settings

The window never opens the keyboard. On the Mac raw HID is exclusive, and
the agent is the one clock owner, so the agent carries settings traffic
between its own, as it does the firmware update's.

- **A local socket,** per user, in the state directory (`settings.sock`,
  mode 0600; a named pipe on Windows), carrying JSON lines. A slider needs
  answers in tens of milliseconds, and the update's file inbox waits for
  the agent's next pass. Requests:
  - `describe`: the fields this keyboard's firmware supports, each with its
    current value. An older firmware leaves out what it lacks, by the
    record's fallbacks (`FALLBACKS`) and the token.
  - `set`: one field and its value, merged by the firmware into whatever
    the keyboard has at that moment (a new sub 9, below), never a whole
    record read earlier. Between a read and a write the Win/Mac switch can
    load the other side's settings, and a whole record would then write
    one side's settings onto the other (codex, 1). The answer is the record
    as applied, read back (sub 4), with the board's status (an effect this
    build lacks is skipped, and says so).
  - `flush`: the deferred writes now (sub 6), its status checked.

  It doesn't reuse the restore's `apply_live`, which forces a flush after
  every apply and handles a refusal by dropping fields (codex, 2).
- **Into the loop, not beside it.** The socket's thread only queues a
  request (coalesced: the latest value per field) and wakes the agent's
  loop. The loop serves it between complete clock and text transactions,
  each request on a handle of its own opened as theirs are
  (`open_noting`), closed before the next one. On the Mac a handle held
  longer would block the clock's next open (codex, second review, 3). Nothing opens the keyboard from the
  socket's thread: on the Mac that would seize raw HID from a clock sync
  coming due (codex, 3).
- **Busy** throughout `FirmwareTick::Busy`, recovery's wait included, and
  while the board isn't on USB. The window says why.
- **Foreign replies:** every read is checked against the command it
  answers, as the agent already does.

### The window

- **One field table,** served by `describe`: each field's name, kind
  (choice, range, hue), range, choices and a sentence or two of
  explanation. The words come from `plans/MENU-TEXT.md` and Help, written
  out in full. Both apps draw from it, so a new setting is a firmware change
  and a row in the agent's table, never two UIs.
- **Live:** a change is applied as the control moves (coalesced to one
  request per ~100 ms while dragging). The keyboard saves on its own after
  it (its deferred writes: the lighting's about a second after the last
  change, the rest five seconds), so a drag costs one write, not one per
  step. Closing the window flushes. This keeps writes to what the keys
  already cost, which matters because each internal-flash write blinks the
  LEDs, and about one in 16 triggers a ~58 ms consolidation
  (`plans/BACKLOG.md`, "A wear-leveling consolidation").
- **Opened from** a Settings button in the main window's Keyboard row; its
  own window, like the firmware update's.

### Sub 9: set one field (firmware)

`[0x07, 0x13, 0x10, 9, field, value...]`. Not sub 8: a dev build from
10-31 (`f70c493e0e`) took sub 8 as the settings' owner, so a probe there
could change it (codex, second review, 1). The firmware applies one field
(hue alone, say) with the same setter the menu uses, saved deferred as
today, against its current state: no read-modify-write on the host. The
answer is a status (applied, refused, or applied but skipped). **The agent never probes it.** The capability is read-only: a bit in
sub 7's reply (the geometry's flags byte, `[10]`), clear on every firmware
before it. Before reading or applying, sub 9 cancels any on-board preview:
otherwise reading back afterwards cancels a preview and restores the saved
lighting over the change (codex, second review, 2).

**So editing needs the next firmware.** On a keyboard without sub 9, the
window shows the settings read-only, with the Firmware row's update: the
app can update the keyboard first.

### The screen's orientation (firmware)

- **What it sets:** MADCTL and INVON at boot, and on a change: `0x68` with
  INVON (the default panel, JD's and gremlin's), or `0xA8` without (fpb's
  panel; `docs/display.md`, "Panel variant"). A change sends INVOFF
  explicitly when it goes to fpb's, since the panel may already have had
  INVON, then redraws the screen. An animation's start and stop write
  MADCTL too, so both use the effective orientation, not the build's
  (codex, second review, 5).
- **Where it's kept:** in EEPROM, in two bits of a byte the live record
  is assembled from (the readout byte's bits 5-6 or the clock byte's,
  decided in W2). The record carries them, so every backup and restore
  does too. The byte's other setters (the clock, Music, the font, the
  readout) rebuild it today and would clear the bits, so each is changed
  to keep them, masked (codex, second review, 4). The values:
  - `00`: the build's own default. Every record from before has it, so an
    old fpb backup restored onto a new fpb build stays right side up
    (codex, 4).
  - `01`: standard.
  - `10`: flipped.
- **Older firmware refuses a record with those bits set.** So both restore
  paths learn to clear them, in the live record and in every stored one,
  recomputing each record's CRC: Rust's `FALLBACKS` and the Python tools'
  (codex, 4). Without that, a restore onto an older build fails, and its
  profiles can stay unpublished.
- **`describe` goes by capability, never by values:** sub 9 answered, and
  the build's token. A zero in the bits says nothing about support.
- **Its words:** "Screen orientation", with the choices "Standard" and
  "Flipped".
- **Not a preference:**
  - loading a profile keeps the current orientation, whatever the profile
    holds;
  - Reset settings leaves it;
  - saving a profile stores it, and a load ignores it. A profile restored
    onto another keyboard (if that's ever allowed) can't flip its screen.
    The live record, not the profiles, keeps it across updates.
- **In the keyboard's menu, under Diagnostics:** a fix for a wrong screen,
  not a setting to change often, and it keeps the Screen page one click
  from brightness. It's the fallback without the app, and the first
  install's fix. In the app's window it's in a Troubleshooting section at
  the end, for the same reason.
- **The builds:** daily and fpb stay, differing only in the setting's
  default, so nothing in the feed, the updater or the release scripts
  changes. One file for both panels is a later step, once owners are on
  firmware that has the setting.

## Decided (12-10)

1. **Names (JD):** "Screen orientation": "Standard" and "Flipped".
2. **The menu (JD):** under Diagnostics, not Screen.
3. **Profiles (JD's question):** stored, and ignored at a load. That
   allows a profile restored onto another keyboard someday.
4. **The window:** its own, from a Settings button (no objection), with the
   orientation in a Troubleshooting section at the end.
5. **Version 1:** no profile editing (no objection). Profiles in two steps
   (P1, P2 below), less needed now that the window changes any setting
   directly: P1 (the list and Load) in the release (JD, 12-10), P2 after.
6. **The window's copy (JD):** one line a description unless more is
   warranted; options named in full where the menu relies on a preview (the
   clock, Music, renamed "Music/media info" in the window); the power modes
   as a list with the ladder's numbers.
7. **Labels on the screen (JD):** a change from the window shows the label
   its Fn key would (the clock, Music, the screen's level, the power mode;
   the lighting's already did).
8. **Jellybean (JD):** its drops take the Saturation setting as their
   ceiling, between half of it and it.

## Phases and gates

- **S0 (JD, about 15 minutes on battery), the backlog's saturation
  question, as it happened:**
  1. A keyed saturation change, on battery.
  2. A confirmed deep sleep. USB keeps the keyboard awake, and so does a
     pending five-second settings write; the saturation's save is the
     RGB's own, about a second.
  3. A key to wake, then a read.

  If it reverts, the cause is found before the window's save rule is
  settled. A test inside the five-second window can't reach deep sleep at
  all (codex, 5).
- **W1, the agent's read side:**
  - the socket and its handoff into the loop;
  - `describe` by capability, and the read (sub 4);
  - busy and the refusals;
  - a fake board for the tests;
  - `ak820 settings get` for testing by hand.

  The gate on white: every field read correctly while the clock syncs and
  the now-playing text runs; a firmware update makes it busy.
- **W2, the firmware:**
  - sub 9;
  - the orientation's two bits, MADCTL and INVON at run time, the redraw;
  - the menu item;
  - the profile and Reset rules.

  On the host: the fallbacks clearing the bits, in Rust and Python.

  The gates on white (a dev build):
  - each field set by sub 9 while the switch flips back and forth: never one
    side's settings on the other;
  - both orientations by the menu (white has one panel, but the flip shows:
    upside down and inverted);
  - an update and a restore keeping it, and an old fpb-style backup (`00`)
    restoring to the build's default;
  - a profile load and Reset settings not touching it;
  - every setting sharing its byte changed, then a cold boot, with the
    orientation intact;
  - an animation started and stopped with it flipped;
  - a host hue change with an on-board saturation preview open, read back
    and kept;
  - a restore onto an older build dropping the bits, the profiles
    published.
- **W3, the agent's write side:** `set` by sub 9, the coalescing,
  `flush`, the statuses. `ak820 settings set FIELD VALUE`. The gate: a hue
  dragged while the clock syncs, with no failed sync and one write after
  the drag.
- **W4, the Mac window:** the table-driven window, live, the flush on
  close, read-only without sub 9. The gate is JD's use of it on white,
  every field.
- **W5, the release:** firmware v0.7.0 (both builds, the setting's
  defaults) and both apps. It's also the first time the app updates owners'
  firmware for real.
- **Windows (Warren), after W3 and W4 settle:** the agent API on a named
  pipe, the window from the same table, the gates on black.

### Profiles (P1 moved before the release, 12-10: JD)

The firmware already has every operation (`menu/profiles.c`: `prof_load`,
`prof_save`, `prof_delete`, and the menu's Rename); what makes them fiddly
is the state around them: each side of the Win/Mac switch has its own
active profile, the `*` when the live settings differ from it, the busy
rules (a flip settling, a restore open, a wake's recovery), the seven-slot
limit, and the keyboard's own Profiles page, which must stay in step if it's
open at the same moment.

- **P1, the list and Load: BUILT 12-10** (firmware `f0ac00d0bb`, host
  `6f764cc`), on white; JD wanted it in the release.
  Was: a Profiles section showing
  each saved profile's name, which one each side uses, and the `*`. The read
  needs no firmware: the agent already reads the block for backups (subs 0
  and 7). Load is one new sub around `prof_load()`, busy by the same rules
  as sub 9, its label on the screen as the Next and Previous keys name it.
- **P2: BUILT 12-10** (firmware `65b249ffb1`, sub 11, with Reset settings;
  host `9a98b36`), on white; JD wanted it in the release too. Was:
  **Save, Save new, Rename, Delete:** a sub for each around the
  firmware's own, and the window's controls. Rename is the payoff: a name
  typed in a text field, not spelled with the knob. Delete and overwrite
  ask first, as the menu does.

Each a codex round or two, then JD's use on white.
- **Codex:** draft 2 once more at most; then W2 and W3 each two to four
  rounds at most, stopping when a round finds no path to a wrong write, a
  lost setting or a stuck keyboard.

## Codex's review of draft 1 (12-10, NOT READY), and what changed

1. **A whole record read earlier can overwrite newer settings** (a
   Win/Mac flip between the read and the apply): the new sub 9, one field
   merged by the firmware.
2. **The restore's `apply_live` is wrong for a slider** (a flush each time,
   fields dropped on a refusal): a sub-8 path with its statuses, the flush
   explicit.
3. **The socket must hand off to the loop:** queued, coalesced, served
   between transactions, busy throughout an update.
4. **The orientation needs compatibility both ways:** two bits with `00` as
   the build's default, and both restore paths clearing them for older
   builds.
5. **S0 couldn't reach deep sleep as written:** it reproduces the original
   sequence on battery.

## Codex's review of draft 2 (12-10, NOT READY), and what changed

1. **Sub 8 was taken by a dev build** (the settings' owner): the setter is
   sub 9, and the capability is a read-only bit in sub 7's reply, never a
   probe.
2. **A readback could undo the edit** (an open preview restored over it):
   sub 9 cancels previews first, and W2 gates on it.
3. **A handle per request:** opened as the clock's is, and closed before
   the next transaction (as W1 does).
4. **The orientation needs a home that survives a reboot:** EEPROM bits,
   kept by every setter of their byte, and W2 gates on a cold boot.
5. **Animations wrote the build's MADCTL:** both writes use the effective
   orientation, and INVOFF is explicit.

