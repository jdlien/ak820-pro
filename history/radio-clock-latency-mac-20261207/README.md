# The Mac's dongle clock latency (2026-12-07, 14:37)

`ak820 radio anchor 200` (`raw81::anchor`, agent `037e17d`) on white running
the dev build of `radio-clock` `066ba5e215` (token `0xb35d7f3b`), the slider
on 2.4G, the cable in for the readback (HC_DEVHOOK op 17 sub 9), the app's
agent paused (`launchctl kill SIGSTOP`, then `SIGCONT`). The 2.4G dongle on
a USB hub. Nobody touching the keyboard.

`L` = the board's reservation of the frame (`r81_clock_rx_ms`) mapped onto
the Mac's clock, minus the instant the frame's body was built
(`plans/RADIO-CLOCK-PLAN.md`): what a frame must add to the wall clock at
its build.

**All 200 kept** (none undispatched, no reply lost, none refused as late).
**L median 6.2 ms**; mean 6.3, sd 1.1, p10 5.0, p90 7.5, min 3.8, max 11.1.
Build to write completion: median 0.9 ms (max 1.7). The board's timer ran
1000.036 ms per Mac second; the mapping's round trips 1.72 and 1.69 ms.

So `radio_clock_latency_ms` on macOS is **6**, and the spread (p10-p90
2.5 ms) is far inside the plan's 10 ms rule: frames keep the frame trim.
Bluetooth's lock lights, for comparison: -14 ms with sd 2.7
(`history/lockchan-clock-latency-mac-20261021/`).

The run is in `anchor200.txt`. The values step by about 1 ms in a slow
sawtooth: the board's anchor is `timer_read32()`, whole milliseconds.
Measured with the cable in, so the board ran its USB tasks too; the frames
go only with the cable's data absent, a difference G2 covers.
