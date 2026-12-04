# The reserve's last stage by its one-hour timer, the keep-alive asleep in it (2026-12-03/04)

The bench supply's second session (`../riden-test2-20261203/` is the
first), hands-free while JD slept. A 2 h lease (22:29-00:29, 3.8 V /
0.3 A), white in Always on, v0.5.0's daily. `scripts/riden_step.py --steps
3.70:3m,3.35:110m --board --every 5`; `step.csv` and `run.log` here.

3.35 V sits just under the RGB cut (3400) and well above the stage's
voltage rule (3225), so only the timer can start the stage: the path a real
pack takes, which until now only the simulator had run.

| Time | Supply | Keyboard | Event |
|---|---|---|---|
| 22:29:19 | 3.70 V on | booting, 75 mA | |
| 22:30:13 | 3.70 V | 3656 mV | "Battery low" |
| 22:32:20 | 3.35 V | | the step |
| 22:36:43 | 3.35 V | 3354 mV | **the RGB cut** (22:36:38-43) |
| 22:36-23:36 | 3.35 V | 3327-3354 mV | awake throughout (Always on, the low cap's dimming: 36-48 mA, the screen dark when idle) |
| 23:36:50 | 3.35 V | 3327 mV, `5C` 19 | **the stage, 60 min 6 s after the cut, by the timer** (the estimate 100 mV above the voltage rule); the screen lit for "Charge now" (41.7 mA), then dark (35.6) |
| 23:36:56 | | | the data line off |
| 23:37:10 | 4.5 mA | | **asleep**, 14 s after the data line (cf. 65 s in the first session) |
| 00:02:53-55 | 33 mA, 3 s | | **the keep-alive wake, 25 min 43 s into the sleep: the screen stayed dark** (no lit phase: no "Charge now" at a passive wake) |
| 00:02:58 | 3.5 mA | | asleep again |
| 00:03:08 | 14 → 45 mA | | **the QT Py's key (F19): woke, the screen lit at once ("Charge now")** |
| 00:03:12 | 41 mA | | dark |
| 00:03:39-44 | 16 → 4 mA | | **asleep, 31 s after the key** |
| 00:03:46 | off | | stopped by SIGTERM to the script itself (OFF confirmed) |

**Passed:** the timer path (one hour of awake time, to the second within
the 5 s sampling); dark and asleep in Always on; the keep-alive's passive
wake leaves the screen dark; a key wake shows "Charge now" at once and the
sleep follows 30 s after the key.

**Not reached:** "Charge now" at the first input after a passive wake
(`woke_owed`): the keep-alive is awake ~3 s, too short to aim the QT Py at;
the knob's wake (needs a hand).

**The logger's current is right in this run.** Its 0.24 scale in the first
session ended at 22:27:13-18, when the presser's REPL session restarted the
QT Py's `code.py` (ratio 0.2 before, 1.0 after, to the second): the INA228
was mis-set by an earlier restart (its charge count had reset before
21:30), not bypassed by the lead. Currents in `../riden-test2-20261203/`
before 22:27:13 are the true ones × 0.24.
