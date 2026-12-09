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

(Running.)
