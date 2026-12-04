# Where the keyboard dies, and where it comes back (2026-12-04)

The bench supply's test 3 (`plans/BACKLOG.md`), a short form on the end of
the overnight lease: 45 s steps for 2 min ones, the data line on (a live
bus keeps the board awake, the worst case, and shows each boot as a USB
arrival), white on v0.5.0's daily, Always on. Three runs:

1. **The sweep** (`step.csv`, `run.log`, `steps.txt`): 3.70 V for 60 s,
   then 2.40 V down in 20 mV steps of 45 s.
2. **Refining** (`refine/`): 3.70 V, then 2.235-2.220 V in 5 mV steps, then
   up from 2.25 V. Cut short by a crash (below).
3. **Recovery** (`recover/`): from cold at 2.20 V, up through 2.25, 2.30,
   2.40, 2.60, 3.00 and 3.70 V; no `--board`.

## Results

- **It runs down to 2.237 V at the supply's terminals** (45 s steady at
  56.8 mA, the stage's dark draw) **and stops at 2.218 V** (00:11:53): off
  USB at once, the current to a steady 1.9-2.3 mA (in reset), **no reboot
  loop** (no pulses, never back on USB). The lead drops ~25 mV at that
  current, so **the board's own floor is ~2.20-2.21 V at its input.** (The
  MAX17048 read 2.168 V at the harness while it ran and 2.170 V after, at
  2 mA, where the drop is ~0: ~45 mV low this far below its 2.5 V rating,
  so not taken at face value; corrected, it agrees.) The pack's
  protector opened at 2.32 V on 11-23, ~0.1 V above it: on the pack the
  protector, not a brownout, always ends a discharge.
- **The floor is a voltage at the board, so the supply's figure depends on
  the load:** stepped straight from 3.70 to 2.235 V with the lights on (run
  2), it died at once: ~75 mA at 3.7 V becomes ~120 mA at 2.2 V
  (constant power), and the lead's drop puts the board under its floor.
- **The zero rule fired on the board** at 2.38-2.40 V (the stage on, the
  averaged estimate still 3486 mV): `5C` reads 0 there, three in a row. On
  a real pack it almost never fires (`docs/battery.md`); its first proof.
- **It comes back by itself:** at 2.20 V from cold it draws 7.3 mA and
  stays off USB; at 2.25 V 39-51 mA, still off USB; **at 2.30 V it boots
  and enumerates** (102-112 mA, the lights on at boot), and runs from
  there up. The floor's hysteresis: off at ~2.21 V, back by 2.25-2.30 V.

## The crash (run 2)

`riden_step.py` died at 00:17:28, just after setting 2.25 V, with no
traceback: SIGTRAP in hidapi, `hid_enumerate` → `IOHIDManagerSetDeviceMatching`
→ `IOHIDDeviceScheduleWithRunLoop` → `CFRunLoopAddSource` →
`__CFCheckCFInfoPACSignature` (the macOS crash report, not kept here: it
carries machine identifiers). The keyboard was reappearing on USB. Each
`--board` read runs in a new worker thread (round 2's HID deadline), and
hidapi's macOS manager is bound to the run loop of the thread that first
used it, long gone: a device arriving schedules onto a dead run loop.
**The output stayed on at 2.25 V for 11 s**, until a manual `ridenctl
off` (within the lease's caps; the lease's silence rule would have ended
it within 60 s). Owed: `--board` through a helper process (Astra's round-3
P2), so a crash there can't take the power control with it. Run 3 used no
`--board`.
