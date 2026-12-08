# Codex review: no owner floor on the dongle (2026-12-08)

The change: the dongle's first clock frame after an acquisition goes at
qualification, not 735 s after the last USB set (`Cadence::owner_floor`,
false for `radio::CADENCE`). Warren saw black reset when the cable came out,
its clock back from the clock chip's whole seconds at -1211 ms, and the
floor holding the correcting frame for 11 minutes. At the dongle's minute
cadence a refusal costs a minute.

Reviewer: codex (gpt-6.2-astra, xhigh, read-only). Verdict: NOT READY.

## The review

**Must-fix**

- A slow, explicitly refused write can overwrite another keyboard’s taint. If A has an unresolved late write, a refusal from B taking over 10 ms replaces A’s taint with B’s. B’s next confirmed STEPPED frame then clears it. Once the host-step quarantine has expired, A can receive a plain frame and trim across the suspect write. Even on one keyboard, a slow refusal can cause an unnecessary PCF write. Skip the late-write taint for `Refused` and keep the wall-clock continuity check. [Post-submit checks](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:797) · [Call after refusal](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:858) · [Taint replacement and clearing](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:309)

**Should-fix**

- Correct the refusal log and G2 instructions. Firmware guards a USB **set for 600 board seconds** and a **read for 10 seconds**. Cable mode and a disconnected module also qualify. G2 still says a USB acknowledgement clears STEPPED, and the radio method still documents the removed floor. See firmware `ch582f_ajazz.c:533–546`. [Log](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:847) · [G2](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:203) · [Radio method](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:171)
- The new test proves immediate qualification, one refusal log, and “after 2 refused.” Its 63-second batches permit an early retry. Assert the deadline immediately after refusal and check the STEPPED bit through the first application. The separate “clock-only” test advances 60 seconds, past the 30-second media keepalive, and checks only the clock count. [Refusal test](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1236) · [Clock-only assertion](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1187) · [Keepalive](/Users/jdlien/code/ak820-pro/ak820-agent/src/media.rs:35)

**Note**

- `sched.sent` itself is correct. It records the attempt and schedules the ordinary 60-second retry. Reacquisition preserves the minimum gap, the idle hold still gates the write, and `maybe_sent` handles uncertain delivery separately. Status records a correction only on application. Windows uses the shared scheduler, and Bluetooth retains its floor. Refusal counts reset on reacquisition, so a hold can discard the count before an application logs it. [Scheduler](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:388) · [Reacquisition](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:195) · [Hold](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:765) · [Outcomes](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:817) · [Windows](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/mod.rs:104) · [Bluetooth default](/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:69)
- Firmware refusal returns before `lcc_set`. It increments diagnostics and can replace and drop an older pending frame. It neither opens nor closes a trim window, touches the PCF, nor refreshes ownership. I reviewed the repository diff and the in-repository Git object for `fw-rc` HEAD `b4e2960b4f`. Evidence is in `lockchan_media.c:128–138,158–163`, `hid_protocol.c:129–152`, and `rtc/rtc.c:1457–1468`. **158 relevant tests passed** from the existing binary.

**NOT READY**
## Dispositions

- **Must-fix, the taint: fixed.** The late-write taint applies only where
  the board may have run the frame: not after `Refused`, `Rejected` or
  `Late`, each of which says it didn't. The continuity check still runs
  after every result.
- **The refusal's log: fixed** to the firmware's rule
  (`lcc_owned_elsewhere`): a USB set within 600 s or a read within 10 s,
  the cable mode, or the module not connected.
- **G2's STEPPED: fixed.** The plan now says a USB set doesn't end the
  dongle's STEPPED (`one_step`); a session's first frame within 3,900 s of
  the agent's start carries it until the board confirms one.
- **`usb_synced`'s doc: fixed** (the floor only for a cadence that keeps it).
- **The tests: fixed.** The refusal test asserts the retry's due time right
  after the refusal (a minute, no sooner) and the STEPPED byte through the
  refusals and the applied frame (1, 1, 1, then 0). The older "clock-only"
  test's keepalive goes with its clock (a minute is two 30 s keepalives),
  so its message now says so, and a new test puts the clock alone on a tick
  with no media due (after a frame twice refused by CRC, due at once).
- **Note, the refusal count reset by a hold's reacquisition: left.** A new
  acquisition starts a new count; the first refusal of each is logged.

Checks: 635 agent tests; `cargo check` for Windows.

## Verify 1

**Must-fix** — None. The `ran` flag correctly skips late-write taint for `Refused`, `Rejected`, and `Late`. Wall-clock continuity is still checked for all three. [radio.rs:803](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:803) · [radio.rs:865](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:865)

**Should-fix** — The refusal fake delays the reply by 20 ms while the write completes immediately, so the original slow-refusal regression would still pass. Exercise a write over 10 ms with another target’s taint outstanding. The fake clock also permits an exact 60-second retry assertion; the current check accepts 59.x seconds. [fake.rs:152](/Users/jdlien/code/ak820-pro/ak820-agent/src/raw81/fake.rs:152) · [radio.rs:1267](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1267)

**Note** — The refusal log matches firmware, `usb_synced` describes the floor correctly, and G2 now describes STEPPED correctly. G2’s 600-second window is measured in **board seconds** and can last longer through sleep. Resetting the refusal count on reacquisition is sound because it affects only logging. [radio.rs:853](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:853) · [radio.rs:171](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:171) · [G2:204](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:204) · [radio.rs:201](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:201)

The tests verify a clock-only tick and STEPPED bytes `1, 1, 1, 0` across two refusals, application, and the next frame. **196 relevant tests passed** from the existing binary. [radio.rs:1252](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1252) · [radio.rs:1281](/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:1281)

**READY**
### Dispositions

- **The slow refusal's test: fixed.** The fake can make a clock write take
  15 ms (`slow_clock_writes`, past `WRITE_LATE`). A new test sends a slow
  refused frame, then a slow applied one: the first taints nothing (the
  next frame plain), the second taints the next (STEPPED). With the `ran`
  flag forced true, the test fails, as it should.
- **The retry's due time: fixed**, asserted exactly (a minute).
- **G2's window in board seconds: noted.** The plan's "up to 600 s" is the
  board's count, longer through a sleep; the probe finds the end either way.

READY. 636 agent tests.
