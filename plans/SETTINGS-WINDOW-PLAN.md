# A settings window in AK820 Agent, and the screen's orientation (2026-12-10)

**Draft 2, after codex's review of draft 1** (NOT READY, four must-fixes and
a should-fix, all taken below and listed at the end; at most one more round,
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
  - `set`: one field and its value, merged by the firmware into whatever
    the keyboard has at that moment (a new sub 8, below), never a whole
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
  on the board handle it already owns. Nothing opens the keyboard from the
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

### Sub 8: set one field (firmware)

`[0x07, 0x13, 0x10, 8, field, value...]`. The firmware applies one field
(hue alone, say) with the same setter the menu uses, saved deferred as
today, against its current state: no read-modify-write on the host. The
answer is a status (applied, refused, or applied but skipped). Older
firmware answers it unhandled (`0xFF`), and that's how the agent learns the
keyboard can't take edits.

**So editing needs the next firmware.** On a keyboard without sub 8, the
window shows the settings read-only, with the Firmware row's update: the
app can update the keyboard first.

### The screen's orientation (firmware)

- **What it sets:** MADCTL and INVON at boot, and on a change: `0x68` with
  INVON (the default panel, JD's and gremlin's), or `0xA8` without (fpb's
  panel; `docs/display.md`, "Panel variant"). A change redraws the screen.
- **Where it's kept:** two of the live record's spare bits (the readout
  byte's bits 5-7 or the clock byte's are clear today; which pair is decided
  in W2), so every backup and restore carries it:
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
- **`describe` goes by capability, never by values:** sub 8 answered, and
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
5. **Version 1:** no profile editing (no objection).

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
  - sub 8;
  - the orientation's two bits, MADCTL and INVON at run time, the redraw;
  - the menu item;
  - the profile and Reset rules.

  On the host: the fallbacks clearing the bits, in Rust and Python.

  The gates on white (a dev build):
  - each field set by sub 8 while the switch flips back and forth: never one
    side's settings on the other;
  - both orientations by the menu (white has one panel, but the flip shows:
    upside down and inverted);
  - an update and a restore keeping it, and an old fpb-style backup (`00`)
    restoring to the build's default;
  - a profile load and Reset settings not touching it;
  - a restore onto an older build dropping the bits, the profiles
    published.
- **W3, the agent's write side:** `set` by sub 8, the coalescing,
  `flush`, the statuses. `ak820 settings set FIELD VALUE`. The gate: a hue
  dragged while the clock syncs, with no failed sync and one write after
  the drag.
- **W4, the Mac window:** the table-driven window, live, the flush on
  close, read-only without sub 8. The gate is JD's use of it on white,
  every field.
- **W5, the release:** firmware v0.7.0 (both builds, the setting's
  defaults) and both apps. It's also the first time the app updates owners'
  firmware for real.
- **Windows (Warren), after W3 and W4 settle:** the agent API on a named
  pipe, the window from the same table, the gates on black.
- **Codex:** draft 2 once more at most; then W2 and W3 each two to four
  rounds at most, stopping when a round finds no path to a wrong write, a
  lost setting or a stuck keyboard.

## Codex's review of draft 1 (12-10, NOT READY), and what changed

1. **A whole record read earlier can overwrite newer settings** (a
   Win/Mac flip between the read and the apply): the new sub 8, one field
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
