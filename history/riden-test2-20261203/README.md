# The bench supply as the pack, first session: Battery low, the cut and the reserve's last stage (2026-12-03)

The Riden RD6006P stood in for white's pack for the first time
(`plans/BACKLOG.md`, "The bench supply as the pack", test 2), on v0.5.0's
daily (`0d8da8b797`, token `0x8c6de7d9`), in Always on. The stage's
on-board test, owed since the release, ran here.

## The setup

- **The lead:** JD's SH plug with Y-clips on the supply's red + and black
  − posts, plugged into the harness's in-line socket in the pack's place
  (~21:50). The pack's removal restarted the keyboard (it booted on USB;
  its RAM battery log held 0 entries at 22:07).
- **Relay 2:** ON when the supply's output came on at 21:53:15 (JD, from the
  panel, 3.9 V / 0.3 A). Switched off at 21:57:16 with `relay
  supply-on-pack on` (relay 2 off, read back, and refused on since). In
  those four minutes **nothing flowed into the supply**: its own record
  reads 3.900 V and 0.0000 A throughout, the logger ±0.06 mA. The charger
  did not charge; likely the open NTC pin of the two-wire lead (not
  verified).
- **The logger's current reads 0.24 of the supply's**, second by second
  through every change (91→42→67 mA against 22→10→16), with the real pack
  it read true. Part of the current bypasses the INA228's shunt in the new
  lead or the harness: the logger's **current and charge count are wrong by
  ~4×** in this wiring; its voltages are not. The supply's current is the
  true one: with the lights on it read 69 mA against the board's own model,
  265 mW (67 mA at 3.96 V). Owed: the bypass, at the harness.
- **An unexplained ~47 mA** from 21:57:17 (the keyboard onto the supply) to
  22:02:35 (JD's `Fn`+`X`): the supply read 89-91 mA with the RGB dark, the
  board's model ~22 mA. At the key it fell to 42 mA, then rose to 67 as the
  lights faded in. Not in the firmware's model (its 7-min average was
  172 mW against ~335 by the supply). Not seen again.
- **The presser:** JD plugged (0,13) back onto the QT Py's A1. Its keycode
  was set from Play/Pause to F19 for the tests at 22:16:05 (the run's own
  HID reader holds macOS's exclusive handle; the write won the race only
  with the fast opener). Owed: back to Play/Pause (`0x00AE`).
- **The run:** `scripts/riden_step.py --steps
  3.70:3m,3.65:4m,3.38:4m,3.18:25m --board --every 5` under `ridenctl lease
  hold` (lease 22:08:33-23:08, 3.8 V / 0.3 A). `step.csv` and `run.log`
  here; the supply's 1 s current over the wake checks in
  `riden-1s-2224-2229.txt`.

## What it showed

| Time | Supply | Keyboard (estimate) | Event |
|---|---|---|---|
| 22:08:50 | 3.70 V on | booting | the run starts |
| 22:09:49 | 3.70 V | 3656 mV, 8.5% | **"Battery low"**, 30 s under 3680 (JD saw it) |
| 22:19:53 | 3.18 V | 3396 mV | the step down, the estimate crossing 3400 |
| 22:20:21 | 3.18 V | 3362 mV, 0% | **the RGB cut** |
| 22:24:53 | 3.18 V | 3213 mV, `5C` 6 | **the reserve's last stage, by the voltage rule** (30 s under 3225); JD saw "Charge now", then the screen dark (50.7 → 35 mA) |
| 22:24:58 | | | the data line off (a live bus holds sleep off) |
| 22:26:06-11 | 17 → 4.1 mA | | **asleep**, ~65 s after the data line went off |
| 22:26:14 | 30 → 48 → 35 mA | | **a wake**, the screen lit ~2-3 s (JD saw "Charge now"); most likely JD's hand (still in the office then, not sure) |
| 22:27:01 | 4.5 mA | | asleep, ~47 s after that wake |
| 22:27:12 | 22 → 48 → 35 mA | | **the QT Py's key (F19): woke, the screen lit at once ("Charge now")** |
| 22:27:49 | 4.0 mA | | **asleep, 37 s after the key**: 30 s, then the sleep's entry |
| 22:28:42 | off | | the run stopped by SIGTERM: OFF confirmed, exit 130 |

**Passed on the board:** "Battery low" at the threshold, once; the cut;
the stage by the voltage rule, which until now only the simulator had run;
dark in Always on; the deep sleep in Always on, which only the stage
allows; a key wake showing "Charge now" at once, and the sleep 30 s after
it.

**Open:**
- the first sleep came ~65 s after the data line dropped, where ~30 s (or
  less: the last input was long before) was expected; the next two came
  on time. Something in the sleep's preconditions after a USB disconnect
  (the bus's live state, the radio's quiet) is the first suspect;
- the 22:26:14 wake, 3 s into a sleep, lit the screen as a key or knob
  wake would. Most likely a hand: JD was still in the office and thinks
  they probably touched the keyboard. Otherwise it was a stray wake taken
  as a key's (the known stray-wake IRQ, `plans/BACKLOG.md`); none came in
  the overnight run's 26 min asleep;
- the knob's wake (needs a hand) and the keep-alive's (the overnight run,
  `../riden-timer-20261203/`).

**The stop:** the first SIGTERM went to the background shell, not the
script: `pgrep -f scripts/riden_step.py` matched the shell's own command
line first (it carries the whole `ridenctl lease hold -- ...` line), the
shell died (exit 144), and the script and its lease ran on, unharmed,
under `ridenctl` re-parented to launchd. Signal the Python process itself (its parent is
`ridenctl`).
