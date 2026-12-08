# The clock over the 2.4G dongle (plan, revision 2, 2026-12-07)

`plans/BACKLOG.md`, "The clock over the 2.4G dongle", for v0.6.0 with the Mac
app. Today the dongle carries now playing but not the clock: off the cable
and off Bluetooth the board keeps time from the PCF, ~5 s a day.

Revision 2 takes every finding of codex's review of revision 1
(`plans/review-codex-radio-clock-2026-12-07.md`, with the dispositions).

**The shape: Bluetooth's type 4, carried by raw81.** Type 4 says "at the
frame's anchor, true local time was T". The board already applies it with
the rules a wireless clock needs (`lockchan_media.c`'s
`lockchan_clock_commit`/`_poll`, `ch582f_ajazz.c`'s `lcc_hooks`): the owner
rules, a 2 s retry, the drop at a link change, a wake or a raw-HID set, the
frame trim (`RTC_SETF_FRAME` unless STEPPED), and bias `0x7FFF` (no wireless
sample feeds the USB learner). This plan adds one raw81 command that hands
that code a type 4 whose anchor is the raw81 frame's reservation, and an
agent sender that builds the body the way the Bluetooth sender does, with a
latency constant measured for the dongle.

Precision target: ~20 ms, as Bluetooth's. A clock showing seconds needs
nothing finer; the two-way variant (a timed round trip) stays out of scope.

**The latency, defined.** `L` = the board's reservation instant (F2), mapped
to host time, minus the host's build instant (A1: after the drain, just
before the body is built, searched and written). Production and calibration
use exactly these two events. The body carries the wall clock at the build
instant plus `L`.

## Firmware

**F1. The command.** Inner `[0x07, 0x10, 0x04]` + type 4's 12-byte body
(`yy mo dd wd hh mi ss ms_lo ms_hi flags bias_lo bias_hi`, local time, flags
0 or `LOCKCHAN_CLOCK_F_STEPPED`, bias `0x7FFF`), zero-padded to
`RAW81_INNER`. `0x10` is `RTC_CHANNEL`; `0x04` is new (`RTC_RADIO_FRAME`).
- `raw81_allowed()` admits exactly `in[1] == 0x10 && in[2] == 0x04` on
  channel `0x10`; the body is validated by `lockchan_clock_parse()`.
- `r81_dispatch()` handles it itself, instead of
  `via_custom_value_command_kb()`: raw HID's RTC handler never sees it, and
  a USB host sending `0x10 0x04` gets `RTC_UNHANDLED` as today.
- Raw HID's clock commands (`0x01`-`0x03`) stay off the radio.

**F2. The anchor, and its age.** `r81_on_frame()` stamps `timer_read32()`
when it reserves a request (`RAW81_V_OK`), into `r81_req.rx_ms`. UART2 is
read from the main loop, so a frame's bytes can wait in the serial queue
through a stall. The drain stamps `r81_empty_ms` each time it finds the queue
empty; the reservation keeps `rx_ms - r81_empty_ms` (the previous empty: the
frame's last byte arrived after it). The dispatch, at most one pass later:
- refuses the frame as `LATE` if that gap exceeds `RAW81_CLOCK_MAX_GAP_MS`
  (25 ms, the firmware's stall threshold): its last byte may have waited
  that long;
- refuses it as `LATE` if the reservation is over `LOCKCHAN_CLOCK_RETRY_MS`
  (2 s) old at the first try (the deferral itself is inside type 4's advance
  from the anchor, so this is a sanity bound);
- otherwise builds `lockchan_frame_t {type 4, len 12, payload = body,
  anchor_ms = commit_ms = rx_ms}` and calls `lockchan_clock_commit(&lcc, &f,
  timer_read32(), &lcc_hooks)`.
One clock state (`lcc`) serves both links: only one is up at a time, and a
newer frame replaces a pending one (`dropped++`), as on Bluetooth.

**F3. The reply.** The 32-byte reply keeps the inner as sent (the link's
echo check), and adds at `[26]` this commit's own result, classified off
`lcc`'s counters (wrapping): **rejected first** (an invalid body leaves an
older pending frame in place, so `pending` alone would misreport it), then
applied, refused, else pending:
- 0 applied, with `[27..28]` the offset before the set (s16 LE ms, target
  minus board; 0 when the board had no time to compare) and `[29]` the
  `RTC_SET_*` status;
- 1 pending (the board's clock busy; type 4 retries for up to 2 s, and its
  outcome reaches the counters, not this reply);
- 2 refused (another owner: the slider's cable mode, unlinked, a raw-HID set
  within `LOCKCHAN_CLOCK_OWNER_S`, or a raw-HID clock read within 10 s, F5);
- 3 rejected (the body, the advance's range, `RTC_SET_REJECT`);
- 4 late (F2).

**F4. Counters.** `r81_clock` (frames dispatched), `r81_clock_rx_ms` (the
last one's anchor), `r81_clock_late`. Health: the type-4 counters (applied,
refused, rejected, retried, dropped, the last status and offset) count both
links. Dev builds: HC_DEVHOOK **op 17 sub 9**, read-only: `[5..8]` frames,
`[9..12]` the last anchor, `[13..16]` the board's ms now, `[17..20]` late.

**F5. Owner rules.** Unchanged but one addition, for both links: type 4 is
refused within 10 s of a raw-HID clock **read** (`RTC_GET_TIME`): a USB host
measuring the offset would otherwise combine samples from either side of a
wireless correction in its learner (a second host on the cable, its first
sync after the 600 s window). A parser-only resync (`r81_reset`) does not
drop a pending clock (its anchor is in the timer, which ran); a real deep
wake drops it through the link-change macro, as now.

## Agent

**A1. One new request on the radio.** `raw81::link` gains `Link::clock(wire,
clock, build)`, the only way onto the clock command:
- after the drain, the build instant is taken and `build(instant)` makes the
  12-byte body; the inner is frozen, `safe_request` searches on exactly those
  bytes, and the returned envelope is written unchanged. The search is
  inside `L`, in production and calibration alike.
- **Retried only on `BadCrc`**, rebuilt (the board certainly did not run
  it). `Unknown` is not retried: the board may have run it.
- Returns the result and the build and write-completion instants.
The module comment says text, the probe and this one command, and why.

**A2. When.** One `lockchan::clock::ClockSched` for the radio, for the
process's life: the step and offset observations, the quarantine, the USB
history and the last possibly applied attempt survive acquisitions. An
acquisition grants eligibility only (`reacquired()`): its first frame waits
for the later of the qualification, `OWNER_FLOOR` after the last possibly
delivered USB set, and `MIN_GAP` after the last possibly applied radio
attempt. Then every `EVERY` (600 s); an offset change or a wall-clock step
at once (with STEPPED for `QUARANTINE`); release revokes eligibility.
- **In the tick:** a due clock is its own reason to continue a tick that got
  past the hold, the silence rule, the wait for input and the backoffs. It
  goes after the text and the readout when those go, and alone when they
  don't. The aged hold is checked right before its write.
- `next_tick` returns no later than the clock's due time.
- **Only with `--clock`**, never with `--radio-only` (a media override), in
  the daemon that owns the clock: macOS's clock flock; on Windows the
  `--clock` preflight, and the owner mutex when Warren's revision 5 lands.
- **The USB events**, as Bluetooth's and with `--lockchan` off too: a
  possibly delivered USB set starts the `OWNER_FLOOR`; an acknowledged one
  ends the quarantine.

**A3. The body.** The Bluetooth sender's build moves into
`lockchan::clock::body()` (done: same behaviour, its tests pass), which both
senders call. The radio also runs Bluetooth's completion-time check: the
host's clock continuous from the build to the end, else the frame is due
again.

**A4. The latency.** `Platform::radio_clock_latency_ms() -> Option<i32>`,
`None` by default: no frame, and the status says "this platform's dongle
latency is not measured". The Mac's from A6 on Buzz; Windows's from Warren's
measurement on gremlin (another USB stack and HID path).
- **The spread rule:** if a platform's measured p10-p90 spread exceeds
  10 ms, its frames always carry STEPPED (no frame trim): at 600 s windows,
  30 ms of jitter reaches the trim's 50 ppm threshold.

**A5. Outcomes.**
- Applied: `sent`; the offset before the set logged and kept
  (`radio_clock_correction_ms`, with its time).
- Pending, refused: `sent`; logged.
- Rejected, late: `later(RETRY)`; logged.
- `Incomplete` (ran, reply lost): `sent`.
- `Unknown`: possibly applied: the next frame waits `MIN_GAP` and carries
  STEPPED; the radio's own silence handling as for text.
- A write completing more than `WRITE_LATE` (25 ms) after the build: the
  next frame carries STEPPED, so no trim window spans the late one.
- `Forbidden` or `Mismatch` (a firmware before F1 that qualifies):
  **the clock alone** stops for the acquisition, before the radio's generic
  refusal (`REFUSED_BACKOFF` must not apply); text continues. Status: "the
  keyboard's firmware doesn't take the clock over the dongle". A board that
  can't qualify follows the silence path, with no clock diagnosis.

**A6. The measurement.** `ak820 radio anchor N` (macOS first; Warren's
`windows/cli.rs` mirrors it): the lock-light anchor's method
(`history/lockchan-clock-latency-mac-20261021/`). A dev build, the slider on
2.4G, the cable in for the readback, the daemon stopped. The machine-wide
radio lock held and the session qualified as the daemon does. For each of N
samples: one `Link::clock` with the production builder's body, its month set
to 0 so the board rejects it and no sample touches the clock; the build
instant; op 17 sub 9 before and after, the sample kept only when the count
advanced by exactly one. The board's ms mapped onto the host's by the
tightest of 40 sub-9 round trips at the start and the end. Prints the
distribution, the mapping RTTs, the losses and the late replies; the
constant is the median.

**A7. The window.** The Mac app's Clock row on the dongle: "Last correction
N ms, M min ago" from a confirmed application; "Not syncing" with the reason
otherwise.

## Tests and gates

- **Firmware host tests:** `raw81_allowed` (the one command; `0x01`-`0x03`
  refused) (done).
- **Agent unit tests:** `Link::clock` (built after the drain, retried only on
  `BadCrc` and rebuilt, `Unknown` not retried, search exhaustion writes
  nothing, the results parsed, `Forbidden` stops the clock and not the
  text); the radio: a clock-only tick, the hold boundary, a due clock while
  held or awaiting input, the gap across acquisitions, the USB events.
- **G1, the latency** on Buzz (A6), and on gremlin.
- **G2, the accuracy**, per platform that ships a constant: a dev build on
  white, the cable out and the slider on 2.4G for 3 h or more:
  - confirmed applications over several 600 s windows, with the firmware's
    frame-trim counts;
  - an independent read (`ak820 clock`: the full date, a bounded RTT) at a
    known time since the last frame, including one near the end of an
    interval: within 50 ms;
  - a run across a deep sleep and its wake.
  - **Run 1 on the Mac (12-07): failed**
    (`history/radio-clock-g2-mac-20261207/`). Every frame was applied, and the
    frame trim ran 4 times. But the board's error swung from -1.6 s to +0.7 s
    across consecutive 10-minute windows. The independent read 9.5 min after
    a frame was 334 ms off. The ILRC's rate moves too fast for 10-minute
    frames. Next: frames every 15-30 s while qualified, or the ILRC
    disciplined against the PCF between frames.
- **G3, old firmware:** v0.5.0 on the board, the new agent: text unaffected,
  the clock off with its reason.
- Codex on the diff before the release.

## Release

Firmware and agent move together in v0.6.0: the firmware rows committed
before the tag (`release-firmware.sh --prepare`), the Mac app's
`<ak820:minimumFirmware>` the release's own tag. A platform whose latency
isn't measured ships with the radio clock off.
