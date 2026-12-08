# G2 on the Mac, run 1: the dongle clock's accuracy (2026-12-07)

`plans/RADIO-CLOCK-PLAN.md`, G2. **Failed: the radio clock works mechanically,
but 10-minute frames can't hold 50 ms.** The board's oscillator (the ILRC)
changes speed by tenths of a percent within tens of minutes, so a rate the frame
trim learns in one window is wrong in the next.

## Setup

- White on the dev build of `radio-clock` `066ba5e215` (token `0xb35d7f3b`),
  flashed about 14:25.
- The slider on 2.4G, the dongle on Buzz.
- The cable out from 14:54:06 to 21:54:34.
- The Mac app's agent (`com.jdlien.ak820pro.app.agent`) sent frames with the
  Mac's latency constant (+6 ms, G1).
- White was JD's daily keyboard throughout, on Balanced, which sleeps 7 min
  after the last key on battery. Always on was suggested around 20:50; whether
  and when it was set isn't recorded.
- Buzz never slept: caffeinate held it, and `pmset -g log` shows no sleep. So no
  host clock step marked frames STEPPED, and the agent logged no late write.

## The frames

Every frame the agent sent was applied. "Off by" is the board's error before
the set (target minus board, so negative means the board was ahead).

| Applied | Off by | Since the last frame |
|---|---|---|
| 15:02:20 | -1229 ms | first after the cable came out (Balanced sleeps 7 min after it) |
| 20:41:47 | -1336 ms | 5 h 39 min, mostly asleep: each wake takes the PCF's time |
| 20:51:48 | -183 ms | 10 min |
| 21:01:49 | **-1593 ms** | 10 min |
| 21:23:05 | +148 ms | 21 min (the radio held: no input on the Mac) |
| 21:33:06 | +143 ms | 10 min |
| 21:43:07 | **+708 ms** | 10 min |

From 16:49 to 19:53 the Mac had input but the board never answered the
radio: it was asleep.

## The readout (21:52, the agent paused with SIGSTOP, then the cable in)

- `ak820 clock --raw`, 9.5 min after the last frame: board minus host -334.0,
  -337.1, -340.0 ms (RTT 2.4-4.2 ms); period 32483, nominal 32483.
- The agent's first USB sync at 21:54:36: before -433.6 ms.
- `scripts/lockchan_clock_counters.py` (op 17 sub 8):
  - applied 7, refused 0, rejected 203 (G1's month-0 samples: 3 + 200), retried 0, dropped 0;
  - last offset +708 ms, stepped;
  - **rate trims 4, last period 32483.**
- `ak820 health`: uptime_ms 6,223,689. That's 1 h 44 min awake since the flash,
  since the system timer stops in deep sleep.

## What it says

- **The pipeline works.** Frames are built, carried, anchored and applied, and
  the latency constant is in use. A frame after a wake corrects the PCF's time
  within about 3 s of the first key.
- **The frame trim ran (4 trims) but can't keep up.** The residual rate swung
  from +305 to +2655 ppm, then to -238 and -1178 ppm, in consecutive
  10-minute windows with the board awake. That's the untrimmed rate October's
  cut test saw (about 2.5 ms/s, a 1.6 s sawtooth; `rtc_payload.h`), so a
  learned rate goes stale within the next window. The 10-21 Bluetooth cut held
  about 20 ms over 30 min on the bench, in steady conditions. JD's real use
  isn't steady: wakes, lighting changes, charging.
- **As built, the dongle clock keeps the board within about 1.6 s.** That's no
  worse than the PCF's 2 s bound with no frames, but far from the 50 ms target.
  The same limit likely applies to Bluetooth's type 4 in real use. That hasn't
  been measured.

## Next

The candidates, in order of cost:

1. **Frames far more often over the dongle while it's qualified.** At the worst
   rate seen (about 3 ms/s), 30 s keeps the error under 100 ms, and 15 s under
   50. The frame trim stays out, since windows under 300 s don't trim. This
   changes the agent's cadence and needs a check of the firmware's slew and PCF
   write at that rate.
2. **A firmware loop that disciplines the ILRC against the PCF's crystal
   (about 58 ppm) between frames,** as the SOF loop does on USB. It would help
   every wireless mode, but it's a real firmware project with bus-timing risk.
3. **Ship with the dongle clock off,** or as is with no accuracy claim, and do
   1 or 2 after.
