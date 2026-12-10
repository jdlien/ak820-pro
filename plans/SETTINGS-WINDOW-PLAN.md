# A settings window in AK820 Agent, and the screen's orientation (2026-12-10)

**Draft 1, for JD's read and one bounded codex review** (two to four rounds,
then hardware). The backlog's two entries, together: "A settings window in
AK820 Agent" and "One firmware for both screens" (`plans/BACKLOG.md`).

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
  - `apply`: a whole live record with one field changed, read just before
    (sub 4, then sub 5). The board answers with what it applied.
  - `flush`: the deferred writes now (sub 6).
- **Busy** while a firmware update runs (the board is the update's), and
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

### The screen's orientation (firmware)

- **What it sets:** MADCTL and INVON at boot, and on a change: `0x68` with
  INVON (the default panel, JD's and gremlin's), or `0xA8` without (fpb's
  panel; `docs/display.md`, "Panel variant"). A change redraws the screen.
- **Where it's kept:** one of the live record's spare bits (the readout
  byte's bits 5-7 or the clock byte's are clear today; which one is decided
  in W3). Then every backup and restore carries it, with no change to
  `flash.sh` or the updater. An older firmware refuses a record with the bit
  set, and the restore's fallbacks already drop such a bit and retry.
- **Not a preference:**
  - loading a profile keeps the current orientation, whatever the profile
    holds;
  - Reset settings leaves it;
  - saving a profile may store it, and a load ignores it.
- **In the menu too,** next to Screen: the fallback without the app, and the
  first install's fix.
- **The builds:** daily and fpb stay, differing only in the setting's
  default, so nothing in the feed, the updater or the release scripts
  changes. One file for both panels is a later step, once owners are on
  firmware that has the setting.

## Open questions for JD

1. **The setting's name and choices.** Proposed: "Screen orientation",
   with "Standard" and "Flipped (for the other panel)". It's the panel's
   rotation and its colours together.
2. **The window's place:** its own window from a Settings button (as
   proposed), or a section of the main window.
3. **Version 1 without profile editing:** profiles stay in the keyboard's
   menu.

## Phases and gates

- **S0, before the window relies on it (JD, ~10 minutes on battery):** the
  backlog's saturation question. Does a wake from deep sleep re-apply an
  older saved live record over a newer applied one? The test: apply a
  change, deep sleep before the five-second save, wake, read. If it
  reverts, the window flushes after each settled change instead of on
  close.
- **W1, the agent's API:**
  - the socket, `describe`, `apply`, `flush`, busy and refusals;
  - a fake board for the tests;
  - `ak820 settings get|set FIELD VALUE` on the same path, for testing by
    hand.

  The gate on white: each field set and read back over the socket. Two
  more checks: the clock's sync and the now-playing text keep running
  while a hue is dragged, and a firmware update refuses settings traffic.
- **W2, the Mac window:** the table-driven window, live apply, the flush
  on close. The gate is JD's use of it on white, every field.
- **W3, the orientation in the firmware:**
  - the bit;
  - MADCTL and INVON at run time, and the redraw;
  - the menu item;
  - the profile, Reset and fallback rules;
  - the agent's table row.

  The gate on white:
  - both orientations by the menu and by the window (white has one panel,
    but the flip shows: upside down and inverted);
  - an update and a restore keeping it;
  - a profile load and Reset settings not touching it;
  - an older firmware's restore dropping the bit.
- **W4, the release:** firmware v0.7.0 (both builds, the setting's
  defaults) and both apps. It's also the first time the app updates owners'
  firmware for real.
- **Windows (Warren), after W1 and W2 settle:** the agent API on a named
  pipe, the window from the same table, the gates on black.
- **Codex:** this plan once; then W1 and W3 each two to four rounds at most,
  stopping when a round finds no path to a wrong write, a lost setting or a
  stuck keyboard.
