# Codex's review of RADIO-CLOCK-PLAN revision 3 (tracking), 2026-12-07

Model gpt-6.2-astra, xhigh, read-only. The prompt asked for a review of
revision 3's first draft against the code (`rtc_payload.h`, `rtc.c`,
`lockchan_media.c`, `ch582f_ajazz.c`, the agent's `clock.rs` and `radio.rs`),
with closed-loop modelling of the fine rule. Verdict: **NOT READY**. Its text
follows, then the dispositions.

---

Revision 3 can track a steady 2,500 ppm rate change. Its main defect is that it can use a rate measured **before** a successful trim to justify a second trim **after** the error has disappeared. One delayed frame then moves a correctly set divider. The PCF write policy also rests on an incorrect reading of the off-USB path.

## Must-fix

**1. Compare the two windows at the same divider setting.** I modeled the rule literally, retaining the previous signed residual across a trim. The table shows the offset reported **before** each set, in milliseconds, with the same sign as G2. At time zero a fine set opens the window at period 32,483. The model uses 60 s frames, integer RTC milliseconds and period counts, the firmware’s 20 ms/s slew, and reloads at tick boundaries. It starts at quarter-second phase and assumes zero ISR service latency. These are model results. [Fine rule, lines 41–59](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:41) · [Period and offset arithmetic](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1384) · [Tick ISR](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:600)

| Oscillator or delivery change | 60 s | 120 s | 180 s | 240 s | 300 s | 360 s | 420 s | 480 s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| +4 ppm/s ramp | −8 | −21 | −29 | −23 | −15 | −15 | −14 | −16 |
| −4 ppm/s ramp | +7 | +21 | +36 | +31 | +15 | +15 | +14 | +16 |
| +2,500 ppm step at time zero | −150 | −151 | −1 | −1 | 0 | −1 | 0 | 0 |
| Same step, frame at 180 s delayed 65 ms | −150 | −151 | −66 | +128 | +64 | +2 | +2 | +1 |
| +2,500 ppm step halfway through the first window | −75 | −150 | −77 | −2 | 0 | 0 | −1 | 0 |

In the fourth row the board adds **81 counts at 120 s**, correcting the rate. At 180 s the delayed frame agrees with the stored pre-trim residual and adds **35 unjustified counts**. The opposite-sign observation arrives one frame too late to prevent it. Starting from a settled divider with no qualifying history, the guard does work. Replaying the 200 samples from each G1 capture in order as minute-spaced disturbances produced zero trims, with offsets of −5 to +4 ms on Mac and −65 to +66 ms on gremlin. Equal consecutive delays cancel inside the run, but the board retains their phase error until a timely set corrects it. [Mac samples](/Users/jdlien/code/ak820-pro/history/radio-clock-latency-mac-20261207/anchor200.txt:6) · [Gremlin samples](/Users/jdlien/code/ak820-pro/history/radio-clock-latency-gremlin-20261207/anchor200.txt:5)

**Fix:** clear the corroborating sample after a nonzero trim, or rebase it by the **actual applied** period change and re-evaluate its floor. Re-run both ramp directions under the chosen rule because clearing or rebasing changes the tracking lag. Add the fourth row to the host tests. The existing simulation already models the difference between successive delivery errors. [Current simulation](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:453)

**2. Give acquisition and steady tracking separate acceptance criteria.** The third accepted frame includes the offset that authorizes the first trim. It can legitimately report 151 ms. Even with perfect delivery, the 8 ms floor can discard the first ramp window, allowing 36 ms at the third window close. Both ramps eventually track at roughly 14–17 ms in this example. G2 run 1 recorded seven applications and four divider changes. The differences between its ten-minute residuals do not establish an upper bound of 4 ppm/s on the oscillator’s instantaneous movement. [R3 expectations and pass criteria](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:80) · [Run 1 offsets and trim count](/Users/jdlien/code/ak820-pro/history/radio-clock-g2-mac-20261207/README.md:24)

**Fix:** score acquisition through the first full interval under the corrected divider, then score continuously qualified, minute-spaced frames. Report first-after-hold, first-after-wake, and rate-step errors separately. Keep the independent full-date, bounded-RTT read near the **end** of an interval, with the USB setter paused before reconnecting. If ±20 ms must hold through an unannounced 2,500 ppm change, the board can consume that allowance in **8 s**. A 60 s one-way observation interval cannot enforce it. [Run 1 independent read](/Users/jdlien/code/ak820-pro/history/radio-clock-g2-mac-20261207/README.md:40) · [Original G2 measurement requirements](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:275)

**3. Rate-limit small radio corrections to the PCF in this revision.** Off cable, `usb_rate` is false and `pcf_sync_may_start()` returns true regardless of LEDs or recent input. Both accepted set paths request a write, including a zero-offset slew. A healthy, awake keyboard in ordinary use can therefore execute **about 60 STOP/write/release/verify cycles per hour**, plus bracket reads. Deep sleep waits for the slew, reload, pending request **and** running writer. A healthy writer normally finishes between frames, so the expected effect is a delay at sleep entry and repeated bus work. A failing writer can spend additional time pending in backoff. The legacy PCF rate estimator also loses its accumulation at every accepted host set. [Off-USB gate](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc_pcf_sync.h:119) · [Actual USB test](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1635) · [Slew request](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1421) · [Step request](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1477) · [Sleep predicate](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1997)

**Fix:** use a fixed deadline from the last verified write for small radio corrections. Preserve prompt writes for acquisition and large corrections, and flush a deferred correction on sleep entry. Keep a deliberately deferred write distinct from `pending`, which blocks sleep. Simply omitting `pcf_sync_request()` is insufficient because host acceptance marks the PCF stale and `rtc_task()` can immediately request it again. Preserve generation supersession for an in-flight write, STOP recovery, and the existing failure backoff. Test continuous minute frames through the ten-minute deadline and a sleep request just before it. [Host acceptance](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1283) · [Generation and retry bookkeeping](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc_pcf_sync.h:60) · [Automatic re-request](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:2425)

**4. Specify recovery from a seed outside the 10,000 ppm cap.** At a constant +11,000 ppm the model produces **−660 ms every minute indefinitely**. Each frame phase-steps, rejects its rate, clears its record and restarts legacy calibration. This is reachable in principle with the 33,600 fresh-flash seed. Run 1 ended at 32,483. The period clamp bounds the actuator, so accumulated windup is not the problem. The tracker can have no route back into its acquisition range. [Cap](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:46) · [Fresh seed](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/config.h:386) · [Legacy window reset](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1277) · [Measured period](/Users/jdlien/code/ak820-pro/history/radio-clock-g2-mac-20261207/README.md:42)

**Fix:** define a bounded coarse acquisition path using repeated consistent observations or an independent reference. If this revision requires a USB-converged seed, state that prerequisite, verify it before G2, and document radio-only cold-start behavior. Keep the single-sample cap.

## Should-fix

**5. Make the fine-window update one transaction per accepted set.** Publish the proposed period and next evidence exactly once. A valid first window must save evidence even when `np == p`, or the tracker can wait forever for a previous sample. A slew opens immediately. A phase step currently calls `ft_accepted()` twice, with its `clock_gen++` between calls. Preserve the close result across that increment and snapshot the new opening afterward. A wire `STEPPED` frame has no trim eligibility and opens coarse. An ordinary fine frame that returns `RTC_SET_STEPPED` for a large phase correction can still open fine. [Pure propose/publish](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:105) · [Slew acceptance](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1410) · [Two step calls](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1447) · [Wire STEPPED handling](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:549)

Apply these lifecycle rules in the implementation and tests:

- A USB millisecond set opens coarse. A legacy whole-second set and SOF exit drop the window. A legacy set can move the live clock even if its PCF write fails. An internal PCF acquisition steps the clock without opening a host window. Mixed fine/coarse endpoints use the existing coarse rule, including its 300 s minimum. [Legacy drop](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1342) · [SOF exit](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:737) · [Internal acquisition](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1920)
- A failed continuity check must yield **empty next evidence** on the next accepted set. This covers a real sleep even with zero counted seconds, a late wake credit, either wake calendar correction, a legacy discipline snap, and a recovered boot seed. Explicitly invalidate on an external divider change too. Comparing only the two endpoint periods misses a divider that moves away and back during a long hold. [Sleep accounting](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/sleep.c:714) · [Sleep generation](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:2042) · [Wake credit and calendar changes](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:2142) · [Legacy divider change and snap](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:1175) · [Seed recovery](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:2464)
- Refusal, parse rejection, pending, expiry and replacement leave accepted RTC history alone. A successful retry uses target time advanced from its own anchor and opens at **actual application time**. Carry `fine` beside the validated pending copy and pass it explicitly to the set hook. `lockchan_clock_advance()` reconstructs its output field by field, so a bit added only to the parsed struct can disappear. Test both replacement directions, invalid replacement, and link loss between commit and poll. [Advance and retry](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/lockchan_media.c:105) · [Commit, poll and drop](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/lockchan_media.c:150)

**6. Keep the 60 s scheduler policy radio-specific.** Parameterize every use of the cadence and gap in `sent()`, `maybe_sent()`, `reacquired()` and `woke()`. BT constructs the same scheduler and should retain 600/300 s. The existing radio hold test has a concrete stale assumption: it expects a reacquisition after 180 s idle still to be inside `MIN_GAP`. With a 60 s gap, a frame is then due. Test a short release/reacquisition separately. Keep the 30 s retry for definite rejection or lateness, and the possibly-applied gap and taint for unknown delivery. A rejected frame never opened a 30 s RTC window. [Scheduler](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:229) · [Normal cadence](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:322) · [BT construction](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/sender.rs:495) · [Stale test](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1158) · [Radio outcomes](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:791)

Keep the **735 s owner floor**, **3,900 s quarantine**, and **180 s input hold**. A fresh agent on radio alone can spend the entire proposed one-hour G2 run sending `STEPPED`. Start the run after an acknowledged USB set following the first host-clock observation, wait out ownership, and record the flags. During G2, capture every confirmed offset and interval on the host. Normal log suppression and a status file retaining only the latest correction cannot reconstruct that trace. [Quarantine and taint](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:199) · [First observation](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:297) · [Hold](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:575) · [Status update](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:797)

## Notes

- **Transport marking is sound with the pending-copy fix.** Raw81 and lock-LED have distinct commit sites. Give only raw81 `fine=true`, even if lock-LED bytes arrive over the dongle. USB rejects wire bit `0x04`. Link loss cancels pending work, and the poll rechecks ownership. The link-loss macro does not clear an already accepted RTC window. If a real handover can change the host time source, clear fine corroboration there too. [Raw81 commit](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:1094) · [Lock-LED commit](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:575) · [Link loss](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:643) · [USB validation](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:135)
- **45 s leaves enough settling time.** Even a 500 ms slew takes about 25–26 intervals, plus tick alignment and any pending reload. The new nominal starts affecting a slew at the next tick. `reload_pending` can survive the final slew restore for one extra tick. Preserve the acceptance-time opening and test that ordering. At 60 s the 8 ms floor is 133 ppm and one count is about 1.85 ms. At 3,600 s the floor is 2.2 ppm but a count is about 111 ms. With today’s truncation a persistent 20 ppm error can yield 72 ms and zero counts. Treat long holdover and minute tracking separately. Alternating delivery errors can also deny sign agreement indefinitely, so avoid a guarantee of convergence under sustained jitter. [Slew and reload priority](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:606) · [Integer count conversion](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:62)
- **Keep `WRITE_LATE` at 10 ms as a host diagnostic.** Both measured build-to-write maxima fit comfortably below it. Gremlin’s 71.1 ms reservation occurred in a run whose slowest write was 2.2 ms. The check can taint subsequent frames only, so it cannot protect the divider update already made by the late frame. [Mac timing](/Users/jdlien/code/ak820-pro/history/radio-clock-latency-mac-20261207/README.md:14) · [Gremlin timing](/Users/jdlien/code/ak820-pro/history/radio-clock-latency-gremlin-20261207/README.md:16) · [Post-submit check](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:769)
- **Keep the merged-image and board gates.** Compare before/after deltas for verified PCF runs, restarts, bracket failures, UART overruns and stalls. The writer admits at most one transaction per pass, but a bracket can take many passes and a pass using the bus defers display work. For the merged dev image, retain the load-segment check against `0x3F400` and the 128 B heap-gap floor. The quoted 1,516 B is a budget. Final fit, scan timing and board accuracy remain unverified. I ran the models in memory and made no edits or builds. [Writer admission](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:2380) · [PCF counters](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/rtc/rtc.c:2399) · [Build gates](/Users/jdlien/code/ak820-pro/build.sh:224)

**NOT READY for implementation.**
---

## Dispositions

- **Must-fix 1 (a stale pre-trim rate justifies a second trim): taken.** The
  record is rebased by the period's actual change (`left = ppm - done`), so a
  settled clock's record is near zero. Codex's case (81 counts, then a 65 ms
  late frame) is a host test, and the simulation runs both ramp directions:
  worst 32 and 34 ms.
- **Must-fix 2 (separate acceptance criteria): taken.** G2 run 2 scores
  acquisition, steady minute frames, first-after-hold, first-after-wake and
  rate steps apart. Steady passes at ±35 ms (the simulation's worst warm-up),
  not ±20. The independent read is near the end of an interval, the agent
  paused first. The plan says 4 ppm/s is run 1's implication, not a bound.
- **Must-fix 3 (PCF writes every minute off USB): taken, by a different rule
  than proposed.** Codex suggested deferring small corrections' writes to a
  deadline and flushing at sleep entry. Instead, a fine correction under 250
  ms with the PCF verified in the last 10 min doesn't mark the PCF stale and
  requests nothing (`pcf_keep()`). The PCF keeps its own crystal's time since
  that write (58 ppm, 35 ms in 10 min). The correction is the ILRC's error,
  not the PCF's, so the PCF is still a fit reference, and there's nothing
  deferred to flush or to hold sleep. A larger correction, an older write, a
  stale PCF, a writer pending or running (the bracket), or a STOP recovery
  take the usual path.
- **Must-fix 4 (no route back from past the cap): taken.** One over-cap
  window is a measure. Two agreeing ones trim at the cap (10,000 ppm). A cold
  start from the fresh-flash seed 33,600 settles by the fifth frame in the
  simulation.
- **Should-fix 5 (one transaction per set; lifecycle):**
  - The record is saved whether or not the window trims.
  - The step path publishes before its `clock_gen` move and opens after it,
    with the close's record.
  - A wire-STEPPED frame opens coarse.
  - A failed continuity check yields an empty record.
  - `fine` rides in the pending copy, and `lockchan_clock_advance()` carries
    it. Tested through a retry, replacement both ways, an invalid
    replacement and a link loss.
  - The legacy PCF trim's divider change now drops the window explicitly.
- **Should-fix 6 (radio-specific cadence): taken.**
  - `Cadence` is threaded through `sent()`, `maybe_sent()`, `reacquired()`
    and `woke()`, with BT's default unchanged and tested.
  - The stale hold test is rewritten: the 60 s gap is shorter than the 180 s
    hold.
  - Every applied frame is logged, with its interval and STEPPED mark: G2's
    trace.
  - G2 starts after the flash's acknowledged USB set and the owner floor, so
    frames aren't STEPPED.
- **Notes:**
  - Transport marking, the 45 s minimum and `WRITE_LATE` at 10 ms as a
    diagnostic are agreed, and noted in the plan.
  - The count quantum (111 ms an hour of holdover) and the absence of a
    convergence guarantee under sustained alternating jitter are in R3-3.
  - The image and counter gates are in the plan's gates.

---

# Codex's verify of the implementation (firmware 3b093e4c89, the agent uncommitted)

Same model and settings. It ran the C host test, 54 of the agent's clock and
radio tests, and modelled the real `rtc_set_time_ms()` with G1's recorded
samples. Verdict: **NOT READY**. Its text follows, then the dispositions.

---

The merged dev image fits. The blockers are in the tracking evidence, the PCF’s qualification as a phase reference, and the evidence for G2’s ±35 ms gate. I matched both supplied diffs to the reviewed sources, ran the C host test from source in memory, and ran 54 clock and radio tests from the existing Rust test binary. All passed. The counterexamples below exercise cases those tests miss.

## Must-fix

1. **Must-fix 1 is only partly addressed. A residual below the 8 ms floor can still authorize another trim.** The rebase correctly subtracts the period change actually applied, including a clamp. But `rec.ok` then checks only that the remainder is nonzero and has the same sign. I ran the real helper at period 32,500 with three 60 s offsets of **−144, −150, −65 ms**. The second observation applied 78 counts and left 101 ppm, equivalent to **6.06 ms**. The delayed third frame used that sub-floor evidence to apply another **3 counts**. The submitted regression passes because its 8 ppm remainder rounds to zero counts on the next call. Recheck the residual against the 8 ms floor using the interval that produced it, with 64-bit arithmetic. Add this sequence and its sign reversal. [rtc_payload.h:103](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:103) · [Rebase at rtc_payload.h:129](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:129) · [Existing regression:607](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:607)

2. **Must-fix 3 reduces writes in steady tracking, but a failed phase bracket still earns ten minutes of trust.** `PS_VERIFY` stamps `pcf_verified_s` as soon as it reads STOP clear. I exercised that path in `rtc.c`, then let the bracket time out. The result was `pcf_brk_fails=1`, `stale=0`, `pending=0`, and **`pcf_keep(..., 0)` returned true**. A bracket that measures a large phase error also leaves the stamp valid. A subsequent wake can reacquire that phase. The quoted 35 ms is the crystal’s *additional drift* over ten minutes. The initial write error still counts, including any radio delivery error copied into the PCF. Invalidate keep eligibility when a write replaces the reference. Grant it after a current-generation, nonvoid bracket observes an edge within an explicit phase tolerance. A missed bracket can then let the next fine set request a write without adding a sleep-entry flush. [STOP verification at rtc.c:1775](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1775) · [Bracket timeout and measured error at rtc.c:1797](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1797) · [Wake acquisition at rtc.c:1953](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1953)

   The legacy set also stamps `pcf_verified_s` on an I²C write acknowledgement. This board’s clone preserves its old subsecond phase on that write. The 600 s USB-owner guard normally masks the problem until the stamp expires, but the stamp itself certifies something the write did not establish. Clear keep eligibility on a legacy set and preserve its existing calendar-write semantics. [rtc.c:1355](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1355) · [Owner stamp at hid_protocol.c:73](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/hid_protocol.c:73) · [Measured PCF behavior](/Users/jdlien/code/ak820-pro/docs/clock.md:48)

3. **Must-fix 2 separates the scoring categories, but the tracker can fail the revised steady gate under the plan’s own warm-up.** I replayed the recorded Mac delivery samples through the real `rtc_set_time_ms()` and tick callback, with 60 s frames, zero ISR latency, a 250 ms starting phase, and a ten-minute linear ramp beginning after 20 minutes of tracking. Starting at zero-based G1 sample 35 for the +4 ppm/s ramp gave **−40 ms**. Starting at sample 31 for the −4 ppm/s ramp gave **+39 ms**. Both occurred three minutes into the ramp, after acquisition, with no hold, wake, or rate step. These are modeled receipt offsets. The submitted simulation uses a fixed 60 s denominator, treats each phase correction as immediate, and scores `err` while the board reports `off`. Add these replays to the gate and tune against the measured quantity if ±35 ms remains the requirement. [G2 criteria:150](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:150) · [Submitted model:87](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:87) · [RTC tick harness:113](/Users/jdlien/code/ak820-pro/scripts/rtc_slew_test/test.c:113) · [Mac G1 samples:6](/Users/jdlien/code/ak820-pro/history/radio-clock-latency-mac-20261207/anchor200.txt:6)

## Should-fix

- **G2 setup and observability.** The running USB daemon sets every 180 or 300 s, and each attempt refreshes the 735 s owner floor. Waiting 735 s *with the cable in* does not establish the intended starting condition. Record this agent’s acknowledged USB set after its first clock observation, unplug, then count from the **last** possibly delivered USB set. For scoring, the new log correctly records each confirmed offset, wire `STEPPED` mark, and whole seconds since the previous confirmation. It cannot identify the first divider trim, and a pending application can occur between confirmations. Return the cumulative trim count in the dev reply or define an acquisition boundary observable from the trace. Mark pending or lost-reply intervals explicitly. For the independent read, check the full date and RTT as well as the printed offset, which uses seconds of day. [Run instructions:143](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:143) · [USB intervals:27](/Users/jdlien/code/ak820-pro/ak820-agent/src/clock/scheduler.rs:27) · [Owner refresh:533](/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:533) · [Radio log:799](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:799) · [Read calculation:174](/Users/jdlien/code/ak820-pro/ak820-agent/src/clock/transaction.rs:174)

- **Radio-only quarantine restores the minute-by-minute PCF writes.** A fresh agent can send `STEPPED` for 3,900 s. `lcc_set()` passes flags zero on every such frame, so even a zero-offset correction bypasses `pcf_keep()` and queues a write. That is roughly **65 STOP/write/release/verify runs** during continuously qualified use, with no fine acquisition during that time. Preserve the first write after a genuine discontinuity and rate-limit repeated quarantined writes, or use a slower cadence while quarantined. Test a radio-only startup through quarantine expiry. [Quarantine decision:224](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:224) · [Flag mapping at ch582f_ajazz.c:549](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:549) · [Write request at rtc.c:1451](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1451)

- **A fine trim leaves the coarse rule’s last-trim sign stale.** Starting with coarse sign `+1`, I applied a negative fine trim from 32,500 to 32,419. The stored sign remained `+1`. A BT close 600 s later at −1,500 ms therefore added the full 81 counts, although the immediately preceding divider change was negative and the coarse rule calls for 40. Update or clear the coarse sign on an actual fine divider change and cover this handover. [Coarse damping at rtc_payload.h:67](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:67) · [Propose and publish at rtc_payload.h:182](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:182)

## Notes

- **Must-fix 4 is addressed for an in-range divider.** The full-width offset guard precedes negation and multiplication. The signed conversions fit, and two agreeing measurements recover a bad seed at the 10,000 ppm cap. In the real-setter replay from 33,600, the offset was +219 ms five minutes after the opening frame and +7 ms at six minutes. Count cold acquisition from an actual opening frame. One edge case deserves a test: the legacy estimator permits `P_nom` outside 28,000–40,000. From 41,000, clamping directly to 40,000 exceeds the per-update cap. Define that as explicit recovery and discard the prior evidence, or bound recovery separately. [Fine arithmetic:105](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:105) · [Legacy bounds:1169](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1169)

- **The PCF deadline and sleep bookkeeping otherwise hold.** I checked an unsigned seconds-counter wrap: age 599 kept the PCF and age 600 requested the ordinary write path. Kept frames never refresh the stamp. Boot starts unverified. A failed control-register verify or STOP recovery does not award a fresh stamp. Pending, stale, running, and maybe-stopped states exclude keep. `host_sync_gen` still advances, `rtc_cal_valid` resets, and the early return can leave `ps_brk_void` alone because it requires an idle writer. I found no healthy continuous-frame path that suppresses writes indefinitely. Add regression coverage for those states, both ±250 ms boundaries, and sleep immediately before expiry. [Keep and acceptance at rtc.c:1289](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1289) · [STOP recovery:1839](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1839) · [Sleep predicate:2040](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:2040)

- **Should-fixes 5 and 6 are implemented for window lifecycle, transport, and cadence.** The slew opens with the proposed record even on a zero-count trim. The step publishes once, increments `clock_gen`, then opens with the saved record. Its second `ft_accepted()` has equal periods and cannot count a second trim. The internal acquisition opens nothing. Legacy set and SOF exit drop the window, the external PCF divider change now drops it, and failed continuity produces empty evidence. Raw81’s fine mark survives advance, retry, and valid replacement. Invalid replacement preserves the pending copy. Lock-LED stays coarse, and USB rejects `0x04`. Radio uses 60/60 s throughout the scheduler, BT retains 600/300 s, and the rejection retry, unknown-delivery taint, and hold remain in place. [Slew acceptance:1447](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1447) · [Step acceptance:1483](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1483) · [Pending transport:120](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/lockchan_media.c:120) · [Scheduler:263](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:263) · [BT construction:495](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/sender.rs:495)

- **The exact merged dev image passes both size gates.** I verified the archived ELF and binary hashes for clean commit `3b093e4c89`. The heap gap is **256 B**, down from 272 B and **128 B above the floor**. `ft` grew from 28 to 36 B and `lcc` stayed at 36 B. The load image ends at **`0x3F218`**, leaving **488 B** before the settings store. No files were edited and no board was flashed or exercised. On-board accuracy, stalls, UART overruns, and PCF counter deltas remain unmeasured for this review. [Dev manifest:5](/Users/jdlien/code/ak820-pro/ak820pro-builds/out/via-dev-3b093e4c89-20261207-222310.json:5) · [ELF gates:224](/Users/jdlien/code/ak820-pro/build.sh:224)

**NOT READY**
---

## Dispositions of the verify

- **Must-fix 1 (a remainder under the floor authorizes a trim): taken.** The
  rebased record is `ok` only when what's left, over the window that measured
  it, clears the 8 ms floor. The -144, -150, -65 sequence and its reverse are
  host tests.
- **Must-fix 2 (the PCF earns keep too early): taken.**
  - Keep eligibility is granted only where a run's bracket sees the PCF's
    second land within 25 ms of the boundary it aimed at (`!ps_brk_void`, the
    latest generation, not stale).
  - A run's start ends it, the STOP-clear verify grants nothing, a missed
    bracket earns nothing, and a legacy whole-second set ends it.
- **Must-fix 3 (±35 ms fails under the plan's own warm-up): taken.**
  - G2's steady gate is ±50 ms, with the replay's -40 and +39 ms and the
    simulation's 39 ms (worse since must-fix 1's floor) in the plan.
  - The simulation checks 50.
  - A replay through the real setter isn't a repository test yet. The
    `rtc_slew_test` harness builds again and could take it.
- **Should-fix (G2 setup and observability): taken.**
  - The plan counts the owner floor from the cable's removal, and says the
    agent's quarantine already ended by its USB sets.
  - The reply's `[30..31]` carry the board's trim count, and the log line
    prints it.
  - Pending and lost replies already log their own lines.
  - The independent read checks the full date and the RTT.
- **Should-fix (the quarantine restores minute writes): taken.** A
  wire-STEPPED dongle frame passes `RTC_SETF_FRAME_FINE` alone. It trims
  nothing and opens coarse, but the PCF rule applies by size.
- **Should-fix (the coarse sign stale after a fine trim): taken.**
  `rtc_ft_propose()` sets the sign on a fine trim, and the handover (a
  negative fine trim, then a BT close halved) is a host test.
- **Notes:**
  - A period outside 28000-40000 is recovered to the clamp with its evidence
    discarded (tested).
  - `pcf_keep()` has its every state, both 250 ms boundaries, 599/600 s and
    the counter's wrap tested in `scripts/rtc_slew_test` against the real
    `rtc.c`, and through the real setter (kept, BT's written, too large, too
    old, never measured).
  - Both `rtc.c` harnesses had stopped building at the row ISR rewrite. They
    build and pass again with a `matrix.h` stub and the row hold's stubs.
  - Sleep just before the deadline needs no flush: a kept PCF isn't stale and
    nothing is pending.

---

# Codex's second verify (firmware 6fbf808036, the agent uncommitted)

It reproduced both must-fixes in the real writer and setter, and confirmed
the image fits (280 B to spare, heap gap 256 B). Verdict: **NOT READY**. Its
text follows, then the dispositions.

---

The dev image **fits**, and all three requested C harnesses passed. Two PCF paths still allow the board to keep an inaccurate wake reference. I reproduced the bracket failure in the real writer and the discontinuity case in the real setter.

## Must-fix

1. **The bracket can certify an edge outside ±25 ms.** The grant tests the estimated midpoint. In the real `PS_BRACKET` state, reads at +20 and +30 ms around a simulated edge at **+29 ms** produced an estimate of +25 ms and granted keep. Reads at −40 and +70 ms around an edge at **+60 ms** also granted keep. The writer already records the conservative endpoints. Require the previous read’s start and the current read’s end both to fall inside the tolerance before granting ten minutes of eligibility. The midpoint can still drive lead adaptation. [rtc.c:1821](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1821) · [Plan requirement:119](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:119)

2. **A genuine host-clock step can leave the PCF on the old time.** Suppose the board gains 600 ms during a four-minute hold, then the host clock steps forward 600 ms. The agent detects the step and sends `STEPPED`. The setter sees zero offset against the board, although the PCF is now 600 ms behind the host. With a 240-second-old stamp, I confirmed the real setter left `stale=0`, `pending=0`, and permitted sleep after the slew. Wake acquisition can then restore the old PCF time. Preserve one PCF write for a newly detected discontinuity while suppressing repeated writes during quarantine. [Original verify:143](/Users/jdlien/code/ak820-pro/plans/review-codex-radio-clock-r3-2026-12-07.md:143) · [Host step detection:319](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:319) · [Keep decision:1325](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1325) · [Wake acquisition:1965](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1965)

## Should-fix

- **Apply the remainder floor before rounding to whole ppm.** The original −144, −150, −65 ms regression and its reversal pass. A narrower boundary case remains. At period 32,550, successive 60 s offsets of −95 and −102 ms apply 51 counts. The remainder is **7.9937 ms**. Separately truncating the measured and applied rates gives 134 ppm, or **8.04 ms**, so a subsequent −65 ms frame applies another four counts. I reproduced both signs. Compare the residual against 8 ms by cross-multiplying the original offset and actual count change in 64-bit arithmetic. [rtc_payload.h:114](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:114) · [Rebase and floor:134](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:134)
- **Align the G2 simulation with the scored receipt offset.** The revised ±50 ms gate covers the original Mac replays. I reproduced −40 and +39 ms, with extrema of −41 and +43 ms across all 200 starting samples in both ramp directions. The simulation still scores `err`, while the board reports `off`, and skips the injected delivery tails. Replaying gremlin’s recorded 71.1 ms delivery at constant oscillator rate, well after acquisition, produced **−67 and +65 ms** on consecutive confirmed frames. The divider held steady. Specify how those frames count toward the per-platform gate and test the quantity the agent logs. [Simulation:89](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:89) · [G2 gate:180](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:180) · [Gremlin capture:5](/Users/jdlien/code/ak820-pro/history/radio-clock-latency-gremlin-20261207/anchor200.txt:5)
- **Correct the G2 start time and identify unanswered clock attempts.** The 735 s floor runs from the last possibly delivered USB set. Unplugging 200 s later leaves 535 s on that floor. The plan still equates unplug time with set time. Pending and receipt-confirmed lost replies have explicit clock log lines. A submitted clock frame that gets neither reply nor receipt goes through the generic radio failure logger, so the trace can lose which command was outstanding. The independent-read instructions now require the full date and bounded RTT. [Plan:171](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:171) · [Owner floor:251](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:251) · [Unanswered attempt:861](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:861) · [Independent read:192](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:192)

## Notes

- **Writer lifecycle and expiry passed.** Both `pcf_sync_run_start` sites clear eligibility. STOP-clear verification grants none. Voided, stale, timed-out, and clearly out-of-tolerance brackets granted none in my checks. The legacy setter clears eligibility after its `if/else` on all four paths I exercised. The ±250 ms boundaries, 599/600 s cutoff, counter wrap, and sleep immediately before expiry behaved as dispositioned. [Run start:1716](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1716) · [Replan:1741](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1741) · [Legacy set:1368](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1368) · [Boundary tests:220](/Users/jdlien/code/ak820-pro/scripts/rtc_slew_test/test.c:220)
- **Recovery, sign, and flag handling passed.** Out-of-range recovery clamps immediately and discards evidence. An actual negative fine trim publishes the negative sign, and the following opposite BT correction applies 40 counts. `FINE` alone opens coarse, skips the trim proposal, and leaves the normal slew/step decision intact. USB validation rejects `0x04` before the HID handler masks `INTERNAL`. In a healthy 67-frame replay spanning quarantine expiry, the writer ran seven times, and fine windows resumed after expiry. [Recovery:105](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:105) · [Sign handover test:713](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:713) · [Setter flags:1418](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1418) · [USB validation:156](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/hid_protocol.c:156)
- **Reply and confirmed-frame logging passed.** Bytes 30–31 hold the post-set little-endian trim count inside the 32-byte CRC-covered reply. The agent checks the echoed 15-byte clock command. Older clock-capable firmware zero-initializes the reply and writes through byte 29, so the new agent reads zero there. Each confirmed application logs the signed offset, configured latency, wire `STEPPED` mark when present, trim count, and elapsed whole seconds after the first confirmation. [Firmware reply:1105](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:1105) · [Reply CRC:248](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/bluetooth/raw81.c:248) · [Echo check:483](/Users/jdlien/code/ak820-pro/ak820-agent/src/raw81/link.rs:483) · [Log line:811](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:811)
- **Exact image fit confirmed.** A clean archived dev build for `6fbf808036` became available during review. Both hashes matched its manifest. The flash load ends at **`0x3F2E8`**, leaving **280 B** below the settings store. The fixes consumed **208 B** of flash. The heap gap remains **256 B**, against the 128 B floor. [Dev manifest:5](/Users/jdlien/code/ak820-pro/ak820pro-builds/out/via-dev-6fbf808036-20261207-224006.json:5) · [Build gates:224](/Users/jdlien/code/ak820-pro/build.sh:224)

Both supplied diffs matched the reviewed sources. I compiled and ran the C tests in memory because the sandbox denied `/tmp` writes. The media, slew, step-race, and PCF-sync tests passed, as did 101 relevant tests from the existing Rust test binary. I made no repository edits. On-board G2 accuracy and hardware counter deltas remain unmeasured in this review.

**NOT READY**
---

## Dispositions of the second verify

- **Must-fix 1 (the bracket's midpoint inside ±25 ms with its edge
  outside): taken.** Keep eligibility needs the bracket's conservative ends
  inside the tolerance: the previous read's start at or after -25 ms, and
  this read's end at or before +25 ms. The midpoint still drives the lead's
  adaptation.
- **Must-fix 2 (a host step hidden by the board's drift): taken, by
  changing the STEPPED side rather than by detecting a fresh discontinuity on
  the board.**
  - A STEPPED dongle frame passes flags 0 again and always writes the PCF
    (`pcf_keep()` requires `FRAME|FRAME_FINE`).
  - The agent's dongle cadence ends a discontinuity's STEPPED at the first
    confirmed STEPPED frame (`Cadence::one_step`): the dongle's minute
    windows mean that frame's window is the only one spanning it. So one
    write per discontinuity, which also closes the first verify's
    quarantine finding.
  - BT keeps the 3,900 s quarantine.
  - Tested in `clock.rs` (both cadences) and in the radio's minute test (the
    second frame is plain).
- **Should-fix (the floor before rounding): taken.** It's exact in 64-bit:
  the offset times (p+1), less the count change times 1000 times the
  interval, against 8 times (p+1). Codex's -95/-102 case and its reverse are
  host tests.
- **Should-fix (score what the agent logs): taken.** The simulation scores
  the reported offset (worst 40 and 34 ms on the ramps). G2 counts delivery
  outliers apart: past 50 ms, answered on the next frame by the other sign
  and a similar size, with the trim count unmoved.
- **Should-fix (the G2 start; unanswered attempts): taken.** The plan
  counts 735 s from the last USB set, up to 300 s before the unplug. A
  submitted clock frame with no answer logs its own line.

---

# Codex's third verify (firmware 1b3d057908, the agent uncommitted)

The second verify's two firmware must-fixes were confirmed fixed in the real
writer and setter. Verdict: **NOT READY**. Its text follows, then the
dispositions.

---

The two firmware blockers from the second verify are fixed at `1b3d057908`. The remaining blocker is in the agent. A `STEPPED` acknowledgement from one keyboard can authorize a plain frame to another keyboard whose trim window still spans the host-clock step.

## Must-fix

**Scope `stepped_applied` to the keyboard that acknowledged the frame.** `applied(true)` saves the last send time. Releasing the radio link preserves that timestamp, and `host_stepped()` trusts it after reacquisition without checking which keyboard answered. This is reachable with one dongle attached at a time. [clock.rs:239](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:239) · [clock.rs:292](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:292) · [clock.rs:309](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:309) · [radio.rs:664](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:664)

For example, B accepts a marked frame and stays awake. The host clock advances 600 ms while A is attached, and A confirms the marked correction. When B returns 600 s after its own set, the scheduler permits a plain frame. B still has its coarse window from before the step. I exercised that close through the real setter. The +600 ms offset moved the divider **32,500 → 32,484** and incremented the trim count despite zero oscillator drift. A marked return frame would have skipped the proposal. Bind the acknowledgement to a known target, or require a fresh marked confirmation when the agent cannot establish target continuity. [Radio release](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:459) · [Firmware link-loss handling](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/lockchan_media.c:186) · [Setter proposal](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1435)

## Should-fix

- **Distinguish a negative receipt from silence in the new log line.** `attempt.submitted` stays true when the board answers `BadCrc`, `Stale`, or `Busy`. Those paths can log “unanswered … possibly applied” and taint the next frame, which now requests a PCF write. A matching negative receipt establishes that the frame did not run. The clock-specific line is correct for a genuinely unknown outcome. [Write bookkeeping](/Users/jdlien/code/ak820-pro/ak820-agent/src/raw81/link.rs:432) · [Negative receipts](/Users/jdlien/code/ak820-pro/ak820-agent/src/raw81/link.rs:496) · [Failure log and taint](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:868)
- **Make the simulation enforce G2’s delivery-outlier rule.** It now scores the reported `off`. The two ramp runs produced **40 and 34 ms**, and their large delivery pairs were **−75/+65** and **−67/+73 ms**, with zero divider movement. But the test excludes those frames by index and allows up to 15 counts of movement on an injected late frame. It would miss a regression against G2’s requirement that the trim count stay unchanged across the pair. Assert that requirement on both frames and define “similar size” numerically for scoring the board trace. [Simulation:90](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:90) · [G2 rule:201](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:201)
- **Remove the contradictory G2 start instruction.** The plan still says the first frame comes 735 s after unplug, then correctly counts from the last USB set. If the last possibly delivered set was 200 s before unplug, **535 s** of the owner floor remain. Qualification and the radio gap can delay the frame further. The expected-results paragraph also still says 39 ms for the upward ramp. [G2 setup:190](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:190) · [Scheduler floor](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:264) · [Ramp expectation:155](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:155)

## Notes

- **PCF bracket and lifecycle passed.** The real writer denied `[+20,+30]` and `[−40,+70]` ms, granted `[−25,+25]`, and denied brackets with either endpoint 1 ms outside. Voided and stale brackets earned no grant. STOP verification grants none. Both run-start sites clear eligibility, and the legacy setter clears it after its write/request `if/else`. [Bracket grant](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1821) · [Run start](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1720) · [Replan](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1745) · [Legacy clear](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1372)
- **Flags and cadence passed on a continuous connection.** Wire `STEPPED` passes zero. With zero offset and a 240-second-old grant, the real setter marked the PCF stale, queued the write, and opened coarse. `FINE` alone qualifies for neither keep nor fine trim, leaves the ordinary slew/step decision intact, and is rejected on USB before the HID mask. Only a confirmed marked application earns `stepped_applied`. BT keeps its 600/300 s cadence and 3,900 s quarantine. [Flag mapping](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:556) · [Keep predicate](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1331) · [Setter flags](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1422) · [USB validation](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/hid_protocol.c:156) · [Both-cadence test](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:544)
- **Remainder, recovery, and sign passed.** The pinned implementation tests the signed residual using the actual clamped count change. Its offset and interval guards keep the expression below `1.442 × 10¹²` in magnitude, safely inside `int64_t`. I checked 400,000 cases against a 128-bit calculation, both signs of the 7.99 ms regression, and the inclusive 8 ms boundary. Out-of-range recovery discards evidence. An actual fine trim publishes the sign used by the next coarse close. [Pinned arithmetic](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/r3-firmware.diff:395) · [Exact floor](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/r3-firmware.diff:429) · [Sign update](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/r3-firmware.diff:487)
- **Reply compatibility and confirmed-frame logging passed.** Bytes 30–31 carry the post-set little-endian trim count inside the 32-byte CRC. The agent checks the 15-byte command echo. Earlier clock-capable firmware zero-fills those two bytes. The confirmed log records the signed offset, configured latency, wire mark, trim count, and interval since the previous confirmation. [Firmware reply](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:1104) · [Receipt CRC](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/bluetooth/raw81.c:248) · [Echo check](/Users/jdlien/code/ak820-pro/ak820-agent/src/raw81/link.rs:483) · [Confirmed log](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:812)
- **The exact dev image fits with 32 B of flash to spare.** Both archived hashes matched the clean `1b3d057908` manifest. The load image ends at `0x3F3E0`, 32 B below `0x3F400`. The fixes consumed 248 of the previous 280 B. The heap gap is **256 B**, against the 128 B floor. [Dev manifest](/Users/jdlien/code/ak820-pro/ak820pro-builds/out/via-dev-1b3d057908-20261207-225030.json:5) · [Build gates](/Users/jdlien/code/ak820-pro/build.sh:224)

The media, real-RTC slew, real-RTC step-race, and PCF-sync harnesses passed in memory. All 102 selected Rust tests passed from the existing test binary. The firmware worktree advanced to `96f2bf9d6f` during review, so I reran the requested harnesses against the named commit and supplied host-test snapshot. I made no repository edits. Hardware G2 accuracy and counter deltas remain unmeasured.

**NOT READY**
---

## Dispositions of the third verify

- **Must-fix (a STEPPED confirmation from one keyboard authorizing a plain
  frame to another): taken.** `ClockSched::revoked()` forgets
  `stepped_applied`, so after a release, within a discontinuity's
  quarantine, the next acquisition marks one frame STEPPED again. It's
  tested in `one_step_ends_a_discontinuitys_stepped_at_its_first_confirmed_frame`.
- **Should-fix (a negative receipt logged as possibly applied): taken.**
  BadCrc, Stale and Busy leave the frame due, untainted and unlogged as
  unanswered. The fake board gained `nak_clocks`.
  `a_negative_receipt_leaves_the_clock_due_and_untainted` fails on the old
  code. The unanswered line is asserted in the drop test.
- **Should-fix (the simulation and G2's outlier rule): taken.** The
  simulation asserts that the period doesn't move at a late frame or at the
  frame after it. The plan defines "similar size" as the other sign, at
  least half the size.
- **Should-fix (the plan's start and the 39 ms): taken.**
- **Also since 1b3d057908: 96f2bf9d6f.** The exact floor left the merged dev
  image 32 B below the settings store, so the fine rule is now 32-bit but for
  the floor's one product. Offsets are bounded at 2,000 s, far past any fine
  rate. The same tests pass, clean under UBSan and ASan, with the bound
  tested. The image is 364 B below the store, heap gap 256 B.

---

# Codex's fourth verify (firmware 96f2bf9d6f, the agent uncommitted)

The first run was cut off by the model provider's content filter ("flagged
for possible cybersecurity risk", a false positive on the prompt's
"int32 overflow" wording) after its harnesses had passed. It was rerun with
"stays within the int32 range". Verdict: **NOT READY**. Its text follows,
then the dispositions.

---

## Must-fix

1. **The 32-bit rewrite overflows on an allowed `prev.ppm`.** With `p=32500`, `interval_s=60`, `off_ms=150`, and `prev={.ok=true, .ppm=INT32_MIN}`, the measured rate is −2,500 ppm. The signs agree, so the function evaluates `-prev.ppm`. UBSan reports signed overflow at line 122. The earlier 64-bit function returns period **32,419** and record **`{.ok=false, .ppm=-8}`**. The tracker’s own records cannot reach `INT32_MIN`, but the requested input domain includes it. After the sign check, select the signed minimum for two positive rates and the signed maximum for two negative rates. Add this case as a regression. [rtc_payload.h:119](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:119) · [Overflow at rtc_payload.h:122](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:122)

2. **An acknowledgement from keyboard A can still authorize a plain frame to keyboard B.** Clearing `stepped_applied` fixes the explicit radio-release case. Two paths remain. First, the radio opens the dongle on every tick. If dongles are exchanged between ticks, both opens can succeed. macOS replaces the device when its registry ID changes, while `Radio` retains its qualified link and A’s acknowledgement. Second, even after an observed release, an acknowledged **USB** set to A independently ends the quarantine for B. The 735 s owner floor can expire while B’s pre-step trim window is still valid. Scope both acknowledgements to the target, or require a marked frame when target continuity is unknown. [Radio open and release:604](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:604) · [macOS device replacement:387](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/device.rs:387) · [Quarantine decision:239](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:239) · [USB acknowledgement:546](/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:546)

   I traced those paths in the agent and reproduced their consequence through the real firmware setter. With zero oscillator drift and a +600 ms host step, a plain return frame moved B’s divider **32,500 → 32,484** after 600 s, and **32,500 → 32,490** after 900 s. A marked frame kept it at **32,500** with zero trims in both runs. [Wire flag mapping:556](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/bluetooth/ch582f_ajazz.c:556) · [Setter proposal:1435](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc.c:1435)

## Should-fix

- **Assert when the negative-receipt retry is due.** `BadCrc`, `Stale`, and `Busy` now avoid the possibly-applied gap, taint, and “unanswered” log. The fake exercises both CRC refusals, and the drop test checks genuine silence. The new negative-receipt test waits 40 three-second ticks before checking the next frame, so an accidental 60-second gap alone would pass. Assert the due time immediately after the second refusal. [Failure handling:871](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:871) · [Negative-receipt test:1274](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1274) · [Drop test:1301](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1301)
- **Apply the numerical G2 outlier rule in the simulation.** The new assertion catches divider movement on either frame. I measured **−75/+65 ms** and **−67/+73 ms**, with zero movement across both pairs. The steady-error check still exempts frames by index, so a future same-sign pair exceeding 50 ms could escape scoring. Exempt a pair only when its observed offsets also satisfy the plan’s opposite-sign and half-size conditions. [Simulation:94](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:94) · [G2 rule:202](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:202)

## Note

- **The remaining arithmetic checks passed.** `|-off × 1000| ≤ 2,000,000,000`, `|ppm| ≤ 44,444,444`, the capped period product is at most 400,010,000 in magnitude, and the actual divider change is at most 400 counts. The `done` numerator therefore fits within ±400,000,000. All three divisors are positive and signed, so negative quotients truncate toward zero as in the earlier version. `ppm - done` fits, and the exact `left_x` expression is bounded by 81,442,000,000 in `int64_t`. Across **1,040,362** boundary and randomized cases where both versions accept the offset and the new arithmetic is defined, the period and both record fields matched. [Rate calculation:119](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:119) · [Trim and exact remainder:130](/private/tmp/claude-501/-Users-jdlien-code-ak820-pro/ae231e7d-be57-4a63-8869-e3b131136e11/scratchpad/fw-rc/keyboards/a_jazz/ak820pro/rtc/rtc_payload.h:130)
- Both supplied diffs matched the reviewed sources. The media, real-RTC slew, and step-race harnesses passed in memory, as did **103** relevant tests from the existing Rust test binary. The plan now counts the owner floor from the last possibly delivered USB set and reports the measured simulation maxima of **40/34 ms**. The archived dev image hashes matched, with **364 B** of flash headroom and a **256 B** heap gap. Hardware G2 remains unmeasured. I made no repository edits. [Ramp figures:155](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:155) · [G2 start:192](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:192) · [Dev manifest:5](/Users/jdlien/code/ak820-pro/ak820pro-builds/out/via-dev-96f2bf9d6f-20261207-225201.json:5)

**NOT READY**
---

## Dispositions of the fourth verify

- **Must-fix 1 (`-prev.ppm` at INT32_MIN): taken.** The smaller rate is the
  lesser of two positives or the greater of two negatives, with no
  negation. INT32_MIN and INT32_MAX records are host tests, clean under
  UBSan.
- **Must-fix 2 (a confirmation from keyboard A authorizing B): taken.**
  - `stepped_applied` keeps its target: the radio's acquisition count and
    the link's session count (`ClockSched::set_target`, set before each
    frame). A swapped dongle's keyboard answers Stale, and its new session is
    a new target.
  - For `one_step`, a USB set no longer ends the discontinuity.
  - Tested: another target marks again, a USB set doesn't end it, and the
    first target still holds.
- **Should-fix (the negative receipt's due time): taken.** The test asserts
  the frame is due at once after the second refusal.
- **Should-fix (the simulation's outlier rule): taken.** It scores the
  offsets after the run, exempting a pair only when the plan's rule holds
  (past 50 ms, the other sign, at least half the size). The period must not
  move across an exempt pair, and each ramp run has at least one such pair.

---

# Codex's fifth verify (main 59dedda, firmware db2499171c)

The firmware's fixes passed: the negation-free rate at INT32_MIN and
INT32_MAX under UBSan, and every harness. Its findings are in the agent, and
only for several keyboards on one host. Verdict: **NOT READY**. Its text
follows, then the dispositions. White was flashed with db2499171c on JD's
advance go before this verify returned: none of its findings is in the
firmware.

---

The fourth verify’s target-scoping blocker remains at `59dedda` and `db2499171c`. The signed-rate fix and the negative-receipt due-time assertion passed.

### Must-fix

1. **A dongle swap can preserve the old keyboard’s `STEPPED` acknowledgement.** `clock_step` sets the target before building the frame, but both parts of that target are host counters. macOS can open a replacement dongle between ticks while `Radio` retains its qualified link and both counters. The disposition assumes keyboard B will answer `Stale`. At `db2499171c`, `bluetooth/raw81.c:170` checks sequence freshness only for a live session, and `bluetooth/ch582f_ajazz.c:909` sets its lifetime to one second. An idle B can accept the first request immediately. I verified the consequence through the pinned RTC setter. With B’s coarse window open for 600 s and a +600 ms host step, a plain frame moved its divider from **32,500 to 32,484**. A marked frame kept it at **32,500**. Bind the acknowledgement to observed device identity, or require a marked frame when continuity is uncertain. Add a swap test in which both opens succeed. [radio.rs:608](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:608) · [radio.rs:750](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:750) · [macOS device.rs:387](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/device.rs:387) · [receiver idle test:341](/Users/jdlien/code/ak820-pro/scripts/raw81_test.py:341)

2. **A different keyboard can also clear the guard after a late or unanswered write.** `taint_next` saves only a timestamp, and any confirmed marked frame clears it. Even with correctly distinguished targets, B can receive a late write, A can acknowledge the marked retry, and B can then receive a plain frame while its affected trim window is still open. This path applies once the host-step quarantine has expired. The guard needs to survive until the affected keyboard confirms a marked frame or its window expires. [clock.rs:246](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:246) · [clock.rs:297](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:297) · [clock.rs:305](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:305)

### Should-fix

- **Align the simulation and G2 outlier rules.** The simulation now scores observed offsets and checks divider movement on both frames. Its magnitude test also imposes an upper bound of twice the first offset. For example, `−60/+125 ms` with zero trims qualifies under the written G2 rule but fails the simulation rule. The current ramp pairs were `−75/+65` and `−67/+73 ms`, with zero divider movement across either pair. [lockchan_media_test.c:108](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:108) · [RADIO-CLOCK-PLAN.md:209](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:209)
- **Correct the G2 startup expectation.** `one_step` correctly ignores `usb_set`. Within 3,900 s of a discontinuity, the first radio frame for a target without a marked confirmation still carries `STEPPED`, even after the 735 s USB owner floor expires. The G2 instructions still predict plain frames from USB acknowledgements alone. [clock.rs:251](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:251) · [RADIO-CLOCK-PLAN.md:195](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:195)

### Note

- At `db2499171c`, `rtc/rtc_payload.h:125` selects the smaller magnitude by signed comparison without negating either rate. Both `INT32_MIN` and `INT32_MAX` regressions passed with undefined-behavior trapping enabled. The negative-receipt test checks `due <= now` immediately after the second CRC refusal. [lockchan_media_test.c:685](/Users/jdlien/code/ak820-pro/scripts/lockchan_media_test.c:685) · [radio.rs:1289](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1289)
- The media, RTC slew, RTC step-race, and PCF-sync harnesses passed from the pinned Git sources. All 103 selected Rust tests passed from the existing test binary. Hardware G2 was not run. No repository edits were made.

**NOT READY**
---

## Dispositions of the fifth verify

- **Must-fix 1 (a dongle swap keeps the old keyboard's acknowledgement):
  deferred to `plans/BACKLOG.md`** ("The clock over the 2.4G dongle", left
  open).
  - It needs two keyboards' dongles swapped between two ticks on one host,
    with both opens succeeding, and an idle board accepting the old session.
  - The cost is one trim of about the host step over the window, which the
    fine rule corrects within a few minutes.
  - The fix (the dongle's device identity through `Wire`) touches both
    platforms' device code, Warren's included. No one here runs two
    keyboards on one host.
- **Must-fix 2 (another keyboard's confirmation clearing a taint): taken.**
  The taint keeps its target, and only that target's confirmed STEPPED frame
  clears it. Tested.
- **Should-fix (the simulation's and G2's outlier rules): taken.** The plan
  says "within a factor of two", which is the simulation's rule.
- **Should-fix (the G2 startup expectation): taken.** The plan says each new
  radio session's first frame carries STEPPED until 3,900 s after the
  agent's start, then plain.
