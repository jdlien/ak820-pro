# Backlog — known, accepted, or deferred items

Finished items move to [`history/BACKLOG-DONE.md`](../history/BACKLOG-DONE.md) with their
headings, so a pointer to a section by name that is not here is there.

## One firmware for both screens (2026-12-10) -- an idea, the shape JD prefers: a menu setting, kept across updates; not built

Releases ship two builds: daily, for the panel JD's and gremlin's boards
have (fpb's "other" one), and fpb, for the panel fpb's port was written
for (mounted 180° and not inverted: `docs/display.md`, "Panel variant").
- **The app:** an owner on one of our releases is never asked. The build
  token names the flavour, so the update keeps it. The window asks only for
  a dev build, or a build no release names.
- **The first install:** from stock, with `flash.sh`, nothing reports
  anything, so a stranger guesses, and if the screen comes up upside down
  and inverted, flashes the other file.

**Detecting it.** The panel is wired write-only. SPI0's MISO (P3.1) isn't
connected to it (`docs/sn32f299.md`, the pin table), so the controller's
ID can't simply be read. Two leads:
- **Its SDA may be bidirectional.** ST7789-family panels in their 4-line
  serial mode read back on SDA. A read of RDDID (`0x04`), bit-banged with
  P3.2 turned to input after the command, might return the ID. That helps
  only if the two revisions report different IDs, which needs a board with
  the other panel to compare; white and black both have the default one.
- **AJAZZ's stock firmware drives both revisions,** if one image does. If
  so, it tells them apart somehow: an ID read, or a strap on the board.
  fpb's stock images and notes might show which.

**Without detecting it: the orientation as a menu setting.** One build
chooses MADCTL and INVON at boot from a saved setting, set in the
keyboard's own menu (next to the other screen settings).
- **Reachable on the wrong setting:** an upside-down, inverted screen is
  still readable enough to find the item.
- **Saved with the live settings,** which the app's update and `flash.sh`
  back up and restore, so it survives every update.
- **Not in profiles:** it describes the hardware, not a preference, and
  loading a profile must never flip the screen.
- **Not reset** by Reset settings, which would flip an fpb-panel owner
  back to the unreadable side.

Then a release ships one file, a first install needs at most one change in
the menu, and the app never asks. **To go out with the settings window**
("A settings window in AK820 Agent", below), where the orientation is one
plain choice instead of a menu read upside down.

The cost:
- **The firmware:** the display's init at run time, the menu item, and the
  setting. EEPROM is full, so find a spare bit in the live record first.
- **The release scripts:** one build instead of two.
- **Both apps:** the screen question only for builds from before this.

## Firmware updates from AK820 Agent (2026-12-08) -- BUILT AND RELEASED in v0.6.2 (12-10), Mac and Windows (`plans/FIRMWARE-UPDATE-PLAN.md`, `plans/RELEASE-v0.6.2.md`); the notes below are the idea as first written

**Why:** the app's update guard tells an owner "this update needs keyboard
firmware v0.6.0", and then the only way to get it is `flash.sh` from a
clone. The app should do it: a firmware button when the board runs an older
release, the same safety `flash.sh` has.

**The flow:**
1. The app knows the running build (health page 6's token, over USB) and its
   panel flavour from `firmware-releases.json`; an unknown token (a dev build)
   asks which panel.
2. It downloads the release's `.bin` and checks it against the release's
   `firmware-sha256sums.txt` (and, better, a signature with the update key).
3. **Backups first, over raw HID, refusing on any failure:** the VIA keymap
   with the encoders and macros, the lighting, the profiles and the live
   settings (`ak820keymap.py`, `ak820lighting.py`, `ak820profiles.py`, ported
   to Rust in the agent, which already speaks the board's raw HID). It
   refuses on battery once the RGB cut has fired, as `flash.sh` does.
4. **The bootloader:** a release build has no raw-HID jump, so the app asks:
   "Put the keyboard in update mode: press Fn+Esc, or press Fn and click
   the knob, then choose Diagnostics, Bootloader." It waits for the
   bootloader (USB `0C45:7140`; it looks like a dead board, so the window
   says so). A dev build's `HC_BOOTLOADER` jump can skip the step.
5. Flash and verify, then restore the backups in `flash.sh`'s order, sync the
   clock, and read the new token back. The agent is paused through it (it
   holds the raw HID).

**Decisions owed:** SonixFlasherC is GPLv3: bundling its binary or porting
its code brings that licence along; a clean implementation of the bootloader
protocol in the agent avoids it. Assets (`flash_assets.bin`, unchanged since
v0.2.0) stay out unless a release changes them. **Size:** a few days for the
Rust core and the Mac window; Windows' window after, on the same core.

## A settings window in AK820 Agent (2026-12-08) -- BUILT 12-10 (plans/SETTINGS-WINDOW-PLAN.md), on white; its release and Windows owed; profiles in the window after the release (the plan's P1, P2)

**The point:** a window on the computer that shows and explains each of the
keyboard's settings, with room to say what each one does, not a 12-character
menu row. Worth doing only this way (the agent's own window); VIA's custom
menus, the cheaper route, would only move the settings into another cramped
UI, and on the Mac VIA needs the agent paused.

**What exists:** the protocol. `flash.sh` already reads and applies the live
settings as one 27-byte record over raw HID (`HC_PROFILES` subs 4, 5 and 6:
read, apply, flush; `hostagent/ak820profiles.py`): the lighting, the screen
level, the indicators, the clock format and Music, the readout and the font,
the power mode. Apply defers the EEPROM write until the flush, so a slider
can apply as it moves. The profiles are a block on subs 0-3 and 7.

**Since 12-10, partly in place** (from the firmware updater):
- **The live record and the profiles in Rust:** `firmware/profiles.rs`,
  with `ak820profiles.py`'s parity corpus and its older-firmware
  fallbacks.
- **An app-to-agent channel:** the update's request inbox, its answers
  and the agent's status file. Settings changes could travel the same way,
  or over a socket where a slider needs speed.

**The screen's orientation belongs in it** (JD, 12-10; "One firmware for
both screens", above). It's the one setting the on-board menu serves
badly: an owner with the wrong one is reading an upside-down, inverted
screen. In the window it's one plain choice. The firmware side (the
setting, read at boot, kept in the live record, out of profiles and Reset
settings) is the same either way, so the two go out together.

**What it takes:**
- **The app asks the agent.** The agent holds the keyboard's raw HID
  (exclusively on the Mac) and is the one clock owner, so the window sends
  requests over a local socket (a named pipe on Windows) and the agent slots
  them between its clock and text traffic.
- **The record in Rust:** `ak820profiles.py`'s codec and its older-firmware
  fallbacks (Music, Icon only, the face), ported once.
- **One field table** (name, range, choices, the explanation, from
  `plans/MENU-TEXT.md` and Help's text), which both windows draw from, so a
  new setting is a firmware change and a row, not two UIs.

**Less moot than it looked (12-08):** most of its settings are about the screen,
and the screen is where their effect shows, so the on-board menu with its
previews is the right place for them. The window's real case is a board
with no screen (a port of this firmware to the non-Pro AK820, if its
hardware allows), where it is the only UI: the lighting, the power mode
and what it does, the indicators, and the battery's level and time left in
the menu bar or tray.

**Scope for a few days' hard work:** the Mac first, over the USB cable,
the live settings only (no profile editing), the table-driven window. Then
Windows on the same table and channel. The 2.4G dongle later would need
raw81 commands for the record; Bluetooth has no channel for it.

## The deep sleep's wake can release over a failed band clear (2026-12-07) -- noted by codex, from before the Music setting; not fixed

`lcd_clear_rect()` drops a failed window command, `draw_clock()` clears its
repaint flag anyway, and the bus is idle, so a wake's backlight hold can
release in that pass with the old band still up; the next pump sees the
latched loss and repairs it. A latched `gq_retry_clock` alone likewise
doesn't hold the release once the queue drains. Seen only in codex's
in-memory trace (the Music plan's third verify); rare, brief, self-repairing.
Fix if it is ever seen: hold the release on a latched loss or a pending
`gq_retry_clock`.

## The clock over the 2.4G dongle (2026-12-07) -- built (`plans/RADIO-CLOCK-PLAN.md`); revision 3, the minute frames and the fine trim, on white since 23:14 12-07 for G2's second run

**Left open (codex, revision 3's fifth verify), for several keyboards on one
host only.**
- **The problem:** the agent's STEPPED confirmations are scoped to the radio's
  acquisition and link session, not to the keyboard itself. If two keyboards'
  dongles are swapped between two ticks and both opens succeed, an idle
  keyboard can accept the old session at once. Then one plain frame can
  close a window on the other keyboard that spans a host clock step: one
  trim of about the step over the window (codex: 600 ms over 600 s moved
  32,500 to 32,484), corrected by the fine rule within a few minutes.
- **The fix:** bind the target to the dongle's own identity (macOS's registry
  ID, Windows's device path, through the radio's `Wire`), or mark a frame
  STEPPED whenever the device was reopened.
- **Not built:** it needs both platforms' device code, and no one here runs
  two keyboards on one host.


Over the dongle the agent carries now playing but not the clock (left out on
10-19, `RAWHID-24G-PLAN.md`: a clock GET reply fills the whole report, so a
stale one can't be told from a fresh one, and the USB sync's precision comes
from matching and timing it). Off the cable and off Bluetooth the board keeps
time from the PCF, ~5 s a day (`docs/clock.md`), about half a minute a week
for someone who lives on the dongle: visible on a clock with seconds. A
clock that stays right is one of this firmware's big wins over the stock one,
which drifted by seconds a minute.

**The shape: Bluetooth's one-way clock frame, over the dongle.** Bluetooth's
type 4 (`LOCK-LED-CHANNEL-PLAN.md`, C1-C4) sends "at the anchor, true local
time was T" with a fixed latency correction, ~20 ms accurate. Over the
dongle:
- **Firmware:** one more allow-listed raw81 command carrying type 4's
  12-byte payload, applied by type 4's code (`rtc_set_local_ms`, its owner
  rules: refused on USB and within 10 min of a raw-HID set, its retry).
- **Agent:** a sender in the radio path, after text in priority, one frame
  after each acquisition and then every 10 minutes, only with `--clock`.
  Unlike Bluetooth, raw81's CRC-checked receipt confirms delivery.
- **The latency constant** for the dongle path, measured before any frame
  is sent (`None` until then, as on Bluetooth).
- **The test:** hours on 2.4G, then the cable in; the first USB sync's
  `before` is the error.

A firmware release and a flash; the agent and the firmware move together.
Two-way (stage 3: a radio clock command whose reply carries the sequence
number, so the round trip can be timed) would be more precise and more
work; not needed for a clock that shows seconds.

## "Battery low" is easy to miss: once a discharge, for a minute (2026-11-23) -- an idea, optional, not built

**What:** the warning (`battery.c`, `protection_tick()`: the `5C` mean
under 3680 mV, the curve's 10%, for 30 s) puts "Battery low" in the status
band for 60 s (`ALERT_HOLD_MS`), once a discharge. Nothing repeats it until
a real charging session re-arms it, and it does not wait for a lit screen
the way "Saving power" does (`power.c`'s `low_owed`), so one that trips
while nobody is looking is gone. On the drain from 11-05 the pack first
held under 3680 mV while JD typed on the afternoon of 11-20 (the logger's
two-minute mean from 16:47; the `5C` can sit ~10 mV either side of the
logger), and at 4% on 11-23 JD had not seen the message.

**Whether it fired:** `ak820battery.py cfg` prints `warned` (HC_BATTCFG's
byte 5). It is read with the battery log at this drain's cut, not before:
the read needs the data line up and the daemon paused.

**What already says "low", and is probably enough:** the battery icon, red
from 15% and nearly empty; the level in single digits; "Saving power" and
the Power saver bulb (the low cap, once a discharge, below 15%); and "Nh use
left" after a long absence, once under 10 h. This item is for if a louder
warning is wanted.

**Options, quietest first:**
1. **Hold it for a lit screen,** as "Saving power" is held: an alert that
   trips with the screen dark waits for it to light. A few lines; it still
   shows once.
2. **Repeat it with the welcome-back notice:** at the first key after a
   long absence (`power_wake_notice()`, sleep.c's `RC_LONG_SLEEP_S`),
   while `warned` holds and the lights are not cut, show "Battery low" in
   the time-left notice's place, or both in one message (the band takes 12
   characters: "Low: 3h left"). No new state.
3. **A standing mark:** a short "Low" kept in the band while the pack
   stays under the threshold. The loudest, and it takes room the clock and
   now-playing use.

**Wait for:** the `warned` read at the cut, to know whether it fired. Then
JD's call; any of these can ride along with a later firmware change.

## The bench supply as the pack: tests that no longer need a drain (2026-11-18) -- tests 2 and 3 run 12-03/04; 1, 4 and 5 open

The bench's Riden RD6006P ([docs/test-bench.md](../docs/test-bench.md),
"The bench supply") can stand in for the pack at any voltage, for as long
as a test wants, with the logger still measuring. Each test below is a lease
of up to 2 h that JD grants on the supply's page. The wiring is one
hands-on step: the supply's plug goes into the harness's in-line socket,
with relay 2 off. None of these runs during the drain.

**Run 12-03/04** (`history/riden-test2-20261203/`, `riden-timer-20261203/`,
`riden-brownout-20261204/`): test 2's warning and cut, and the reserve's
last stage by all three of its triggers; test 3 in a short form (45 s
steps): **the board stops at ~2.20-2.21 V at its input, cleanly, and boots
by itself at 2.30 V**. Left of 2 and 3: the threshold-dwell timing (2, the
2/5/10 mV holds) and the ladder below 15% in Balanced (2); test 3 at 2 min
steps with `--board` once that runs in a helper process (the worker
thread crashed hidapi at a USB arrival, 00:17:28 12-04). The wiring held:
`relay supply-on-pack` (12-03) keeps relay 2 off while the supply is on
the harness.

1. **Calibrate the voltage readings (two leases).** Step from 4.10 V down
   to 3.10 V. Read the reference at the harness: the meter, then the
   MAX17048. ⚠️ The firmware's voltage is a trimmed mean of the last 64
   `5C` reports, ~2-2.5 min of them (`battery.c`, "`5C`: intake,
   freshness, the estimate"), so hold each step ~3 min before reading its
   estimate (`HC_CONN`). At 25 mV steps that's about 2 h, so it takes two
   leases. The raw reports come only from the analyser on UART2 (test 4).
   It gives:
   - **The module's `5C` line over its whole range,** with both clamp ends
     (~4.036 and ~3.161 V, [docs/battery.md](../docs/battery.md)) measured
     instead of extrapolated. Compare it with `c5_to_mv()`'s line, which was
     fitted on one unit from 3.30-3.84 V on discharge. Refit only if it's
     off by more than the ±11 mV the firmware allows for.
   - **The INA228's VBUS:** it has read ~215 mV low since 10-15, cause not
     found. Across a range of voltages it shows whether that's an offset
     or a gain error.
   - **The MAX17048's VCELL** against the meter.
2. **Battery low and the RGB cut on demand (one lease).** The firmware's
   rules (`battery.c`, `protection_tick()`), judged on the trimmed mean
   above, not on single reports:
   - the warning at 3680 mV after 30 s under it, once a discharge;
   - the cut at 3400 mV after 30 s under it, latched until 5 s of external
     power;
   - at the bottom clamp, three zero reports in a row cut at once (raw
     reports, the one rule that isn't on the mean).

   `HC_BATTCFG` already moves the thresholds, which tests the logic. The
   supply makes the voltage real, with the module's real noise. To check on
   the keyboard, each in minutes:
   - each fires 30 s after the estimate crosses (read the crossing over
     `HC_CONN`), and the warning fires only once. Expect a step's effect
     to show only after the mean has moved, a minute or two after the step;
   - **a voltage held within a few mV of the threshold:** the mean
     resolves about a tenth of a count (~1 mV), so it can still cross back
     and forth, and each time it reads at or above the threshold the 30 s
     starts over. Hold 2, 5 and 10 mV either side, and time it;
   - a drop straight below 3.161 V cuts at once and shows "Low";
   - the ladder below 15% (under ~3.75 V): Power saver's stages and the
     3 min sleep (`low_now`). ⚠️ Run this one in Balanced, since Always on
     never sleeps (`power_sleep_wanted()`). Confirm the level reads 15% or
     less, then cut the data line with `uhubctl` (relay 2 stays off), since
     USB traffic blocks deep sleep (`DSB_USB`). The logger then shows the
     sleep.

   This leaves out the restore, because it needs the cable's 5 V, which
   would push current back into the supply. The drain's end checks it on
   the pack.
3. **Where the keyboard dies (one lease).** Below 3.161 V the module reads
   0, and the voltage the keyboard dies at is unknown
   ([docs/power.md](../docs/power.md), "The battery"). **It is below
   2.32 V:** on 11-23 the board still ran there (66.7 mA) when the pack's
   protector opened (`history/current-status-to-20261126.md`, the drain's death). Step
   down from 2.40 V in 20 mV steps, 2 min each, to 2.0 V or until it
   stops. Keep the keyboard awake (Always on,
   so it never sleeps) with the data line on, and watch both currents (the
   supply's and the logger's). Find:
   - the voltage it stops at;
   - whether it stops cleanly or reboots over and over. ⚠️ The watchdog
     record can't tell: a brownout's reset (POR or LVD) clears it
     (`watchdog_record.h`). And the logger's 1 Hz rows can miss a fast
     cycle. With the data line on, though, each reboot re-enumerates on
     USB, so watch the Mac's USB log; the current pulsing is supporting
     evidence. The analyser on a pin gives the exact timing, if the case
     is open;
   - whether it comes back by itself when the voltage returns to 3.7 V or
     needs the slider, and whether its settings and keymap survive.

   This gives the reserve's lower end on the keyboard's side: whichever
   comes first, this voltage or the pack's protector (not identified;
   similar packs cut off at 2.75 or 3.0 V), ends a real reserve. It
   doesn't give the reserve's size: that's the pack's energy below the
   cut, which only a logged discharge past the cut measures ("A day of
   typing after the LED cut", below).

   This is the brownout sweep ridenboard plans (riden-bridge's phase D,
   `sweep --from … --to … --step … --hold 2m --stop-if 'i<0.005'`). Until
   that's built, `scripts/riden_step.py --sweep 2.40:2.00:0.02:2m
   --stop-below-ma 5 --after 3.70:2m --board` runs it under `lease hold`.
4. **The module's `5C` near empty, with the analyser (one lease, the case
   open).** This is the 10-31 audit's second optional check
   (`plans/AUDIT-2026-10-31.md`): whether a poll's three `5C` frames
   agree, and whether a `5C 00` comes above ~3.2 V. It needed a pack near
   empty. The supply can hold 3.15-3.30 V for as long as it takes, with the
   analyser on UART2 (docs/test-bench.md, "The logic analyser"). The same
   capture gives test 1 its raw reports.
5. **The charge, measured from the USB end.** The logger sees only the
   pack. Put the supply on the cable's 5 V instead, through a USB power
   breakout or a cable with its VBUS cut, with the data through the hub,
   the real pack in, and relay 2 off. Then it measures what the keyboard
   draws from USB:
   - a whole charge's energy from USB against what reaches the pack. That's
     the whole system's figure, not the charger's alone: the keyboard runs
     from USB while it charges ([docs/power.md](../docs/power.md),
     "Charging"), and the cable and the hub take their share. The draw once
     the charger has stopped, at the end, is the keyboard's part to take
     out. The pack's recharge after tests 1-3 is the chance;
   - the keyboard on a sagging 5 V (4.4-4.75 V, like a weak hub).

   A charge takes ~10 h, so that's five or six leases, unless the 2 h cap
   is lifted for it.

**Free with tests 1-4:** with no pack protector in the circuit, a keyboard
that goes dark on the supply at a healthy voltage can't be the protector's
doing. That points at the board's own power path for the same symptom. It
doesn't settle the 09-24 shutdown itself, which happened on the pack
([docs/battery.md](../docs/battery.md), "The shutdown of 2026-09-24").

**Order:** 1 and 2 in one sitting with JD there (the first lease, with the
wiring checked), then 3. Do 4 when the case is open for something else, and
5 at the pack's recharge if the breakout is to hand.

## Stray white pixels on the screen (2026-11-09) -- at nearly every track change on the daily `4790208267`, by JD: the title arrives, its letters land in the wrong window; a regression, not explained

**Closed 11-17:** cured by fix A (in every build since `6683c18134`, released in v0.4.0), its bus-
level cause left unproven by JD's call. The analyser that came is 24 MS/s (a CBM9002A, an FX2LP
clone): one sample per clock of the screen's 24 MHz SPI, so it can't decode the link, and DC against
the last edge needs 100 MS/s or more. It stays on hand for slow signals, such as the CH582F's
115200-baud UART (P1.7/P1.6) and the 10-31 audit's two optional module checks.

**What JD saw:** a few white-ish pixels, mostly a horizontal speckle, at the top right, above and
to the right of the connected Bluetooth channel. The board was white on the daily build of
`row-isr` `4790208267`, flashed 00:35 11-07. `Fn`+`D` and back cleared them: the page's exit
clears and repaints every band, so the panel is not failing. There is no photo. It is the first
sighting on record.

**What paints that corner** (`display.c`):
- The connection strip, x 29-107 and rows 0-23, is one 3.8 KB DMA image from the asset flash
  (`draw_conn_row`). It is repainted only at a slider or OS change, or at a page's restore.
- The channel digit's rect, x 108-120 and rows 0-23, is repainted at every link-state change, so a
  reconnect cleans it.
- x 121-127 is painted only by a full repaint.
- Neither the panel nor the flash sleeps with the board; only the backlight goes off. So whatever
  landed there stayed until a full repaint, and could date from any time since the last one.

**Suspects, none proven:**
1. A paint sent to the wrong place, or fed bad data, on SPI0, where the panel and the asset flash
   share the DMA path: a lost completion, a starved source, or a window command gone wrong. The
   recovery counts its timeouts in `blit_timeouts` (health). A non-zero count since the boot at
   00:35 11-07 would point here. Zero would not clear a bad window whose DMA completed.
2. The row ISR rewrite shares priority 3 with SPI0, and changing either moves which transfers are
   exposed to races (CLAUDE.md). But it has been on white since 11-01, and this is the first
   sighting.
3. This build paints the Mac's title and clock over Bluetooth again, where the daily before it
   dropped them, so the bus is busier. Dev builds carried the same load for weeks with no sighting.

Not image retention ("A ghost of the dashboard's 100%", below): that is a faint copy of something
shown. These were bright pixels where nothing had been drawn.

**The read, 11:45 11-09** (data line up 11:45:48 to 11:45:51, daemon out from ~11:45:46, relay 2 off;
`history/lcd-speckle-20261109/health-1145.txt`): every blit counter is zero since the flash's boot (00:35 11-07,
reset flags 0x01, no watchdog): 5,246 blits issued, 0 timeouts, 0 never started, 0 stalled, 0 lost
completions, 0 unknown, 0 retries; `blit_gap_max_ms` 6, `loop_gap_max_ms` 9, no pass of 25 ms or
more. (`uptime_ms` read 62.7 min: the system timer stands still asleep, so it counts awake time.) So
none of the known failure paths fired in this boot, the 09-22/23 class among them; as suspect 1 says,
that does not clear a bad window or extra bytes on a transfer that completed.

**What the place and the colour suggest, by inference:** white is `0xFFFF` in RGB565, what all-ones
bytes paint, and all-ones is what an undriven line or erased flash reads. Bytes that reach the panel
after a write has filled its window land at that window's start, since the panel's pointer wraps to
it. The channel digit's rect is x 108-119, rows 0-23, starting at (108, 0): its top row is above the
digit and right of the strip, where JD saw the speckle. The digit repaints at every link-state change,
so at every wake's reconnect. A few stray all-ones bytes right after a digit repaint fit both the place
and the colour. Unproven; it says where to look, the digit's paint and what follows it on SPI0, and
makes "had the board just woken or reconnected" the useful question at the next sighting.

**The second sighting, 12:06 11-09, during use, with a photo** (`history/lcd-speckle-20261109/`,
`photo-1206.jpg` and the enlarged `photo-1206-band.jpg`):
- **The junk:** a bright full-width line, about two rows, between the artist and the title (the row
  between the two song lines, ~41, which only a clear covers). Also a block the size of a glyph cell,
  mostly white with blue, in the title line's cell at x ~92, three cells past the title's end.
- **The title never updated:** the screen reads "Tonebox" / "Implosion" / 3:51/6:06. By the Mac's
  log (`~/Library/Logs/ak820pro/ak820-agent.log`), Implosion's title went at 11:46:07. At 12:02:47
  the title "Tonebox - Launch Disintegration" went, and at 12:02:50 the transport, play 0:04/6:06.
  3:51 at 12:06:37 is that new track (0:04 + 3:47). So **the board took the transport frame but
  never painted the new title, and the junk sits in the title band**. The next title, "Nocturn",
  went at 12:08:54.
- **A clear is a flash read too:** `lcd_clear_rect()` copies the stock all-black frame at flash
  `0x000000` by DMA. A source read that goes wrong paints white where black was meant: a full-width
  clear's first rows would be the line between the songs. Both sightings now sit at a window's
  start or in a gap that nothing repaints.
- **What this narrows:** the Bluetooth title path, new to the daily build at 00:35 11-07: the
  frame's receipt, the text slot's paint, or the two together. The dev builds that painted titles
  carried other commits and a different row-ISR flavour.

**Codex's trace (11-09, `plans/review-codex-lcd-speckle-raw.md`): no proven trigger.** Its best fit:
the title frame was accepted into RAM, and its paint went wrong silently on SPI0. `queue_line`
records the new text as painted (the shadow) before the glyphs reach the panel, so a write that the
peripheral completed but the panel took wrongly is never repaired: identical title refreshes don't
dirty the text, and type 3 updates the readout as usual. That explains the old title kept for
minutes with the new track's time and zero health faults. The block at x ~92 sits in the new
title's added cells. Its limits: every glyph sends its own window, so keeping all nine old letters
needs several misses, and nothing in a normal title update paints row 41. The second candidate, a
lost or rejected type 1 with type 3 applied to the old slot (type 3 carries no title identity), is
reachable, but explains no junk and fits the minutes badly (only type 1 renews the 180 s lease).
Corrections it made: the large song face's glyphs are 8x14 CPU-polled writes from internal flash, not
asset-flash DMA, and are not in `blits_issued`; a polled window give-up is counted only in a dev
diagnostic, though it latches a repaint; the channel's clear is x 109-121. A setter arriving
mid-sequence leaves `text_dirty` for the next sequence, the same as raw HID's path for months. Its
named unproven trigger: SPI0's 8-to-16-bit mode change with the panel selected, at a DMA's start and
end (`hal_spi_v2_lld.c:218`, `:306`). Daily against dev changes timing (no detector in the row
handler, no DPROBE, a per-byte RX read), not the rendering rules.

**The test that splits it, at the next sighting, needs no new firmware:** a photo; pause the music,
so no new title arrives; then `Fn`+`D` and back, and a second photo. The new title appearing means
RAM held it and the paint failed; the old one means the frame never landed. **The smallest firmware
diagnostic,** for the next change and not a flash of its own: a read-only health page with the RAM
title and the shadow's, `text_dirty`, `ts_step`, the queue's depth, the polled give-up count, and
the lock-light frames accepted and rejected by type with the last type 1's sequence.

**The third sighting, 13:23 11-09, and a repro** (`photo-1323.jpg`, metadata stripped). JD: it comes
at nearly every track change and stays until a page change, and the repaint then shows the new song.
That is the test's first outcome: the title arrives over the lock lights and is held, and its paint
fails. JD has watched titles paint for weeks on dev builds and never saw this before the daily
`4790208267`, so it is a regression, not a fluke. The Mac's log: the title "Lucy In Disguise -
Southbound" at 13:22:10, the transport, play 0:06/5:00, at 13:22:13. The photo (13:23:04) shows the
old "Volkor X" / "Beacon (fe" (13:07:17's "Volkor X - Beacon (feat. Dimi Ka...") with the new 0:59/5:00.
- **The junk has a shape.** A thin speckled band crosses the top row or two of each song line, edge
  to edge. On the artist line it grows into a block at the right end, about x 101-127 and 8 rows tall.
  The title line has no block. A speckle also sits top right beside the channel digit, the first
  sighting's place.
- **The old title's tail is gone.** The line reads "Beacon (fe", ten cells, then black, and
  "Southbound" has ten letters. So the clear past the new text's end (a DMA from flash) landed right
  and the letters (polled writes) did not.
- **By inference, unproven, one fit for all of it:** each letter's window has the right left edge and
  top row, but its right edge is x 127. Its 112 pixels (8x14) then fill 112/(128-x) rows from its
  corner: under one row for a letter at the line's start, two at x 72, six at x 110, eleven at x 118.
  "Southbound" ends at x 80, so its band stays thin. The artist's 16 letters from x 14 reach the
  right edge, hence the block. The old letters survive because only their top rows are overwritten.
  An end column left at 127 by an earlier full-width window, with the column command's end not
  taking, would do it. Which command misses, and why, is the question for codex.
- **What changed:** `feef9b4bfe` (dev, 11-05 12:46) was the last build that painted titles for JD.
  From it to `4790208267` the paint path's code is unchanged: in `graphics/` only the Help page's
  text moved (`menu_text_pages.h`), and nothing outside the board's directory. What did change:
  `ch582f_ajazz.c` and `.h`, `hid_protocol.c`, `rules.mk`, `ak820pro.h`, three lines of `rowisr.c`
  and the effects (`ee2013b5c0`, the lock-LED channel in every build; `4790208267`, the ACK deferral
  in every build and the channel's two ownership fixes; Rain's mode number), and the flavour, dev to
  daily. **The dev build of the same commit,
  `via-dev-4790208267-20261105-221041.bin` (token `0x50f8f2d1`), splits the two:** the glitch kept
  means the two commits, gone means the daily's timing. It also carries the dongle's raw HID
  (`AK820_DEV_HOOKS`), so titles reach the screen over 2.4G as well.
- **2.4G on the daily shows no song at all.** The Mac's lock-light writer opens only the board's
  Bluetooth keyboard (`lock_lights.rs`, transport "Bluetooth Low Energy"), and the daily has no raw
  HID over the dongle: the daemon's radio checks every ~34 s end "no answer on the radio". JD moved
  the slider to 2.4G at ~13:25, which reboots the board as a rule, so the RAM counters restarted.

**Settled 11-09 afternoon: the daily build's paint, not the transport and not the new commits.**
JD: it happens at nearly every track change, and `Fn`+`D` and back shows the new title, so the
title was in RAM and its paint failed (codex's first outcome). Over USB (13:38, the data line up, the
daemon sending) the daily garbled too, so the Bluetooth receiver is cleared. On the dev build of the
same source (`0x50f8f2d1`, from 13:39) titles paint reliably over Bluetooth. The paint path differs
between the flavours only by diagnostics (DPROBE's sub-microsecond timer reads, the scratch and stream
checks, `PO_FAIL` bookkeeping), so the difference is timing. **Released firmware is likely affected:**
the large song font's polled letters date from 10-28; JD ran dev builds since, and the one daily on
white before this painted no titles, so no daily on record had painted this font, while v0.3.0 and
v0.3.1 ship daily with it as the default.

**The shape fits one cause:** each letter's window keeps the right XS and rows with XE stuck at 127,
the last full-to-the-edge window (the line's remainder clear, by DMA). 112 px from x fill
112/(128-x) rows: a thin band from the left, a growing block toward x 101-127, as in the photos.
**The hypothesis (H1, unproven; `plans/LCD-TITLE-GARBLE-PLAN.md` has the evidence and the open
points):** the polled send returned with the column end still queued, and the caller's DC flip made
the panel take XE's low byte as a command. `spi0_poll_send` counted any receive entry as its own and
returned on BUSY alone, where the DMA's teardown waits for TX_EMPTY as well. Commands and XS land
right on every letter, so if H1 holds, the early return is systematic on the 4-byte parameter sends,
not random strays.

**The fix, built, not flashed: `row-isr` `862acd7b0c`** (daily `0x7d11d483`, dev `0xd4a286ae`): the
send discards leftovers at its start instead of refusing, counts an entry as its own only while one of
its bytes is in flight, and returns only after three reads in a row of an empty FIFO and an idle
shifter. Two counters on health page 4's reserved bytes, every build, `spi0_poll_strays` and
`spi0_poll_late` (host tools at `10f88c2`). If titles paint and `late` climbs at each title change,
H1 is confirmed; if titles garble with `late` at 0, H1 is wrong. Codex's review of the diff is
running; two reviews of the hypothesis are Hutch's.

**The dev read, 13:53 11-09** (`history/lcd-speckle-20261109/dev-read-1353.txt`, after JD's title
changes on dev): op 27's sticky failures 0, so no polled send on dev gave up, and no losses or damage;
0 blit timeouts. So dev does not avoid the fault by refusing sends over leftover receive entries. That
fits a systematic early return on the daily's layout and timing, not random strays, and the same send
code timed differently on dev.

**If it comes back:** a photo first, before any key. Note what was on screen, roughly when, and
whether the board had just woken. Then one health read for `blit_timeouts` (the data line up, the
daemon paused). On a dev build the console names each timeout's class (`[lcd] blit timeout #n
kind=...`).

**A workaround, JD's idea (11-09), pinned, not built:** repaint the whole screen at a wake. JD: it
would hide the bug, not fix it. The second sighting came during use, where a wake's repaint would
not have caught it.
- **Cost:** cheap in battery. It is a fraction of a second of drawing per wake that lights the screen,
  so microamp-hours. Skip the keep-alive's dark wakes.
- **Stalls:** done as `Fn`+`D`'s exit does it, there is none: a banded clear, then one component a
  pass, the worst pass ~12-13 ms. A plain full-screen clear would block ~43 ms, past the 25 ms that
  can lose a key, right when the waking key matters.
- **Unseen:** the backlight is held dark at the wake until the clock and battery have repainted, so
  the repaint could run inside the hold. It may lengthen the hold; the restore's whole duration is
  unmeasured.
- **The catch:** if the stray bytes come from the channel digit's own redraw at the reconnect, which
  comes after the wake, a repaint at the wake's start runs first and misses them. Run it once the
  link has settled instead, or repaint just the strip and digit then, a few ms (the strip's DMA is
  3.8 KB). It hides the symptom and leaves the cause open. Fold it into the next firmware change
  rather than a flash of its own.

## On 2.4G with music playing, the board barely sleeps (2026-11-09) -- measured; a daemon hold and a firmware guard, neither built; blocks raw81 in a release

raw81, now in every build (`row-isr` `585f14a23e` and fix A `6683c18134`), puts the Mac's titles on
the screen over the dongle. The daemon's `--radio` path has no idle hold. It polls the media every
3 s and sends the playback readout each time, even unchanged; it also sends both text lines every
30 s and on a change. A silent board gets a new session about every 34 s.

**Measured on white, 14:22:50-14:38 11-09** (dev `4790208267`, 2.4G, Power saver, music playing, the
board untouched; `power.csv` and the wake ring `history/lcd-speckle-20261109/wake-ring-1448.txt`):
- It slept 3 min after the last key (14:25:55), at a 3.33 mA floor.
- Each daemon session drew a ~5 s blip to ~16 mA. The ring has no entry for them, so they are the
  CH582F's radio with the MCU asleep, about +1.9 mA at the 34 s cadence.
- Twice it woke lit, at ~44 mA for 3-4 min: 14:26:49 and 14:33:21. Both were KEY wakes on matrix
  columns nobody pressed (P0.7, column 7; P0.4, column 0), each within seconds of a radio session's
  start. A KEY wake restarts the idle (`sleep.c`), so the lights stay on for Power saver's 3 min.
  Radio frames themselves don't count as input (`power.c`: the ladder reads key and encoder
  activity only).
- **The mean over 14:26-14:38 was ~28 mA**, against 3.3 asleep.

**Two fixes, neither built:**
1. **The daemon (host side, the main one):** hold radio pushes after `HOLD_IDLE` of Mac input
   idle, as the lock-light path does (`lockchan/sender.rs`), and send the playback readout only on
   a change (the board advances the position itself). That cuts the sessions, so the blips and
   the chances for a phantom wake both drop.
2. **The firmware:** count a KEY wake as input only if the matrix reports a key within the
   recovery's input step (`SLEEP_RC_INPUT`, ~50 ms). Otherwise record a phantom, stay dark and
   sleep again, so a phantom costs a blip, not 3 min lit. Why column pins edge at a radio session is
   open (coupling from the module's transmit is a guess), on two events so far.

Before raw81 ships in a release, fix 1 at least, and the same measurement repeated after it.

## Brightness after the new curve (2026-11-04) -- open; before the row ISR's merge

The ceilings are settled (`SAVER_VAL` 191, `DIM_VAL` 102, from the percent map of
11-05). Owed: JD's eye on them on battery, `scripts/ladder_check.py --rig`, and a look
at the gauge's fixed LED term (`plans/ROW-ISR-PLAN.md`, "The curve's candidates"): on the
new driver the board's model reads low at middling brightness, the board drawing 3-5.5%
more than it in white from 5% to 75% (5.5% at 50%, ~7 mW), 1.6% at 90%, 0.1% at full,
and less at 1% (the percent map, 11-05; `plans/POWER-CHARTS-PLAN.md`, "Codex's review of
that commit"). Done 11-13 for v0.4.0: `site/power/`'s calculator models the new curve
(`5937de2` and the review's fixes) and `docs/power.md` names brightness on it. Some effects could go or be rethought; Drift
is fine as it is for now.

## Next phase: record in daily use, then polish for other owners (2026-10-18)

The order agreed after the sleep experiments:

1. **Record over days and weeks** with the ladder and (once built) deep sleep
   in daily use: R5's logged drain at real use, the gauge against the logged
   energy, the runtime against R3's, how the timings feel.
2. **If it holds up, clean up and polish for a broader release**, for other
   AK820 Pro owners rather than upstream. Things that would need doing,
   none started:
   - a README a stranger can follow cold (flash, VIA, Fn+B, what deep sleep
     does and how a key wakes it), separate from the working notes;
   - JD-specific defaults made neutral or documented (the default keymap is
     JD's VIA layout; the bench's relay key at (0,13));
   - the bench tooling (relay, logger, `uhubctl`) and `history/` set apart
     from what an owner needs;
   - the daily and fpb builds carrying the features, released through the
     existing tag-and-CI path, with the clean-install check;
   - the firmware commits pushed and `deps.lock` pinned to them;
   - a final pass for anything personal (the public-repo rule: no family or
     household details);
   - power charts and a calculator page on GitHub Pages
     ([`POWER-CHARTS-PLAN.md`](POWER-CHARTS-PLAN.md)); its sweep runs before
     step 1's full charge, not during it.

## The first key after a long sleep takes ~2.4 s to register on the Mac (2026-11-02) -- the module's 30 min idle disconnect, measured; the keep-alive wake built (11-03), passed on white (11-04) and on Windows (black, 11-05)

Seen at 22:36 11-02 on white, Bluetooth, after a 1 h 52 min sleep: "a few
seconds before keystrokes registered", like the Nuphy. The Mac's own log
has the whole chain ([`../docs/wireless.md`](../docs/wireless.md), "The
module ends the link"): the module ends the link itself 30:00 after the
last traffic it saw from either side (six drops in two days, each to the
second), and after that it sits idle until a key; then the Mac connects at
+0.6 s, has the link ready at +1.2 s and the keyboard device at +2.4 s,
and the keys in between are lost. Awake, the board's 5 s battery poll
feeds the module's timer, so the link never drops while the board is
awake; asleep, only the Mac's lock-light frames do (while music plays on
an unlocked Mac, at the ~1.6 mA of the item below). So **this came with
deep sleep (10-19)**, not with anything since: before it the board was
always awake and the link never dropped. The same two days held dozens of
sleeps under 30 min, every one with its link kept and its first key
through at once (22:44:48 11-02: a 3 min sleep, "instantly registered").
Not a firmware fault, and not the row ISR's: the firmware never held
reports on the link state nor re-selected after the module's own drop.
- **The idea, pinned 23:00 11-02 for later (the current behaviour accepted; to explore if it turns out to annoy): a keep-alive wake.** Asleep, wake every ~25 min of counted
  seconds (the ILRC runs ~13% slow asleep, so ~28 real minutes, inside
  the 30), send the module one poll, and sleep again with nothing lit and
  no recovery beyond the clock's slept time. About a second at ~27 mA
  every 28 min: ~0.02 mA on the 3.2 mA floor, for a link that never drops
  and a first key at 48-64 ms after any absence, as before deep sleep.
  The 24 h backstop (`DS_BACKSTOP_S`) is the shape to copy. To prove
  first, on the bench: that one poll from a board that then sleeps again
  restarts the module's 30 min (the awake evidence says the poll is what
  feeds it; a wake that sends nothing would tell the two apart), and that
  the Mac keeps a link idle for hours as it did before 10-19. 2.4G
  untested: the dongle may hold its own link differently.
- **Not worth doing instead:** a faster advertising start at the wake
  (the earlier note under "Connected over BT but no typing") buys at most
  the module's ~0.5 s of the 2.4; the rest is macOS's encryption, GATT
  init and device creation, the same for every BLE keyboard, the Nuphy
  included.
- **What it is not:** the deep sleep's wake itself (the waking key is
  counted within 50 ms and reaches the Mac in 48-64 ms when the link is
  up), the row ISR, or the lock-light channel (its frames keep the link,
  they do not drop it).
- **Built (11-03) and passed on white (11-04).** JD chose the keep-alive
  over a ~1.5 s hold of the waking key (11-03): a ladder sleep with a BT
  link up wakes after ~25 real minutes (each PCF-timed sleep measures the
  counted seconds' rate for the next), its usual recovery sends the
  battery poll, and it sleeps again; only for 18 h asleep since the last
  input, so a night away keeps the link and a weekend lets it go.
  `gremlin/keepalive` `3b04a983a24` on v0.3.1's base (codex:
  [`review-codex-keepalive-2026-11-03.md`](review-codex-keepalive-2026-11-03.md)),
  cherry-picked into row-isr's stage 5; `ak820 sleep` names wake reason 7
  "keep-alive". Hutch's runs on white
  ([`../history/keepalive-20261103/`](../history/keepalive-20261103/README.md)):
  - **The link held** 4 h 19 min asleep on stage 5e (11-03 evening) and
    7.5 h on 5g (00:36-08:07 11-04), with no disconnect: the poll
    restarts the module's 30 min.
  - **The calibration works:** the first keep-alive 26 min after the
    sleep on the default 872 per mille, then every 24:58 once measured
    (~841).
  - **The cost:** each wake dark, 4-6 s, peak ~29 mA, a median 99 mA*s
    above the 3.375 mA floor (~0.066 mA over 25 min); the night's mean
    3.73 mA, so ~0.3 mA asleep with the held link (0.14 of it), not the
    ~0.02 guessed above for a one-poll wake.
  - **The first key after 32 min asleep arrived** in the same second
    (09:20 11-04, stage 5h, F19 from the presser, no link event in
    bluetoothd); the control lost that key (11-03).
  - **Not pursued: a lean keep-alive wake** (no supply or USB step). It
    would save at most ~0.06 mA, under 2% of the sleep draw and only in
    the 18 h, and the USB step is how a wake tells a cable-out board from
    a suspended host (codex), so skipping it needs its own validation.
  - **Passed on Windows too** (black, 11-04/11-05, GREMLIN-RESULTS §21).
    Its link trace came first (16:00 11-04: the waking key lost, sent
    14 ms before the module's link was back at 119 ms). With the
    keep-alive the link held overnight and dropped at 11:35:26, ~18 h
    28 min after black slept, the bound and the module's 30 min; a key
    1 h 50 min into a later sleep, after four keep-alive wakes, typed at
    once (JD: "No second keypress needed"). 2.4G is untested.

## The saturation read 191 after a keyed change to 0 and two deep-sleep wakes (2026-11-01) -- unexplained, noted

On white, JD took the saturation of his Alphas/Mods theme (hue 178, sat
219, val 177) to zero from the keyboard at 20:45 (his layout's Fn+`,`;
stage 2's uniform-white check, `history/rowisr-stage1-20261101/`). Two
deep-sleep wakes on a key followed (the wake gate's case 3, 21:03-21:13).
At 21:13 the lighting channel read sat 191, neither the 0 he saw nor the
219 the 20:10 settings dump had held; the restore from
`~/Documents/ak820pro-lighting.json` put 219 back
(`history/rowisr-stage1-20261101/lighting-restore.log`). Candidates: a
key after the check (JD was not asked at the time); a wake re-applying a
flushed live record over the keys' change (the profiles' live record is
applied before its commit since v0.3.0, so the order at a wake is worth
reading); or the keyed change's deferred EEPROM flush against the sleep.
Not chased. Ten minutes at a board settles it: `ak820lighting.py show`,
a keyed change, a deep sleep and a key, `show` again.

## The firmware audit of 10-31 -- in v0.3.0, F-033 in v0.3.1, the wake gate complete; left: F-008, F-034 (upstream), `display_blink()`'s wrap, the loose ends

A multi-agent audit of the whole firmware ([`AUDIT-2026-10-31.md`](AUDIT-2026-10-31.md): 15 reviewers, 8 libFuzzer targets, a refute-then-test verifier per finding; the verifiers' harnesses on Buzz in `~/code/ak820pro-audit-20261031/`). 49 unique findings: 1 critical, 1 high, 16 medium, 26 low confirmed or plausible, 4 for the bench, 1 refuted. No memory-safety bug in the board's own code.

**Fixed** on the firmware's `audit-fixes` (10-31), each with its host test in `scripts/` (`scripts/audit_tests.sh` runs them) and codex's review of each batch with every finding dispositioned (`review-codex-audit-batch1-2026-10-31.md` to `-batch4-`; the verifies of 3 and 4 at the end of `-batch3-`): F-001 to F-007, F-009 to F-032, F-034 (on this board's 8-byte store, by F-010's length check), F-036 to F-044, Warren's wake fixes (F-032 and the PHY pair, the bench's F-045), the link hold's bound (Warren's reading of F-023) and the dev op 17 clamp. F-002 is the one that mattered most in use: both Shifts plus B, Esc, Backspace or 1 no longer jump to the bootloader, format the EEPROM or swap the base layer. On white since 20:19 10-31: Batches 1-5 (`57d1368f17`, `history/audit-fixes-flash2-20261031/`); the review fixes since and the low sweep not yet on a board.

**Open:**
- **F-008:** a lock change made while the board sleeps is lost (below): the daemon-side refresh.
- **F-033:** the row ISR reads `led_state[255]` at the 9 empty matrix cells (upstream code). No longer cosmetic: the row ISR's stage 1 A/B on white (11-01, Always on, 40 s holds) measured a dark frame at 41.94 mA on stage 1, where the read lands on the wear-leveling cache, against 40.62 on `4c7395a4c6`, where it lands on the raw-HID IN queue's slot 0 and so comes and goes with the last reply (zero through those holds). With the fix both read 40.58-40.62 dark, 45.25-45.26 at white 64, 88.72-89.35 at white 255. **Fixed** (both PWM paths `continue` on `NO_LED`): `cfe6c2d3a5` (dev `0xc1237f1a`, measured on white 18:05-18:09), `ak820pro-jdlien` fast-forwarded to it and `deps.lock` pinned at 18:36 11-01, test `scripts/led_noled_test`, for v0.3.1; stage 1 carries the same line on `row-isr`.
- **F-034 upstream:** the 2- and 4-byte wear-leveling stores still over-read on a length of 6 or 7 (`ak820pro-builds/UPSTREAM-CONTRIBUTIONS.md`).
- **F-035:** nothing rate-limits host-driven EEPROM writes over `HC_PROFILES`; accepted (a real restore costs one consolidation).
- **F-045, the bench:** case 3 (a uhubctl reconnect across a deep sleep, a key waking it) **passed on white 21:03-21:13 11-01** in both forms, the re-attach's and the plain reconnect's, HID read and no reset, on the row ISR's stage 2 (v0.3.1's USB and sleep code) (`history/wake-case3-20261101/`). Cases 1, 2 and 4 passed on black after it, so the gate is complete (`history/current-status-to-20261126.md`).
- **Small:** `display_blink()` cuts one cycle short at the 49.7-day wrap; the audit's loose ends (stale comments, the SN32 serial and USB LLD notes, the row ISR's per-column divide).

## A lock change made while the board sleeps is lost (the 10-31 audit, F-008) -- documented; a daemon-side refresh is the fix, not built

The deep sleep turns UART2's receiver off, and the module forwards a host's
LED change only when it changes (three copies, 0-5 ms apart), so a Caps toggled
on another keyboard of a Windows host while the board sleeps stays wrong on
the board until the next change (macOS keeps Caps per keyboard: the Mac is
unaffected). Firmware can't ask the module for the state, and UART2's RX as a
wake source would wake the board on every lock-light frame. The audit's way:
on a host with the daemon, after the board's link comes back, write the LED
report once with a padding bit set and then the real value, so the module sees
a change and forwards it; the board's `(d & ~0x1F) == 0` guard drops the
first. Windows only, where the daemon owns the lock-light channel. The frames
in the pass that sleeps were fixed with F-020 (the admission checks UART2's
input queue).

## Connected over BT but no typing after a wake (2026-10-29) -- JD's bug; located 10-30: Windows stops attaching the board's keyboard collection to the session (the keys reach hidclass); the trigger unproven, the daemon's lock-light frame the suspect

JD, ~23:35 10-29, over BT: "After being away for a bit, the
keyboard claimed it was connected but I couldn't type after logging in
(which, oddly, worked). I had to switch bt channels back and forth." JD:
not worth chasing until it reproduces.

What is known: the keys reached the host for the login, then stopped; the
board still showed BT connected; switching channel away and back (the
CH582's link made again) brought typing back, with no reset or power
cycle.

**Where, from the logs: gremlin's own board, on gremlin**,
by elimination (read only; JD's to correct):
- **Not on Buzz, by its logs** (Buzz's session): JD's board had no key
  after 23:33:47 (dim 23:34:47, asleep 23:36:49), no held title went at
  any return that evening, and the Mac's `bluetoothd` shows no channel
  switch all day (only six remote link drops, each ~30 min into a quiet
  sleep, each made again within ~1 s of the next key); it stayed
  connected to Buzz from 22:47:15 to 23:59, and was asleep from 23:36:49
  to at least 23:44.
- **gremlin:** the screen woke at 23:34:08 and the session unlocked at
  23:34:23 (Winlogon/Operational 1, 2). The daemon (0.2.0, `--lockchan`)
  had the lock-light channel granted all day, so a BLE AK820 was
  connected: the pairing `CC:40:5F:CA:52:BC` from 10-20. It had held a
  title since 19:23:29, and sent it at 23:34:39, 16 s after the unlock.
  It then sent a transport pause at 23:34:42 and a clock at 23:34:57.

**A lead to check first, not a cause:** the daemon's lock-light hold went
from 45 s to 3 min that morning (`9bfdbb0`; Buzz 09:04, gremlin 09:06). A
title held while JD was away goes at the first input after the login,
which on gremlin was 16 s after the unlock. So a lock-light frame (a burst
of `IOCTL_KEYBOARD_SET_INDICATORS` LED reports over BLE) would have
reached the board just as typing stopped. 52 such frames went into JD's
sleeping board that day (`history/ds-phase-cableout-20261029/`), harmless
as far as its power log shows.

**The repeat, 10-30 08:40-09:08, located** (the board left as it was; the
board's counters over its cable, raw input on gremlin, and an HCI trace by
Burrow, an elevated session on gremlin):
- **The firmware:** token `0xb5f2fdab` is a clean dev build of
  `8ec0c8b9b4` (`more-info`), flashed at Gizmo by Gizmo's session at
  JD's word, 23:34 10-28. The same source as JD's board's
  `0xe612779e`; nothing in the BT, UART or CH582 paths.
- **The same shape:** gremlin's screen woke at 08:40:36 and the session
  unlocked at 08:40:49. The daemon's first lock-light frame since
  23:47:18 went at 08:41:21, 32 s later. After that, no typing.
- **The board is fine:** its MCU counted every key and handed each to the
  CH582 as an `A1` frame. All were ACKed, with `tx_drops` 0, no reset
  and the watchdog record empty. The ACK timeouts climbed (10% of sends
  early on, ~60% by 08:59), and all were retried successfully.
- **The link is fine:** Windows showed it connected and read the battery
  over GATT. Caps Lock from another keyboard lit the board's light, as a
  Write Command to handle `0x0040`. The knob and the play key worked
  throughout, as notifications on `0x0047`, reaching raw input from the
  BLE device's `Col04`.
- **The keys reached Windows:** each one is a Handle Value Notification
  on `0x003C` (8 bytes) in the HCI trace, and hidclass's
  `NumReadReports` grew by exactly the link's notification count
  (385 = 219 + 120 + 46). There were no CCCD, Protocol Mode or other
  writes, and no reconnection. But raw input got **no** keyboard events
  from the BLE device's `Col01`. So the loss was above hidclass, in
  kbdhid, kbdclass or the session's raw input.
- **What cleared it:** JD RDP'd in (09:06:01) and came back to the
  console (reconnected 09:08:07). The board's keys reached raw input at
  09:08:08.4, and typing has worked since. A session reconnect re-attaches
  the keyboards to the session, as a channel switch does by reconnecting
  the board.
- **The suspect:** the daemon's Windows sender opens exactly that
  collection's keyboard-class interface (`Col01`, access 0) and sends
  `IOCTL_KEYBOARD_SET_INDICATORS` bursts through it
  (`platform/windows/lock_lights.rs`), holding the handle while the
  channel is granted. Both times the frame came 16-32 s after an unlock.
  The Mac's sender does the same within seconds of a wake (16 times on
  JD's board since 10-29 09:40) without a loss, but it has no kbdclass.
  Unproven.

**The repro, 10-30 09:12-11:40: none of seven runs reproduced it**
(cable out, the channel granted; raw input, the daemon's log and
Winlogon on gremlin; Burrow's HCI trace and hidclass rundowns):
- **A frame mid-typing**, at the cable pull (09:12:23) and later
  ones: typing carried on.
- **A 9 s lock** (09:13:45-54): clean.
- **The incidents' whole chain** (Lights out; locked 09:17:41; the
  board asleep 09:18:40). The CH582 ended the link itself at
  09:48:39.687, exactly 30:00 after its last packet (reason 0x13, as
  on the Mac). A key at ~09:54:13 got the reconnect at 09:54:23.4:
  host-initiated from a passive accept-list scan, encryption at +50 ms
  (bonded), MTU 527/76, the Scan Refresh exchange (0x002B/0x0028), the
  LED restore. There was no GATT discovery and no CCCD or Protocol Mode
  write. The unlock was at 09:54:35 and the daemon's frame writes at
  09:54:37-56 ("sent clock"), and typing was fine. The daemon's
  handle survived the drop (hidclass OpenCount 13 throughout).
- **Idle stretches unlocked**, the board asleep in Lights out, a frame
  at the return (10:07, 10:12): clean.
- **Balanced, locked 37 min** (10:28:48-11:05:55; asleep, the link
  held). The unlock was at 11:06:11, then hands off while the frame
  went (11:06:11-29) and the play-time frames after, then a return at
  11:34 after the board's sleep: clean.
- **A frame takes ~20 s of writes** before the daemon logs it as sent
  (~350 Write Commands to `0x0040`). So in both incidents the writes
  began at or just after the unlock, as they did in these runs.
- **No filter drivers:** the BLE keyboard's stack is `kbdclass` |
  `kbdhid` | `mshidumdf`. gremlin's radio is a MediaTek adapter
  (0489:E13A, driver 1.1043.0.542) on Windows 11 25H2 (26200).
  Web reports of BLE keyboards "connected but not typing" on Windows
  after sleep or idle are common across brands (Logitech, Microsoft,
  HP), fixed by toggling Bluetooth or re-pairing. None documents this
  exact split (the consumer collection alive, the keyboard detached).

**Also seen:** on Windows the waking key is lost, but only once the
link has dropped (30 min of the board's radio silence). At 09:54 the
first key took ~10 s to get a link (Windows' passive scan while locked
and dark), and only one report of it arrived; the Mac reconnects within
~1 s. After a sleep with the link still held (11:05, 11:34; JD: the
first key "correctly seemed to pass through"), it is not lost. A faster advertising burst after a wake might help; not
investigated.
Again 10-31 14:12 on black after a 9 h deep sleep (JD: "I swear I
lost a keystroke there"): the firmware counted the waking key inside
50 ms, and Windows' last-connected stamp puts the link's return ~1 s
after the wake (GREMLIN-RESULTS §21). The link trace (11-04, black)
puts it at 0.12 s: the module's `5B 32` 119 ms after the wake (and
Windows' stamp has the ms), with the waking key taken by the module
14 ms before it and never typed. The keep-alive (the item on the
first key after a long sleep) keeps the link instead.

**If it recurs:** don't switch channels. Plug the cable in, slider on BT
(the BT state survives that), and read `ak820 health`. Check raw input
per collection, and have an elevated shell take a HIDCLASS rundown. The
trigger is still unproven. To clear or convict the daemon: a stretch of
daily use with `--lockchan` off.

## A watchdog reset inside a deep sleep (2026-10-28) -- open, not seen again: the keyboard on gremlin, ~8 min into an untouched sleep on BT, cable out; (c) ruled out on JD's board; the wake fixes in v0.3.0; the `ds-phase` diagnostic's runs clean (GREMLIN-RESULTS §21), on no board now

The record named only `deep_sleep()` (site 27), and the sleep's facts were
in `.bss`. Reading the code leaves (a) a wedge at the wake's first flash
fetch, (b) an interrupt storm at the unlock, (c) the WDT counting asleep.
`gremlin/ds-phase` (`27d1105d`) splits the site into phases (28-31) and, on
dev builds, keeps the sleep under way through a reset (HC_DEVHOOK op 24
slot 9). Buzz's session runs the repro on its bench: unfed armed sleeps
(for c), long untouched sleeps on battery with the host away, and, by JD's
hand, sleeps with the cable fully out (the bench's cable stays in the hub).

**(c) is out: the WDT does not count in Deep-sleep** (23:31-23:50 10-28,
[`../history/wdt-asleep-20261028-2330/`](../history/wdt-asleep-20261028-2330/README.md)).
Three armed sleeps, unfed, on JD's board ran to the cap: 120, 120 and 600
counted seconds, against an ~11.5 s timeout. Before tonight the only
evidence was 10-18's single 30 s run. So the reset needed the core awake
~12 s without a feed: (a) or (b). For (b), `usb_phy_onI()` turns the USB
transceiver on at every wake, and the driver stays `USB_ACTIVE` after a
pull.

**What's different from every bench sleep:** the cable fully out (relay 2
and `uhubctl` cut the power and the data, but D+/D- stay on the hub port),
and the host away (it's always been near, or the board on 2.4G). Gremlin's
board had slept cable-out six times before, each woken on purpose within
minutes.

**On JD's board since 00:03 10-29** (`fcb7ae00b4`, token `0xf2a645a7`;
`27d1105dc1` from 23:51): slot 9 survives a reset through the bootloader
([`../history/ds-phase-check-20261028-2350/`](../history/ds-phase-check-20261028-2350/README.md)),
so a reset inside a sleep will now say where, what woke it, when and the
strays.

**Next:**
1. The board untouched overnight with its cable fully out, on the pack. The
   logger timestamps any wake.
2. Then long sleeps on the pack, with the host away where it can be done.

**Two unanchored reviews (10-31):** codex (Astra, xhigh) and Fable 5.1
(xhigh), given the facts and the measurements but not (a)-(c)
([`review-codex-ds-wake-unanchored-2026-10-31.md`](review-codex-ds-wake-unanchored-2026-10-31.md),
[`review-fable-ds-wake-unanchored-2026-10-31.md`](review-fable-ds-wake-unanchored-2026-10-31.md)).
Both rank (a) and a USB storm at the unmask on top (codex the flash first,
Fable USB). New from them:
- **An unbounded spin under the lock in phase 30:** `pwm_tick_startI()`
  (`sleep.c:607`) reaches `CT16B3_ResetTimer()`, `while (TMRCTRL & CRST)`
  (`sn32_ct.h:421-424`). It runs at every full wake; it would hang only if
  the timer's clock did not run.
- **USB flags the LLD never clears:** `ERR_TIMEOUT`, `EP0_PRESETUP` outside
  the SETUP branch, nothing when `INSTS` reads 0; a level-held one is a
  storm with no bound. And `usb_phy_onI()` restores `PHY_EN` but not
  `ESD_EN`, which the suspend ISR clears too.
- **More unbounded loops a wake can reach:** the USB FIFO's `RWSTATUS` waits
  (`hal_usb_lld.c:147`) and UART2's ISR drain loops (priority 0).
- **"Untouched" does not rule out a full wake:** the knob wakes on either
  edge and CHRG on any falling edge, neither qualified, so a glitch can
  start one.
- **The WDT's "does not count asleep" is white's measurement only;** black
  has never run the unfed sleep.

JD (10-31): probably untouched. The board lay beside JD, in view and
unused, so a bumped key is possible but unlikely; JD saw it crash. That
leans to (a) or a glitch-started wake. `ds-phase` on black tells them apart
at a repeat: 29 the flash return, 30 the restore (the CT16B3 spin), 31 an
interrupt that never lets go, 28 the WDT counting asleep.
3. **On black:** 10-28's shape with a long sleep (idle on USB 10+ min,
   pulled, untouched 15+ min), as often as JD can; the unfed sleep once;
   and in `ds-phase`, phase 30 split around the CT16B3 reset, and `INSTS`,
   `CFG` and a USB ISR entry count kept with phase 31.
4. **Later, on the mainline:** the CT16B3 wait bounded, with its own site
   before the reset. Clearing the USB flags at the wake waits until black
   has had its chance to repeat, since it could hide the cause.

**Built and on black from 03:19 10-31** (`gremlin/ds-phase`
`05ef0f5bbc9`, token `0x4de76a30`; GREMLIN-RESULTS section 21): item
3's split and census. A reset reads 29 (the wait or the flash read), 64
(the return's fetches), 65 (the restore), 66 (CT16B3's spin), 67 (the
USB transceiver, the clocks' accounting) or 31, and slot 11 holds the
window's interrupts and USB's flags. On gremlin `ak820 sleep` reads it,
and `--unfed` arms the unfed sleep. The incident build's ELF passed
codex's host-only check: the WFI to the dummy read is all SRAM.

**The unfed sleep on black (10-31 04:00): the WDT does not count
asleep there either** (120 counted s unfed, woken on the cap, no reset),
so mechanism 3 is out. Its cable-out wake's census: `BUS_SUSPEND`
latched with `BUS_IE` on, `PHY_EN` on and `ESD_EN` off (F-045's state),
and no USB interrupt in the window.

**10-28's shape on black (10-31 05:00-14:12): 9 h 12 min asleep
cable-out, no reset.** 29,659 counted seconds, each a return to flash
and a WDT feed, ran clean, where 10-28 reset ~480 in; so the per-second
loop is unlikely to be the site, and the once-a-sleep exit (sites 29,
64-67, 30, 31) or a wake other than the second is what is left. The
exit ran clean once; its census shows `ESD_EN` off again (F-045).
Proposed next: the mainline's fixes (the CT16B3 wait bounded with its
own site, `ESD_EN` restored, F-032), with black left on the ladder to
catch a repeat.

**The fixes, built (10-31, JD: "I want to try both fixes"):**
`gremlin/wake-fixes` `70f7c1ea10e` (sites 68 and 69, codex cleared it
after its three P2s), on black as the ds-phase merge `0118d39e67e` from
14:57, and in Buzz's `audit-fixes`. The gate before the mainline is
codex's four USB cases; case 1, a plug-in after a cable-out wake, passed
on black at 15:28 with both bits off at the wake as the driver left
them (GREMLIN-RESULTS §21). Case 3 passed on white at 21:13 11-01
(`history/wake-case3-20261101/`) and case 2, the cable's insertion
waking the sleeping board, on black at 21:37 11-01 (§21), and case 4,
gremlin's S3 with the key's remote wake (on a back port; the
power-switched hub carries no wake for any device) and the host's
resume, at 22:02 11-01 (§21). The gate is complete.


## A day of typing after the LED cut: sleep at 60 s and a dim screen on the reserve (2026-10-28) -- BUILT 11-23/24 on `low-reserve` (`0d8da8b797`, daily token `0x8c6de7d9`): 1 h of use past the cut (or 3225 mV, or the zero rule), then dark, asleep at 30 s, "Charge now" at every wake; three Astra rounds, every P0/P1 fixed; on white since 19:37 11-24; the on-board test owed

JD (10-28): "There's almost no downside to aggressive sleeping when the
board is in this state since the lights are off anyways. But at least we
could ensure the board continues to type for a day or so after we get to
the LED cut... a user can make it through the rest of their day before they
have to charge in most cases." This revisits "Sleep after the LED cut in
every mode" (10-21, now in `history/BACKLOG-DONE.md`), which was left alone.

- **Today, after the cut** (3400 mV, `power_set_lights_cut`): the RGB is
  capped to 0 and nothing else changes. Below 15% the ladder already runs
  Power saver's stages and sleeps at 3 min (`low_now`, `LOW_CAP_PM`); Lights
  out keeps its 60 s; Always on never sleeps.
- **The change:** once the cut fires, sleep after 60 s idle (Lights out's
  `sleep_ms`) and cap the screen while awake (`SCREEN_DIM_LEVEL`, 37 of
  100, or lower). In `power.c`: `power_sleep_wanted()`'s shortening under
  `low_now` gains one under `lights_cut`, and `apply()`'s backlight cap one
  for the cut. To settle when built: Always on too (the 10-21 proposal said
  yes; `power_sleep_wanted()` returns false for it first), and how dim the
  screen goes.
- **What it buys, modelled:** the reserve was ~5 h awake and dark at
  ~26 mA on 10-02, about 130 mAh. A working day of 8 h at ~10 mA (60 s
  sleep, mostly asleep between bursts) and 16 h asleep at ~3 mA is about
  130 mAh: a day, but only just. The sleep is the lever (3 mA against ~27
  awake); the screen is ~1 mA at JD's level, a few mA brighter.
- **Measure first:** R5, the drain since 04:44 10-24, runs on past the cut
  to shutdown and measures the reserve as built at real use, and what ends
  it (`history/current-status-to-20261126.md`). Size the change against that.
- **The direction, settled 11-23, two stages after the cut:**
  1. **A couple of hours of normal use** after the RGB cut, as now: the
     screen on, the mode's own sleep.
  2. **Then an ultra-low mode:** the screen dark, a sleep within seconds to
     a minute of the last key, and **a message on every wake** ("Charge
     battery", or the like) so the behaviour explains itself; otherwise an
     owner will think it broken and flip the slider. The band holds 12
     characters ("Charge now" fits; "Charge battery" needs a full-screen
     paint, like the "Low" glyph).
- **As built (11-23, `low-reserve` `8e9e864f26` to `5038099c84`):**
  stage 2 starts at the first of **1 h of awake time past the RGB cut**
  (`power.c`, `RESERVE_AFTER_CUT_MS`, counted by the pass; the system
  counter stops asleep, and a step is capped at 1 s besides; 1 h, not the
  first build's 2: on 11-23 1 h of use past the cut left 154 of the
  reserve's 199 mAh, 2 h 104), **the estimate under 3225 mV for 30 s** (`battery.c`,
  `RESERVE_MV`, the bottom of `5C`'s accurate range), or **the zero rule**.
  Then: dark at once in every mode, typing too; asleep **30 s** after the
  last input in every mode, Always on included; **"Charge now"** as an alert
  at entry and at every wake someone caused (a key or the knob; after a
  keep-alive's or the backstop's, at the first input), the screen lit 4 s
  for it as Lights out lights a message; the bulb Lights out's. Latched with
  the cut (lifts after 5 s of external power), RAM only. HC_BATTCFG's reply
  carries it at [8] (`ak820battery.py cfg` prints `reserve`). The flash tidy
  already stops at the cut, so no consolidation runs on a dying pack. Keys
  type; the BT keep-alive runs. Fn+D's page closes at the sleep time; no
  sleep for ~5.5 s after the alert's post; the alert comes down at once on
  the cable. Host checks: `scripts/battery_sim`, 264 cases, eight of them
  the stage's (`l_reserve*`, `restore_short_plug`). Astra's review and its
  dispositions: `plans/review-codex-low-reserve-2026-11-23.md`. Not yet
  tested on the board: the wake paths in sleep.c (the simulator has no
  sleep.c), so the on-board test is the Riden at ~3.2 V, or the cut forced
  over HC_BATTCFG and an hour of use.
- **Why not the zero rule alone, as first written below:** on 11-23 the
  module never sent three zeros; near empty `5C` flattens at a few counts
  ([docs/battery.md](../docs/battery.md), "The reserve below 0%"). The first
  build (`8e9e864f26`) had the zero rule only and would not have fired.
- **The trigger for stage 2, as first proposed:** `5C`'s bottom
  clamp (~3.161 V, `c5_zero_run >= CRITICAL_ZEROES`), no timer needed. On
  the 11-05 drain the cut fired at 13:41:22 11-23 and the awake two-minute
  mean crossed 3161 mV at 16:55:15: **2 h 09 min awake after the cut
  (3 h 14 min of the clock), 102 mAh**, JD typing on and off in Power
  saver. Past the floor, 74 mAh more by 20:40 and still running.
- **A slider flip must land in the same state:** the cut and the stage are
  RAM-only, so a reboot on battery has to derive them from the voltage
  again (it does for the cut: a fresh 0 is "critically low"). Stage 2 at
  boot, with the message, when the first reports read the floor.
- **Settled when built:** whether keys still type in stage 2 (yes, unless
  there is reason not to); whether the BT keep-alive stops there (~0.1 mA
  saved, the first key after 30 min then ~2.4 s); no settings writes past
  the floor, so a pack that dies mid-write cannot tear one (the wear
  leveling's check catches a torn line, but nothing is better). Sized
  against the Riden's test 3 (where the board itself browns out).
- **The reserve, measured on 11-23** (`history/current-status-to-20261126.md`): **8 h
  02 min and 199 mAh from the cut to the death**, 4 h 48 min and 97 mAh of
  it past the floor, at JD's on-and-off use in Power saver. **What ends it:
  the pack's protector, cleanly** (21:43:10, the plug at 2,322.5 mV under
  66.7 mA, then nothing drawn and no cycling); the board still ran at
  2.32 V. So no boot loop to design around at this pack's end, and stage
  2 starts with ~97 mAh in hand: at deep sleep's ~4.5 mA near empty, most
  of a day.

## The LED blink at an internal-flash write (2026-10-27) -- JD's bug; the consolidation is the blink; the scan through writes and the early cleanup in v0.2.0 (`dc8e6d0c`); left: the other flicker, the clock chip's write after each sync, and the unexplained settings writes

JD (10-27): "the board flickers once in a while. Hard to replicate, somewhat
sporadic, and subtle. But it does look glitchy when it happens"; "I mainly
notice the lights ... I haven't noticed screen blinking."
- **The mechanism** (docs/leds.md, "What an internal-flash write does"):
  while EFLD1 is in FLASH_PGM the row ISR de-selects every mux row
  (`drivers/led/sn32f2xx.c`), so the board is dark for each program call;
  a consolidation (~every 16 saves) rewrites 1 KB in chunks, a run of
  blanks over tens of ms. The deferred writes (RGB ~1 s, kb_eeconfig 5 s,
  the profiles' pair after kb's) put the blink seconds after its cause.
- **Who writes, unprompted** (the daemon's `ak820-health.csv`, a week): in
  quiet stretches ~1 a night, the clock's period (rtc_persist, ~04:30);
  on battery the level's milestones; the rest JD's own changes.
- **The idea:** the guard went in 09-01 on the belief that masked program
  windows froze a row for milliseconds; 10-04 corrected it (masked 10-20 us
  a line, the ISR runs between). The bright row came from the old code
  SKIPPING the scan in FLASH_PGM. So scanning straight through a write may
  show nothing (a row a few us late), and keep the key scan going too. The
  cost: writes slower (the ISR takes ~73% of the CPU), the consolidation's
  ~58 ms pause longer.
- **The test (JD: "a dev-only option in the menu that lets you do a write
  strategy test"):** a dev-only Diagnostics page: a write, a burst, a
  consolidation, and the guard's strategy as a choice switched at run time,
  so the same writes compare by eye. Deferring writes to when the board is
  dark only with a deadline (Always on, or typing for hours, never goes
  dark), and it trades against the change-of-computers brownout that today's
  flip fix guards.
- **JD's eyes on the page (10-27, Solid near-white):** One write and Ten
  writes show nothing on either strategy ("zero flicker"). Cleanup on Blank
  is "a very noticeable flicker"; on Scan, "a more subtle flicker". So the
  ordinary write is not the blink JD sees: the consolidation is. What Scan
  leaves is most likely the erase: two 1 KB pages, 1-2 ms each, stall the
  CPU and the row ISR (sn32f299.md, p. 251), so the scan stops with every
  LED off (the clock chip's video showed that stall: below). Not yet
  tried: Dim + write.
- **How often a consolidation comes:** when the log fills, never on a timer.
  The log is 127 lines; a write takes a line per 5 bytes of its block. A
  settled kb_eeconfig change (10 B) or an RGB save (8 B) costs 2, a profile
  save ~8, a Win/Mac flip with profiles ~10 (the 27 B last record, RGB, kb).
  So one every ~60 ordinary changes, ~16 saves or ~12 flips; the background
  writers alone (the clock's period nightly, the level's milestones on
  battery) every few weeks. The daemon's week can't count JD's own: the
  test passes reset the counters many times a day.
- **JD's direction (10-27):** "on dimming, using the scan strategy and doing
  the cleanup on dimming could help ... we just have to do it on a timer
  with 'always on' or plugged in configurations."; then "build 1-3 and the
  Dim + cleanup test ... Someone who hasn't typed for ten minutes is
  probably not looking closely at their keyboard."
- **Built (`gremlin/write-test`, `4ee668eb`..`dc8e6d0c`; codex three
  rounds, `plans/review-codex-flash-tidy-2026-10-27.md`):** the scan through
  a flash program by default (`sn32f2xx_pgm_scan`); `flash_tidy.c`, a
  consolidation once the log is half full, when the committed frame is dark
  and 30 s pass without input, or after 10 min without input on USB or in
  Always on (on battery the other modes go dark first); the Write test's
  Dim + cleanup, waiting for two rendered frames after the cap. Docs:
  docs/leds.md, "The blink is the consolidation". GREMLIN-RESULTS §20z.
  The Write test page was retired on 11-04 (`row-isr` `b9f892460d`): its
  question settled, its two menu nodes went to stage 6's Floor probe;
  `sn32f2xx_pgm_scan` stays at its default, nothing toggles it now.
- **Dim + cleanup, by eye (10-27, ~17:55):** JD: "can't see any flicker at
  the dim". But JD saw one flicker "in between me trying the options"
  and wonders whether there is another cause. The board's counters for
  those minutes (17:53:58-17:57:40): 13 flash writes, 10 passes >= 25 ms,
  every one in a flash write (none outside), no early cleanup (the count
  stayed 2) and the log empty, so no full-log consolidation either. Each
  long pass was a Cleanup or Dim + cleanup click, unless JD clicked fewer
  than ten. Not counted there: the row ISR slowed by the CPU-fed SPI0
  fills (docs/leds.md), which the fill-poll fix cut to 1.3% of the rows.
  A read-only watcher on gremlin logs every flash write, long pass and
  dip in the row rate with its time, for JD to match a flicker against
  the keyboard's clock.
- **The second cause: the clock chip's write (10-27, ~19:05-19:20).** JD
  saw another "scrolling between my selected theme and Save new" on
  Profiles. The watcher saw nothing there, but the daemon's log had a
  clock sync a minute or two before each sighting (17:55:12, 19:05:14).
  Every sync's correction requests a PCF write, and every PCF transaction
  holds the row ISR off, which leaves all the LEDs off. Predicted at
  19:15:14 + the slew; JD filmed it at 240 fps and saw "a set of (I
  think) three flickers": three bursts, the writer's three steps, on
  the second (history/pcf-flicker-20261027/; docs/leds.md, "The other
  flicker").
- **JD's call:** "Update the clock, only write the RTC when we sleep or
  after a pretty long no-typing delay. The failure mode is pretty minor
  since the board corrects the clock in a few minutes after a reboot
  anyways". Built (`gremlin/pcf-unseen`, `65f86da5`..`ecb10f0e`; codex
  four rounds, `plans/review-codex-pcf-unseen-2026-10-27.md`): on USB
  the writer's start waits for the committed frame dark or 10 min without
  input; off USB it goes at once (codex: the board's own discipline
  against the PCF waits on a pending one, so deferring off USB left it
  off and carried drift into the PCF). A run under way finishes (STOP is
  never left asserted). Open: on battery with the Mac's radio clock, the
  write still follows each sync.
- **Open:** 16 settings writes 19:01-19:05 (the log 0 to 304 B) while
  JD was on Profiles; scrolling and its previews write nothing
  (`prof_preview()` and the rollback are `_noeeprom`), so either JD
  saved or loaded, or something writes that shouldn't.
- **Owed:** JD's watch on the board day to day; then the merge.

## The default keymap as AJazz ships the board (2026-10-27) -- JD's call, the polish phase

JD (10-27): "the default keymap should probably reflect how AJazz ships
these boards, because my layout doesn't even match the keys and most
people probably wouldn't expect the Fn layer that I have (mostly inspired
by the Vortex Pok3r's defaults)". Today `keymaps/via/keymap.c` and
`keymaps/default` are JD's VIA layout (`scripts/keymap_to_c.py`); the base
layers and the Fn layers should be the stock firmware's, from AJazz's
manual and the stock images (fpb/ajazz-ak820-pro has them), with this
firmware's own keys (the menu's knob click, the profile keys, Fn+D, Fn+B,
Fn+C) placed where the stock Fn layer leaves room. JD keeps his layout in
VIA, as now. A menu item to put the keymap back to that default (QMK's
`dynamic_keymap_reset()`) is a separate feature, after it, with its own
confirm: the keymap is the hardest thing to lose and `flash.sh`'s backup
is the only copy off the board.

## A wear-leveling consolidation blocks one pass ~58 ms (2026-10-25) -- measured, not profiles'; every settings write can trigger one

P5a's first board measure (`history/config-menu-p3-20261025/p5a-measure-5ecc9a32.json`,
`scripts/p5a_measure.py`; plans/SETTINGS-PROFILES-PLAN.md, "When"), on the
keyboard on gremlin with JD's Drift at full brightness and speed:

| Pass | Median | Worst |
|---|---|---|
| No write (baseline, 20) | 6.4 ms | 8.4 ms |
| One profile save (26 B body and 3 single bytes; 23 saves) | 10.7 ms | 14.6 ms |
| A save that consolidated (2) | 58.4 ms | 58.9 ms |

- **Ordinary saves are inside C10's 15 ms ceiling,** so the plan's rule
  stands: profile writes happen at the click.
- **A consolidation came about every 16 saves:** wear_leveling.c:303 erases
  the 2 KB backing store and rewrites the 1 KB cache. That pass is over the
  25 ms bound where a key can be lost.
- **It isn't the profiles' doing.** Every writer of the emulated EEPROM can
  land on one: kb_eeconfig's settled write, VIA's keymap and lighting saves,
  the RGB flush. Profiles only make writes a little more frequent when
  someone saves a lot.
- **Today's exposure:** a consolidation is rare (the log fills after ~1 KB
  of writes), and the profile saves come from a knob click in the menu, not
  mid-typing.
- **If it matters:** split the consolidation across passes (erase a page a
  pass, then program it in pieces). That's a change to quantum/wear_leveling
  or the EFL backing store, both core files.

## A ghost of the dashboard's "100%" on gremlin's LCD (2026-10-24) -- noted, low priority

S0's photos (`plans/GREMLIN-RESULTS.md` §10) showed a faint "100%" in the
bottom-right dark grey fills: the dashboard's battery percentage, which
gremlin's screen shows day and night on USB, since it never sleeps there.
Most likely LCD image retention, which usually fades, not OLED-style
burn-in; not yet proved. JD (10-24): don't worry much, keep a note. If it
ever matters:
- **The test:** hold a grey fill over it for 10 min, photographed at the
  start and the end.
- **The remedies:** a pixel or two of shift for static text now and then;
  the screen off after a long idle, even on USB; the panel's inversion
  setting. JD's board sleeps on battery, so it's less exposed.

## Help's Shortcuts from the live keymap (2026-10-24) -- JD: "cool to have in there later"

Help's Shortcuts page is fixed text (`plans/MENU-TEXT.md`, generated by
`scripts/gen_menu_text.py`), so a VIA remap leaves it wrong. The menu could
build the page at runtime from the dynamic keymap: find which key holds
each function on the Fn layers and name it. Needs a keycode-to-label table
and the key names. Skipped for now (JD, 10-24). Meanwhile the cheap half,
checking the text against the *default* keymap at build time as the
generator already checks the times it quotes, is still open.

## The knob is sampled once a main-loop pass (2026-10-24) -- noted, measure before acting

Found in codex's review of the encoder change (`plans/review-codex-s1-encoder-2026-10-24.md`, finding 3):
`encoder_driver_task()` reads the quadrature pins once a pass, from the
main loop, not the row ISR that scans the matrix. One sample can enqueue at
most one detent, so no backlog forms, but a long pass is a long gap
between samples: at 15 ms a pass the knob is read at ~67 Hz. A fast spin
that moves two transitions between samples loses or garbles a detent, and
op 27's "nothing dropped" can't see that (it counts coalesced turns, not
transitions). JD (10-24) on fast spins: "'hard as I can' gets ignored by
the hardware, I'm sure". It may be this, not the hardware.
- **To measure:** count the quadrature driver's skipped transitions (both
  pins changed between samples: `encoder_LUT`'s entries 3, 6, 9 and 12 in
  `drivers/encoder/encoder_quadrature.c`, which count as no movement)
  during a hard spin, on a dev build.
- **If it matters:** sample the pins in the row ISR (~3,900 Hz) into a small
  ring, and decode in the main loop.

## The keyboard as an agent pager: an attention key (2026-10-22) -- idea, the most worth doing of the bigger ideas

**The idea.** JD runs several Claude sessions a day, and they wait for him
unnoticed. Claude Code's hooks (a session needs input, or has finished) call
`ak820 notify`. The daemon sends it to the board, where one key turns amber
over the lighting and the text slot says `2 waiting: ak820-pro, webapps`.
Pressing that key brings up the waiting session. On an all-white board one
amber key is hard to miss. A notice that lands while the board sleeps shows
on the next wake.

**Prior art: quill4gen7's `notify` branch** (credited in the README). It has
notifications on the LCD, a Claude Code hook, and answers from the keyboard.
- **The answers:** allow, deny, cancel and options 1-4, sent as unbound
  "application launch" consumer usages, each after a marker naming the
  question.
- **The transports:** Linux only, over the dongle and the cable. The lock
  lights carry data in, and the consumer usages carry answers out, both
  plain HID, so it is portable in principle. Bluetooth is untested.
- **What we have that it lacked:** macOS and Windows hosts for the lock
  lights over BLE, the dongle's raw-HID relay, and the daemon on both.
- Its details are in "Community", quill4gen7, items 1-2 below.

**The paths, by connection:**

| Connection | Host to board | Board to host |
|---|---|---|
| USB | raw HID | raw HID |
| 2.4G | raw HID over the dongle, ~26 ms | the same |
| Bluetooth | the lock-light channel (P3 on the Mac, P0 on Windows) | a key the daemon watches for, as the F19 listener does (Input Monitoring) |

**What it takes, a few days:**
- **Firmware:** a lock-light frame type for notices, and an overlay that
  lights one key over any effect.
- **Daemon:** a `notify` command, and a local way for hooks to reach it.
  macOS raw HID is exclusive, so it goes through the daemon, never the
  Python tools.
- **The hooks.**
- **To check first:** raising the right terminal tab depends on the
  terminal app.
- **Power:** one lit key is small against JD's lighting.

**Open questions:**
- Approve from the keyboard? The screen shows ~30 characters, so a prompt is
  approved from one line (`Bash: git push`). Treat "take me there" as the
  main action, and allow-from-the-keyboard as JD's call, for low-stakes
  prompts at most.
- The same overlay makes cheap follow-ons:
  - a CI light from `gh`;
  - the next meeting on the clock band (needs calendar consent on the Mac);
  - knob modes labelled on the screen.

**Linux:** a fourth daemon backend: hidraw found through sysfs (no
enumeration), the lock lights through sysfs, the clock as elsewhere,
now-playing through MPRIS (a D-Bus dependency, or `playerctl`). quill4gen7
already wrote that Linux side. Asking them is JD's call.

## "Battery low" with the hours left (2026-10-22) -- planned, with the flash after the drain

The time-left estimate is already shown in three places:
- on the battery row once under 10 h (`18% 6h`);
- once on a wake after 2 h or more asleep (`6h use left`);
- at any length on `Fn`+`D`'s camera page.

The low-battery alert itself still says only `Battery low` (`battery.c`, at
3680 mV, the curve's 10% and ~5 h before the cut at full white; it was
3550 mV, ~2.3 h). The idea: put
the number in the alert, the moment someone is actually looking for it.
- **The text:** the alert slot holds 12 characters (`CONN_STATUS_MAX`), so
  `Batt low: 2h` or `Batt low <1h`.
- **The fallback:** plain `Battery low` when there is no time left to show:
  the average under an hour old, the level unknown, or the cut latched
  (the same conditions as power.c's `6h use left`).
- **Check first:** the drain in progress is the first to reach the warning
  with the estimate on the board. Read its time left over data near the
  bottom, and set it against when the cut actually comes, before putting
  the number in an alert.
- **When:** build it with `ce229f87c6`'s flash after the drain, through
  codex like any flash.

## Time left on a long sleep's wake, as the battery row, and a QR code to the power page (2026-10-22) -- the first planned, the second parked

**The wake notice, at any level.** Today a wake after 2 h or more asleep
(`RC_LONG_SLEEP_S`, sleep.c) shows `6h use left` in the status band, for
`PARAM_OVERLAY_HOLD_MS` (2 s), and only under 10 h (`power.c`, `left < 600u`).
- **No threshold.** Any cap misreads across settings. At full white the most
  there ever is is ~55-60 h, so a cap at 99 h would show every time. With the
  lights off it would show only from ~2/3 down, which looks broken.
- **The battery row itself, not the status band.** For ~5 s the whole row
  gives way to the time left, as an alternative gauge, then comes back. The
  width is the same in both places: the big face is 10 px a glyph, so the
  full width holds 12 (x 4 to 124, inside the bezel), as the status band
  does (`CONN_STATUS_X`, `CONN_STATUS_MAX`). The row's usual 7 cells are only
  because the icon and the bulb share its line. `143h of use` fits (the most
  is ~150 h, awake and dark), and so does `<1h of use`; `143h use left` (13)
  does not, in either place. The row is the better place because it is the
  gauge, and the status band carries the now-playing title. Hours only: "days" would read as calendar days
  to the next charge at your real use, which the board can't know.
  - ⚠️ The camera page's `4d` from 100 h has the same problem: hours there
    too.
- **The same conditions as today, less the cap:** on battery, the level
  known and not cut, the average an hour old or more. On USB, nothing.
- **Details for the plan:**
  - The wake holds the backlight dark until the row is repainted from the
    corrected level (`display_wake_repainted`). The time view comes after
    that release, from the debited level, or it is that repaint.
  - The big digits are synchronous, ~2.5 ms a glyph (`BATT_TXT_CHUNK`), so
    the view paints and restores a few glyphs a pass, as the row already
    does. Keep each pass under 10 ms.
  - Keep it to the long-sleep wake, the morning and after lunch. Balanced
    wakes several times an hour on a stop-start day, and a view on each
    would become wallpaper.
- **Cost:** a timed view of the row and its restore. It could ride the
  flash after the drain, with the "Battery low" hours (above).

**A QR code to the power page with the board's own settings.**
- The page already takes its settings in the URL
  (`site/power/index.html`, `syncUrl`): `v`, `h`, `s`, `lcd`, `mode`,
  `radio`, `rgb=0`, `lcdon=0`, `fx=other`. The board knows every one of them.
- **Size:** leaving out the page's defaults, the URL is ~45-85 bytes, a QR
  version 4 or 5 (33 or 37 modules). At 3 px a module that's ~100-110 px,
  so it fits the 128 px panel.
- **What it needs:**
  - an encoder in firmware: Nayuki's `qrcodegen` (MIT), a few KB of flash
    and a few hundred bytes of stack;
  - a page to show it, for example a third tap of `Fn`+`D` after the
    camera page, painted in bands as the debug page is, so it never stalls
    typing.
- **Why:** an owner scans it and sees what their settings cost, then moves
  the sliders.
- **Parked:** fun, but not planned. A key that types the same URL with
  QMK's `SEND_STRING` would be even simpler, and is no more planned.

## Power saver's typing cap at 65% instead of 50% (2026-10-21) -- parked, decide after daily use

`SAVER_VAL` (128, 50%) caps the lighting while typing in Power saver. The
idea is 166 (~65%), where white starts to look properly bright in a lit
room. Modelled (white 100%, screen 5, BT): typing draw 153 -> 181 mW (+18%;
the LEDs 42 -> 70 mW), Power saver's days office 10.8 -> 9.4, stop-start
15.5 -> 13.8, light use 21.3 -> 19.2 (10-13% fewer), still ~40% ahead of
Balanced's 6.6 on an office day. ~73% is where brightness per mW of the whole
board peaks (QMK's CIE curve against the model), so 65% is still on the cheap
side. **If done, split the constant:** `SAVER_VAL` is also the low-battery
cap every mode takes at or below 150 permille, which should stay at 128.
Then the simulator, `ladder_check`, the docs' "half brightness", codex, a
flash. Parked because 50% or less is the setting JD uses most; other owners
may want it brighter.

## The model's base reads ~1.5 mW light with nothing lit (2026-10-21) -- noted, no change

The 10-21 sweep of every knob
([`current-map-20261021-1738/`](../history/power-bench-2026-10-15/current-map-20261021-1738/README.md))
has every lit state within 1% of `model_nj`, but the dark floor at 115.6 mW
against 114.0. Measured from that floor, the first lit drive costs ~7 mW
against `P_RGB_A`'s 8.64, so the two errors cancel once an LED is on, which
is where JD's settings live. Moving ~1.5 mW from `P_RGB_A` to `P_BASE` would
fix the dark and screen-only states without moving the lit ones.
- **Why it waits:** the offset has drifted between maps (within 0.03% on
  10-15, +0.9 mW on 10-19, +1.6 today), so a refit should follow a second
  dark-floor measurement on the same firmware, not one run.
- **What it affects:** lights-out and screen-only time-left, by ~1.4%.
- **If done:** battery.c, the simulator's expectations, the docs' figures,
  the page's test gates (dark 1.8%, screen 1.4%), codex, a flash.

## The power page could model Cycle All (2026-10-21) -- offered, not built

On 10-21, Cycle All at 255 and 128 drew 211.0 and 139.5 mW. The model
averaged over every hue at saturation 255 gives 211.1 and 139.2, within
0.2%. So the page's Effect menu could offer Cycle All (and any effect that
moves one hue across every LED) as that average, instead of "not modelled".
Effects that light keys differently (reactive, Alphas/Mods) would still be
out.

## The RGB model's 82 LEDs: the board has 81 (2026-10-21) -- FIXED in v0.2.0 (`36330d5ec8`) and the host's fit; left: the refit with the sweep, and the LED count hardcoded on the host

Found by codex reviewing [`POWER-CHARTS-PLAN.md`](POWER-CHARTS-PLAN.md),
confirmed against the source. The board has **81** RGB LEDs
(`keyboard.json`'s `rgb_matrix` layout; `config.h:33`), and the drive per
mille the bench records divides by `RGB_MATRIX_LED_COUNT * 3 * 255`
(`battery.c:540`). But `scripts/rgb_fit.py:15` turns that per mille back
into channel sums with `N = 82 * 255`, so the per-colour slopes it fitted,
now `battery.c`'s `P_RGB_R/G/B_NW`, are low by 81/82 (~1.2%). The firmware
then applies them to its real 81-LED sums.

- **Effect:** the board's modelled RGB draw reads ~1.2% low, about 0.7% of
  the total at full white and screen 5 (294.4 mW modelled where the fit
  meant 296.6). The gauge's count runs that much slow on the plateau, so the
  level reads slightly high (the dangerous direction, if small), and the
  time-left slightly long.
- **The fix, on two branches named `rgb-81-leds`:**
  - **Firmware `36330d5ec8`** (on `ak820pro-jdlien` at `9e52400ec9`):
    `battery.c`'s slopes 3681 / 2565 / 2322 nW, from `rgb_fit.py` rerun with
    81 (3681.25 / 2564.53 / 2322.01; the same fit rescaled, `P_RGB_A`
    unchanged). Dev, daily and fpb compile with no warnings.
  - **Host `df8553b` + `7178afb`** (on `main` at `d225f6c`): `rgb_fit.py`'s
    `N`; the simulator's stub, uniform buffer, half load and replay
    conversion, all 81; `docs/power.md` and `docs/battery.md`'s slopes and
    their accuracy claims.
  - **Simulator:** against the fix, every scenario passes; against
    `9e52400ec9` with 81-LED stubs the energy count's scenarios fail
    (`c_rate`'s draw 298.5 mW against 300.65); the pinned baselines are
    unchanged.
- **Codex cleared it** ([`review-codex-rgb-81-leds-2026-10-21.md`](review-codex-rgb-81-leds-2026-10-21.md)):
  the firmware for the next dev flash, after the current test session; the
  host branch only **with the `deps.lock` pin in the same commit**, since
  it fails the default simulator run against today's pin. The order: merge
  and push `36330d5ec8` into `ak820pro-jdlien`, then merge the host branch
  and move `deps.lock` to the merged firmware in one host commit, then run
  `scripts/battery_sim/run.sh` with no override (it reads the firmware
  checkout, so `./setup.sh` first). Its should-fixes, all documentation,
  are in `7178afb`.
- **Effect once flashed:** at full white and screen 5 the modelled draw
  goes 294.4 -> 296.6 mW untethered (+0.74%); the count runs that much
  faster, the low cap's 150 permille arrives ~20 min sooner on an
  uninterrupted full-white count, and the time-left shortens to match.
  RGB-off, sleep, the voltage thresholds and `HC_POWER`'s format are
  unchanged.
- **Left, separate and small:** the per mille is a rounded integer, so
  the fit's drive is approximate (red at value 16 sums 162, `led 2` gives
  123.9). Refitting from the recorded settings through QMK's CIE table
  gives 3681.16 / 2565.98 / 2323.79 nW and an intercept of 7.600 mW
  against 7.713 (codex's finding 3). Worth doing with the power-charts
  sweep, which records the settings, not as a fix of its own. Also left:
  `rgb_fit.py` and the simulator could read the LED count from
  `keyboard.json` instead of carrying it.

## A stray-wake storm in a soak beside lock-light frames (2026-10-20) -- not the frames; caught by the diagnostic 11-02: one pending port IRQ that the sleep loop never clears, so its 1000 strays are one event; its source not known

Found in the power-modes flash's BT soak (`845996c39c`,
`history/power-modes-20261020/deep-bt*`): 17 of 20 cycles passed. The
daemon was installed with `--lockchan`, and each cycle cut the cable's data,
so it took BT and sent about 45 frames across the run (one in flight in
cycle 20).
- **Cycle 5 ended its sleep as `strays: 1000`** (`DS_STRAYS_MAX`): the
  sleep loop's WFI returned 1000 times with neither a wake pin's `RIS` bit
  nor a second. The waking tap then reached the Mac in 39 ms (an awake board;
  awake-from-sleep taps took 63-102).
- **Cycles 14 and 19 counted a UART overrun** at the wake: likely incoming
  frames meeting the wake's masked stretches (the PCF's reads).
- **2.4G, no frames:** 9 of 10, no strays, no overruns (the one failure a
  known 25 ms wake paint).

**Tested the same evening** ([`../history/stray-test-20261020/`](../history/stray-test-20261020/README.md)):
80 frames sent into 10 sleeps gave no stray and no overrun; neither did a
10-sleep control. **Frames into a sleeping board are harmless.** The soak's
overruns most likely came from the daemon's clock syncs at each data-on: a
sync writes the PCF. The stray is still unexplained, about one in 50 sleeps.
The diagnostic (`6fda6cd1c2`, op 24 slot 8) now names its source the next
time; the long soak is the place to catch one. The stray cycle's 39 ms
tap-to-Mac latency is no sign of an awake board: 28-54 ms is ordinary while
the BLE link carries traffic.

**First claimed, then corrected the same hour: that each frame ends the
sleep.** One stray wake in about 45 frames says frames do not reliably do
it. So the 60 s refresh does not wake the board every minute. Whether the
traffic matters at all is unproven. The 10-18/19 night (247/247, no
lock-light frames) had no strays.

**What the code already does** (`sleep.c`, `deep_sleep()`), which narrows
it:
- UART2's receiver is switched off (`RXEN`);
- every NVIC line is disabled and cleared but P0-P2 and the RTC;
- SysTick is stopped and its pending bit cleared;
- GPIO `IE` is set only on the wake pins, and the RTC's only on SECIE;
- `take_second()` clears the RTC in the peripheral and the NVIC.

So a stray is a WFI that returns with none of those. The candidates:
- a pending exception the loop does not clear (PendSV: PRIMASK masks it,
  but it can still end a WFI);
- a port IRQ from a pin outside the wake mask;
- spurious returns from noise on a pin.

**Caught on white, 11:31 11-02** (row ISR stage 2, `b120a2069c`; read
16:41 before its next flash, `history/rowisr-stage1-20261101/preflash-read.log`).
The ladder's own sleep in Power saver, 911 counted s in, about 18 min by
the PCF. Op 24's ring logged wake #4 as `strays`, 1000 strays, with no
pin's bit (p0, p1 and p2 all 0). Slot 8 holds the record:
- **All 1000 strays came in the first one's counted second** (`same_s`
  1000, `first_s` 911). The last snapshot is the same as the first.
- **`NVIC->ISPR` 0xa0000000: P2 (IRQ 29) and P0 (IRQ 31) pending.** These
  are the column ports. `ICSR`'s vectpending was 45 (IRQ 29). Nothing else
  was pending: no PendSV, no SysTick.
- **No flags.** IE was set on no pin outside the wake mask, and no RIS bit
  was set with IE there. NVIC's enables matched the wake set.
- **No wake pin's RIS bit at any of them**, which is what makes a return
  a stray, so the ring's pins are 0.
- **After the wake** the board was up 3.1 s (the logger shows 28.8 mA),
  then slept until JD's key at 16:40.

**The loop explains the count.** The loop clears the port lines' NVIC
pending bits before the sleep and after the exit, and never inside the
loop (`sleep.c`, `deep_sleep()`). `take_second()` clears only the RTC's.
So once P0 or P2 is pending with no RIS bit to show for it, every later
WFI returns at once. The loop counts 1000 strays in microseconds and
leaves through the backstop. **A storm is one event, not a thousand.**

**What is still open is the event:** the column ports pended at the NVIC
with no RIS bit in any port, in the wake mask or outside it. Both ports
pended at once. An edge would have left its RIS latched, since the
columns are edge sensed. Its cost is small: a 3 s wake, about one sleep in
50 by 10-20's count, and one of white's six since 19:44 11-01. A fix could clear a pending port line with no RIS bit and sleep
on. While a source is asserted it pends again. That is the shape for
codex, not a decision.

**Not at a link drop, and not at a lock-light burst, as far as the logs
show.** One lead was that radio activity couples onto the columns. Two
kinds were checked: the link's loss, and the ~14.5 mA bursts of ~10 s
every ~62 s, which are the Mac's lock-light frames into the board
(docs/wireless.md, "The module ends the link"). White's logger is 1 Hz,
so a pulse under a second is invisible to it.
- **White's link was up.** The Mac's log has white's drops at 22:56:28
  11-01 and 12:09:55 11-02, and none near 11:31.
- **No burst came before the stray.** The logger read 3.25 and 3.84 mA at
  11:31:02-03, and the MCU was awake at 11:31:04-06. The episode's first
  burst came at 11:31:07, the second the MCU slept again; the daemon sent
  a clock frame at 11:31:14. The bursts followed the wake. They ran to
  11:40:05.
- **Two episodes began inside the night's deep sleep with no stray:**
  21:27:47 and 21:47:57 11-01, each from ~3.4 mA. The ring's only stray
  since the 19:44 boot is #4. This agrees with 10-20's test: 80 frames
  into 10 sleeps, no stray.

Black's ring at its next replug is the other check: is there a stray near
its link's loss at ~11:50 11-02?

**Next:**
1. ~~**A dev diagnostic**~~ (done: `6fda6cd1c2`, op 24 slot 8; it caught
   the 11-02 stray above): at the first stray and at the exit, the full `RIS`
   of P0-P3, `NVIC->ISPR & ISER`, `SCB->ICSR`, and the counted second of the
   first stray (how fast they came).
2. **A deliberate test:** many frames sent during a long bench sleep
   (`ak820 lockchan send --repeat` while the board sleeps, the daemon
   paused), and the same sleep with none, for a rate per frame against a
   control.
3. **Then the fix, through codex,** shaped by what the diagnostic shows.
   Also clear UART2's status at the wake, so bytes lost to a sleep are not
   counted as overruns.

**The sender keeps its cadence** (agreed with Gremlin). Host idle does not
mean the board is asleep: in Always on, or while JD listens without typing,
the board is awake, and without refreshes the title would expire mid-track.
**Only the clock frame (type 4, being designed) is held while input is idle
past 60 s,** with one sent at the wake guess instead.

## Slept seconds count the wake's awake seconds twice (2026-10-20) -- small, left

From Gremlin's `rtc.c` work for the wireless clock. `wake_coarse()` adds
`diff` (the PCF's elapsed seconds against the counted ones) to
`rtc_seconds_count`. The seconds awake between the wake and the coarse read
are in both, so each sleep's slept total runs about a second or two long,
and the gauge's slept seconds with it. Left as is: small against a sleep of
minutes to hours. Fix it with `wk_ticks0` (Gremlin's branch has it) if the
gauge's energy count ever needs it.

## The agent in its own repo: a notarized Mac release, a signed Windows build (2026-10-20) -- the repo move dropped 12-07; the Mac app in `MAC-APP-PLAN.md`, built here

JD is fine with moving `ak820-agent/` to a separate repository and
releasing it properly from there:
- **macOS:** notarized and stapled;
- **Windows:** properly code-signed.

He has everything this needs. Today Phase 6 stops before Apple
([`AK820-AGENT-CROSSPLATFORM-PLAN.md`](AK820-AGENT-CROSSPLATFORM-PLAN.md)):
the Mac `.dmg` is signed but not notarized, and the Windows zips (v0.1.0,
v0.1.1) are unsigned. None of it is started:

1. **The new repo,** with `ak820-agent/`'s history (a subtree split or
   `git filter-repo`) and its release workflow moved over.
   - **Its fixtures come from this repo,** so they move or are vendored:
     `scripts/gen_ascii_fold.py` checks against `hostagent/ak820text.py`,
     and `scripts/clock_oracle.c` is the pinned `ak820ctl.c`.
   - **The vendored MediaRemote helper** (`ak820-agent/helper/`) moves with
     it.
2. **macOS, Phase 6:**
   - `scripts/package-macos.sh`'s `.dmg` notarized and stapled, as the
     plan's signing section lays out (after `../streamdeck-now-playing/build/`);
   - `INSTALL-macos.txt` brought up to date.
3. **Windows: JD already pays for Azure Artifact Signing** (formerly
   Trusted Signing), and
   `../unifi-protect-viewer/.github/workflows/release.yml` is the template:
   - its step `azure/trusted-signing-action@v0.5.0`, with the same endpoint,
     signing account and certificate profile, and the three secrets
     `AZURE_TENANT_ID`, `AZURE_CLIENT_ID` and `AZURE_CLIENT_SECRET` (that
     repo's `RELEASING.md` lists them);
   - here it goes in `.github/workflows/release.yml` between `cargo build
     --release --locked` and the zip, over `ak820-agent/target/release`,
     filtered to `exe`. Signing changes the exes, so the sha256 sums must be
     taken after it, as they already are;
   - skipped when the secrets are absent, as the viewer does, so it can land
     before they are added. Adding them is JD's, in the repo's settings;
   - `scripts/sandbox-6b.ps1`'s clean-install check run on the signed zip.
   - The viewer's macOS job is a pattern for CI notarization too
     (`CSC_LINK`, `APPLE_ID`, an app-specific password), but this agent's
     Mac release can stay local (`package-macos.sh --submit`).
4. **Releases from tags there.** This repo's README points at them, and the
   firmware's artifacts stay released here.
5. **The installer:** `ak820 install` already does the work on both. Windows:
   the zip plus `ak820 install` is enough. Mac: a double-click wrapper in
   the `.dmg`, not a `.pkg` (a `.pkg` installs as root, and the daemon is a
   per-user LaunchAgent).
6. **Updates: notify, then update on request.** A daily check of the
   repo's Releases shown in `ak820 status` and the log (one a user can turn
   off: it contacts GitHub), and an `ak820 update` the user runs. That
   command verifies the download's signature names the same publisher
   (the Developer ID team; the Artifact Signing certificate), checks that
   the board's firmware speaks the new build's protocols, then reinstalls.
   Not silent self-updating: the agent and the firmware move together (type
   4 needed both), and an agent ahead of its firmware breaks the clock or
   the channel quietly.
7. **First, the firmware path for strangers:** the agent does nothing on
   stock firmware. A prebuilt daily build, flashing steps a stranger can
   follow, and an agent that says "this firmware is too old: flash vX".
8. **When:** after the protocol has held still for a couple of weeks. The
   lock-light channel, the radio and the clock changed almost daily in
   October, from two sessions on one repo.
9. **Release defaults:**
   - `--lockchan` only against firmware with the lock-LED handler: in every
     build on `ak820pro-jdlien` since 11-05, so not in v0.3.1 or earlier, whose
     release builds drop the frames while the README and `INSTALL.txt` tell
     every owner to pass the flag;
   - the Mac's `--radio` the same, for the 2.4G dongle's raw HID (`raw81`),
     still dev-only: this ISR has no recorded 2.4G run, and it changes the
     release builds' UART drain and TX pump. Decide after that run.

## A battery mutant the simulator no longer catches: the re-seat before RELAX_S (2026-10-20)

`mutants.py` (B2's table) had not run since Phase 2: `tail_fw.c` lacked a stub
for the LED drive Phase 2 added, so every grid catcher failed to link. With
the stub (on the power-modes branch), 17 of B2's 18 are caught. One survives
on `8b06e4dcc4`'s battery.c, unchanged by the power work:
- **The mutant:** the re-seat taken before RELAX_S (`if (!relax_done)
  return;` removed).
- **Its catcher, `m_reseat_0929`,** passes anyway. Phase 2 rewrote it for the
  count: the level is the count, re-seated into the voltage's band, and its
  check is "under 900 and in the band", which an early re-seat also meets.
- **To decide:** whether an early re-seat can now do harm (then the catcher
  needs a sharper check, such as the exact level after RELAX_S), or whether
  the band makes RELAX_S's wait redundant here (then the mutant retires, as
  round 4's "990 cap" did).

Until then `mutants.py` lists it in `KNOWN_SURVIVORS` and prints it on every
run instead of failing.

## UART overruns on the radio link, ~1-2 an hour, likely the PCF's I2C (2026-10-19)

**Mostly fixed 2026-10-20 (`ce70c8da41`, then `b2a07e0d37`;
[`UART-LATENCY-PLAN.md`](UART-LATENCY-PLAN.md),
[`../history/uart-latency-20261020/`](../history/uart-latency-20261020/README.md)).**
The PCF's transfer runs unlocked, with only the row ISR held off, and UART2
sits above USB. Under stage 2's back-to-back load:
- the PCF burst's 199-205 OEs an arm (7.7% of requests lost) fell to 3-6;
- with no burst, priority 0 against 1 gives 2-5 against 9-15.

**What is left:** ~1 OE a minute under full load. The gap monitor sees
almost no interrupt gap of 128 µs or more, so the suspects are masked
stretches of ~90-128 µs, below its first threshold. Lower that threshold,
or add one at 90 µs, to name them.


The module-to-board link loses a byte now and then: **92 overruns in 51.9 h
on flash 2f's drain, 13 in 16.9 h on 2e, 6 in the 2.5 h after the 10-19
icons flash** (HC_LINK `uart_overrun`; no framing or parity errors). It is
the link's base rate, not deep sleep's: the 10-19 soak's 3 in 85 min match
it (`history/deep-cycles-20261019-icons/`). A lost byte costs a module frame
(an ACK, retried; a `5C`; a link state), never a key, which goes the other
way.

**The likely cause, inferred:** the PCF8563's I2C is bit-banged (ChibiOS's
fallback LLD), and `i2cMasterTransmitTimeout` runs the whole transaction
under `osalSysLock()` (`lib/chibios/os/hal/src/hal_i2c.c:203-214`), so UART2
goes unserviced for its length: up to 101 ILRC cycles, ~2.9 ms, against a
16550-style FIFO whose unstated depth, if 16 bytes, holds ~1.4 ms at 115200.
The host's sync writes the PCF every 5 min; two syncs fell in the Caps
windows after the soak, when the module was busy.

**Measured 10-19** ([`OVERRUN-CAPS-PLAN.md`](OVERRUN-CAPS-PLAN.md), [`../history/overrun-ab-20261019/`](../history/overrun-ab-20261019/README.md)): the PCF's long reads do cause overruns under load, but **the receiver holds far less than 16 bytes** (a per-byte lock's 0.3 ms stretches overran ~8x more often), and overruns with nothing in progress continue. The per-byte lock is not the fix; the depth is next.

**To do:** first confirm it (do the overruns line up with PCF transactions:
a cheap per-overrun stamp, or an hour's correlation with the daemon's sync
times). Then a bit-bang without the whole-transaction lock. ⚠️ The open-drain
emulation switches pin modes with read-modify-writes of P0's `MODE`
(`SW_I2C_USE_OPENDRAIN FALSE`, `hal_pal_lld.c:202-227`), and P0 also carries
two key rows (A18, A19) that the row ISR drives, so each mode switch needs a
short lock of its own (or `BSET`/`BCLR`-only writes). A plan and codex first.

## `raw_edges` undercounts by design; it could be exact (2026-10-19)

The health counter `raw_edges` comes up ~0.5% short of 2 per press (797-799
of 800 on 10-18, 397-399 of 400 per burst on 10-19) while `key_presses`
counts every press. Why: `matrix_scan_custom()` (sn32f2xx.c) counts edges
UNLOCKED, before the locked compare and copy, so an edge the row ISR
publishes between the two is copied (and processed) but never counted; the
next consume sees nothing to count. Keystrokes are not affected: all n
presses register, and a key cannot register again without its release, so
all 2n edges reached QMK. The comment gives the reason as a timer read,
which moved into the ISR since (`input_note_row_scan()`), so the count could
now go inside the lock (a popcount over 6 rows) and be exact, and the tests
could check `edges == 2n` again. Cheap; for a flash that is happening anyway.

## The bench's restore dies with the run (2026-10-18)

The sleep scripts restore relay 2, the data and the board in a `finally`,
and their deadline guard is a thread, so a killed run leaves the keyboard
unplugged (docs/test-bench.md, "Truly unplugged, from software"). It cost
1 h 46 min on the pack on 10-18 and would have stopped the overnight queue
at its first check. The fix: a small watcher process, started first, that
puts the bench back if its parent's PID disappears. Until then, check the
relay and the port after killing a run.

## From the manual's distillation (docs/sn32f299.md, 2026-10-18): five things to check

Found while writing [`docs/sn32f299.md`](../docs/sn32f299.md); none verified
on the board, none urgent:

- **battery.md's "free pins" list is partly wrong.** B6/B7 are the CH582F's
  UART and B10/B11 the external flash's data lines, assigned through the pin
  mux rather than by name; the flash is on SPI1, not on SPI0's MISO. Recheck
  the list (and any doc that says the flash shares SPI0) before using a pin.
- **SysTick's priority may be 0, the highest**, above UART2: ChibiOS's
  default of 8 seems to overflow the M0's 2-bit field. Reading `SCB->SHPR[1]`
  on the board (a dev hook) settles it; see docs/leds.md's priority table.
- **ChibiOS's GPIO interrupt handler can lose edges**: it reads the flags,
  then clears all of them (the SPI0 lost-completion pattern). Unused here
  (`PAL_USE_CALLBACKS` is off); a wake handler must clear only what it read.
- **The package pitch disagrees**: the manual's LQFP80 is 0.4 mm, battery.md
  records the clone as 0.5 mm.
- **The reference repo's README gives P1.2 as both the encoder's A pin and
  the flash's WP#.**

## Community: who is building on this, and when to reach out (2026-10-10)

**TOUCH BASE WITH fpb once the battery work and the power ladder are close to
done** (JD, 10-10). JD has never contacted him. Bring:
- an offer to test his **v2 panel** builds (JD's unit is one; his are
  "untested on real hardware");
- pointers to the battery gauge, the clock sync and the test bench;
- **the battery gauge first.** JD (10-10): it is the biggest win for other
  forks because it is the part they can least reproduce. It took weeks of
  bench trials, a cable with its 5 V routed through a relay, and soon an
  INA228 wired to the pack; adopting it costs a flash. fpb would likely do
  such hardware work himself (his repo traces the module's pads and the
  pinouts), and he already uses our work, but none of his commits is battery
  work. ⚠️ The curve is fitted to JD's pack: one drain on a second unit
  would show how well it carries over before it is offered as general.

**fpb (Fernando Birra), the upstream port**, is using this work:
- he **starred `jdlien/ak820-pro`**;
- `jdlien/qmk_firmware` is a GitHub fork of `fpb/qmk_firmware`, in his fork
  network;
- `jdlien/time-util-ak820pro` forks his `time-util-ak820pro`.

From 09-02 to 09-27 he shipped 38 firmware commits, among them this list's
upstream items:
- 1.1, 1.3 and 3.2;
- **2.1-2.4 in one commit (`21f103fd19`) that nearly repeats the write-up**;
- `LCD_PANEL_V1/V2`, "cross-referenced against a fork that hit and fixed this
  on its own unit".

None of it is battery work (`ak820pro-builds/UPSTREAM-CONTRIBUTIONS.md`, "Upstream
status").

**quill4gen7, the one other fork with original work.** Forked both of JD's repos
on 09-24 and built on `ak820pro-jdlien` (merge base `44e7314e65`): branches
`notify` (ak820-pro), `ak820pro-notify` and `quill-personal` (qmk_firmware),
the personal one with Italian commit messages. Its `docs/notify.md` describes
host notifications on the LCD, with questions answered from the keyboard and
a Claude Code hook. Ideas worth taking:
1. ⭐ **A host-to-board data channel over the air.** **Built to a proven
   transport and parked (10-18):**
   [`LOCK-LED-CHANNEL-PLAN.md`](LOCK-LED-CHANNEL-PLAN.md). The only thing the CH582F
   forwards from host to board is the keyboard-LED bitmap (`5A <leds>`). It
   toggles Num and Scroll Lock (keys this board lacks) as bits: ~10 ms a bit,
   CRC-8, each frame sent twice. Measured 42/42 frames intact at 8-40 ms a bit
   on the 2.4G receiver. Bluetooth takes the same path but is untested. The
   host side is Linux-only: driving one keyboard's LEDs from macOS or Windows
   is "the open question". **For us:** clock sync and now-playing without the
   cable (both are USB raw HID today), at ~100 bit/s.
   **Assessed 10-10, drawbacks included. Worth one experiment, Mac only:**
   - **Host side effects depend on the OS.** On Linux each keyboard's LEDs
     are separate, so the system lock state never moves (proven by
     quill4gen7). On macOS no system-wide Num or Scroll behaviour depends on
     them, so the risk is low, but whether the Mac can set one Bluetooth
     keyboard's LED is unknown. On Windows the lock states are global:
     toggling them hits other keyboards' number pads, Excel's scroll mode and
     anything that watches. Avoid Windows unless per-device indicator calls
     prove clean. A KVM in the path may drop or merge the updates; the CRC
     rejects those frames, so it fails safe.
   - **Board side: a stall hazard here.** The LCD's lock band shows Scroll
     Lock (`display.c` ~1834), and each repaint costs ~25-30 ms. The decoder
     must own Num and Scroll, the band must ignore them, and Caps is never
     touched.
     **Keep SCR instead of removing it (as quill4gen7 did): show it settled.**
     - The host ends every frame by putting the lights back as they were.
       That's one extra report, since any state is one move from any other.
     - The band shows Scroll Lock only once it has held for ~1.5 s, longer
       than any gap inside a frame and than the 500 ms between a frame's two
       copies.
     - A frame then never changes the indicator, a real Scroll Lock (another
       host, an app) still shows, ~1.5 s late, and the band repaints once per
       settled change, not once per bit.
     - If the restore is lost, SCR shows wrongly until the next change. The
       frame's CRC does not cover the restore, so a valid frame can still
       leave it wrong, for good if the host then locks (codex, 10-18:
       `LOCK-LED-CHANNEL-PLAN.md` now keeps Scroll out of the default profile).
     - The likely real use is a key remapped to Scroll Lock and bumped by
       accident ("why is Excel scrolling the sheet?"). The board sent that
       press itself, so a Scroll Lock change arriving within ~250 ms of its
       own `KC_SCRL` can show at once; only changes it did not cause wait to
       settle. (macOS ignores the key; Windows echoes it in milliseconds.)
   - **Power: negligible.** One BLE output report and one `5A` UART frame per
     bit, in bursts of 1-2 s. Only a constant stream would show.
   - **Limits:** ~100 bit/s, one way, each frame sent twice; timing to
     ~0.1 s at best (BLE connection-interval jitter), against ~3 ms on USB.
   - **The module's BLE descriptor (read from the Mac's registry, 10-17):**
     the only host-to-device report is the LED byte (report 2, 1 byte); there
     are no feature reports. Everything else is input: a 6-key keyboard and a
     120-key bitmap, system power keys, a 5-button mouse with wheel and pan,
     consumer keys, an eject bit, and a Surface Dial collection. The LED field
     is **5 bits** (Report Count 5 against usages 1-3), so macOS makes
     controls for Num, Caps and Scroll only, but a raw output report can set
     bits 3-4 too. If the module forwards them in `5A` (the board's guard
     already accepts `d <= 0x1F`), the host owns 4 bits, not 2: 15 moves per
     change, ~3.9 bits, against quill4gen7's 1. Unknown until the firmware can
     show `host_leds`. Probe: `hostagent/ledprobe/`, `scripts/build-led-probe.sh`.
   - **Link 2 PROVEN, 23:22:35-23:23:37 10-17: the Mac sets this keyboard's
     Scroll Lock over Bluetooth.** `ledprobe run`: SCR blinked six times on
     the LCD as sent; all 12 BLE writes returned success. The USB control
     before it (Scroll Lock on for 20 s over the cable) showed nothing, as
     `led_update_kb` says: in BT mode the lock lights come from the radio
     only. Each synchronous `IOHIDDeviceSetReport` 5 s apart took
     **23.7-355.3 ms (median 106)**, against 2.1-2.4 ms over USB.
   - **That was the idle link waking up, not a floor per report.** `ledprobe
     pace 40` at 23:27:48, back to back: the first write 236.1 ms, then
     27.6-47.1 ms (median 29.9), **26.2 writes/s**. ~30 ms looks like two
     connection events per acknowledged write (request, then response, at a
     ~15 ms interval: an inference, not read off the link). So a frame pays
     one wake-up, then ~33 reports/s while each write waits for the last.
     Async writes (`IOHIDDeviceSetReportWithCallback`) might pack more into
     each event; untested. Whether the board received all 40 is unknown
     until the hook below.
   - **Typing removes the wake-up, nothing else.** `pace 200` at 23:46:30
     with JD typing throughout: the first write 25.0 ms (idle: 236.1), then
     median 29.9, p90 31.1, max 44.9 ms, 33.1 writes/s. The steady ~30 ms is
     the link's, busy or not.
   - **The Mac's own Caps Lock updates do not wipe the host's bits.** `hold`
     at 23:48:30: Scroll Lock set over BLE, then Caps on and off from the
     keyboard; SCR stayed lit through both (on the LCD). So a Caps press
     mid-frame does not garble it, at least on macOS.
   - ⚠️ **Locked, the Mac refuses every write.** The display slept at
     23:49:37 and the session locked with it; `night` at 23:51:15 opened the
     BLE device, then all 54 synchronous writes and all 200 async ones came
     back `0xe00002e2` (`kIOReturnNotPermitted`) in under 1 ms: nothing was
     sent. Input Monitoring holds only while the session is unlocked, as the
     F19 listener is blind then (`docs/test-bench.md`). For the daemon: no
     clock or now-playing over the air while the Mac is locked, so resync on
     unlock. Its three tests (repeats, the unnamed bits, async writes) ran
     again unlocked at 08:02 10-18, below.
   - **The stall hazard above is real: one pass >= 25 ms during these
     tests.** The guard's count went from 0 (23:45:51 10-17) to 1 (23:50:52):
     `loop_gap_max_ms` 25, marked `blit`. That window holds `pace 200`
     (Scroll Lock toggled ~33 times a second) and `hold`'s two Caps presses;
     the guard reads every 5 min, so which one is not known, but the burst
     means one band repaint per toggle (an inference). The settled indicator
     above removes it: one repaint per settled change.
     (`history/battery-2026-10-15-drain-2f/README.md`.)
   - **Rule for the encoding (codex, flash 2g): never leave Scroll Lock
     changed for 1.5 s at a stretch inside a frame**, pauses and retries
     included. The settled indicator restarts its clock only on a Scroll Lock
     transition, so a frame that holds the bit flipped that long shows SCR.
   - **Repeats are sent, Mac side.** `night`, 08:02:29 10-18: a write of the
     value already set took as long as a change (18 repeats median 29.7 ms,
     6 changes 30.2; 27.5-42.1). macOS does not drop a repeat; it goes out
     and is acknowledged. Whether the module passes a repeated `5A` on to the
     SN32 is still unknown.
   - **Bits 3-4 are sent too, Mac side.** `0x08`, `0x10` and `0x18` each
     took a full acknowledged write (medians 30.0, 30.1, 29.8 ms; `0x04`
     29.8), so a raw report carries the whole byte. Whether the module
     forwards them is the hook's to say.
   - **Async writes do not beat the link.** 200
     `IOHIDDeviceSetReportWithCallback` writes were all accepted in 11.2 ms
     and all completed successfully, the last at 6226.9 ms: **32.1/s**, the
     same as synchronous (33.1/s). The ceiling is one acknowledged write per
     ~31 ms, not the Mac's call overhead. So the budget is ~32 reports/s:
     with all 5 bits forwarded and repeats counted, 5 bits per report is
     ~160 bit/s, a 30-character title in ~2 s. With 3 bits and change coding
     it is ~2.8 bits per report, ~90 bit/s (both inferences from the Mac-side
     times).
   - **Where it would live: the Rust daemon (`ak820-agent/`).** It already
     owns now-playing and the clock on both OSes, and only one process may
     run clock transactions, so a clock over the air cannot be a separate
     tool. The lights become a second transport for the same messages, used
     when the cable's raw HID is absent; on macOS it is the probe's
     `IOHIDDeviceSetReport`, in the daemon's hand-rolled IOKit style.
   - **Windows is unproven and harder** (from memory, unverified):
     1. a per-keyboard output report (`HidD_SetOutputReport`): Windows holds
        keyboard collections exclusively, so an app's write is probably
        refused;
     2. the keyboard class driver's `IOCTL_KEYBOARD_SET_INDICATORS`, the old
        trick of disk-activity LED tools: sets one keyboard's lights without
        moving the lock state, but untested on Windows 11 and on a BLE
        keyboard, and Windows may reassert the lights on any lock change;
     3. toggling the real lock keys: global, the side effects above. Few
        machines have two keyboards, so the other keyboards' lights are
        cosmetic; the lock *state* is not, for the seconds a frame lasts:
        Scroll Lock moves Excel's arrows and is a hotkey in software KVMs
        (Synergy's cursor lock), Num Lock turns some laptops' letter keys
        into digits, and the toggles are injected keystrokes apps can see.
        Workable as a last resort if frames go only while the user is idle
        (`GetLastInputInfo`) and the state is restored after each.
     A Windows probe first, finding the board without enumerating HID (the
     daemon's finder already does), and only if a Windows PC uses the
     keyboard wirelessly: over the cable, raw HID already does all of it.
   - **The test that answers the rest without JD's eyes (after R3, one `dev`
     flash):** a dev hook that returns the last `5A` byte and a count of `5A`
     frames. The probe then sends all 32 byte values and reads back what
     arrived (which bits pass), sends the same byte twice (are repeats
     forwarded? if so, no change is needed per report), and sweeps the pace
     as quill4gen7 did (40 down to 6 ms) to find where reports merge. Width,
     repeats and speed in one sitting, over the cable, no LCD watching.
   - **The payoff:** clock sync and now-playing over BT. Off USB the clock
     drifts: it was 1.6 s off after 26 min on battery on 10-08.
   - **First step, one evening on the Mac, testing item 2 at the same time:**
     can macOS set this keyboard's Num and Scroll LEDs over BT with no other
     effect, and do the `5A` frames reach the board (it counts them)? And the
     other way: can a Mac app read an unbound usage the board sends over BT?
     Both hinge on the Mac exchanging these reports with one BT keyboard. If
     neither works, drop both. A distraction from the battery work (JD,
     10-10): after Phase 1b, not during it.
2. ⭐ **A board-to-host channel over the air: unbound media keys.** Besides
   keystrokes, the only thing the CH582F carries from board to host is a
   consumer report (`A3`), and it passes unusual usages through. quill4gen7
   answers questions with "AL" (application launch) usages that nothing binds
   on his desktop:
   - allow `0x191` AL Finance, deny `0x1AB` AL Spell Check, cancel `0x1BD`
     AL Info, options 1-4 `0x1B6` `0x1B7` `0x1B8` `0x1BC`;
   - each answer follows a marker naming the question it answers (`0x199`,
     `0x1A7`, `0x1AE`, `0x18E`), at 10 Hz with a release between, so reports
     never merge;
   - the host reads the "Consumer Control" input device (media keys only,
     never typing).

   **Proven on one board, Linux only, over the 2.4G receiver and the cable;
   not over Bluetooth** (his `docs/notify.md`, branch `notify`). **For us:**
   - **the real battery level on the host:** a marker and two digit usages
     every few minutes, under a second of reports each, so negligible power.
     A menu-bar item on the Mac, the Rust daemon on Windows. It cannot change
     System Settings' number ("macOS shows the module's battery percent",
     below);
   - with item 1, a two-way channel over BT: clock sync and now-playing
     without the cable.
   - **Unknowns:** Bluetooth; whether a Mac app can read these usages from a
     BT keyboard (likely behind Input Monitoring); whether macOS or any app
     acts on one, so check each usage before using it.
3. **A raw-HID jump to the bootloader**, compiled in only with
   `-DNOTIFY_RAW_BOOTLOADER`. **For us:** unattended flashing on the bench. Its
   caveat stands: any process that can open raw HID could drop the board into
   a state that looks dead.
4. **An AMBIENT screensaver** (a GIF after N s idle) where the waking key is not
   swallowed: prior art for Phase 2's wake rule.
5. A settings menu on Fn plus the knob, and per-key-category "cyber" lighting.

**Nothing new elsewhere:** `naviltsev/qmk_ak820pro_firmware` is a copy of fpb's
branches (created and last pushed in the same minute); `smsourov` and the older
`ajazz-ak820-pro` forks have no commits of their own.

## The level after a flash: two niceties, low priority (2026-10-11)

**What:** a flash wipes the board's RAM. On battery the level comes straight back
from the pack voltage (1.5% within seconds after the 15:39 flash on 10-11). On
USB power the charger lifts the voltage, and the charging model has no starting
point, so the screen says "Charge" until FULL, or until an unplug plus `RELAX_S`
(30 min).

**JD (10-11):** a nice touch at most. Owners do not flash every 30 minutes, and
only development does.
- **The correct one: hand the level back.** `flash.sh` already dumps the battery
  log seconds before the flash, so the Mac knows the level. A raw-HID "seed"
  command after the flash would let the charging model carry on. It needs a
  firmware command and its bounds, and dev builds only would do.
- **The cosmetic one: a provisional level** for the 30 minutes after an unplug
  the model could not track. Show the voltage's reading at once, marked as
  provisional; it starts a few points high and drifts down as the pack relaxes.
  Flash 2b's item 4, not built.

## macOS shows the module's battery percent, not ours: what could change it (2026-10-10)

**What:** macOS's Bluetooth battery (System Settings) is the CH582F's own
`5C`, a straight line on the pack voltage, served over Bluetooth's battery
service. It reads high most of the way down: 96% against our 66.4% at 03:50
10-10, and, computed from the line and our curve, ~59% at our 10% and ~27% at
the RGB cut. Our firmware runs on the SN32 and reaches the module only over
UART. The right number is already on the LCD; this is about the host. Three
routes:

1. **A module command that sets it: low odds, desk work first** (flash 2b
   item 5, task 8.7). All known traffic runs the other way: the SN32 polls
   (`A6 53`) and the module answers `5C`. Three commands the stock firmware
   sends are unexplained: `A4` (a 2-byte "parameter"), `A8` and `AB`. Do not
   probe them blind. `A7` drops the link and `A9` writes the advertised name
   into the module's storage, so a stored setting changed by mistake could
   not be put back. Find where the stock SN32 image sends them and what feeds
   them. Only a 0-100 value from something battery-like earns one live test.
2. **The level on the host instead, over media keys** (Community, quill4gen7
   item 2): a menu-bar item on the Mac, the daemon on Windows. Never System
   Settings.
3. **Replace the module's firmware: the big hammer, not for now.**
   - **Access is not through the keyboard's USB port.** The module's traced
     link to the SN32 is serial only. fpb's README ("MCU-BT Module wiring")
     traces five pads of a 2×5 header beside the module:
     - the module's pins 10 and 11 (the SN32 link);
     - pins 6 and 7 (`RXD1`/`TXD1`, its UART1);
     - pin 17 (`PB22`).

     On WCH's CH58x chips `PB22` selects the ROM bootloader at power-on, and
     UART1 is a serial ISP port (from memory: verify against the CH583
     datasheet). It looks like the factory's programming header. Using it
     means opening the case.
   - **No way back yet.** Nobody has published the stock module image, and as
     far as we know WCH's ISP bootloader has no read-out command. Erase it and
     the board's wireless is whatever we write.
   - **What we would write:** WCH's SDK has a BLE HID keyboard example with a
     battery service, so the percent is easy. The work is:
     - bonding with three hosts;
     - Bluetooth as solid as stock;
     - the 2.4G dongle, whose protocol is undocumented: likely lost unless
       the dongle is reflashed too.
   - **The reason it might be worth it is power, not the percent.** With stock
     firmware the module's idle draw is out of our hands. If Phase 2's INA228
     measurements show the module is what limits Bluetooth life, owning its
     firmware is the only fix. Decide then.
   - **A first look that changes nothing:**
     - check whether AJAZZ's updater ships a module image, which would be a
       way back;
     - case open: a 3.3 V USB-serial adapter on `RXD1`/`TXD1`, with `PB22`
       held low at power-on, should reach the bootloader. It reports the chip
       ID and its protection settings without erasing, and a normal power-up
       returns it to stock;
     - if read protection is off, the chip's 2-wire debug link might dump the
       stock firmware, making the project reversible. Its pins are not among
       the five traced pads; they may be among the other five.

## USB connects with no 5 V in the wireless positions: a spec deviation we now rely on (2026-10-08)

**What:** in the BT and 2.4G positions the board runs from its battery, and
QMK connects USB at boot regardless of VBUS (`init_usb_driver()`,
`tmk_core/protocol/chibios/usb_main.c:346`, an unconditional
`usbConnectBus`). The board has no VBUS sensing. So on a cable whose 5 V is
cut but whose data lines are not, the board enumerates and works over data
alone, without charging. Found on the Acasis hub, whose port buttons cut VBUS
only: `docs/test-bench.md`, and `history/battery-2026-10-08-partial-charge/`
from 15:41 to 16:10. On cable the board runs from USB, so with no 5 V it is
simply off.

**Strictly a violation:** USB 2.0 §7.1.5.1 requires a self-powered device's
D+ pull-up to be powered from, or switched by, VBUS, so that with no VBUS it
puts no current on the data line. The cost here is ~1 mA through the 1.5 kΩ
pull-up into an unpowered port (a laptop that is off, say). No harm is known.

**Kept deliberately:** it is the test bench's data-only mode. The board can be
read and dumped while it discharges, without charging it.

**If it is ever fixed:** gate `usbConnectBus` on `battery.c`'s supply decision
(EXTERNAL), and disconnect when the supply returns to BATTERY. That costs the
dwell (~0.5 s) at every plug-in, and the bench loses its data-only mode. Offered
upstream as a note (`ak820pro-builds/UPSTREAM-CONTRIBUTIONS.md`, 3.3), not as
a patch.

## ⚠️ Concurrent raw-HID use breaks VIA, and has been all along (2026-09-05)

**Symptom JD sees:** VIA's console fills with `Receiving incorrect
response for command`, and lighting or keymap changes appear not to take.

**Cause.** Windows delivers HID input reports to every open handle, so any
other process talking to the board injects replies into VIA's stream. Measured
with VIA's own log: it asked `CUSTOM_MENU_SET_VALUE` and received
`07 11 01 00 85 60 17 CE` — an `FC_INFO` reply meant for another process — and
also `07 12 04 00`, the **now-playing agent's** `TEXT_PLAYBACK` echo. That agent
writes every ~3 s, so this is a near-certainty during any VIA session.

⚠️ **One injected report desyncs VIA persistently.** After the first bad pair,
every subsequent command received the *previous* command's echo; the stream
does not resynchronise on its own.

⚠️ **The writes still land.** The board executes and echoes each command — VIA
loses the confirmation, not the write. So a change made during a desync has
probably applied even though VIA reported an error, and VIA's displayed state
may then disagree with the board. Read values back (lighting is
`[0x08, 3, 1..4]`) rather than trusting the UI afterwards.

**Workaround now:** stop the host agents before a VIA session — `ak820
status` shows the daemon and the older Python/bash agents, on either OS.

**Fix, proposed for `ak820-agent` phase 4** and recorded in
[AK820-AGENT-PLAN.md](AK820-AGENT-PLAN.md#️-via-coexistence-the-broadcast-is-bidirectional-and-via-is-the-victim):
VIA's traffic is unmistakable in the daemon's drain log — leading id
`0x07`/`0x08`/`0x09` on QMK lighting channel `0x03`, which none of our four
channels can collide with — so the daemon can defer non-urgent work while VIA
is active. A clock sync has 300 s of slack and no reason to spend it stepping
on somebody's UI. That would make the daemon **better** for VIA than the Python
agents it replaces.

## Row-ISR body: the one lever that lifts scan rate, main loop and field rate together (measured 2026-09-03)

**Planned (10-31):** [`ROW-ISR-PLAN.md`](ROW-ISR-PLAN.md), revision 14,
READY for stages 0-3 after fourteen codex readiness reviews; the "not for
now" below is superseded. The flicker at the clock chip's write is the
reason; the CPU and the field rate come with it.

`rgb_callback` re-arms its PWM counter at its END, so its period is (body +
~70 µs) and the body sets everything downstream. Health page 4
(`ak820health.py --isr`): 3,876 ISR/s, body **188 µs mean** (160 µs LED-only,
261 µs with the row scan), **72.8% of the CPU**. Where it goes: 15
`pwmDisableChannel` + 15 `pwmEnableChannel` through the ChibiOS API at ~5 µs
each (osalSysLock/Unlock, driver dispatch, RMW on PWMIOENB/PWMCTRL), 18 row-pin
writes, and a ~85–100 µs row scan whose `select_row`/`unselect_row` go through
`palSetLineMode` (slow on SN32). Direct register writes and a pre-computed
IOENB mask per row would plausibly halve the body; the row scan could drive the
row pin without a mode change. Every 10 µs off the body is ~+4% ISR rate, i.e.
+4% field rate AND +4% per-row sampling AND a proportionally faster main loop.
Not for now: it is a rewrite of a shared core driver on the input path of a
daily driver, and JD's constraint is "any flickering is a non-option".
Measure with `--isr` before and after; the observer effect of the hooks is nil.

## Clock: the sync interval and the firmware's frequency window must agree, and nothing checks it (2026-09-04)

`sync_interval` (host, `ak820-timekeeper.py`) must exceed `WIN_LOCKED` (firmware,
`rtc/rtc.c`) plus a slew's settling: a slew writes the period register ~3 times
and every write restarts the frequency window, so a window longer than the
clean stretch between syncs never completes and the loop freezes. That is
exactly what happened 05:30–11:00 on 2026-09-04: a 120-s "fast" interval
against the then 128-s window froze the loop at a wrong period while the ILRC
sped up ~0.8 % overnight, the residual stayed at +300 ms per sync, and the
large residual is what kept the interval fast — the symptom sustained its own
cause. Both constants were individually reasonable; only their product was
wrong, and it presented as "the clock is 300 ms off", not as two constants
disagreeing. Fixed by hand (interval 180 s, window 32 s), which restores the
convention but not a check.

**Proposed:** expose `WIN_LOCKED` and the slew rate on an `HC_RTC` page and have
the timekeeper read them at startup and refuse or warn if its interval is too
short. That turns an unenforceable cross-language, cross-repo comment into a
runtime check on the only channel that sees both sides; the health version byte
degrades it gracefully on older firmware.

## rx_malformed baseline

The fault suite's byte soup legitimately raises rx_malformed (by ~5 per
run) for the remainder of that boot. Normal-use expectation is 0 growth.

## Slider power asymmetry + host-switch key clearing (2026-09-01, Rachel + JD)

Measured: wired->BT does NOT reboot; BT->wired reboots EVERY time (power-
source switchover; direction-asymmetric ride-through). The boot reset cause
is now readable -- HC_CONN reply byte 7 carries raw RSTST. MEASURED
2026-09-01: the BT->cable flip reset is rstst=0x05 (LVD+SW, no POR) --
an LVD BROWNOUT during the power-source switchover. Question CLOSED.

Held-key-across-host-switch: QMK's handle_host_changed() verifiably never
clears report state (Rachel, from source), but the predicted stuck key did
NOT reproduce on macOS. clear_keyboard() now runs before the route flips
anyway (bt_ui_mode_slider). Upstream issue DEFERRED until the consequence
reproduces on some host (try Windows) -- the source-level observation alone
is thin receipts.

## Host tooling — found during the packaging work (2026-09-01)

### `nowplaying-macos.sh` still hides late Automation failures

`probe_automation()` now reports a TCC denial at startup, which closes the case
that made the agent look like "nothing is playing" forever. But the per-call
getters still send `osascript` stderr to `/dev/null`, so a permission **revoked
while the agent is running** is silent again until the next restart. Low
priority — revocation mid-run is rare — but the fix is cheap: have `state_of()`
distinguish an empty result from an error and log the first one it sees.

### `ak820ctl` and the timekeeper both open the raw-HID interface

Not a defect today — the timekeeper shells out per transaction, so it holds the
interface only for the length of one call, and `install-agents.sh` refuses to
install a second clock agent. Neither runs unattended now: the Rust daemon
owns the clock and runs its own transaction (on Windows since 2026-09-06, on
the Mac since 2026-09-16), so the timekeeper is the fallback and `ak820ctl`
runs by hand. Worth remembering before adding any third host tool that
polls: on macOS the interface is exclusive to hidapi (see "macOS raw HID is
EXCLUSIVE" in
[AK820-AGENT-CROSSPLATFORM-PLAN.md](AK820-AGENT-CROSSPLATFORM-PLAN.md)), on
Windows replies reach every open handle, and either failure looks like a
firmware fault rather than a host one.

## Status-band text uses synchronous per-glyph blits — measured, NOT a defect

`draw_locks()`, `draw_battery()` and `draw_conn_number()` paint through
`lcd_draw_flash_text()`, which is synchronous and issues **one LCD operation per
glyph** — a window command, a flash read and a DMA arm each, all of which dwarf
the ~460 bytes of a 10×23 cell. The clock and host-text bands do not do this;
they queue through `display_blit_pump()` at one glyph per main-loop pass.

**Measured 2026-09-03, page closed, over the cable, ~10 Caps Lock presses:**

```
count_ge_25ms        0        blit_gap_max_ms   22
count_ge_10ms       19        key_presses       54
```

**22 ms, and that is under the line that matters.** A stall shorter than the
shortest keypress (25 ms) cannot lose a press — the key is still down when the
loop catches up. So this costs latency, never a keystroke, and it does not need
fixing on those grounds. The prediction that it "has been costing a stall on
every Caps press" was wrong; the measurement is what corrected it.

It exceeded 25 ms in exactly one place: the **Fn+D debug-page exit**, which forced
a full repaint after clearing, so `draw_locks` painted CAPS *and* WIN *and* the
slot text in one pass. ~30 ms, on a deliberate keypress, on a feature added the
same day. **Fixed the same evening (`821431e3e4`)** without touching the queue:
the restore stays on its lock stage painting one component per pass, and
`draw_battery()` stopped clearing its whole 128x22 strip (~7.6 ms) on every
percent tick. Measured after the flash: `count_ge_25ms_nonflash` 0 across
several dismissals and 682 presses, `blit_gap_max_ms` 20 (Caps-on, unchanged).

### If it is ever worth doing

Route the status band's text through `queue_line()` like the clock band already
does. With the exit stall gone this would only trim the 10-20 ms Caps/battery
paints and the sub-10 ms hitches — the queue moves glyphs, not the padlock,
bar, bolt or clears — so the payoff is latency, not keystrokes.

**Weigh the risk honestly.** This is shared dashboard code that runs constantly,
and it was broken twice on 2026-09-03 while chasing this same class of problem —
once badly enough to hang the board and trip the watchdog (`8dc74f7015`,
reverted). With nothing on the board over 25 ms any more, the remaining exposure
is zero keystrokes and a few milliseconds of latency. That is a poor trade for
touching this subsystem without a plan.

Related, larger, same file: `display.c` is ~2,200 lines carrying ten owners
(clock, playback, text band, battery, locks, connection strip, backlight,
splash, glyph queue, shadow diffing, debug page). The queue and its shadow
machinery are a self-contained subsystem with real invariants and would be much
safer behind their own boundary.

## Host tooling still enumerates HID; only ak820text was fixed (2026-09-05)

**Why it matters.** `hid_enumerate` on Windows opens **every** HID device on the
machine to read its attributes; the VID/PID filter is applied afterwards and
spares none of them. `../jdrgb/docs/ups-wedge-incident.md` records that pattern
twice wedging an APC Back-UPS here.

`hostagent/ak820text.py` was fixed (`61038c6`, `b31acd9`): cached path,
exponential backoff, and a `GetSystemPowerStatus` gate that holds off while AC
is offline and for 60 s after it returns -- the window jdups measured both
wedges in. **The rest was not.** Still enumerating:

| Source | Frequency |
|---|---|
| `ak820-timekeeper.py` `hid_present()` | every `LOOP` (15 s) |
| `ak820-timekeeper.py` `controller_id()` (Windows) | every loop while the cache has no bias |
| `ak820ctl` — **every invocation**, including `clock --bias` | 2-3 per sync |
| `clock-phase.py`, `ak820health.py` | per run |

Roughly 8 enumerations a minute, continuously, plus the per-sync ones.

**Accepted for now** on jdups' own evidence: it saw no trouble in the window we
were running hard, and enumeration on steady mains has never hurt it. But
⚠️ **fix the timekeeper's two before any long capture run for
[AK820-AGENT-CLOCK-PARITY.md](AK820-AGENT-CLOCK-PARITY.md) phase 3a**, which
deliberately runs the oracle harder and longer than normal operation.

The Rust agent removes the class entirely, and as of 2026-09-05 this is built
rather than intended: `ak820-agent`'s discovery reads the Configuration
Manager's own records and opens nothing. `ak820 list` prints the ratio it
avoids — **33 HID interfaces present, 5 of them this board's** — and at most
one of those five is ever opened.

**2026-09-06:** the Python now-playing agent is retired on this machine (the
daemon has its job), which removes `ak820text.py`'s share. The timekeeper's
two enumerations per loop went with it at 14:40 the same day (`ak820 install
--clock`, the plan's phase 4b): **nothing on this machine enumerates HID now**
except a hand-run `ak820ctl` or `clock-phase.py`.

## The daemon's verify residual runs +1.7 ms above the C's (2026-09-06)

Measured across the takeover's first ten syncs: `after` minus `before` — the
verify GET's offset against the burst's min-RTT sample — averages +1.7 ms
(max +2.9) in the daemon, +0.4 (max +1.2) in the last 60 Python-driven
`ak820ctl` syncs on the same board. Everything else in the line is inside the
C's spread (`plans/AK820-AGENT-PLAN.md`, "Phase 3b evidence").

**Why it is not urgent:** neither learner uses `after`. The lead learns from
the SET reply's receipt offset and the bias from `before`; `after` feeds the
printed line and the stepped-case `warning:` gate only.

**Why it is worth understanding:** a single sample's offset sitting +2 ms off
the min-RTT sample's means the two transports' write/read asymmetry differs,
and asymmetry is what the midpoint estimate cannot see — so `before` itself
could carry a small constant offset the C's did not. The check is cheap:
capture a burst's five (t0, t1, board) triples with `ak820 clock --raw` (with
the daemon stopped, never beside it) and compare per-sample offsets against
the same capture through `ak820ctl clock --read` on the pinned C.

## 64-bit time math on every main-loop pass (2026-10-20)

On the M0 every `TIME_I2MS`/`TIME_I2US` of a run-time value, `timer_read32()`
and `timer_elapsed32()` is a 64-bit software divide: ~100-250 µs under the
row ISR's 73%. The UART-latency build added one per pass and `b2a07e0d37`
took it out: `rtc_fast` fell from 0.207 to 0.061 ms a pass. Others predate it.

**Gremlin's objdump of `ce70c8da41`'s callers of the 64-bit helpers:**
- `sleep_task`
- `energy_tick` (9 multiplies, 7 divides)
- `board_ms_now` (every pass during an acquisition)
- `pcf_machine_step`
- `rtc_task`
- QMK's `usb_idle_timer_elapsed` and `usb_shared_idle_timer_elapsed`
- the housekeeping cadence check (`ak820pro.c`)
- health sampling (`health.c`)

**To do:** count them with HC_ACCT. Move the ones that run every pass to
system-tick compares against constants (`TIME_MS2I(constant)` folds at
compile time). And a fast `timer_read32`, which Gremlin proposed.

**Why it matters:** the slow passes under radio load are 10-12 ms, built by
stacking, so a fraction of a millisecond a pass decides how many cross
10 ms. None reaches 25 ms.

## Request RTT under radio load: what the UART-latency build still adds (2026-10-20)

Stage 2's 1000-stream RTT median read 25.1-25.6 ms on `ce70c8da41` at ~1 h
up, and 27.0-27.5 ms on `b2a07e0d37` within 10 min of a boot (twice, the
daemon swapped between). The fix cannot add time, so uptime was the
first suspect. **But Gremlin's board separates by build, not uptime**
(01:21 10-20, `history/raw81-v2-gremlin-b2a07e0d.json`):

| build | median RTT | ge10 per 1000 |
|---|---|---|
| 0ae4 | 25.0 ms | +11 |
| ce70 | 26.9 ms, flat at 27 min up | +35 to +39 |
| b2a0 | 25.9 ms | +17 to +24 |

So the fix took back about half there. The ~1 ms and ~+10 left against
0ae4 are likely the always-on dev UART hooks. The test is a dev build with only
the UART enter/exit hooks compiled out: a daily build answers no raw81
request, so the 1000-stream cannot run on it. This Mac's board reads b2a0 at ~27 ms at every uptime
(1 to 56 min, and across a reboot), so not uptime. Its one 25 ms ce70
reading came straight after the hour-long A/B and stays unexplained.

