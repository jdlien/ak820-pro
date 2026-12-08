# Codex's review of F1, firmware updates (2026-12-08)

The code of F1 of [`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md):
`ak820-agent/src/firmware/` (`keymap`, `lighting`, `profiles`, `backup`,
`feed`, `txn`, `pipeline`, `via_rw`), the parity test
`tests/profiles_parity.rs` with `scripts/gen_profiles_corpus.py`, and the Mac
CLI's `ak820 firmware backup|restore|show|import`. Reviewed by codex
(gpt-6.2-astra, xhigh, read-only) in a review and seven verifies; **READY for
F1 on code at `632eed0`**, its last two should-fixes done after. The
hardware half of F1's gate, the cross-restore with the Python tools on
white, is owed.

Every round was read against the code, and every finding taken; none was
disputed. What each round found, and what changed:

## The review (NOT READY)

Nine must-fixes:

1. The board lock dropped at the handoff; other board clients ignored it.
2. Power and the board's identity weren't positive at the handoff; the
   backup's handle wasn't tied to the identified board.
3. The Cancel/authorize decision file was visible empty before its write.
4. Recovery took any journal error for a never-journaled claim.
5. An unknown build passed on the previous release's assets alone.
6. Publishing a backup could delete a sibling `<dir>.partial`; a missing
   `profiles.json` read as a firmware before profiles.
7. A failure after the live settings landed let the lighting be written
   over them.
8. A write cancelled before it left could be matched by another client's
   reply; "unhandled" anywhere in a snapshot meant no profiles.
9. The gate's tests didn't prove their reasons or that earlier backups were
   untouched.

And should-fixes: image geometry and the target's layers and macro room
before the jump; the snapshot's side consistency; Python imports; feed
parsing (base64 pad bits, loose tags).

Fixed in `323abbd` and `b4ea1c1`.

## Verifies 1 to 7

| Verify | Found (must-fix unless said) | Fixed in |
|---|---|---|
| 1 | Recovery cleared an ID despite a decision or an attempt beside a lost journal; a profiles probe could drop the profiles after a handled geometry; a lost apply reply let the lighting follow; the request inbox counted as a transaction | `9d12796` |
| 2 | Board opens checked the lock and dropped it before their I/O; recovery's table rejected real crash states and accepted impossible ones; a flush failure after an acknowledged apply let the lighting follow; a mixed-provenance set passed the port exception; a same-ID arrival got Busy | `26e9c99` |
| 3 | An untried lock let opens through; a Cancel during the wait then a refusal left a permanent blocker; a write error after submission read as "not applied"; replays straddled publications | `eed7dfa`, `edbd93a` |
| 4 | The agent's stop and the app's Cancel could both win (fixed by a third decision word, `stopped`); a Mac completion timeout read as definite; the reader's reservation dropped too early; a FIFO could stall the lock's open | `f298ad9` |
| 5 | A failure beside a Cancel cleared; a missing journal beside the agent's stop cleared; a FIFO for a journal could stall the CLI | `c3057a7` |
| 6 | A stop published at `backed-up` (unreachable) cleared; a vanished decision or a stray marker beside a readable journal cleared; the temporary journal could be written through a link | `632eed0` |
| 7 | **None. READY.** Should-fixes: retry only the publication race; an untried lock with anything listed is presence | after `632eed0` |

## What F1 settles, and what F2 owes

In the plan, "Settled in F1's review": the board lock on the Mac (an
exclusive holder for updates, backups and restores; a share for every other
USB open, for its handle's life; a waiting writer's reservation), recovery's
table, and the list F2 owes (the post-flash token check, the cross-account
marker, writer evidence, the flasher's own hash check, the real hardware,
one exclusive guard from recovery to the handoff).
