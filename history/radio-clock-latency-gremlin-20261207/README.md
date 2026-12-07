# Gremlin's dongle clock latency (2026-12-07, 14:51)

`ak820 radio anchor 200` (`raw81::anchor`, the Windows command from
`ca08546`) on black running the dev build of `radio-clock` `066ba5e215e`
(gremlin's own build, token `0xa40d1942`, heap gap 272 B; v0.5.0 plus the
radio clock), flashed at 14:45 by `flash.sh` with the keymap, profiles and
live settings restored. JD moved the slider to 2.4G with the cable in for
the readback (HC_DEVHOOK op 17 sub 9); the daemon's task was stopped for the
run and restarted at 14:53:10. The 2.4G dongle in one of gremlin's USB
ports. Nobody touching the keyboard.

`L` = the board's reservation of the frame mapped onto gremlin's clock,
minus the instant the frame's body was built (`plans/RADIO-CLOCK-PLAN.md`),
as on the Mac (`../radio-clock-latency-mac-20261207/`).

**All 200 kept** (none undispatched, no reply lost, none refused as late,
none doubled). **L median 6.2 ms**, the Mac's exactly; mean 6.7, sd 4.8,
p10 5.1, p90 7.7, min 4.2, max 71.1. The sd is one sample of 71.1 ms and a
short run near the middle (18.6, 10.2, 13.8): Windows' scheduler, most
likely, since the build-to-write times stayed tight (median 1.5 ms, max
2.2). The board's timer ran 1000.230 ms per gremlin second; the mapping's
round trips 1.82 and 2.04 ms.

So `radio_clock_latency_ms` on Windows is **6**, the same as macOS, and the
spread (p10-p90 2.6 ms) is far inside the plan's 10 ms rule: frames keep the
frame trim. The run is in `anchor200.txt`.
