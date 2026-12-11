# Current status

Updated 2026-12-04 (v0.5.0; the bench supply's first sessions). Written to be read cold. The day-by-day log
this file used to carry, from the September crash hunt to the v0.5.0
release, is in
[`../history/current-status-to-20261126.md`](../history/current-status-to-20261126.md);
look there for the detail behind anything summarized here.

## Where things stand

**v0.7.0, released 12-11 on both platforms: Keyboard Settings.** Tag
`c2c4fe5`; firmware `ebabf5f4cf` (`ak820pro-jdlien` fast-forwarded from
v0.6.0, pinned in `deps.lock`; daily `0xc444ffde`, fpb `0x45d6b4b7`, the
first firmware the apps' own updater offers owners); the agent and both apps
0.7.0. The window edits every live setting through the agent (subs 9-11:
one field, a profile's load, its save, rename and delete, Reset settings),
the screen orientation is a setting (the window's Troubleshooting, the
menu's Diagnostics), Jellybean follows Saturation. JD used the Mac window
(12-11: "fantastic") and the Windows one on gremlin; Warren published
Windows and installed it there; JD ran the firmware upload and the Mac
release; both feeds verify. [`SETTINGS-WINDOW-PLAN.md`](SETTINGS-WINDOW-PLAN.md)
has the record. Not run before it, JD's choice: the three hand gates (a
Win/Mac flip during a change, an animation flipped, a change with the
knob's saturation editor open), the menu's Orientation row both ways, S0.
White still runs the jump build of the same source (`0xa7b27c41`), black
its own (`0xfdfbc1f7`): moving either to the release is JD's call.

**v0.6.2, released 12-10 on both platforms: firmware updates from the app.**
The Mac (F2, F3) and Windows (F4, Warren's) run one shared update core
(`ak820-agent/src/firmware/`). Each platform was proven on its own keyboard:
- the Mac on white: `history/firmware-f2-white-20261209/`,
  `history/firmware-flasher-012-white-20261210/`,
  `history/firmware-agent-062-mac-20261210/`;
- Windows on black: `history/firmware-f4-*`,
  `history/windows-v062-release-20261210/`.

No new firmware: the feed on v0.6.2 names v0.6.0's builds. The flasher is
the fork's `ak820pro.12` (`deps.lock`). v0.6.1 is a tag whose Mac release
never went out.

**White runs `b4e2960b4f` dev (`0xf14ac342`).** JD's Mac runs the app built
from `83a1e49`; Sparkle offers it 0.6.2. **Black runs its dev build**
(`0x265f9aef`) on gremlin's installed 0.6.2.

Done since the release (12-10):
- libusb's source and the fork's source are on v0.6.2, and
  `release-macos.sh` uploads them itself;
- the disk image is made by `diskutil image create`;
- the update prompt is worded by the keymap too, so a remapped Fn+Esc leads
  with the menu (`history/firmware-prompt-keymap-white-20261210/`);
- the Mac's requests name their keyboard by registry ID
  (`history/firmware-source-id-mac-20261210/`);
- recovery stamps a missing end conservatively (codex's deferred finding).

These reach owners in the next release.

Owed:
- the clean-Windows install (Windows Sandbox is off on gremlin);
- the rest of codex's deferred findings, which are Windows-only (Warren's,
  `plans/RELEASE-v0.6.2.md`);
- the Mac's check after opening that the handle is the named keyboard
  (Windows has it).

The plan: [`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md).

**The firmware is feature-complete for JD's board, and released.**
[v0.5.0](https://github.com/jdlien/ak820-pro/releases/tag/v0.5.0) went out
on 11-26 from `ak820pro-jdlien` `0d8da8b797`, pinned in `deps.lock`. It is
v0.4.0 plus **the reserve's last stage**: after the RGB cut the board types
on as before; an hour of awake use later (or sooner by voltage) it goes
dark in every mode, sleeps 30 s after the last input, and shows "Charge
now" at every wake ([`../docs/battery.md`](../docs/battery.md), "The
reserve's last stage"). The agent 0.5.0 is a version bump only. The
release carries the daily and fpb firmware, the assets, `via.json` and the
Windows agent zip; its daily binary is the one on white.

What's left for the project as a whole: the checks owed below, then
stripping the bench, a soak, and a release meant for other owners (the
README already is their front door).

**Releases so far:** v0.5.0 (11-26, the reserve's last stage), v0.4.0
(11-13, the row ISR rewrite, D9's brightness curve, Rain, now playing and
the clock without the cable), v0.3.1 (11-01, F-033's fix), v0.3.0 (11-01,
the 10-31 audit's fixes, Icon only), v0.2.0 (10-29, the menu, profiles,
fonts, Help's More info). Release notes are on GitHub; the process is in
`CLAUDE.md`, "Build & flash".

## The boards and the bench, now

**White (JD's board, on Buzz's bench):**
- **Firmware:** the daily of `0d8da8b797` (token `0x8c6de7d9`) since
  19:37 11-24. JD pressed `Fn`+`Esc` with the data line off, so `flash.sh`
  found the bootloader at once and restored the 00:20 backups (keymap,
  lighting, profiles, live settings). A daily has no USB bootloader jump:
  every flash from it needs JD's `Fn`+`Esc`.
- **Its read at 20:42 11-26** (the daemon out, the data line on for
  seconds): 41,990 presses since the flash, no stall >= 25 ms (one pass
  >= 10 ms, the clock chip's I2C at 10), no watchdog event, no blit
  fault. BT `tx_timeouts` 18,372 of 119,167, no give-ups or drops: the
  module's slow-ACK mode
  ([`../docs/wireless.md`](../docs/wireless.md)). `cfg`: `lights_cut 0`,
  `reserve 0`, the pack full (`level 100.0 %`).
- **The power mode** read Lights out at 20:42 11-26 (the flash's restore
  had set Power saver) and Always on at 20:38 12-03. JD doesn't remember
  switching it but recalls testing with the modes around then, so it is
  taken as theirs, not a repeat of 11-14's unexplained switch (the
  archive's 11-13 block). Set the mode JD wants with `Fn`+`B` before a
  test on battery.
- **The battery log** was dumped at 20:38 12-03 before the swap to the
  Riden (`~/Documents/ak820pro-battlogs/log-20261203-203843-preriden.csv`,
  720 entries).
- **Keymap:** (0,13) is Play/Pause again (`0x00AE` on layers 0 and 2,
  since 19:37 11-24). (0,13)'s switch is on the QT Py's A1 again since 12-03
  (the presser); its keycode Play/Pause, F19 only for bench runs.
- **Power:** relay 2 on (the board on the bench's 5 V); the data line off;
  the daemon running. The bench supply stood in for the pack 12-03 to 12-06.
- **The pack:** charged. The recharge from empty ran from 21:47:46 11-23
  to 10:17:18 11-24 (the last row under -5 mA): **4,103.7 mAh in over 12 h
  30 min**, 17 mAh more than the drain took out. FULL's reference for a
  new drain: `charge_mah` **-3864.725** at 10:17:18 11-24, so mAh since
  FULL = `charge_mah` + 3864.725 (the INA228 counts charge negative).

**The logger** (INA228 + MAX17048 on the pack lead, a QT Py on Buzz)
writes `history/power-bench-2026-10-15/power.csv` once a second. ⚠️ Its
QT Py dropped off USB for 3 s at 12:49:02 11-23 and its count restarted;
any count crossing that moment needs the offset (the archive's 11-13
block).

**Black (gremlin's board):** as last recorded, `row-isr` `6683c18134` dev
since 11-11 (`GREMLIN-RESULTS.md`, §22). Warren's.

**The bench supply:** a Riden RD6006P, `ridenctl` on Buzz since 11-18,
its server (ridenboard) on bun. Reads and OFF are free; anything that
powers the output needs a lease JD grants with a passkey, 2 h at most
([`../docs/test-bench.md`](../docs/test-bench.md), "The bench supply").
Raising the cap to 8 h (where it was before a review cut it) is JD's call:
an edit to riden-bridge and a sudo deploy on bun. ⚠️ **ridenboard has had
no link to the supply since 09:09 11-29** ("no reply for 31s"; `ridenctl
status` at 20:39 12-03), and the bench note is from 11-16: the supply's
power and Wi-Fi need a look before any lease. **The stepping script:**
`scripts/riden_step.py` (12-03; docs/test-bench.md), revised after three
Astra reviews (`plans/review-codex-riden-step-2026-12-03.md`), 49 tests,
run on the supply 12-03/04 (`--board` owed a helper process: owed 3). To stand in for the pack: the red and
black posts, not the green battery terminal; one plug from JD's SH lead
kit into the harness's in-line socket, no soldering, the polarity by pin
position. **Before the pack comes out:** `venv/bin/python
scripts/usb_relay.py supply-on-pack on` (relay 2 off, read back, and
refused on until `supply-on-pack off`, which comes only once the pack is
back), so the charger never pushes into the supply. The battery log was
dumped at 20:38 12-03 for the swap.

## Owed, in order

1. **The bench is retired (12-06).** The battery log dumped at 23:07
   (`~/Documents/ak820pro-battlogs/log-20261206-*-prestrip.csv`); the power
   logger stopped at 23:14:19 and its LaunchAgent disabled (`launchctl
   enable gui/$UID/com.jdlien.ak820pro.powerlog`, then `bootstrap`, brings
   it back). **White is reassembled as an ordinary keyboard** (by 23:21
   12-06): the harness, logger and presser out, the pack on the board, the
   case closed, on a plain USB cable to Buzz. No relay, data-line switching
   or logger for it any more; a flash takes `flash.sh` and JD's `Fn`+`Esc`
   (the daily build). The daemon found it over USB at 23:21:48 and synced
   the clock.
2. **The reserve's last stage on the board: done but for two paths**
   (12-03/04; `docs/battery.md`, "The reserve's last stage";
   `history/riden-test2-20261203/`, `riden-timer-20261203/`,
   `riden-brownout-20261204/`). All three triggers fired (the voltage
   rule, the one-hour timer to the second, the zero rule); dark and asleep
   in Always on; a key wake shows "Charge now" and sleeps 30 s later; the
   keep-alive's passive wake stays dark. Not reached: "Charge now" at the
   first input after a passive wake, and the knob's wake (a hand). **To
   look at:** a first sleep ~65 s after the data line dropped (once; 14 s
   the next time). A wake 3 s into a sleep at 22:26:14 12-03 that lit the
   screen was most likely JD's hand (at the desk then, not sure).
3. **The bench supply's tests** (`plans/BACKLOG.md`, "The bench supply as
   the pack"). 2 and 3 run (12-03/04): **the board stops at ~2.20-2.21 V at
   its input and boots by itself at 2.30 V**. Open: test 1 (calibration,
   two leases), 2's dwell timing and the ladder below 15% in Balanced, 3 at
   2 min steps, 4 (the analyser), 5 (the charge from the USB end).
   **Before `--board` runs again:** its HID reads must move to a helper
   process (the worker thread crashed hidapi at a USB arrival, 00:17:28
   12-04, and the output sat on for 11 s until a manual OFF). Signal the
   script's own Python process to stop a run, not its shell (12-03's first
   SIGTERM killed the shell and left the run going). ⚠️ The logger's
   INA228 can come up mis-set after a QT Py restart: on 12-03 it read
   0.24 of the true current until `code.py` restarted (22:27:13); compare
   it with the supply before trusting its current.
4. **The clean-Windows install of the release zip:**
   `scripts/sandbox-6b.ps1 -Tag v0.5.0 -Wait`. Owed since v0.3.0;
   gremlin's Windows Sandbox is off, and every release since has shipped
   without it.
5. **Measurements owed on v0.4.0's curve** (`plans/BACKLOG.md`,
   "Brightness after the new curve"): the knobs sweep, and the gauge
   model's gap at middling brightness (the board draws 3-5.5% more than
   its model from 5% to 75%).
6. **A stale backlog heading:** "On 2.4G with music playing, the board
   barely sleeps" still reads "neither built; blocks raw81 in a release",
   but v0.4.0 shipped raw81 with the agent's 180 s radio hold (its fix 1,
   in part). Re-measure the sleeping board on 2.4G with music, then
   update the item.
7. **Housekeeping:** `.taskmaster/tasks/tasks.json` (untracked) has many
   items still in progress that are done (the audit, the fonts, More
   info, deep sleep).

**Waiting on JD's yes (ideas and offers, not to build unasked):**
- a louder "Battery low": it shows once a discharge for 60 s and JD
  never saw it this time (`plans/BACKLOG.md`, the first item);
- the README's Lights out line (README.md, the power-mode table);
- an after-drain analyser for the logger's CSV;
- the supply's stepping script, tried first against ridenboard's
  simulator;
- JD's two checks of the agent on black (an Ø/ß title, a skip with no
  pause flash), which JD skipped for v0.4.0.

## What the last drain settled

The drain from FULL at 13:56:13 11-05 ran at JD's real use, untethered,
to the end (`docs/battery.md`, "The reserve below 0%"):
- **The RGB cut at 13:41:22 11-23**, after 17 d 23 h 45 min and 3,888 mAh.
  "Battery low" had fired (`warned 1`), unseen.
- **The end at 21:43:10 11-23**, 8 h 02 min and 199 mAh after the cut:
  the pack's protector opened cleanly at 2.32 V under ~67 mA, with the
  board still running. A brownout isn't what ends a discharge.
- Whole drain: 18 d 7 h 47 min, **4,087 mAh** net, 9.29 mA mean.
- ⚠️ **Near empty, `5C` flattens above 0 and reads high** (3 counts with
  the pack at 3.00 V), so the zero rule almost never fires. That is why
  the last stage starts by time and at 3225 mV.
- 1 h of use past the cut left 154 of the reserve's 199 mAh; 2 h left
  104. Hence the hour.

## Bench rules (details in [`../docs/test-bench.md`](../docs/test-bench.md))

- ⚠️ **Never enumerate HID**, and **pause the daemon before any raw-HID
  tool** (`launchctl bootout gui/$UID/com.jdlien.ak820pro.agent`; back
  with `launchctl bootstrap gui/$UID
  ~/Library/LaunchAgents/com.jdlien.ak820pro.agent.plist`).
- **White's data line:** `timeout 20 uhubctl -l 3-1.3.4 -p 2 -a on|off -e`,
  3 s between an off and an on. ⚠️ **Port 4 on that hub is the UPS:
  never touch it.**
- **Relay 2 is the keyboard's 5 V:** `venv/bin/python
  scripts/usb_relay.py on|off|status 2`.
- **Dump the battery log before any reset or flash** (`flash.sh` does it
  when the board is running QMK; from the bootloader it can't).
- **The slider stays on BT or 2.4G**: it is a power switch.
- **Flash only provenance-named artifacts, on JD's go each time.**
- **Don't poll the board:** a read is traffic; the daemon's status file
  (`~/Library/Application Support/ak820pro/ak820-agent.status`) shows
  what it sees, though on BT with the data line off the board reads
  absent there.
