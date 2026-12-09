# The clock over the 2.4G dongle (plan, revision 3, 2026-12-07)

`plans/BACKLOG.md`, "The clock over the 2.4G dongle", for v0.6.0 with the Mac
app. Today the dongle carries now playing but not the clock: off the cable
and off Bluetooth the board keeps time from the PCF, ~5 s a day.

Revision 2 takes every finding of codex's review of revision 1
(`plans/review-codex-radio-clock-2026-12-07.md`, with the dispositions).

## Revision 3: tracking (12-07)

G2's first run failed (`history/radio-clock-g2-mac-20261207/`). Every frame
was applied and the frame trim ran 4 times, but the ILRC's rate moved up to
about 2,300 ppm between consecutive 10-minute windows: warm-up after a wake,
the lights, charging (docs/clock.md's SOF history saw hundreds of ppm on
5-minute scales after a brighter LED default). A rate learned in one
10-minute window was stale in the next, and the error swung from -1.6 s to
+0.7 s. Revision 3 makes the dongle's frames frequent enough for the trim to
track: every 60 s. Warren's review of the idea shaped the guards below, and
BT stays exactly as it is.

Codex reviewed this revision before the code, then verified the code twice
(`plans/review-codex-radio-clock-r3-2026-12-07.md`), and every finding is
taken below.

**R3-1. Fine frames (firmware).** The raw81 path marks its own clock frames
fine. The host doesn't declare it, and no body flag changes. The pure
`lockchan_clock_commit_fine()` keeps `fine` in the pending copy, and
`lockchan_clock_advance()` carries it, so a retry within the 2 s keeps it.
BT's `lockchan_clock_commit()` passes false, even for lock-LED bytes that
arrive over the dongle. `lcc_set()` passes `RTC_SETF_FRAME |
RTC_SETF_FRAME_FINE` (new, 0x04) for a fine frame. A wire-STEPPED frame
passes 0, as before: it opens coarse, and it always writes the PCF (R3-5). A
host can't send 0x04: `rtc_ms_payload_valid()` refuses flags above 0x03. The reply's `[30..31]`
carry the board's frame trims since boot (u16 LE), so the host's log shows
where acquisition ends.

**R3-2. The window remembers its opening (firmware).** `rtc_ft_t` keeps
whether a fine frame's accepted set opened it (`fine_open`), and `prev`: what
the window that closed at that set measured, less any trim that set made.
- **A fine frame closing a fine-opened window** uses R3-3. Every other close
  uses today's rules unchanged (300 s, 50 ppm, the half step). So a BT frame
  landing 60 s after a radio frame or a USB set never trims with BT's jitter
  (gremlin's BT run: median 38 ms, p10-p90 20-54, max 147), and a radio
  frame closing a window a BT set opened doesn't either.
- **What opens the window:**
  - A USB millisecond set, or a wire-STEPPED frame, opens coarse.
  - A fine frame's set opens fine, whether it slews or steps. The step
    publishes its trim before its `clock_gen` move and opens after it.
  - The internal acquisition after a wake opens nothing.
- **What drops the window:** a legacy whole-second set, SOF's exit, and now
  the legacy PCF trim's own divider change (explicitly, not only through the
  end-to-end period check).
- **A close that fails continuity leaves an empty record:** a sleep, a wake
  credit, a calendar move, a period change, or a slew still running.
- **Refusal, rejection, pending, expiry and replacement** leave the RTC's
  history alone.

**R3-3. The fine rule (firmware; pure, `rtc_frame_trim_fine()` in
`rtc_payload.h`).**
- **The window** is 45 to 3600 s.
- **The floor is an offset:** |off| ≥ 8 ms. In ppm the floor would shrink
  with the window. G1's latency (Mac p10-p90 5.0-7.5 ms, gremlin 2.6 ms
  wide) puts two frames' combined error well under 8 ms.
- **The trim:** only when this window and `prev` both clear the floor and
  agree in sign, and then by the smaller of the two rates.
  - A frame late in a way the host can't see (gremlin's G1 tail: 71.1 ms
    once, and 18.6, 10.2 and 13.8 ms, with build-to-write under 2.2 ms) reads
    high in its own window. Its set is off by the delay, so the next window
    reads low. They disagree and nothing trims. Similar delays in a row
    cancel.
  - Every measured window leaves its record, trim or not.
- **`prev` is what the last trim left, not the rate it corrected** (codex's
  must-fix 1). With the raw rate kept, a 2,500 ppm step settled by an
  81-count trim, and one 65 ms late frame after it then agreed with the stale
  2,500 and added 35 counts. The record is rebased by the period's actual
  change, so a clamp counts.
  - **What's left must clear the same 8 ms floor**, over the window that
    measured it, or it's no evidence (the verify's must-fix 1: -144, then
    -150, left 6 ms, and a 65 ms late frame then trimmed 3 counts). The check
    is exact in 64-bit before any rounding to ppm: -95 then -102 leaves 7.99
    ms, which rounded up past the floor (the second verify).
- **A fine trim is also the coarse rule's last trim:** it sets the sign BT's
  half step reads (the verify).
- **A period outside 28000-40000** (the legacy PCF trim's bounds are wider)
  is recovered to the clamp at once, with the evidence discarded.
- **Past `RTC_FT_MAX_PPM` (10,000), one window is a measure, not a trim**
  (a host's step). Two agreeing windows are a rate, followed at the cap
  (codex's must-fix 4). A seed far off, such as a fresh flash's 33,600 never
  tuned on USB, comes into range instead of stepping 2 s a minute forever.
- **No half-step rule** for fine windows: the agreement replaces it.
- **The period** is clamped to 28000-40000, as now. One count is about 31 ppm:
  1.9 ms a minute, but 111 ms an hour, so a long holdover between frames
  can't be finer than that.
- **No guarantee under sustained alternating jitter:** that denies agreement,
  and then nothing trims.

**R3-4. The cadence (agent).** The radio's `ClockSched` runs a `Cadence` of
60 s (`every`) and 60 s (`min_gap`) in `sent()`, `maybe_sent()`,
`reacquired()` and `woke()`. BT's default keeps 600 and 300. The 180 s hold
and RETRY (30 s, for a definite rejection or lateness) are unchanged.
- **No owner floor on the dongle (12-08,** `Cadence::owner_floor`**).** BT's
  first frame after an acquisition still waits 735 s after the last USB set,
  since a refusal costs it ten minutes. The dongle's goes at qualification: a
  refusal (the board's own window after a USB set or read) costs a minute,
  logged once and counted into the frame that is taken ("after N refused").
  A board that reset as the cable came out has no window to wait out: on
  black (Warren, 12-08) a slider flip and an unplug each reset it, the clock
  came back from the clock chip's whole seconds at -1211 ms, and the floor
  held the correcting frame for 11 minutes.
- **One STEPPED frame per discontinuity** (`Cadence::one_step`). A host
  clock step, an offset change or the agent's first observation ends at the
  first STEPPED frame the board confirms, not after BT's 3,900 s quarantine.
  The dongle's windows are a minute, so the window that STEPPED frame opens
  is the only one that spans the discontinuity, and the board writes the PCF
  at each STEPPED frame (R3-5): one write per discontinuity, not an hour of
  them (codex's second verify).
  - The confirmation counts only for the keyboard that gave it: the radio's
    acquisition and the link's session (`ClockSched::set_target`). A USB set
    doesn't end a dongle's discontinuity: it could be another keyboard's
    (codex's third and fourth verifies). A swapped dongle's keyboard answers
    Stale, so its new session marks one frame again.
  - A negative receipt (a bad CRC, a stale or busy session) leaves the frame
    due, untainted.
  - The taint (a late write or an unknown outcome) already lasts one
    confirmed frame.
  - BT's windows reach an hour, so it keeps the quarantine. Frames still go only while the
session is qualified: a sleeping board doesn't answer, so 60 s frames add
nothing into a sleeping board.
- **The log:** every applied frame, with the seconds since the last, whether
  it carried STEPPED, and the board's trim count: G2's trace (codex). A
  submitted frame with no answer logs its own line too. That's about 7 KB an hour of
  active use, inside the log's 1 MB rotation.
- **`WRITE_LATE`** drops from 25 to 10 ms (G1's build-to-write: max 1.7 ms on
  the Mac, 2.2 on gremlin). It's a diagnostic: it can only mark later frames,
  never undo the trim a late frame already made.

**R3-5. The clock chip (firmware).** Revision 3's first draft was wrong here
(codex's must-fix 3). The pcf-unseen deferral holds writes only while SOF
owns the rate. Off USB every accepted set writes the PCF at once: at 60 s,
sixty STOP/write/release/verify runs an hour, each with its bracket.
- **The rule:** a plain dongle frame's correction under 250 ms leaves the PCF
  as it is (not stale, not asked for) when the PCF's phase was measured
  within the last 10 min.
- **A STEPPED frame always writes,** whatever its offset. It follows a
  discontinuity in the host's clock, and the board may have drifted onto the
  new time, so a small offset doesn't mean the PCF holds it (codex's second
  verify). R3-4 makes that one frame per discontinuity.
- **"Measured"** means a writer's run of the latest generation whose bracket
  put the PCF's second within 25 ms of the boundary it aimed at, with no
  correction voiding it. Both ends of the bracket count, the previous read's
  start and this read's end, not only the midpoint (codex's second verify). A write's STOP-clear read proves no phase, a missed
  bracket earns nothing, and a legacy whole-second set ends the eligibility,
  since this board's clone keeps its old subsecond phase through one (the
  verify's must-fix 2). A run's start ends it too.
  - Since that write, the PCF has kept its own crystal's time: within 25 ms
    of the board's at the bracket, plus about 58 ppm, or 35 ms in 10 min.
  - The correction is the board's ILRC's error, not the PCF's, so the PCF stays
    a fit reference for a wake and the discipline. Nothing new waits on
    `pending`, so sleep isn't held off.
- **The usual path otherwise:** a larger correction, an older write, a PCF
  already stale, a writer pending or running (its bracket would learn a moved
  phase), or a STOP recovery. So a write still lands every 10 min or so while
  frames come.
- **The host's acceptance** still moves `host_sync_gen` (a wake's recovery
  yields to it) and restarts the legacy trim's window.

**R3-6. Expected** (`scripts/lockchan_media_test.c`'s simulation, G1's noise,
gremlin's late frames):
- **Steady:** about 40 ms at worst at each frame through a 4 ppm/s warm-up
  either way (40 and 34 ms in the simulation, scoring the offset the board
  reports; codex's replay of G1's Mac samples
  through the real setter gave -40 and +39 ms), and a few ms when the rate
  holds.
- **A sudden 1,000 ppm step:** up to about 65 ms for up to five frames.
- **A cold start from 33,600:** settled by the fifth frame.
- **After a wake:** the PCF's error until the first frame, about 3 s after the
  first key.
- **The limits:** 4 ppm/s is what G2's first run implies, not a bound on the
  ILRC. A rate step costs its size times 60 s until two windows agree. No
  minute cadence can hold ±20 ms through an unannounced 2,500 ppm change.

**Gates.**
- **Host tests** (`scripts/lockchan_media_test.c`):
  - `rtc_frame_trim_fine`: agreement, a lone late frame, a run of delays, the
    floor, the first window, the record after a trim and its floor, codex's
    65 ms cases, the cap's coarse path, the clamp and recovery from outside
    it, and the coarse sign after a fine trim.
  - `pcf_keep()`, in `scripts/rtc_slew_test` (the real `rtc.c`): every state
    and boundary (±250 ms, 599/600 s, the wrap), then through the real setter:
    kept, BT's written, too large, too old, never measured. The two `rtc.c`
    harnesses had stopped building at the row ISR rewrite (`matrix.h`, the
    row hold), now stubbed.
  - Simulated ramps both ways, a step and a cold start.
  - The window's lifecycle: fine and not at either end, slewing, a sleep, a
    drop.
  - `lockchan_clock_commit_fine`: through a retry, replacement both ways, an
    invalid replacement, and a link loss.
- **Agent tests:** the cadence (`a_cadence_sets_the_period_and_the_gap`), the
  radio's minute frames and log, and BT's default unchanged.
- **The dev image** must fit below the settings store at 0x3F400 with the
  128 B heap-gap floor (Music revision 4 left 1,516 B).
- **G2 run 2 on white:** one flash of `clock-tracking` (Music revision 4 plus
  this). A USB set doesn't end a STEPPED for the dongle (`one_step`): within
  3,900 s of the agent's start, a session's first frame carries STEPPED until
  the board confirms one, and the next is plain; the log's marks show it. The
  daemon's USB syncs refresh the board's owner window while the cable is in,
  so no wait with it in helps. The first frame goes at the radio's
  qualification; a board that kept its owner window refuses it, and frames
  follow a minute apart until the window ends (up to 600 s after the last USB
  set; the log names the first refusal and the count).
  - **The run:** Always on, the cable out, an hour or more of normal use,
    including a break of 10 min or more away from the Mac. Then Balanced,
    through a deep sleep and its wake.
  - **Scored apart**, from the log (every applied frame, its interval, the
    STEPPED mark and the board's trim count; a pending or lost reply logs its
    own line):
    - acquisition, up to the first full interval after the first trim;
    - delivery outliers: an offset past 50 ms answered on the next frame by
      one of the other sign within a factor of two of its size, with the trim
      count unmoved across both (the simulation scores the same rule, and
      asserts the period doesn't move);
      That's a late delivery the host can't see (gremlin's 71 ms reads about
      -67 then +65), counted apart. The Mac's G1 saw nothing past 11 ms;
    - steady minute frames;
    - the first frame after a hold;
    - the first after a wake;
    - any rate step.
  - **The first frames:** the agent was started at the app's install
    (23:14:10 12-07), its first observation a discontinuity. Until 3,900 s
    after it, each new radio session's first frame carries STEPPED (a USB
    set doesn't end a dongle's discontinuity, R3-4) and the next ones don't.
    After that window, sessions start plain.
  - **Pass:**
    - steady frames within ±50 ms (the simulation's and codex's replay's
      worst warm-up is about 40);
    - the first after a hold or a wake corrected within one frame;
    - a cable read within 50 ms at a known time near the end of an interval
      (the agent paused before the cable goes in, `ak820 clock --raw --anyway`:
      `ak820 clock` refuses beside the app's agent, even a paused one, and the
      pause is what makes the read safe; the full date and a bounded RTT
      checked as well as the offset).
  - **Before and after the run:** the PCF's verified runs, restarts, bracket
    failures, UART overruns, the stall counters, and the trim count.

## Revision 2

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
for the later of the qualification and `MIN_GAP` after the last possibly
applied radio attempt (and, for a cadence that keeps it, `OWNER_FLOOR` after
the last possibly delivered USB set: Bluetooth's; the dongle's dropped it on
12-08, R3-4). Then every `EVERY` (600 s); an offset change or a wall-clock step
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
  - **Run 2 on the Mac (12-08), revision 3's minute frames: the Always-on
    half passed** (`history/radio-clock-g2-mac-20261208/`). 45 steady
    frames, from -8 to +18 ms. A 135 s hold and a 3 h hold (-998 ms) were
    each corrected by the next frame (+0, -33 ms). The cable read, 32 s after
    a frame, was 12.5 ms. Owed: the Balanced half, a deep sleep and its wake.
- **G3, old firmware:** v0.5.0 on the board, the new agent: text unaffected,
  the clock off with its reason.
- Codex on the diff before the release.

## Release

Firmware and agent move together in v0.6.0: the firmware rows committed
before the tag (`release-firmware.sh --prepare`), the Mac app's
`<ak820:minimumFirmware>` the release's own tag. A platform whose latency
isn't measured ships with the radio clock off.
