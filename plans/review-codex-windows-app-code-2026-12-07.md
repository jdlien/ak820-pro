# Codex: the Windows app's code (2026-12-07)

The review of `warren/windows-app` at `90a78e5`, `48c8d1a`, `0437582` (prompt: `plans/review-prompt-windows-app-code.txt`), verbatim, then each finding's disposition. Verdict: NOT READY for gremlin's migration and for a first signed release.

## The review, verbatim

**Gremlin migration: NOT READY. First signed release: NOT READY.**

I reviewed the three commits with `git show` and traced their callers. Two later commits added the production public key and `-Dev -Sign`; neither resolves the findings below. Links use current file lines, including the release script’s small line shifts. I changed nothing and performed no installation, task mutation, process termination, or keyboard access.

1. **P1 — Controllers mutate tasks without establishing ownership.**  
   [lifecycle.rs:428](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:428), [lifecycle.rs:343](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:343), [lifecycle.rs:566](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:566), [lifecycle.rs:599](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:599)

   On saves and disables whatever occupies the app task’s name, then replaces it. Off and uninstall delete by name. The stop fallback calls `task::stop` by name without checking that task’s action. `definition_is_ours()` exists, but these controllers do not use it.

   **Failure:** a stale, repointed, or colliding registration runs another program. On replaces its registration; Off deletes it; a stop fallback can terminate its running action. The SID embedded in a task’s name proves neither its principal nor its executable.

   **Fix:** require a verified task definition before every disable, stop, replace, restore, or delete—including the update task. Validate principal and the complete action set, distinguish missing files from inspection errors, and reject foreign definitions. Use the same validation in `register_update_task`, daemon cleanup, and leftovers cleanup.

2. **P1 — The repository’s Python installer can start a second clock owner beside the app.**  
   [install-agents-windows.ps1:117](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:117), [install-agents-windows.ps1:169](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:169), [ak820-timekeeper.py:302](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:302)

   The installer still checks only `\ak820pro\AK820Pro-agent`, takes no lifecycle mutex, and starts Python immediately. The timekeeper still takes its clock lock only when **not Windows**.

   **Failure:** after gremlin migrates, the old CLI task is absent. Running this repository’s installer passes its fence and starts the unlocked timekeeper alongside the app daemon. Both perform clock transactions. The daemon’s startup checks cannot protect against this later launch.

   **Fix:** implement the planned Windows timekeeper reservation and clean-start boundary; fence the PowerShell installer under lifecycle against the app and clock reservation. Its removal path must also stop and confirm the processes and surviving children before unregistering. These are missing implementation requirements, beyond deviations (a)–(e).

3. **P1 — Access denied is silently treated as absence.**  
   [clock_lock.rs:151](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/clock_lock.rs:151), [lifecycle.rs:152](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:152)

   `entry_checks()` skips access-denied candidates. `managed_daemons()` suppresses unknown verdicts by searching their error text for `"access denied"`.

   **Failure:** JD’s elevated legacy timekeeper cannot be opened with the requested termination rights. It is skipped even though it belongs to JD, allowing another clock participant to start. Similarly, an elevated managed daemon can be omitted from Off’s process set; Off deletes its task and reports success while it continues running.

   **Fix:** separate query-only inspection from obtaining termination rights. Establish the user before applying any other-account exception. An unidentified candidate must remain unknown and block the operation; use typed errors rather than message substring tests.

4. **P1 — Uninstall can delete through an unchecked app-root junction.**  
   [lifecycle.rs:590](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:590), [lifecycle.rs:614](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:614)

   On calls `Roots::check`; uninstall does not. `Roots::get()` constructs the two paths but does not validate their descendants.

   **Failure:** `ak820pro\app` resolves to another directory—for example the retained CLI’s `bin`. Cleanup follows it when deleting `ak820-agent.exe`, `.old`, and `.new`. It can remove the stopped CLI daemon binary needed for recovery, despite process classification correctly rejecting that location as app-owned.

   **Fix:** validate both roots before destructive cleanup, and operate only on verified locations. Apply the same rule to the proof/scratch deletion in [main.rs:182](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:182). A root-validation failure must stop deletion.

5. **P1 — Uninstall proceeds without the lifecycle mutex when acquisition fails.**  
   [lifecycle.rs:598](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:598)

   `_lock` is a `Result<LifecycleLock, _>`. An error is logged, but execution proceeds into task deletion and file removal.

   **Failure:** another controller holds lifecycle during replacement or rollback. After five seconds, uninstall races that controller anyway, potentially deleting its staged or retained executable and registration.

   **Fix:** explicitly match acquisition and return from mutating cleanup on failure. The hook can still exit zero as Velopack requires; that does not authorize unlocked mutations. Log incomplete cleanup and rely on the defined backstops.

6. **P1 — Ordinary window close or update handoff can kill an active lifecycle worker.**  
   [app.rs:222](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:222), [ui.rs:745](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/ui.rs:745), [main.rs:127](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:127), [update.rs:291](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:291)

   Lifecycle workers are detached. Closing the window ends the main loop and process without joining them. Update installation is independently enabled during lifecycle work, and handoff calls `process::exit(0)`.

   **Failure:** close the window after On has stopped the old daemon and renamed its executable to `.old`, or let an update finish downloading at that point. The worker disappears before replacement or rollback, leaving no agent and a disabled task. Crash recovery should not be the normal Close behavior.

   **Fix:** coordinate close and update handoff with lifecycle completion. Defer exit while an operation is active, or implement cancellation that reaches a verified safe state before exit. Gate update installation and lifecycle actions against each other.

7. **P1 — “The agent is back as it was” does not prove restoration.**  
   [lifecycle.rs:451](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:451), [lifecycle.rs:546](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:546)

   The early rename-failure branch ignores re-enable/start errors and returns `Restored`. Rollback otherwise treats an accepted `task::start()` as restoration without proving a fresh daemon.

   **Failure:** Repair starts with a running orphan daemon and no task. Replacement fails. Rollback restores the file, deletes the temporary registration, skips restarting because `before_xml` was absent, then says the agent is back. There is now no running agent. With an existing registration, a restart that immediately refuses also receives the “restored” result.

   **Fix:** verify the restored registration, enabled state, executable, and fresh process/status before returning `Restored`. Where the previous running state cannot be restored, report `RepairNeeded`. Once fencing has changed state, do not return “refused before anything changed” unless restoration is established.

   The retained CLI procedure has related **pre-existing** weaknesses: its restore closure starts the current registration, not saved old bytes/XML, and missing startup status still falls through to success. [cli.rs:804](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:804), [cli.rs:880](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:880). Keeping separate procedures is reasonable; retaining those claims needs correction.

8. **P1 — A missing published signature resets the cumulative manifest.**  
   [release-windows.ps1:259](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:259)

   Both manifest and signature downloads share the same 404 handler.

   **Failure:** the existing manifest returns 200, but its signature returns 404. The script declares a first release, deletes the downloaded history, and signs a manifest containing only the new package. Older package entries disappear, breaking clients holding an older index.

   **Fix:** allow bootstrap only when the manifest itself is confirmed absent under an explicit first-publication condition. Once a manifest exists, a missing signature must abort. Keep the existing cumulative-extension helper; its comparison of an existing version’s complete entry is sound.

9. **P2 — Uninstall sends `WM_CLOSE` before verifying the window’s process.**  
   [main.rs:192](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:192)

   **Failure:** a development copy running from this repository owns the `AK820AgentWindow` class. Uninstalling the installed app closes that development process, although it lies outside both owned roots. The subsequent handle-based classification does not undo the earlier message.

   **Fix:** obtain the window’s PID, classify and retain its process handle, and send close only after ownership is established.

10. **P2 — Interrupted package uploads cannot safely resume under the never-replace rule.**  
    [release-windows.ps1:310](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:310)

    Packages are uploaded directly to their final immutable names.

    **Failure:** SFTP disconnects halfway through a package. Its final URL now serves partial bytes; the next run finds different bytes and correctly refuses replacement. The version is stranded. `Setup.exe` is also overwritten directly, exposing partial installer bytes during upload.

    **Fix:** upload to staging names, verify the staged payloads, then publish completed files atomically. Preserve immutable-package conflict detection and serialize publishers so the absence check cannot race another publication. Replace mutable aliases such as Setup atomically.

    The existing **package → Setup → manifest → signature → index** ordering is otherwise appropriate, and the batch does stop on errors.

11. **P2 — Publication read-back fails on text responses.**  
    [release-windows.ps1:299](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:299)

    `Get-Published` passes `Invoke-WebRequest.Content` directly to `WriteAllBytes`.

    **Failure:** JSON and signature responses are decoded strings, not byte arrays. The final verification throws after publication has already changed the feed. I reproduced the string-to-`byte[]` conversion failure without network or filesystem mutation.

    **Fix:** download with `-OutFile` and hash those raw bytes. Do not decode and re-encode signed JSON. Also include `sha256sums-windows-installer.txt` in publication; it is generated at line 283 but omitted from the upload and read-back sets.

12. **P2 — Production manifest verification can retain development trust.**  
    [release-windows.ps1:113](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:113), [release-windows.ps1:128](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:128), [ak820-release-tool.rs:84](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:84)

    `Build-Tool` runs before release mode clears `AK820_UPDATE_TEST_KEY`. The helper’s default verifier uses `update::keys()`, including its compile-time test key.

    **Failure:** invoke Dev and then release in the same PowerShell session. The release helper can retain the development public key even though the subsequently built production app does not. It can accept development-signed history and re-sign it into the production cumulative manifest.

    **Fix:** establish and validate the mode/environment before building any helper. Production verification should explicitly use only committed production keys, independently of the app’s development-feed mechanism.

13. **P2 — Multiple-signature reading exists, but multiple-signature publishing does not.**  
    [ak820-release-tool.rs:71](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:71), [release-windows.ps1:273](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:273)

    `sign` overwrites the signature file with one line from one environment key.

    **Failure:** rotate to K2 using the supplied release workflow. Clients that skipped the bridge release and know only K1 cannot authenticate subsequent manifests.

    **Fix:** support an explicit set of active signing keys, generate all signatures over the identical manifest bytes, and verify each required signature before publication. Deviation (c), the one-file format, is fine; the publisher currently cannot fulfill its rotation contract.

14. **P2 — Failed refresh loses the promised mixed-version display and Repair action.**  
    [lifecycle.rs:236](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:236), [app.rs:317](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:317), [app.rs:339](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:339)

    An enabled registration plus an existing copy is considered clean, regardless of version or sustained startup failure. Repair is offered only when `clean()` returns `None`.

    **Failure:** app B’s refresh fails and daemon A is restored. The window shows “Running,” gives no daemon/app version comparison, and offers no Repair. A registered daemon that never becomes fresh can also remain “Starting…” indefinitely.

    **Fix:** model desired state, observed liveness, installed version, copy version, and failed refresh separately. Offer Repair for mixed versions and failed startup. Preserve this diagnosis across observations and relaunches.

15. **P2 — Fresh heartbeat is incorrectly used as fresh health and clock evidence.**  
    [model.rs:60](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:60), [model.rs:217](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:217), [model.rs:222](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:222)

    **Failure:** health reads or clock syncs stop succeeding while the daemon keeps updating its status file. An old zero-stall sample still produces “healthy,” and an old successful offset still produces “In sync.” There is no ten-minute health-age check.

    **Fix:** age each observation using its own timestamp; show unknown/stale health and the last successful sync’s age, alongside the latest attempt.

    There is also a definite timezone error: [model.rs:163](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:163) calls `utc_local()` for “now,” while daemon timestamps are local time. On gremlin, a just-completed event can read “6 h ago.” Use `SystemHost.local()` consistently.

The threading arrangement is otherwise substantially correct. Task Scheduler calls from observation, launch duties, and On/Off run on workers; hooks execute before the UI’s STA initialization. [task.rs:463](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:463) balances successful MTA initialization after its COM objects are dropped. Lifecycle acquisition and destruction stay on the same worker thread. The daemon’s cleanup thread can wait for lifecycle without preventing its main loop from answering a stop request.

The modal-dialog borrow handling is also correct: [ui.rs:851](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/ui.rs:851) removes the callback before invoking it, so no `RefCell` borrow spans the dialog’s nested message loop. It does discard refresh callbacks while the dialog is open; queue a refresh after restoring the callback. The serious threading defect is process exit during detached lifecycle work, finding 6.

Several remaining contracts also need explicit closure:

| Contract | Code assessment and required correction |
|---|---|
| Scheduler completion after caller death | Still unresolved. [LifecycleLock::take](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:130) immediately accepts abandonment; subsequent task mutations have no completion boundary. A late old delete can invalidate a newer successful On. Deviation (e) remains a release gate, pending measurement and any required implementation. |
| Off proves everything stopped | [stop_managed](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:322) uses one process snapshot and returns immediately when empty; Off does not verify scheduler instances or re-observe its postcondition. Cover already-dispatched starts, including the daemon accepting an existing **disabled** task at [daemon.rs:226](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:226). |
| Startup proof | [prove](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:486) checks changed `started`, file age, PID identity and path, but neither expected version nor final task definition. Add those checks and a reliable generation identity rather than relying solely on a seconds-resolution timestamp. |
| Busy-holder recovery | [LifecycleLock::take](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:134) supplies neither holder PID nor the planned verified Force action. A live stuck controller can leave every operation permanently busy. |
| Explicit object security | Lifecycle and generation-event creation still pass `None` security attributes: [lifecycle.rs:121](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:121), [instance.rs:123](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:123). Implement the promised user/SYSTEM descriptors and exercise the W1 cases. |
| Bundled diagnostic-only CLI | [cli.rs:1062](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1062) dispatches `--app-leftovers` before `refuse_if_bundled`. Move the fence ahead of all uninstall variants. |
| Release provenance | The tag/version checks and locked builds are useful, but native failures from metadata, status, `ls-files`, and `public` are not all checked. Check every exit and verify both lockfiles after preparation/build. |
| First-run/firmware/proof presentation | The special first-run firmware guidance and online firmware guard are absent. Missing-proof fallback is logged at [app.rs:182](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:182), but not shown in the window as promised. |

On authentication, **I found no feed-only bypass of the normal package-to-apply path**: the manifest is authenticated before parsing, the archive hash and membership are checked, executable signatures are checked, proof is kept before handoff, and the exact package is hashed again before being passed to `Update.exe`. Deviation (b) is acceptable on that basis; using `UpdateManager` would not itself improve this boundary.

“FullSpec Systems” is a reasonable configured identity given the supplied evidence. The unsigned-development policy is also coherent with mandatory Ed25519 update authentication. The release inventory covers Setup and packaged EXEs/DLLs, including the execution stub and `Squirrel.exe`; W2 should establish the latter’s relationship to installed `Update.exe`. Tighten the release script’s subject **prefix** comparison at [line 234](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:234) to the same exact identity policy used by the app.

**Keep gremlin’s working CLI registration for now.** The ordinary app path does preserve the CLI binaries and avoids its shared stop event, but the demonstrated smoke test never exercised the new daemon, replacement, or rollback. Fix the lifecycle and clock-participation findings, then prove those paths under failure before migration. A first signed release additionally needs the publication fixes and the remaining W1/W2 acceptance evidence; the later successful signing inventory is useful evidence, but does not establish those outcomes.
## Dispositions (Warren, 12-07 late evening)

1. **Taken.** `lifecycle.rs`: `definition_is` judges a registration by its principal (the SID), exactly one `<Exec>` and no other action, the program's place and the arguments. `check_app_task` and `check_update_task` return Absent, Ours or Foreign. On refuses on Foreign. Off, uninstall, the stop's task fallback, `register_update_task`, the daemon's cleanup and the leftovers touch only Ours. A leftover's program must be under our roots and confirmed missing (not-found, not any error).
2. **Taken.** `ak820-timekeeper.py` takes `Global\ak820pro-clock-owner` on Windows without waiting (exit 2 if held, its task retrying), then waits `RESYNC_SETTLE`. `install-agents-windows.ps1` takes the lifecycle mutex for each whole operation. Its install refuses while the app's task, `%LOCALAPPDATA%\AK820Agent`, or the app's daemon is there. It stops and confirms its own Python agents and their `ak820ctl.exe` children (by parent pid, created after it, held by handle), then refuses if the clock lock is still held. `-Uninstall` disables, stops and confirms, then unregisters. Missing tasks are told apart from failed queries (COM, by HRESULT).
3. **Taken.** `identity.rs`: a process is opened with query and synchronise rights only, and termination is asked for separately, by pid, checked by creation time while the verified handle is held. Open errors are typed (`OpenError::Gone`, `Denied`, `Other`). `managed_daemons` errors on any unknown. `entry_checks` passes over a process only when it is proven another account's: by its token, or by running in another session. Otherwise an unreadable candidate is a finding.
4. **Taken.** `uninstall_cleanup` checks both roots and deletes no file if either resolves elsewhere. `main.rs` deletes the proofs and the scratch folder only under a checked root.
5. **Taken.** The hook takes the lifecycle lock first (40 s, so a switch in the window finishes). Without it, nothing is changed, and the backstops stand. `uninstall_cleanup` requires the held lock as a parameter.
6. **Taken.** The window's close is the app's decision (`Event::Close`): during a switch or an update download it is deferred and closes when that's done. A switch never starts during an update's download and handoff; an Install isn't offered or started during a switch. The hook waits for the lock before closing other windows.
7. **Taken.** `switch_on` refuses before anything changes when a daemon of ours runs without its task. Every failure after the fence goes through `restore`, which proves the registration as it was (Ours with the same enabled state, or Absent). It also proves a running agent running again, a new generation reporting through `prove`, or nothing running that wasn't. Anything less is `RepairNeeded`, with the task left disabled. The CLI's restore claims are pre-existing and noted, not changed here.
8. **Taken.** The manifest and its signature are fetched separately. A published manifest without its signature stops the run. A new history starts only on a confirmed 404 of the manifest with `-FirstRelease` said, and `-FirstRelease` beside a published manifest stops too.
9. **Taken.** The hook gets the window's process (`GetWindowThreadProcessId`) and classifies it. Only a window of ours under Velopack's root is sent `WM_CLOSE`.
10. **Taken.** Every upload goes to a fixed `.uploading` name and is renamed into place: the package (only when absent), Setup.exe, the sums, the manifest, its signature, the index. One publisher: this script, from gremlin, the only place the account is reachable from.
11. **Taken.** The read-back fetches raw bytes to a file (`-OutFile`) and hashes them. The sums file is uploaded and read back too.
12. **Taken.** The mode clears `AK820_UPDATE_TEST_KEY` before anything is built. The release tool's verify uses the committed `update-keys.txt` only, never `update::keys()`.
13. **Taken.** `AK820_UPDATE_KEY` may hold several seeds, comma-separated. `sign` writes one line per key, each verified by its own key before writing. The release checks every active key's public half against `update-keys.txt`.
14. **Taken, in part.** The observer compares the copy's hash with this version's source (`copy_current`). The window shows "Running an older agent" with Repair when they differ, and "Not running (see the log)" with Repair when an agent that is on hasn't reported 90 s after the last switch or the app's start. A Foreign task shows Needs repair with the switch disabled. Separate version fields in the status file are not added: the hash says which, and survives relaunches by being recomputed.
15. **Taken.** The firmware row and the health tile need a sample under 10 minutes old, read after the board came. Otherwise the tile is grey and "unknown", not green. The clock row says "Last synced N ago" for a sync over 15 minutes old. `local_now` uses `SystemHost.local` (the six-hour error).

**Threading:** a refresh or close arriving while the handler runs (a dialog's nested loop) is queued and replayed after it.

**The contracts table:**
- **The completion boundary: open, a gate for the first release.** It waits on W1's measurement of a Task Scheduler request after its caller's death.
- **Off: taken.** It fences, stops, waits for the scheduler's instances to reach zero, deletes, then observes the postcondition (no task, no daemon). A managed daemon now refuses to start when its task is disabled or isn't ours (`daemon.rs`), so a start already dispatched stands down.
- **The startup proof: taken.** A process of ours running the copy, created after the operation began (`GetProcessTimes`), named by the status file, with the task still ours and enabled.
- **Busy holders: in part.** The busy message names this user's processes that could hold the lock. Force isn't built.
- **Object security: taken.** The lifecycle mutex and the generation stop event are created with a protected DACL for this user and SYSTEM (`identity::UserOnly`).
- **The bundled CLI: taken.** The fence comes before every uninstall variant.
- **Release provenance: taken.** Every native step's exit code is checked, and both lockfiles are checked after the build.
- **First-run guidance, the online firmware guard, the proof's absence: the proof's absence is taken.** The window says so when earlier versions kept a manifest and this one didn't. The first-run screen and the firmware guard are open, before the first release.
- **The signer: taken.** The inventory compares the certificate's simple name exactly with "FullSpec Systems", the app's identity.
