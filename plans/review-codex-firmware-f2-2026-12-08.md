# Codex's review of F2, firmware updates (2026-12-08)

The code of F2 of [`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md), and
F3's first pieces in the app: `ak820-agent/src/firmware/` (`evidence`,
`finish`, `restore`, `pipeline`'s F2 parts), the Mac's `fw_hw` and
`fw_agent`, `ak820 firmware update|status|cancel|resume|check-feed`, the
app's `Firmware.swift`, and our flasher fork (`jdlien/SonixFlasherC`,
`ak820pro`). Reviewed by codex (gpt-6.2-astra, xhigh, read-only).

## The review (NOT READY at `7ceb734`)

Twelve must-fixes, all taken in `425570f` (the fork's in `fa5e9a4`, pinned
by `5d5ee9f`):

| | Finding | The fix |
|---|---|---|
| 1 | A retry took its digest from the journal; recovery skipped the feed; a journal could point the restore at another set | The digest and length from the kept signed feed, checked again with the key and against the journal; the restore takes only this update's own set, from this keyboard |
| 2 | The fork dropped `--location` outside its checked mode, and `--length` alone took the old path | Every option checked on its own |
| 3 | A second bootloader, or one replaced at the same port, could inherit the authorization | The update-mode device's registry entry ID recorded when seen, checked at the decision and before a retry; the fork opens once, and never beside another |
| 4 | A result could pass without its `writer.json`, or with a mismatched one | Evidence pairs (one process, this image, this device); a result for another image holds; a resume past the flash re-judges it |
| 5 | Attempt 2 erasing nothing hid attempt 1's erase | An erase by any attempt holds |
| 6 | The jump went out on a reserve or an unknown supply; a failed refresh kept an older good reading | Power admitted before every jump; the newest reading stands, unreadable too; the busy retry honours the deadline |
| 7 | No cross-account marker | `firmware-<uid>.active` beside the board lock, from the claim to the end; another account's update, backup and restore refuse |
| 8 | A late keyboard or writer stranded the update; recovery gave up after one lock timeout; `--reboot-only` had no caller | Holds record their phase and `ak820 firmware retry ID` finishes from the evidence (and Restore Again); recovery retried until it runs; an unerased keyboard this update left in update mode is sent back |
| 9 | The app's `staged/` read as a transaction and blocked every update | Staging outside the namespace, `staged` reserved; pre-claim refusals answered in `requests/<id>.refused` |
| 10 | Requests during an update ran after it; a replay opened the keyboard first | Answered busy; a replay answered from its record before anything opens |
| 11 | The guard dropped before the handles; the lock lights went on | The pipeline borrows the caller's guard, declared before every handle; the lock lights pause |
| 12 | The app could restart the agent, or Sparkle install, mid-update | Guarded at the operations themselves; Sparkle postpones; the agent is active from its first heartbeat |

Should-fixes, taken: liveness is alive, dead (gone, a zombie, another
process under the PID) or unknown; the fork's transfers and results exact;
an empty-macro restore also clears a validity byte left set.

## Verifies

**First (NOT READY at `425570f`):** eleven must-fixes and three
should-fixes, all taken in `61f07bd` (the fork's `9a51f43`):

1. The flasher's open bound to the authorized device: the fork checks the
   update mode's registry entry ID just before and after its open.
2. Evidence judged affirmatively; earlier attempts must each be retryable;
   the reaped exit recorded and compared.
3. The owner's retry checked under the lock as recovery judges it.
4. The fork's result and exit always agree.
5. The live authorization passed to finishing; recovery re-runs the feed's
   selection; the backup set checked before a retry.
6. A keyboard sent back only on proof from the record; cleanup a crash cut
   short finished at recovery.
7. The account's marker named for its transaction, checked under the lock,
   its temporary created exclusively and without following links.
8. The deadline checked before every jump.
9. A refusal's answer published before the request goes.
10. The lock lights quiet (up to 5 s) before an update takes the board.
11. The app's one busy test for every operation that could interrupt an
    update; no quitting mid-update (Sparkle installs at quit).

**Second (NOT READY at `61f07bd`):** ten must-fixes and four should-fixes,
all taken (the fork's `3dc0ab0` and `f80b640`, `ak820pro.3`):

| | Finding | The fix |
|---|---|---|
| 1 | A retry could be given a replacement's registry ID from a reread journal; a different update mode at the port during the manual wait | `writer.json` names its `--registry-id`, and every attempt must name the journal's device; the live handoff keeps the authorization (image and device) in memory, and finishing checks the journal against it; update mode must follow the keyboard's leaving USB within 10 s |
| 2 | Any exit 1 without an OK checksum allowed a second erase (a host failure at the open, or an impossible result) | The fork's protocol, stage by stage: a second erase only after the board's own failure once the erase began (the erase, the programming, the verify); a failure before the erase is untouched and never retried; anything else holds; at most two attempts, in recovery too |
| 3 | A writer killed by a signal after its success file could be restored before its exit was seen | The live caller waits for the exit it reaped (a short grace after the writer's gone), and it must agree; an unreadable record holds; `writer.json`'s directory sync is mandatory again |
| 4 | Send-back read the bare phase (a contradicted `cancelled` beside an attempt); the Firmware row could say "unplug" while a surviving writer ran | Send-back only for an ended update recovery accepts, every attempt untouched; the row says "keep it plugged in" while anything is in flight on disk |
| 5 | A shortened keymap passed until the restore, after the erase | `backup::restorable` (the restore's own shape checks, the profiles' records, regular files) read back from disk at the decision and before a retry |
| 6 | An unreadable journal lost its marker; the owner's retry reopened before marking | The marker cleared only for an ended update recovery accepts, or one that's gone; marked before any resumed board I/O and before the owner's retry reopens |
| 7 | An answered request could still run; a request in a worker's last moment; Cancel before the claim failed silently | An answered request never runs; a busy sweep at the worker's end; `ak820 firmware cancel` before the claim makes the directory with the Cancel in it (the claim's exclusive mkdir settles the race), and the app says a Cancel that didn't take |
| 8 | Cancel during the power read, and the BUSY minute's last jump | Cancellation and the deadline checked again after the power read; no jump once the BUSY minute is spent; a Cancel after a sent jump waits for update mode so its device is recorded and sent back |
| 9 | A live agent with a stale heartbeat opened the app's guard; Move to Applications unguarded | The guard by the agent's PID and path, not its heartbeat; Move to Applications guarded |
| 10 | S1 part two used a real flash | The fork's `--test-writer`, started by the agent as a flash's writer is, behind a developer's switch file (`history/firmware-s1-launchd-20261208/`) |

Should-fixes: the lock lights' quiet test covers the clock frame
(`sending clock`); `firmware resume` reports a restore that failed in its
own run; Try Again and Restore Again stay reachable after a relaunch (the
row's Finish, the sheet's reattachment, the retry followed until answered);
the update-mode words use the verified feed's history; the fork's default
(hidapi) build compiles again.

**Third (NOT READY at `6720dd3`):** ten must-fixes and four should-fixes,
all taken (the fork's `b954566`, `ak820pro.4`):

| | Finding | The fix |
|---|---|---|
| 1 | The 10 s continuity checked only on polls that found no update mode | Checked on the poll that finds it too: a wait that stalled past the gap refuses what it finds, with the cold exit said |
| 2 | A lost USB transfer at the erase read as the board's failure | The fork's result names its cause, `board` (the bootloader answered no) or `transport` (a transfer that didn't complete), reset at each stage; a second erase only on `board`; a lost transfer after the erase began holds |
| 3 | A Try Again in the same agent accepted an exit its reaper couldn't record | The reaped exit held in the agent's memory too (`Reaped`), and every judgement compares it |
| 4 | The cold exit said for a held board, or during another account's flash | Said only for a keyboard no update claims: none in flight, held, failed in its restore, unreadable beside an attempt, nor another account's marker |
| 5 | A same-length damaged profile record passed the pre-erase check | `profiles::preflight`, the restore's offline checks (format and length, the live record, every occupied record's crc, the count) |
| 6 | A never-journaled claim kept its marker forever; a failed look read as absence | `txn::settled` (finished, or a marked never-journaled claim) clears it; absence only by an explicit NotFound; a Cancel that won the claim is settled and answered cancelled |
| 7 | `ak820pro.3` named two evidence formats | `ak820pro.4`, required exactly by the agent and the app's build |
| 8 | The BUSY minute's end not checked after the power read | Checked: the owner's turn, no jump |
| 9 | A `.retry` could be acted on twice across a crash | Taken from the inbox before anything is reopened, and bound to the journal the owner saw (its phase and its notes' count) |
| 10 | The S1 reconciler took any missing exit record for survival | The launcher's identity recorded; survival only with no record and the launcher gone; the F2 gate's unregister is launchd's own `bootout` (the switch rightly refuses mid-update) |

Should-fixes: a queued Try Again is followed after a relaunch; `resume`'s
retry advice only for a failed restore; a poisoned lock-light sender waits
the five seconds; the S1 switch inside the reserved `writer-tests/`. The note's
hardening taken too: an untouched attempt must have ended at a pre-erase
stage.

**Fourth (NOT READY at `97b3bc5`):** nine must-fixes and four should-fixes,
all taken (the fork's `c42d935`, `ak820pro.5`):

| | Finding | The fix |
|---|---|---|
| 1 | The continuity window on `Instant`, which stops while the Mac sleeps, and restarted after the jump; a replacement keyboard at the port refreshed it | The window and the power reading's age on `CLOCK_MONOTONIC` (it counts sleep); it runs from the last time the board itself answered or its own registry entry was seen at its location |
| 2 | A reply to another command counted as the board's failure | The fork calls it `unrelated`: held, never flashed again |
| 3 | A contradictory exit one coordinator saw was lost to the next | Every exit this process reaps is written to the journal (`exits`) before it's judged, and an exit there binds every later coordinator |
| 4 | An unreadable or empty Try Again retried unconditionally; the worker's end could remove a newer one | Unreadable or unbound: refused, choose again; removed once, before anything reopens, and nowhere else |
| 5 | A held CLI update, or an unreadable shared directory, still got "unplug" | Every update of the account's (held, failed in its restore, unreadable beside an attempt), and an unreadable marker directory, counts as claimed |
| 6 | A Cancel that won the claim on an early return; a Cancel or the BUSY minute's end during the jump's drain | The request's own record settled on every way out (`run_request`, then `settle_own`); the jump's permission checked at the write itself (`exchange_withholding`, `Error::Withheld`) |
| 7 | A request waiting while an agent crash interrupted an update ran after the restart | Recovery names what it found interrupted, and every request waiting then is answered busy |
| 8 | Another account's update didn't hold what replaces the shared bundle | `bundleBusy` (this account's update or another's) holds Sparkle's install, the move, and a quit while Sparkle has an install pending |
| 9 | S1's reconciler took an unknown launcher for a dead one, and inferred survival; the white gate's re-registration was conditional | Survival only by observation (the launcher dead, the same writer by PID and start time alive, seen by the next agent), then matched to the result; `mkdir -p` in the procedure; the gate's teardown is `--test-reregister` (SMAppService's unregister and register, by a deliberate test route), accepted only with the new agent's PID and its restore |

Should-fixes: the sheet follows a Try Again until the journal moves (or a
minute, or a refusal); the CLI's retry advice only where a retry would take
it; the flasher's backend checked (`--version` names it; the agent and the
app's build require `(libusb)`); a restore that fails at the lighting
keeps what landed before it in its answer.

**Fifth (NOT READY at `40cb389`; S1 part two's procedure ready):** eight
must-fixes and four should-fixes, all taken (the fork's `1619bf4`,
`ak820pro.6`):

| | Finding | The fix |
|---|---|---|
| 1 | A jump with no reply refreshed the continuity window; a replacement keyboard at the port didn't end the wait; the BUSY minute and the power's age at the write on `Instant` | No reply is no sighting: the window runs from the board's last answer or its own registry entry; another keyboard at the location ends the wait; the BUSY minute and the power reading's freshness at the write (under 10 s) on the sleep-counting clock |
| 2 | A keymap retry could reopen a replacement keyboard with the same build | The returned keyboard's registry entry is read with it, and every reopened handle must still be that entry, or nothing more is written |
| 3 | An exit reaped after the hold, its record failing, was lost to the next coordinator | The reaper tries its record for a minute; each attempt records its coordinator (PID and start time), and while that process lives, a later coordinator holds: the exit is its |
| 4 | A jump whose reply ended `Absent` wasn't counted as sent | Sent means the write was attempted (`request_bootloader` knows); any end after it may be the jump |
| 5 | A Try Again refused before it was taken came back; a Cancel's win reported as busy | Taken from the inbox when it's chosen (kept with the job through the lock lights' wait), never twice; a request's Cancel answers it whatever stopped the run first |
| 6 | The busy answer lived in memory; `firmware resume` discarded it | `answer_waiting_busy`, published before recovery settles anything, from both entry points; `txn::interrupted` by classification alone (the owner's pre-claim Cancel excepted) |
| 7 | An unlistable directory read as empty; the account's own marker ignored | Either counts as claimed: no unplug advice |
| 8 | Sparkle's dismissed install-at-quit, and a CLI flash with the agent off, didn't hold the bundle | The dismissal at installing counts as pending; `bundleBusy` includes the account's own marker |

Should-fixes: `unrelated` has its own hold words; a queued Try Again keeps
its binding across a relaunch and says when the agent hasn't taken it; the
CLI's retry advice by `owner_retry`'s own checks; `--test-reregister` exits
1 on a failure; the forced checksum failure (`--test-flip-byte` by a switch
file) and the restore's attribution (`restoring by process PID`) recorded
in the gate; the backup set's ownership checked at the first erase too.

**Sixth (NOT READY at `92435cf`; S1 part two's procedure ready):** six
must-fixes and five should-fixes, taken but the last (the fork's
`86e2a3d`, `ak820pro.7`):

| | Finding | The fix |
|---|---|---|
| 1 | The gate's `--test-flip-byte` flipped the image before the expected checksum was taken from it: the board's checksum would match, and the altered image flash as a success | The flip only in the transmitted chunk; the expectation from the checked image; an attempt with `test_flip` is never accepted as a flash |
| 2 | A contradictory exit its coordinator reaped and couldn't record was lost once that coordinator died | The fork records its launcher (at the start) and its parent (at the result): the same, its launcher reaped it and the record is lost, held; launchd's, it outlived its launcher, the result stands; an unreadable or malformed coordinator record holds |
| 3 | A power reply that waited out a sleep was timed at its read; a retry after a sleep went on the first erase's power | Timed from before its exchange; a second erase only within 5 minutes of the authorization, on the sleep-counting clock (`Authorized.at`, `Hardware::clock`) |
| 4 | A flasher that never started held an intact keyboard in update mode | The spawn's failure is proof it never ran: `not-started` in the attempt, failed, the keyboard sent back (`ended_untouched` accepts it); held if even that can't be recorded |
| 5 | Listing errors read as an empty inbox; arrivals during `firmware resume` | `inbox_scan` errors; `firmware resume` answers arrivals once its recovery ends |
| 6 | Quitting at Sparkle's Ready to Install | `didExtractUpdate` counts as an install pending at quit |

Should-fixes taken: the indeterminate hold's words (unknown, the backup
kept, nothing more written); a busy answer yields to a Cancel that won
(checked before and after); the jump counts as sent at the write itself
(`exchange_withholding`'s `wrote`); the app's scan only of transaction
names; the CLI's advice by `owner_retry` itself. **Accepted, not taken:**
the fifth, which needs a second AK820 at the same port inside the restore's
window (identity from the opened handle, kept across a restart), and the
note's substituted backup set, which needs the owner's own state directory
edited mid-update.

**Seventh (NOT READY at `f0c5db7`; S1 part two ready; both acceptances
found sound):** eight must-fixes and four should-fixes, all taken (the
fork's `0e1d04a`, `ak820pro.8`), two by a change of design:

- **The result is the authority** (must-fix 2). The fork writes its result
  only after its last command to the board and after closing the device,
  so an exit that disagrees with a result on disk can only be a signal after
  that, which changes nothing the keyboard holds. A recorded exit that
  disagrees (beside the evidence, in this process, or in the journal) still
  holds, as a fork that misbehaves; no record anywhere never holds. That
  retires the launcher, parent and live-coordinator rules of the fifth and
  sixth rounds, each of which grew a new edge; the fields stay in the
  evidence for the record.
- **Busy by arrival** (must-fix 5). Each journal records when it was
  claimed and when it ended (`claimed_ns`, `ended_ns`); a request whose
  file arrived between them, for any other update, is answered busy
  whenever it's picked up (`txn::arrived_during`). The record is the
  journals themselves, so no sweep has to survive a crash or a failed
  listing; the live sweep stays as the prompt answer.

| | Finding | The fix |
|---|---|---|
| 1 | The test flip's switch file could arm an ordinary later update | Gone: a debug build's `ak820 firmware update --test-flip`, bound to that update's first attempt; a release build refuses the flag |
| 2 | Exit evidence | The result is the authority (above) |
| 3 | Sleep during journal syncs, the spawn or the flasher's start could push the erase past the power's window | `--not-after` (CLOCK_MONOTONIC, the reading's time plus 5 minutes) carried into the fork, required with `--sha256`, checked before the code security's reset and before the erase |
| 4 | A `not-started` attempt found by recovery waited for a writer that couldn't exist | Recovery (finishing at `flashing`) fails it and sends the same, alone, identified keyboard back; after an earlier erase, held |
| 5 | Busy answers lost to a failed listing or a crash | Busy by arrival (above) |
| 6 | Repair with a status file naming a dead predecessor | The app's guard holds while any `ak820-agent` of this account runs, by process, not only the status file's PID |
| 7 | `getppid` in the Windows MinGW build | `parent_pid()`, 0 on Windows |
| 8 | The teardown's timing not shown | The gate records it (the plan): `Flashing device` before the teardown, the journal's note of the writer running on after its coordinator is gone (seen by the replacement), its result, one attempt, the restorer's PID, the cold read-back |

Should-fixes: `firmware cancel` defers to an answer already published; a
device already gone before the write leaves the jump unsent; Sparkle's
pending flag set at once on the main thread, and cleared when the cycle
aborts; the CLI's just-failed-restore advice by `owner_retry`; the app's
recovery picker by transaction names.

**Eighth (NOT READY at `c44e92c`; S1 part two ready; "the result is the
authority" found sound, no success result written before the board's last
command):** five must-fixes and five should-fixes, all taken (the fork's
`0f08ae3`, `ak820pro.9`):

| | Finding | The fix |
|---|---|---|
| 1 | The window was checked before the log's writes that precede the destructive send | The code security's reset and the erase each check `--not-after`, record their stage and the erase's start, at the send itself |
| 2 | Clearing "sent" on `Absent` stranded a keyboard that accepted the jump (the Mac transport says `Absent` on both sides of a submission) | Reverted: any end after the write may follow a submitted jump; a Cancel waits up to 15 s for update mode (the price of the conservative side) |
| 3 | A claim that never journaled, and a request whose file predated its publication | A never-journaled claim's run is its directory's making to its marking (the owner's Cancel excepted); a request's arrival is the later of its mtime and ctime, and the app stamps it at publication; a reopening keeps each run (`earlier_runs`), so the idle gap isn't one |
| 4 | An error cleared Sparkle's pending install | Only a Skip clears it; an error establishes nothing |
| 5 | A teardown after the last board command could pass for mid-flash | `programming N of M bytes at T` lines in the flasher's log (the wall clock), after the teardown's recorded time, and the journal's note requiring the result not yet written |

Should-fixes: the result's authority at every judgement (a reaper not yet
done never defers a judgement); send-back pending through a lookup that
failed (the settling proves the device before sending); a Cancel that wins
after a busy answer rewrites the answer; the app counts an agent whose
owner can't be read; Sparkle's Skip clears; the plan's two passages and the
fork's README brought in line. Unchanged and recorded: journals from before
these timestamps, and a wall clock stepped backwards, fall outside the
arrival rule.

**Ninth (NOT READY at `dee1985`; S1 part two ready; no new accidental path
to wrong bytes or a wrong device, a restore on an unverified result, a
reflash in recovery, or an overwritten backup):** five must-fixes and three
should-fixes, all taken (the fork's `5902336`, `ak820pro.10`):

| | Finding | The fix |
|---|---|---|
| 1 | A Cancel during the owner's Fn+Esc splash, and the prompt after a Cancel, could strand an unerased keyboard in update mode | A Cancel waits up to 15 s for update mode whenever it may be on its way (the jump sent, or the keyboard already gone from USB); no prompt after a Cancel |
| 2 | A journal write that failed left an open update the running agent never took up again | A worker that ends with an update still open (or a send-back pending) re-arms recovery, in 30 s |
| 3 | The app's restamp could date a request after the update it arrived during; the claim was timed after its sync; a Cancel couldn't be told from an agent's dead claim | A request's arrival is its rename's status-change time (the app's restamp is gone); the claim timed before its mkdir; the owner's pre-claim Cancel marks its directory (`owner-cancel`, allowed by recovery's judgement) |
| 4 | The app's restart, repair and switch-off could cross an update's claim | Each under the board lock (the agent's own exclusive flock, opened as the agent opens it), re-checked under it; a kickstart waited for |
| 5 | The gate could credit a teardown after the last chunk | A progress line with chunks still to send strictly after the replacement's timed observation, besides one before the teardown |

Should-fixes: a settling whose registry lookup fails leaves the send-back
pending (re-armed); the app shows a Cancel decision that won over a busy
answer published beside it, and the CLI's rewrite uses its own temporary;
`--debug` refused with `--sha256` and the README's `--not-after` narrowed to
what it guards.

**Tenth (NOT READY at `dd49db7`; S1 part two ready; the white gate's
timing criterion ready; one accidental path to an unexpected erase, no
wrong bytes or device, unverified restore, recovery reflash or overwritten
backup):** five must-fixes and three should-fixes, taken:

| | Finding | The fix |
|---|---|---|
| 1 | An update's end was stamped before its journal said so: a request arriving between, after a crash, could run a fresh flash (the one erase path) | The end is stamped after the finished journal is published (a second write); a stop between the two writes takes the journal's own change time as the end (`txn::changed_ns`) |
| 2 | A Cancel during the Fn+Esc splash (the keyboard still on USB 1.5 s) could strand it; prompts after a Cancel | Once Fn+Esc was asked for, a Cancel waits its 15 s for update mode too; every prompt site checks Cancel first |
| 3 | A failed lookup at the continuity check dropped a send-back the agent could prove | Pending (`left_in_update_mode`), for the settling's own proof |
| 4 | A failed listing forgot an owed recovery; the agent's traffic resumed during the wait | A listing (or a classification) that fails counts as work owed; while owed, the board stays the update's (`OWED`: Busy, the app's hands-off holding) |
| 5 | Move to Applications could cross a claim | The move under the board lock |

Should-fixes: the app takes the agent's waiting-writer reservation before
the lock, refuses a linked directory, and bounds a kickstart to 5 s; the
sheet re-reads the decision when its Cancel finishes; the notes (the
macros' warning) show while the update runs. **Accepted, with reasons:**
Sparkle's installer replaces the bundle after the app has quit, beyond any
lock the app can hold; a claim crossing it finds its flasher gone (the spawn
fails: never started; the send-back runs the same path and fails too, so
the window gives the cold exit), a protocol-compatible build (the version
is checked before the spawn by its path, so the flash can complete, with the
checked bytes), or an incompatible one (a writer with no evidence: a hold). Never wrong bytes: the image's digest is
the flasher's own check. (Worded so after the eleventh verify; the tenth's
record said every crossing ended untouched.) And another account's request whose update ran in
this account: its agent refuses while this account's marker stands; once
this update has ended the keyboard is free, verified again by B's own
claim, with B's own backup.

**Eleventh (NOT READY at `e6c344f`; the tenth's timestamp race fixed; S1
part two and the white gate's timing ready):** seven must-fixes and three
should-fixes, taken:

| | Finding | The fix |
|---|---|---|
| 1 | A second CLI update waiting on the lock could run after the first ended (an erase) | The CLI takes its arrival before the lock and refuses busy by arrival, as the inbox does |
| 2 | An unreadable journal was skipped by the arrival scan (an erase) | An unreadable history is an error: no proof the request arrived outside it |
| 3 | A backup's disabled macros (a VIA write cut short) restored enabled | Restored with the validity byte as the backup had it: still disabled, said in the restore's lines |
| 4 | A Cancel at the wait's last second, or a failed USB look in the splash, could strand an intact keyboard | The grace outlives the deadline (a late sighting is refused, identified and sent back, never erased); a failed look is retried for 5 s |
| 5 | Failed reads passed for settled outcomes | Recovery and the send-back keep a failed read (`UNINSPECTABLE`, `NotUntouched::Unknown`, an I/O error reading a journal) apart from a contradiction on disk: owed another look |
| 6 | `OWED` stayed set once nothing was owed | Cleared, with the app's hands-off rule, when the next look finds nothing |
| 7 | Move rechecked only this account's busy; a timed-out kickstart released the lock early | Move rechecks `bundleBusy()` under the lock; the kickstart keeps the lock, off the main thread, until launchctl ends |

Should-fixes: a reopened finish whose end was never stamped keeps its run
(its journal's publication as the end); the sheet resolves a Cancel's
decision at its end, and never ends while its Cancel runs; macros that
won't fit the target stop the update before anything changes, and the sheet
then offers "Update without the macros" (the request's
`macros_dropped_ok`, the CLI's `--drop-macros`); the sheet says the battery
log isn't kept and where the saved copy goes. The white procedure's two
clarifications are in the plan (the kept image replaced, on a build without
the jump; QMK back and the journal at `flashed` for the pre-restore
teardown).

**Twelfth (NOT READY at `10701d7`; S1 part two, the white gate's timing and
its image cases ready):** seven must-fixes and five should-fixes, taken:

| | Finding | The fix |
|---|---|---|
| 1 | The CLI's arrival came after the feed and the flasher check (an erase) | Taken at the command's entry |
| 2 | A sighting's lateness was judged before its look (an erase) | Judged after the look completes, on the clock that counts sleep |
| 3 | A refused request could run after a failed look at its answer (an erase) | The agent runs a request only on a definite absence of its answer; the app drops an answer only on a definite absence of its request (ENOENT) |
| 4 | The macro capacity was one byte short of QMK's; the feed read the working tree's `config.h`; a restore that skipped macros without consent passed silently | Capacity is the whole buffer (the last NUL may be the validity byte); the feed takes `config.h` from the released commit; a skip without consent is said in the notes |
| 5 | A keyboard between modes seen in both lists; the device ID only in memory until the decision; a failed look at `not-started` or the writer | A mixed look is taken again for up to 3 s; the ID is journaled at once; those failed looks are `Unknown` |
| 6 | An inbox error during owed recovery let traffic resume | Recovery runs instead; otherwise Busy while owed |
| 7 | The pre-restore teardown could pass after the old coordinator began writing | The replacement's own "resumed at flashed" log line is required |

Should-fixes: the Python restore keeps a disabled macro set disabled, at
QMK's capacity; the sheet's macro offer is bound to the offer that stopped
(build, target, flavour) and the refusal says the macros are still on the
keyboard and names `--drop-macros`; Quit waits for a restart whose
launchctl hasn't answered; a decision that is not a regular file, or not a
word the agent writes, is a contradiction (blocks), not a failed read; an
account marker naming an ended update is cleanup owed; the sheet says
settings are captured when the update starts. The Sparkle limit's record
corrected (above).

**Thirteenth (NOT READY at `8136f5a`; S1 part two and every white
procedure ready; the Sparkle record accurate):** six must-fixes and four
should-fixes, taken. Asked, for each erase path, what an owner would have to
do: each needs an unusual coincidence (a full disk freed before the request
expires; a sleep at the request's pickup or in the BUSY retries; two CLI
updates raced; a release script run against an edited checkout).

| | Finding | The fix |
|---|---|---|
| 1 | A refusal that couldn't be saved was reported, and the request could run later (an erase) | Reported only once saved; until then held in memory, never run again by that agent, saved again each look, and the window keeps following it (Cancel open) |
| 2 | The request's expiry was judged on a clock read before the claim's I/O; the update-mode wait's sleep-counting deadline began after the jump loop (an erase) | The expiry read at the claim itself (`Inputs.now_unix` is a clock); one sleep-counting deadline from the wait's entry |
| 3 | A first CLI update's run was recorded from its claim, after it had the lock and the board (an erase) | Every run is recorded from its request's arrival (the inbox's publication, the CLI's entry), never later than its claim |
| 4 | `release-firmware.sh` read `config.h` from the working tree; an unagreed skip ended plainly done | Both release scripts read it from the pinned commit; the window says "Updated, but the macros weren't restored" |
| 5 | A stopped-unrecorded recovery dropped the journaled device's send-back | Kept, for the settling's proof |
| 6 | A running agent missed recovery a CLI run left | What's owed is looked at again every 30 s |

Should-fixes: a disabled buffer's flag kept out of the macro text and an
empty disabled buffer kept disabled (both restores); one test for what's
owed, at a run's end and at the next look, which also ends the hands-off
rule once nothing is owed whatever the inbox holds; the macro offer rebuilt
from the journal after a relaunch; a decision that isn't text is damage.

**Fourteenth (NOT READY at `250c71e`; S1 part two and every white
procedure ready):** five must-fixes and three should-fixes, taken, one by a
change of rule:

| | Finding | The fix |
|---|---|---|
| 1 | An unsaved refusal could be run by the next agent; Cancel closed while it was unsaved (an erase) | A request is reserved on disk (`<id>.taken`) before anything is done for it; one taken and never answered is answered by the next agent, never run; Cancel stays open while an answer is unsaved |
| 2 | A run that began and ended while a CLI update prepared passed the arrival check (an erase) | **The rule changed:** a request is busy if any other update ran at any time from its arrival to its claim, whether it began before the arrival or after |
| 3 | Restore Again could put an older backup over a later update | Refused (`superseded_by`) once a later update has flashed the keyboard; the app's Finish no longer offers it |
| 4 | Fn+Esc in the BUSY wait, or a failed write of the device ID, could strand an intact keyboard | An unanswered retry with the keyboard gone becomes the watch for update mode; the ID's write is tried again, and a failure tells the owner the way out |
| 5 | A saved answer replaced an owed recovery's status | Not while recovery is owed: the window reads the saved answer itself |

Should-fixes: an unagreed macro skip is the journal's `macros_skipped`, the
CLI's exit says so, and the window finishes only on a journal read that
look; the macro offer comes back after a relaunch from the newest update's
journal; `config.h` is extracted outside the uploaded stage.

**Fifteenth (NOT READY at `5be0dd3`; the changed busy rule found sound; S1
part two and every white procedure ready):** six must-fixes and three
should-fixes, taken:

| | Finding | The fix |
|---|---|---|
| 1 | Fn+Esc in the BUSY wait with the next reading failed could erase on the reading before it (an erase) | The failed reading stands: whatever is found next is refused and sent back |
| 2 | A CLI update slept in its preparation got a fresh ten minutes (an erase) | Its expiry runs from the command's arrival |
| 3 | A swept busy answer that couldn't be saved left the request runnable (an erase) | The sweep reserves and answers as a selected request is; an unsaved answer is held, never run |
| 4 | Restore Again could put an older backup over another account's later update | Each flash is recorded machine-wide (`flashed-<uid>` beside the markers); Restore Again is refused, and not offered, after another account's flash since |
| 5 | Cancel or a failed look in the BUSY wait, and an ID that couldn't be saved, could strand an intact keyboard | Both go through the watch for update mode; an owed recovery keeps the run's last word, and a cancelled wait with no device recorded gives the way out |
| 6 | A reservation that couldn't be made starved an owed recovery | Recovery runs instead, or Busy while owed |

Should-fixes: supersession only by an attempt that may have run (not a
spawn proved failed), the same rule in the app, from each update's first
run; a partial restore said by `update`, `retry` and `resume` alike, and a
journal that can't be read is no success; journals from before the flag
read by their note; the macro checkbox is a choice, never a gate, and no
offer is restored when a newer journal can't be read.

**Accepted, with reasons:** a busy answer the sweep can neither reserve nor
save (the inbox unwritable), then the agent's restart, then the disk freed,
all within the request's ten minutes and with no other run recorded: the
request then runs as asked, which is what its owner's window still shows.

**Sixteenth (NOT READY at `0bb0723`; no new path to wrong bytes, a wrong
device, a recovery reflash or an overwritten backup; S1 part two and every
white procedure ready; the fifteenth's accepted limit kept):** five
must-fixes and four should-fixes, taken:

| | Finding | The fix |
|---|---|---|
| 1 | A flash whose coordinator died before its cross-account record, or whose record failed, went unrecorded | Recorded in `start_flasher`, before the writer can start; if it can't be, nothing starts (never started, sent back) |
| 2 | A second CLI update could arrive after the first's end but during its send-back (an erase) | The send-back is part of the run: the settling stamps the end again when it's done |
| 3 | A failed last inbox scan could miss a busy request whose first worker never claimed (an erase) | Each worker's run is kept in the agent's memory (the last hour's), journaled or not, and counts for the busy rule |
| 4 | Cancel during the Fn+Esc splash in the BUSY wait returned before the watch | Any stop after a BUSY answer goes through the watch's grace, with no prompt |
| 5 | A private umask made the record unreadable to other accounts | Its mode set on the open file, 0644 |

Should-fixes: the open sheet's Try Again, the Finish picker and the CLI's
advice judge a retry as the agent does (supersession, another account's
flash, an unreadable history or listing withholds it); a never-journaled
owner Cancel no longer withholds the macro offer; a lookup that failed in
the BUSY wait keeps the Fn+Esc prompt (`leaving`, apart from `prompted`);
the window reattaches to a request still in the inbox, so its Cancel is
there.

**Seventeenth (NOT READY at `d7c1533`; asked for a convergence judgement):**
four must-fixes and three should-fixes, taken:

| | Finding | The fix |
|---|---|---|
| 1 | A CLI command that failed before its claim left no record, so a second one waiting on the lock could run (an erase) | A durable run log (`runs.log` under the state root): every agent worker (recovery's too) and every CLI update, retry and resume records its end; the busy rule reads it beside the journals |
| 2 | A send-back whose new end couldn't be saved let a second update through (an erase, with a second failure) | A finished update whose send-back is still pending hasn't ended, for the busy rule |
| 3 | The cross-account flash record wasn't durable through a machine crash | Its directory synced before the writer can start |
| 4 | Some stops after a BUSY answer still returned before the watch | Every stop, and every unanswered reading, after a BUSY answer goes to the watch's grace, with no prompt |

Should-fixes: the window skips a bare claim that recovery marked settled;
the window follows the request the agent takes next (the oldest), and the
main window's "Waiting…" reaches it; a later attempt's failed flash record
no longer stops it (the first attempt's stands).

Its convergence answer: run S1 part two now; if both teardowns pass, run
the individually approved flashes on white while the review continues; the
remaining erase cases need a second update request (or two accounts and a
machine crash in a narrow interval), not likely enough to block a
developer approving each step on his own keyboard. Keep the Update button
hidden in the next public release until the gates pass and the must-fixes
close. Done: the offer is off by default (`FirmwareUpdatesEnabled`). The
verify loop is paused here.

