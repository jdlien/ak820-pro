# G2 on the Mac, run 2: the dongle clock with minute frames (2026-12-08)

`plans/RADIO-CLOCK-PLAN.md`, G2, revision 3 (frames every 60 s while
qualified). **The Always-on half passed.** Every steady frame was within
±18 ms, and both holds were corrected by one frame. The cable read was within
12.5 ms. **Owed:** the Balanced half, through a deep sleep and its wake.

## Setup

- White on `clock-tracking` (dev, token `0x6536cbc3`), on Always on.
- The slider on 2.4G, the dongle on Buzz, the cable out until 18:49:09.
- AK820 Agent 0.6.0's job sent the frames, with the Mac's latency constant
  (+6 ms, G1).
- JD used the keyboard from about 14:50. He was away from 15:48 (the radio
  held at 15:48:35, 181 s after the last input) until 18:47.
- `agent-log-radio.txt`: the agent log's clock lines for the run (the state
  changes, every frame, the USB syncs after it), without the song titles.

"Off by" is the board's error before each set. It is target minus board, so
a negative number means the board was ahead (fast).

## Scored

- **Acquisition.** 6 refusals while the board's USB owner window ran
  (14:51:43 on). The first frame was applied at 14:57:44, STEPPED, -1085 ms.
  Then -171, -165 and -170 ms a minute with no trim yet, the board about
  2.8 thousandths fast. The first trim came at 15:00:44, and the first full
  interval after it read +4 ms (15:01:44).
- **Steady minute frames.** 45, from 15:01:44 to 15:48:04: from -8 to +18 ms,
  mean +4.7, none past 20. The trim count rose from 1 to 9 over those 47
  minutes, one trim every few minutes, with no step in the error.
- **Delivery outliers.** None. No frame was off by more than 50 ms outside a
  hold.
- **The first after a hold:**

  | Hold | Gap | First frame | The next |
  |---|---|---|---|
  | 15:04:24 to 15:05:59 | 135 s | +18 ms | +0 ms |
  | 15:48:35 to 18:47:36 | 10,772 s | -998 ms | -33 ms |

  Both were corrected by one frame. The 3 h hold's -998 ms is 93 ppm fast,
  with the trim unchanged. Its next frame, -33 ms, is the largest steady
  error after a hold. It is within ±50 ms, though about 550 ppm for that
  one minute: the board warming as JD resumed, perhaps.
- **The cable read.** The agent's own sync at 18:49:09, when the cable went
  in, 32 s after the last frame: the board 12.5 ms behind, RTT 2.8 ms.
  `ak820 clock --raw --anyway` agreed 12 s later (-12.5 ms board minus host,
  RTT 3.5 ms). The plan had the agent paused before the cable went in. It was
  paused 5 s after, so the agent's sync made the reading.
- **The board's counters** (`scripts/lockchan_clock_counters.py`, at
  18:49): 52 applied, 6 refused, 0 rejected, 0 retried, 0 dropped. 9 rate
  trims, the last period 32435 (nominal 32514).
- **Health.** No stall of 25 ms or more (the agent's 18:49:09 sample).

## Open

- **-998 ms is close to a whole second.** At 93 ppm, the drift explains it.
  A dropped second would mean the board was really 2 ms ahead. This run
  can't tell them apart. A second long hold that lands far from a whole
  second would settle it.
- **On the cable after the run**, the board went from 12.5 ms behind
  (18:49:09) to 106 ms ahead (18:54:43). F1's cross-restore ran in between
  (`history/firmware-f1-crossrestore-20261208/`), so the cause may be the
  restores' writes or the change from the frame trim to USB's discipline.
- **The Balanced half**: a deep sleep and its wake, the cable out.
