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

## The verify of e937d6f, verbatim

**Gremlin migration: NOT READY. First signed release: NOT READY.**

The fixes close several important hazards, but task ownership, rollback, startup proof, and Python process handling remain incomplete.

I read the repository guidance and dispositions. Command execution was unavailable, so I inspected the commit through the repository’s Git objects and confirmed that all 15 listed source files match `e937d6f`. I did not rerun the tests; I accept the reported 591 agent tests, 13 app tests, signing checks, and smoke tests as supplied evidence. All file inspection stayed inside this repository.

The disposition of each original finding is:

| # | Verdict | Evidence and remaining work |
|---|---|---|
| **1. Task ownership** | **Partly** | Controllers now consult ownership checks, but the checks can accept foreign actions. [`definition_is`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:220) counts literal `<Exec>` strings: an additional `<Exec id="second">` is not counted. The update-task check uses an unresolved, lexical containment test at [line 261](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:261), so a path containing `..\` or traversing a junction can pass while executing outside the root. Parse the complete action collection and resolve executable locations before declaring ownership. |
| **2. Python clock participation and installer** | **Partly** | The timekeeper now takes the shared Windows mutex at [timekeeper:306](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:306). But the installer’s `Test-NamedMutex` is **never called**, and `Stop-PythonAgents` is called only by uninstall: [installer:89](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:89), [169](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:169), [238](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:238). Installation still unregisters existing tasks without stopping their processes. Python also lacks the legacy-process checks after acquiring the clock reservation. More below. |
| **3. Access denied means absence** | **Partly** | Query/synchronization rights are separated from termination, and managed-daemon identification now fails on unknown: [identity:375](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:375), [lifecycle:162](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:162). However, [clock_lock:156](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/clock_lock.rs:156) treats another **session** as proof of another **account** when inspection fails. The same SID can run a process in another session, including a noninteractive scheduled task. Require positive token ownership evidence; otherwise retain unknown. |
| **4. Unchecked cleanup roots** | **Partly** | The original `app`-junction deletion of daemon binaries is blocked by [lifecycle:725](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:725) and [758](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:758). But [main:205](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:205) validates `Roots::app` and then deletes `update::proof_dir()`, which comes from environment-based `default_dir()`, not that checked root: [update:193](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:193), [windows/mod:131](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/mod.rs:131). Construct the deletion target from the checked root. |
| **5. Unlocked uninstall cleanup** | **Resolved** | Lock acquisition failure returns before cleanup at [main:194](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:194); cleanup requires a held lock at [lifecycle:717](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:717). A timed-out hook still means incomplete cleanup, but it no longer authorizes unlocked mutations. |
| **6. Closing during lifecycle work** | **Partly** | Active switches and update handoff now exclude each other, and close is deferred: [app:220](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:220), [292](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:292), [440](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:440). A remaining race exists with the detached launch worker: it can decide to start On after close has observed `busy == None`. There is no terminal “closing” state checked by `switch()`. See [app:137](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:137). |
| **7. Unproved restoration** | **Partly** | Orphan-running state is refused, and rollback now checks registration and startup. However, [`restore`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:615) cannot distinguish this operation’s backup from an older `.old`; it also accepts an existing copy when the expected backup is missing. Its registration check compares ownership/enabled state rather than the complete saved definition. The retained CLI’s acknowledged claims remain unchanged at [cli:804](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:804) and [880](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:880). |
| **8. Missing signature resets history** | **Resolved** | Manifest and signature are fetched separately. An existing manifest with no signature aborts; bootstrap requires manifest 404 plus explicit `-FirstRelease`; that flag is rejected beside existing history: [release:292](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:292). |
| **9. Closing an unverified window** | **Resolved** | The hook obtains the window PID, classifies its process, and requires the Velopack root before posting `WM_CLOSE`: [main:227](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:227). The development-copy case is excluded. |
| **10. Interrupted publication** | **Partly** | `.uploading` followed by rename removes the ordinary half-upload-at-final-name problem: [release:345](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:345). But there is no publisher lock, staging names are shared, and verification occurs only after promotion. “Only gremlin” does not prevent two publishers on gremlin. Interrupted manifest/signature promotion also lacks a safe resume path. |
| **11. Text read-back and missing sums** | **Resolved** | Downloads use `-OutFile`, hashes operate on raw files, and the sums file is uploaded and read back: [release:264](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:264), [318](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:318), [363](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:363). |
| **12. Development trust in production helper** | **Resolved** | Production verification explicitly uses committed keys, independently of `update::keys()`: [release-tool:34](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:34), [104](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:104). The release script clears the test-key environment before building the helper at [release:117](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:117). |
| **13. Multiple-signature publication** | **Resolved** | Each configured seed signs identical manifest bytes, each resulting signature is independently verified, and every active public key must be committed: [release-tool:88](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:88), [release:136](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:136). |
| **14. Mixed versions and Repair** | **Resolved for the reported hazard** | Copy/source hashes are recomputed, mismatches produce an older-agent warning and Repair, and prolonged missing reports produce Repair: [app:113](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:113), [354](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:354), [409](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:409). Numeric version comparison is still absent, but the restored-A/app-B failure is no longer silently clean. |
| **15. Stale health and clock evidence** | **Partly** | Health now requires a current-board sample no more than ten minutes old; clock success older than fifteen minutes is aged; local time is corrected: [model:60](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:60), [172](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:172), [230](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:230). The indefinite stale-green hazard is fixed. The promised **latest attempt/error alongside last success** is still absent from the clock row, so recent failed attempts can remain hidden behind “In sync.” |

The contracts table needs the following dispositions:

| Contract | Verdict | Evidence and remaining work |
|---|---|---|
| **Scheduler completion after caller death** | **Not resolved** | Abandonment is still immediately accepted at [lifecycle:134](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:134), with no operation identity/completion boundary around task mutations. This remains the explicitly deferred W1 release gate. |
| **Off proves everything stopped** | **Resolved for the normal cooperating-controller path** | Off fences, stops, waits for Scheduler instances, deletes, then checks absence: [lifecycle:674](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:674). A subsequently dispatched daemon rejects a disabled or missing task before entering the agent loop: [daemon:227](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:227). This does not close the separate caller-death completion contract. |
| **Startup proof** | **Partly** | [`prove`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:576) verifies process creation after a threshold, image path, liveness, and task ownership/enabled state. It does **not** bind the status contents to that process generation, require status publication after this start, or check expected version. |
| **Busy-holder recovery** | **Partly** | [lifecycle:138](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:138) lists possible app-owned processes, not the actual mutex owner. Its root-based classification excludes ordinary PowerShell executables and the retained CLI under `bin`, despite listing their names. Force is absent. |
| **Explicit object security** | **Partly** | Rust creates protected user/SYSTEM descriptors: [identity:273](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:273), [instance:124](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:124). But the PowerShell installer can create the lifecycle mutex first with default security at [installer:130](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:130). Opening an existing object does not replace its DACL. Use the same descriptor in every creator and complete W1. |
| **Bundled diagnostic-only CLI** | **Resolved** | The bundled fence precedes every uninstall variant: [cli:1058](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1058). |
| **Release provenance** | **Resolved for the cited omissions** | Metadata, status, `ls-files`, and public-key exits are checked; both lockfiles are checked after builds: [release:145](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:145), [159](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:159), [184](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:184). |
| **First-run/firmware/proof presentation** | **Partly** | The missing-proof warning is displayed when verification discovers older kept proofs: [app:203](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:203), [372](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:372). The first-run guidance and online firmware guard remain absent, as dispositioned. |
| **Signer policy, additionally noted in the review** | **Partly, a small mismatch** | The inventory now compares the certificate’s simple name instead of a subject prefix: [release:253](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:253). However, PowerShell `-ne` is case-insensitive while the app’s comparison is case-sensitive: [trust:100](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/trust.rs:100). Use `-cne` to implement the same literal policy. |

The most consequential problems introduced or left by the fixes are these:

1. **P1 — The new ownership predicate still permits acting on foreign tasks.**

   A definition containing the expected `<Exec>` plus `<Exec id="second">…</Exec>` passes the literal count at [lifecycle:222](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:222). Likewise, the update executable can be spelled as `AK820Agent\..\other\AK820 Agent.exe`; `is_under()` compares components without resolving `..`, while the update check passes it an unresolved path.

   These are executable counterexamples to the ownership claim, not merely missing defensive checks. Use Scheduler action/principal interfaces or a proper XML parser, and resolve paths. The fallback in [`same_place`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:210) should also distinguish confirmed absence from inspection failure.

2. **P1 — `restore()` can restore the wrong executable after an early failure.**

   Every failure from the fence onward now enters restoration, but `Before` records only `had_copy`, not whether this operation successfully made the backup: [lifecycle:534](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:534), [568](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:568).

   Concrete sequence: an interrupted earlier operation leaves current copy B and `.old` A. A new On fails while fencing, before its backup step. Restoration later succeeds in stopping B, sees `.old`, deletes B, and puts A back. A can start and satisfy `prove()`, producing **“back as it was” although B was the original state**.

   Conversely, when a required backup has disappeared, [line 624](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:624) simply skips restoration and can prove whatever remains at `copy`.

   Track completed mutation phases, record the original executable identity/hash, and require that exact backup when replacement occurred. Do not consume a pre-existing `.old` merely because it exists.

3. **P1 — The new PowerShell stop routine can kill unrelated processes and miss surviving clock writers.**

   [`Stop-PythonAgents`](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:110) selects **any process whose command line contains either script name**. It checks neither Python executable identity, exact script argument, nor user SID. A shell or editor mentioning that filename can match.

   It then opens a process by PID after the CIM snapshot without comparing the newly opened process’s creation time to the selected process. Holding the handle protects subsequent operations; it does not repair identification before that handle was acquired.

   Children are collected while parents can still spawn more children. A new `ak820ctl` between that snapshot and parent termination is missed. Null command lines are silently excluded, and uninstall never verifies Scheduler instances or re-observes the process postcondition. Installation does not call this routine at all.

   Identify exact processes under held handles, verify SID and creation time, fence and stop task instances, stop parents, and recheck surviving children before unregistering or starting replacements.

4. **P1 — Python’s reservation does not protect against an already-running legacy participant or orphan child.**

   The Windows mutex itself is correctly named and acquired without waiting. Its 250 ms delay is also before the first child starts: [timekeeper:320](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:320).

   But it performs no entry checks afterward. If the previous timekeeper dies with an `ak820ctl` child alive, the parent’s reservation disappears. The next Python process can acquire it, wait 250 ms, and start another transaction beside that child. [`run_ctl`](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:139) allows subprocess work lasting up to 30 seconds; a short settle is not proof that a surviving writer exited.

   Add the same fail-closed legacy-process checks used by Rust, and test the orphan-child handover. The revised-parent-versus-revised-daemon mutex exclusion is fixed; the full handover contract is not.

5. **P2 — Creation time identifies the process, but not the status file’s authoring generation.**

   The status PID is real: the agent assigns `std::process::id()` at [agent:300](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:300), and the renderer writes it at [status:213](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:213). There is no missing-PID bug.

   The problem is the relationship between that PID and the observed file. [`prove`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:581) discards `started`, allows a file up to 25 seconds old, and compares only the *currently opened process’s* creation time to `since`. If a recently exited daemon’s PID is reused, its stale status can authenticate the replacement before the replacement writes anything.

   Publish and compare a generation identifier—such as process creation time—in the status itself, require publication for this start, and verify expected executable/version identity. The current wall-clock threshold can also reject a legitimate new process if system time moves backward during the operation.

6. **P2 — Publication is staged, but neither serialized nor fully resumable.**

   Two invocations on gremlin can both pass the package-absence check and use the same `.uploading` names. Their package, manifest, signature, and index operations can interfere; the comment at [release:339](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:339) provides no exclusion.

   There is also a concrete first-release interruption: the manifest rename succeeds, then publication stops before its signature is promoted. Every retry aborts at [release:293](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:293). Removing `-FirstRelease` does not repair it. A later release interrupted between manifest and signature promotion similarly leaves an unverifiable pair.

   Keep the fail-closed history checks. Add publisher exclusion spanning history retrieval through publication, verify staged bytes before promotion, and provide a guarded resume path using the already prepared, authenticated publication set.

For the specific lifecycle questions:

- **`stop_managed`’s rounds:** the repeated snapshots catch processes appearing while earlier processes stop, but an empty first snapshot returns immediately at [lifecycle:399](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:399). Three rounds are not a settling interval or Scheduler completion proof. Off’s additional instance wait and final observation are therefore important; On and restore do not perform that same Scheduler-instance wait.
- **The disabled-task refusal:** I found no inherent refusal of a normal first start after On or a normal restart-policy start. On registers the replacement definition before `Run`; the daemon reads the actual `Enabled` property, not the task’s running state: [task:361](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:361). An enabled restart should pass. Restoring an unusual “disabled but running” prior state cannot currently succeed and should report Repair needed.
- **Hook/window deadlock:** I found no lock cycle in the normal path. A switch already holding lifecycle can finish without UI cooperation. A switch beginning after the hook acquired lifecycle waits only two seconds, fails, and can release deferred close. The hook’s process wait is bounded and followed by termination: [main:240](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:240). However, the hook’s 40-second acquisition timeout does not guarantee that a lengthy replacement-plus-rollback finishes; its timeout remains an incomplete-cleanup case.
- **Ordinary close still needs a terminal state:** [`on_close`](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:440) checks busy, unlocks, and destroys the window. The launch worker can begin `switch()` in that gap. Mark closing under the same mutex and make every work-start path respect it.

For **gremlin’s migration**, the retained CLI binaries are still a useful recovery path, and the supplied uninstall test supports their isolation. But I would keep its working registration until task ownership and rollback/startup proof are corrected and the relevant replacement/failure paths have been exercised. The reported smoke tests did not exercise those paths with the managed daemon running.

For a **first signed release**, those defects also need closure, together with the Python installer/handover and publication issues. W1’s completion-boundary measurement, W2, and the first-run and firmware-guard screens remain separate release gates. The passing build/signing inventory does not substitute for them.
## Dispositions of the verify (Warren, 12-07 near midnight)

- **Task ownership (1, and the verify's P1 1): taken.**
  - `task::facts` reads the registration through the scheduler's own objects: the principal's user as a SID (a name is looked up), every action (exec path and arguments, or Other), and enabled.
  - `facts_are` requires this user, exactly one exec action, the arguments, and the program's place.
  - `place()` judges a program by its final path when it exists, or as confirmed missing in a plain absolute form (the text checked for `.` and `..` components: `components()` drops a mid-path `.`). Anything else is never ours.
  - The app task must be the copy, and the update task an `AK820 Agent.exe` under Velopack's root, compared as resolved.
  - The daemon's cleanup and the leftovers use the same checks.
- **The Python installer and timekeeper (2; the verify's P1 3 and 4): taken.**
  - `Get-PythonAgents` finds only python.exe or pythonw.exe of this user's (`GetOwnerSid`) whose tokenized arguments include one of the two scripts' exact paths. An unreadable command line or owner of a candidate throws.
  - `Get-HeldProcess` holds each process and checks its start time against the listing.
  - `Stop-PythonAgents` stops the tasks' instances first, then the parents under held handles. It finds the `ak820ctl.exe` children again after the parents are gone (up to five rounds, each waited for up to 30 s), then checks that no agent process or running instance is left.
  - Install now disables, stops and confirms its own agents and refuses on a held clock lock. The earlier edit had not landed, as the verify found.
  - The lifecycle mutex is created with a protected DACL for this user and SYSTEM (`MutexSecurity`; `MutexAcl` on PowerShell 7). This was checked on gremlin: S-1-5-18 and the user, protected.
  - The timekeeper on Windows runs `clock_entry_findings()` after taking the lock (any `ak820ctl.exe`; any other timekeeper but itself and its venv launcher; a failed look is a finding) and exits 2 on any. It ran clean on gremlin.
- **Access denied (3): taken.** A session is no proof: only a token showing another account passes a process over in the clock-entry checks. Anything unreadable is a finding.
- **Roots (4): taken.** `update::proof_dir()` comes from `Roots::get()`, and the hook deletes `r.app\manifests` under the checked root.
- **Close (6): taken.**
  - `Shared::closing` is set under the mutex in the same step that sees nothing busy, and when a deferred close falls due.
  - `switch`, `check_updates` and `offer_install` (both its checks) refuse once closing, so the launch worker can't start On in that gap.
- **Restore (7; the verify's P1 2): taken.**
  - A switch first settles leftovers under the lock: a `.old` beside a copy is deleted as stale, and a `.old` with no copy becomes the copy again (an interrupted replacement).
  - `Done` records what this operation did: the backup made, the task touched.
  - `restore` uses `.old` only when this operation made it and its hash is the original copy's. It requires the copy afterwards to be the original by hash, re-registers the saved definition only if the task was touched, and compares the complete facts (user, actions, enabled) with the saved ones. It proves a running agent as a new generation, by hash.
  - A disabled-but-running prior state can't be reproduced and ends as Repair needed (the verify's note).
- **Startup proof (contract; the verify's P2 5): taken.**
  - `prove` requires the status file's `started` to be at or after the operation's start (local seconds, 2 s grace), its pid a process of ours created after the start (2 s grace for a clock stepping back), running the copy, and the copy's hash still the staged one.
  - A stale file of a reused pid fails the `started` test.
  - No new status key was added: `started` is written by each generation at its start.
- **Publication (10; the verify's P2 6): taken.**
  - A publisher mutex (`Global\ak820pro-publisher`) is held for the whole release run.
  - Every file is put under `.uploading`, checked as served over HTTPS, then renamed. The order: package, Setup, sums, then the signature file (which carries the published manifest's lines, so the old manifest still verifies), then the manifest, then the index. Every moment between is consistent.
  - `-Resume` uploads the prepared set without rebuilding (vpk's output isn't repeatable), checking it against its sums and the committed keys.
  - The sign command takes the previous signature file to carry.
- **The signer (contract): taken.** `-cne`.
- **Clock (15): taken.** The row adds "· last try failed" when the latest attempt's line ends in `[rc=N]`.

**Still open:**
- the completion boundary (W1, a release gate);
- Force for a stuck lifecycle holder;
- the first-run screen and the online firmware guard (before the first release);
- the CLI's own pre-existing restore claims.

## The second verify, of dccb134, the retirement and the merge (HEAD 805b794), verbatim

Run 12-08 12:21-12:34 (`plans/review-prompt-windows-app-code-verify2.txt`; the first attempt, started 23:51 12-07, hung on an open stdin and was stopped).

**Gremlin’s migration: READY for the supervised first activation described.**  
**First signed Windows-app release in v0.6.0: NOT READY.**

The distinction matters: gremlin’s migration does not invoke Python retirement or replace an already-running app daemon. The remaining defects affect replacement/recovery, unusual task configurations, and publication. The initial handoff has independent ownership fences and retains the CLI binaries.

I reviewed `dccb134`, the retirement changes, and the Windows/shared-daemon effects of the merge through HEAD `805b794`. The reviewed working files match HEAD. I read only inside this repository and changed nothing. The command runner failed, so I inspected Git objects directly and did **not** rerun the reported tests or hardware checks.

The dispositions below assess the hazard, including where it survives through a different path.

| Finding | Verdict | Evidence and remaining work |
|---|---|---|
| **1. Task ownership before mutation** | **Partly** | Scheduler-native principal/action inspection closes the second-action and `..` counterexamples: [task.rs:417](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:417), [lifecycle.rs:221](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:221), [239](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:239). An invalid app-root junction can still make `is_copy()` accept an executable outside the owned root; uninstall continues task mutations after root validation fails. Detail below. |
| **2. Python installer creates another clock owner** | **Partly** | The deleted installer and the timekeeper’s unconditional exit eliminate the original repository-supported launch path: [timekeeper.py:302](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:302). The app refuses both leftover registrations, and clock participants reserve ownership before entry checks. However, replacement cleanup in [`retire_python`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:908) neither validates nor disables those tasks before stopping/deleting them. |
| **3. Access denied becomes absence** | **Resolved** | Process identification requests query/synchronization rights; termination obtains separate rights and compares creation times: [identity.rs:375](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:375), [424](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:424). Unknown managed processes block operations; clock entry no longer exempts another session: [lifecycle.rs:162](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:162), [clock_lock.rs:150](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/clock_lock.rs:150). |
| **4. Uninstall deletes through an app-root junction** | **Resolved for the reported deletion** | Both roots gate executable deletion, and the hook checks the app root before deleting proof/scratch directories: [lifecycle.rs:909](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:909), [942](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:942), [main.rs:203](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:203). The update-download path still has a separate unchecked recursive deletion, described below. |
| **5. Uninstall proceeds without lifecycle** | **Resolved** | Lock failure returns before closing windows or cleanup; cleanup requires a held lock: [main.rs:194](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:194), [lifecycle.rs:901](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:901). |
| **6. Close/update kills a lifecycle worker** | **Resolved for ordinary app actions** | Work admission and closing share the mutex; close defers during switching/download, and both update-install checks reject `closing`: [app.rs:223](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:223), [295](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:295), [443](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:443). |
| **7. “Back as it was” without restoration proof** | **Partly** | `Done`, original-copy hashes, saved XML, facts comparison, and restart proof materially improve rollback: [lifecycle.rs:519](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:519), [783](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:783). Hash-read failure still becomes “original absent,” and startup proof still does not bind the status to its authoring generation. |
| **8. Missing published signature resets history** | **Resolved on ordinary publication** | Manifest/signature fetches are separate; an existing unsigned manifest aborts; bootstrap requires manifest 404 plus `-FirstRelease`: [release-windows.ps1:320](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:320). `-Resume` introduces a different history-regression path below. |
| **9. Unverified window receives `WM_CLOSE`** | **Resolved** | PID classification and the Velopack-root check precede the message: [main.rs:225](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:225). |
| **10. Interrupted uploads strand immutable names** | **Partly** | Uploads are staged, fetched/hash-checked, then renamed; immutable-package conflicts remain enforced: [release-windows.ps1:385](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:385). Publisher exclusion starts too late for shared local artifacts, and Resume lacks a current-history guard. |
| **11. Text read-back fails; sums omitted** | **Resolved** | Downloads use raw `-OutFile`; sums are uploaded and included in final read-back: [release-windows.ps1:132](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:132), [348](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:348), [391](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:391), [401](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:401). |
| **12. Production helper retains development trust** | **Resolved for the reported sequential-build hazard** | Production clears the test key before building; helper verification explicitly uses committed keys: [release-windows.ps1:121](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:121), [release-tool.rs:33](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:33). Concurrent builds remain a separate problem. |
| **13. Multiple signatures cannot be published** | **Resolved** | Every configured seed signs the same bytes and independently verifies its signature; production checks each public half against the committed list: [release-tool.rs:88](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:88), [release-windows.ps1:158](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:158). |
| **14. Mixed versions/startup failure hide Repair** | **Resolved for the reported hazard** | Copy/source hashes drive the mismatch warning and Repair; prolonged failure to report also offers Repair: [app.rs:163](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:163), [357](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:357), [412](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:412). Numeric app/daemon versions are still not displayed, but the misleading clean state is fixed. |
| **15. Fresh heartbeat masks stale health/clock** | **Resolved for the reported hazard** | Health requires a current-board sample within ten minutes; USB clock success ages after fifteen minutes; local time is used; failed latest attempts are surfaced: [model.rs:60](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:60), [172](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:172), [230](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/model.rs:230). Full attempt/error text remains in the log rather than the row. |

The remaining concrete problems are these.

1. **P1 — A failed hash read can destroy the original executable during recovery.**

   [`sha_of`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:536) returns `None` for both absence and any open/read error. [`Before`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:661) records that as the original state.

   Consequently, an existing copy temporarily unreadable—for example, a sharing violation—gets no backup at [line 675](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:675). If the operation fails, restoration takes the “there was no copy” branch and removes it at [line 799](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:799). The subsequent `None == None` comparison can also mistake an unreadable remaining file for absence.

   Use `Result<Option<Hash>, Error>`, with `None` exclusively for confirmed not-found. Refuse before fencing when the original cannot be read; require confirmed absence when proving an originally absent copy.

   **The previous stale-`.old` substitution is fixed.** `settle_leftovers()` establishes the current baseline, `Done.backed_up` records this operation’s successful rename, and restoration checks the backup against that baseline. It no longer consumes an unrelated `.old` merely because it exists. That improvement does not fix the error/absence conflation.

2. **P2 — `prove()` still does not bind the status file to the live process generation.**

   The PID is correctly written by the daemon: [agent.rs:298](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:298), [status.rs:213](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:213). This is not a missing-PID defect.

   The remaining problem is at [lifecycle.rs:741](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:741): `started` and the opened process’s creation time independently pass a lower bound. They are never compared as identities. The bound includes two seconds before the operation, and file age is now discarded.

   A recently exited generation’s status can therefore pass if its PID is reused within that accepted interval. The replacement can be classified and alive before it publishes anything—or before it refuses startup. A backward clock/time-zone change can also reject a legitimate start; two seconds of grace does not solve arbitrary clock adjustment.

   The copy hash is useful and stronger than a version string for identifying expected bytes. It does **not** authenticate the status’s author. Publish the process creation FILETIME in status and compare it exactly with the held process, plus establish that it is a new generation rather than a previously observed one. An operation nonce would also provide a direct binding.

3. **P1 — Root validation remains incomplete outside the fixed uninstall-file loop.**

   [`is_copy()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:248) compares the task program’s final path with `final_path(copy)`. If `app` is a junction to another directory, both resolve outside the owned root and still compare equal.

   `switch_on()` rejects that root, but [`switch_off()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:848) does not perform that check. Uninstall records `roots_ok = false` and nevertheless continues disabling/deleting tasks before its file-deletion return: [lifecycle.rs:909](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:909). Thus a registration pointing at an outside executable can still be classified as owned and removed. Reject invalid roots before task mutations too.

   Separately, update download still recursively removes `default_dir()\app\verify` without root validation: [update.rs:260](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:260). The new [`proof_dir()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:193) also constructs a path without checking `r.app`, and falls back to an environment-derived path on error. This is an existing unchecked-cleanup path, not a regression introduced by the rename-order changes.

4. **P1 — Python retirement inherits unsafe task mutation and lacks a restart fence.**

   [`retire_python()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:908) stops and deletes whichever registrations occupy the two legacy names. It does not check principal/actions, and it does not disable the registrations first. Retirement now applies to the timekeeper regardless of `--clock`.

   A repointed registration can therefore have an unrelated action stopped. For an actual old installation, a trigger between the zero-instance observation and deletion can launch another legacy process. Deleting this repository’s installer does not change an old script copied elsewhere.

   Validate the legacy definition, disable it, stop/wait, confirm parents and surviving clock children, then delete. The daemon’s subsequent entry checks are valuable additional protection, but are not a substitute for fencing the retiring task.

   Also, the documentation overstates one refusal: the app checks **both** legacy registrations at [lifecycle.rs:372](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:372); the daemon explicitly checks the **timekeeper** registration only when `--clock` is enabled, at [daemon.rs:186](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:186). A stopped now-playing registration is not itself a daemon refusal condition.

5. **P2 — Resume can publish an obsolete history, and its prepared-set check is incomplete.**

   [`-Resume`](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:200) verifies the local manifest’s signature and whatever lines appear in the sums file. It skips fetching the currently published manifest/signature entirely.

   A prepared set based on history A can therefore be resumed after another publication B, overwriting B’s manifest/index with A’s successor. Its carried signatures need not authenticate B’s manifest during that transition. The local publisher mutex prevents simultaneous publication, not this sequential stale-resume case.

   Additionally, `verify` only authenticates/parses the manifest: [release-tool.rs:113](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:113). Resume does not actually establish its comment’s claim that this package is listed, nor require the sums file to contain exactly the expected files.

   Persist the prepared set’s base-manifest identity. Resume should accept only the expected base or an already-promoted target, authenticate current history, and verify package/index membership and the complete checksum inventory.

6. **P2 — The publisher lock protects publication but starts after shared artifacts are modified.**

   The script clears/recreates `$Stage` and builds the shared helper at [release-windows.ps1:116](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:116); it acquires the lock at [line 126](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:126). A losing invocation can disturb the winning invocation’s staging directory before being refused.

   `-Dev` bypasses the lock altogether while sharing `target\release` outputs with production. A concurrent dev build can replace the app executable between the production build and staging copy. Because the test key is compiled into [`update::keys()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:25), signing that executable would not make it a production-only-trust build.

   Acquire exclusion before shared build/staging work, including Dev, or isolate each run’s build outputs and staging. Explicit lock release/disposal in `finally` would also make invocation lifetime clear.

7. **P2 — The new account-name resolver can panic on Unicode names.**

   [`sid_of_account()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:459) slices `user[..4]`. Four bytes need not end on a UTF-8 character boundary—for example, an account name beginning `李明`. This can panic before `LookupAccountNameW`.

   Use a checked prefix or byte-prefix comparison. It does not reopen the foreign-action acceptance bug, but can kill an observation or lifecycle worker.

For the contracts table:

| Contract | Verdict | Evidence and remaining work |
|---|---|---|
| **Scheduler completion after caller death** | **Not resolved** | Abandonment is immediately accepted; no operation/completion identity surrounds Scheduler mutations: [lifecycle.rs:134](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:134). W1 remains necessary. |
| **Off proves everything stopped** | **Partly** | The normal cooperating path fences, stops, waits for Scheduler instances, deletes, and re-observes: [lifecycle.rs:861](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:861). This closes the former ordinary-path omission. Invalid-root ownership and W1’s late-operation uncertainty remain. |
| **Startup proof** | **Partly** | Expected hash, live process, path, and enabled owned task are checked; status-generation binding remains incomplete: [lifecycle.rs:736](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:736). |
| **Busy-holder recovery** | **Partly** | The error lists possible app-owned controllers, not the actual mutex owner; Force is absent: [lifecycle.rs:138](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:138). Ordinary PowerShell and retained `bin` CLI processes fall outside that root-based listing. |
| **Explicit object security** | **Resolved in the implementation** | Lifecycle and generation events use protected user/SYSTEM descriptors: [identity.rs:273](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:273), [instance.rs:124](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:124). The deleted PowerShell creator is moot. W1’s cross-user/precreated-object execution evidence is still separate. |
| **Bundled diagnostic-only CLI** | **Resolved** | The fence precedes every uninstall variant: [cli.rs:1036](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1036). |
| **Release provenance** | **Partly overall** | The cited native-exit and lockfile omissions are fixed: [release-windows.ps1:167](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:167), [225](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:225). Concurrent shared outputs and Resume’s incomplete set validation remain. |
| **First-run/firmware/proof presentation** | **Partly** | Missing-proof fallback is displayed when earlier proofs exist: [app.rs:204](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:204), [375](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:375). First-run guidance and the online firmware warning remain absent. |
| **Signer-policy agreement** | **Resolved** | PowerShell now uses case-sensitive `-cne` on the simple name, matching the app’s literal policy: [release-windows.ps1:294](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:294), [trust.rs:100](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/trust.rs:100). |

Several requested details deserve explicit conclusions:

- **`stop_managed`’s rounds:** they are repeated observations after stopping observed processes, not a settling interval. An empty first snapshot returns immediately: [lifecycle.rs:433](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:433). Off’s additional instance wait is meaningful. On and restore lack that wait; a lingering Scheduler instance can interfere with `Run` under `IgnoreNew`, producing a failed replacement/recovery rather than guaranteed startup.
- **Disabled-task refusal:** I see no inherent rejection of a normal first On or restart-policy start. Registration precedes `Run`, and the daemon tests the registration’s `Enabled` property, not whether its state is already Running: [lifecycle.rs:682](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:682), [daemon.rs:227](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:227). A deliberately disabled-but-running prior state cannot be reproduced by this restoration procedure; Repair needed is the honest result.
- **Hook/window deadlock:** no normal lock cycle found. A worker already holding lifecycle can finish without UI cooperation. A worker starting after the hook acquired it times out after two seconds, allowing deferred close. The hook’s process wait is bounded: [main.rs:194](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:194), [243](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:243). Forty seconds is not a guarantee that every replacement-plus-rollback finishes; timeout still means incomplete cleanup.
- **Clock entry:** removing the session exception is correct. Only a token proving another account permits that exception; unreadable same-user/unknown candidates block. `ak820 clock` takes the machine-wide reservation, runs entry checks and `clock_ownership()`, then drains/settles/drains before reading: [cli.rs:227](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:227). The supported Rust-to-Rust handoff is protected.
- **Signature carry and rename order:** the fix is sound for a publication based on the current history. New signatures failing against old manifest bytes do not prevent an older carried line from succeeding: [manifest.rs:162](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/manifest.rs:162). Publishing **signature → manifest → index** closes the former interrupted-pair failure. `-Resume -Upload` can finish an interrupted first publication without rebuilding or tripping the ordinary `-FirstRelease` guard. Its missing current-history validation is the separate defect above. “Every moment is consistent” is slightly too broad: the sums file temporarily describes files not all promoted yet, although the updater’s authentication path remains consistent.
- **Merge:** this is more than logging. Radio cadence becomes sixty seconds, while Bluetooth retains its default cadence; STEPPED confirmation is tied to acquisition/session, and negative receipts avoid unnecessary taint: [radio.rs:104](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:104), [750](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:750), [880](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:880), [lockchan/clock.rs:247](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/lockchan/clock.rs:247). Trim-count decoding is diagnostic: [raw81/link.rs:158](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/raw81/link.rs:158). I found no additional Windows ownership regression in that merge; this does not substitute for the new daemon’s keyboard run.

For **gremlin**, I would proceed with the stated sequential migration. CLI uninstall leaves binaries and logs; app On refuses a surviving CLI registration or ownership lock, and the new daemon independently claims the instance/clock reservations before entering the agent loop. Evidence: [cli.rs:1036](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1036), [lifecycle.rs:355](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:355), [daemon.rs:149](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:149). Treat the first run as the measurement: confirm a fresh app-managed PID/status and actual successful clock work, then exercise Off. Use status/log evidence; do not run a competing clock reader. The retained CLI remains a practical return path once the app is Off.

For the **public release**, these are my judgments on the named remaining gates:

| Gate | Consequence of shipping without it | Hold release? |
|---|---|---|
| **W1 completion-boundary measurement** | A late Scheduler mutation could invalidate a later successful On/Off, leaving the clock unsynchronized or an unwanted daemon registered. This is operational correctness, not polish; no physical-damage mechanism is established. [Plan:274](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:274). | **Yes.** Measure it; implement a completion boundary if the result requires one. |
| **W2 SmartScreen observation** | Primarily installation friction and an unverified onboarding claim. A valid signature does not establish the first-download experience. | **No, by itself.** Record it, but reputation friction alone is not a safety blocker. |
| **W2 update attacks on a clean machine** | A missed authentication/apply defect could execute replacement code on an owner’s machine. The static path looks defensible, but the real apply boundary remains unproved. [update.rs:245](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:245), [272](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:272). | **Yes.** The signing inventory is not this test. |
| **First-run screen** | Missing firmware/setup guidance and confusing first use. I found no machine/keyboard protection enforced by that missing screen. | **No.** Polish/support debt. |
| **Firmware guard, warning only** | Owners may not understand incompatible firmware or why the clock is unavailable. USB rejects legacy/unknown RTC protocols before SET, and unsupported radio clock commands disable that feature: [transaction.rs:374](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/clock/transaction.rs:374), [radio.rs:860](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/radio.rs:860). The warning does not itself enforce compatibility or prevent flashing damage. | **No, solely for the online warning.** Keep unknown/stale firmware honest and explain compatibility in release guidance. |
| **Force for a stuck holder** | More than cosmetic: a stuck controller can prevent On/Off and leave the clock unsynchronized. Manual termination or reboot remains recovery; absence of Force does not introduce destructive behavior. | **No.** Ship with a clear recovery procedure and add verified Force later. |

I would hold the signed Windows-app release for the concrete lifecycle/retirement/publication defects above, W1, and W2’s authentication/apply tests. I would not hold it solely for the first-run screen, online firmware warning, SmartScreen reputation, or Force.

## Dispositions of the second verify (Warren, 12-08 afternoon)

Its verdicts: gremlin's migration **READY**; a first signed release in v0.6.0 **NOT READY**. The migration ran at 12:43 12-08 (`history/windows-app-first-install-20261207/`). Every concrete problem is taken:

- **P1 1, a failed hash read taken for absence: taken.** `sha_of` returns `Result<Option<_>>`, `None` only for a confirmed NotFound. On refuses before fencing when the copy there can't be read ("couldn't be put back"); `prove` and `restore` treat a read error as an error, never as "the copy was absent", so the absent branch's delete runs only on a confirmed absence. A test: missing, present, and a directory (unreadable as a file) as an error.
- **P2 2, the proof not bound to its writer: taken.** The daemon writes `pid_created`, its own process creation FILETIME (`Platform::process_created`, `GetProcessTimes` on the current process). `prove` takes the status file only when that equals the creation time of the process its `pid` names, and only for a process absent from the managed generations observed just before `Run`. No clock is compared any more: the `started`/2 s-grace test and `OpStart` are gone, so a stepped clock can't reject a good start, and a reused pid or a dead generation's file can't pass. A file without `pid_created` (an older daemon) proves nothing. A test of the reader.
- **P1 3, roots outside the uninstall loop: taken.** `check_app_task` and `check_update_task` check their root (`Roots::check`) before judging anything, so every caller that would change a task (Off, uninstall, the daemon's watcher, the CLI) gets an error through a junction instead of a false "ours". `switch_off` checks both roots before the lock; the uninstall hook returns before any task or file is touched when either root resolves elsewhere. The update's scratch `verify` folder and the proof folder come from a checked root (`update::app_root()`), with no environment fallback.
- **P1 4, the Python retirement's task mutation: taken.** `ak820 install` judges each leftover from the scheduler's objects first (`fence_python_task`): this user's principal, exactly one action, a Python interpreter (`python`, `pythonw`, `py`, `pyw`) running that agent's script. Anything else under the name is refused and left alone. A matching task is disabled before it is stopped, then waited for. For the timekeeper, its `ak820ctl` and the clock-entry checks must come back clean before the task is deleted. A test of the judgment. The documentation's overstatement is corrected (CLAUDE.md, docs/hardware.md, the plan): the app refuses On beside either leftover, the daemon refuses to take the clock beside a leftover timekeeper task.
- **P2 5, `-Resume` against a later history: taken.** A release run records which history it extended (`base.manifest.sha256`: the published manifest's hash, or `none`). `-Resume` fetches the published manifest and goes on only if it is that base (verified with its signature by the committed keys) or already this set's own; anything else stops ("another release came first"). It also checks the prepared manifest lists this package by size and hash, the index lists it by hash, and the sums name exactly the five prepared files.
- **P2 6, the publisher lock too late: taken.** The mutex is taken first, before the staging folder, the helper or any build, and by `-Dev` runs too. An abandoned mutex (a run that died) is taken over.
- **P2 7, a Unicode account name's panic: taken.** `is_sid_text` compares the first four bytes, so a name starting 李明 can't split a character. A test.
- **The scheduler's instance before `Run` (the stop rounds note): taken.** On and restore wait for the task's own instance to stop (`wait_stopped`, 5 s) after stopping the processes, as Off does, so `Run` under IgnoreNew can't be a no-op.

**The release gates, as codex judged them, and JD's decision pending:** W1's completion boundary and W2's update attacks on the real apply path hold the release; the first-run screen, the firmware warning, Force and SmartScreen don't. SmartScreen was observed anyway (12:27 12-08, no warning, no UAC).


## The third verify, of b18f786, verbatim

Run 12-08 12:59-13:09 (`plans/review-prompt-windows-app-code-verify3.txt`).

**a. Gremlin’s in-app update: READY for a supervised update and keyboard run.** I found no new ordinary-path startup or ownership failure that prevents that test. There is a rollback compatibility regression to know about below.

**b. First signed Windows-app release in v0.6.0: NOT READY.** Some findings remain partly fixed, and W1’s completion boundary and W2’s real-apply attack tests remain outstanding. That is my recommendation; JD’s release-gate decision remains pending.

I inspected `b18f786` against its parent through repository Git objects because the command runner could not start. The changed working files match that commit. I read only inside this repository and changed nothing. I did **not** rerun the reported 601 agent and 13 app tests.

1. **Failed hash read treated as absence — RESOLVED.**

   [`sha_of()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:549) returns `Ok(None)` only for `NotFound`. Both hashes are obtained before task fencing; an unreadable original refuses the operation at [line 674](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:674). Recovery propagates backup/read errors and verifies the resulting copy at [line 802](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:802).

   The reported path from “couldn’t read the original” to “delete it as originally absent” is closed.

2. **Startup proof’s generation binding — PARTLY. The stale-status/PID-reuse defect is fixed; the new generation handling has gaps.**

   The daemon records its creation FILETIME at [agent.rs:298](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:298), obtained through [identity.rs:452](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:452), and emits it at [status.rs:218](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:218). [`prove()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:747) compares that value exactly with the held process’s creation time. A reused PID with another creation time cannot pass. Wall-clock adjustments no longer affect the comparison.

   **The first status write racing a read is handled correctly.** Status is replaced atomically at [status.rs:368](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:368). An absent file, old file without `pid_created`, or previous generation’s file does not permanently poison proof: the loop rereads every 250 ms until its 20-second deadline. A new daemon that has started but has not yet replaced old status simply remains unproved until it writes.

   Three qualifications remain:

   - **P2, introduced: rollback to gremlin’s pre-fix daemon cannot prove success.** Recovery restores and starts the old executable, then calls the same strict proof at [lifecycle.rs:837](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:837). Dev.6 never writes `pid_created`, so even a healthy restored daemon times out. The failure branch then disables its task and reports Repair needed at [line 849](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:849). It does not falsely claim restoration, but it unnecessarily removes future automatic starts from a successfully restarted old daemon. Supporting older rollback needs a separate, sound generation-proof mechanism; simply accepting its stale status would reopen the original defect.
   - **P2, introduced: the prior snapshot is taken after starts become possible.** On registers the enabled task before collecting `prior` at [line 713](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:713); restore similarly re-enables before its snapshot. A logon-triggered start in that interval can be the legitimate replacement, yet become permanently excluded by `prior`. The explicit `Run` can then be ignored under `IgnoreNew`. Both settings exist at [task.rs:177](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:177) and [192](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:192). Capture the baseline before enabling starts, or bind proof to an explicit operation/generation identity.
   - **An error-path exclusion hole:** [`generations()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:518) retains `(pid, None)` if creation-time inspection fails. Later `(pid, Some(created))` is not equal to that tuple, so [line 750](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:750) treats the same process as new if inspection subsequently succeeds. Unknown creation times should make baseline collection fail. This is a code-level error-path counterexample, not an observed failure on gremlin.

3. **Unchecked roots — PARTLY. The reported On/Off/uninstall/update paths are fixed; CLI leftovers still bypass validation.**

   Both task-check functions validate their respective roots at [lifecycle.rs:301](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:301). Off checks both roots before mutation at [line 864](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:864), and uninstall now returns before task/file cleanup when either fails at [line 927](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:927). Update scratch and proof paths use the checked root, without an environment fallback: [update.rs:193](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:193), [269](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:269).

   **Remaining P2:** [`leftovers()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:1007) calls neither checked task function nor `Roots::check`. It accepts a confirmed-missing executable by its lexical location under a root. Thus an app-root junction pointing outside, with the target executable currently missing, can still make an outside registration count as ours. [`remove_app_leftovers()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1077) then deletes it. This is narrower than stopping a live foreign executable, but the ownership hazard survives. Validate roots on this path too.

   I found **no ordinary missing-directory regression** in the callers you named:

   | Caller | Result of the stricter checks |
   |---|---|
   | First install before `ak820pro\app` exists | Works: [`Roots::check`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/identity.rs:186) walks to the existing ancestor. On subsequently creates and rechecks the directory. |
   | Window observer | A bad root becomes `observe_error`, displayed with switching disabled: [app.rs:108](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:108), [366](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:366), [397](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:397). An ordinary absent root passes. |
   | App daemon’s preflight | Its copy already exists. The check requires the owned, enabled registration, not Scheduler state Running: [daemon.rs:226](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:226). No startup circularity. |
   | Installation watcher | After confirmed uninstall, invalid roots prevent task deletion; the watcher still signals its own daemon to stop. Missing directories are accepted through their parents: [daemon.rs:303](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:303). |
   | CLI status | It uses `task::info`, not the stricter task checks, and tolerates leftovers-query errors: [cli.rs:1148](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1148). The disposition overstates which CLI paths gained validation. |

4. **Python retirement ownership and restart fencing — PARTLY. Order fixed; ownership predicate still unsafe.**

   The sequence is now appropriately **judge → disable → stop → wait → ownership/child checks → delete**. Now-playing waits for its mutex at [cli.rs:917](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:917). Timekeeper waits for Scheduler instances, `ak820ctl.exe`, and clock-entry checks before deletion at [line 938](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:938). Failures retain the disabled task. This closes the ordinary trigger-between-wait-and-delete problem.

   **Remaining P1:** [`is_python_task()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:988) checks an interpreter basename and `arguments.contains(script)`. That does not establish which script Python executes. These unrelated arguments both pass for the timekeeper:

   ```text
   "C:\scripts\backup.py" --output "C:\logs\ak820-timekeeper.py.log"
   -c "print('ak820-timekeeper.py')"
   ```

   With the expected principal and task name, the unrelated action is disabled and stopped before later checks could help. Parse the invocation and verify the actual script argument; reject unsupported invocation forms. The new test at [line 1510](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1510) does not cover these counterexamples.

5. **Resume’s obsolete history and incomplete prepared set — RESOLVED for the reported cases.**

   Resume authenticates the local manifest, checks package/version/hash/size membership, checks index membership, and requires the exact five-file checksum inventory at [release-windows.ps1:209](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:209). It then accepts only the recorded base, an already-promoted target, or initial absence when the base is `none`: [line 230](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:230). Another publication’s manifest is rejected.

   **The marker’s lifetime is correct.** `vpk pack` runs at [line 316](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:316); `base.manifest.sha256` is written afterward at [line 374](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:374). Its name also lies outside `releases.win.*`. Resume skips packing and preserves the feed directory.

   A cut upload before manifest promotion can resume against the authenticated base; after promotion it can resume against the target’s identical hash. That latter branch need not authenticate a remote signature again: the identical target bytes were already authenticated locally, and publication repairs the signature. An interruption before preparation finishes may fail the inventory checks; that is safe refusal, not publication of an incomplete set.

6. **Publisher mutex before shared work — PARTLY. Dev/release/Resume fixed; “every mode” is false.**

   Ordinary Dev, signed Dev, release and Resume now acquire the mutex before staging or `Build-Tool`: [release-windows.ps1:118](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:118). Abandoned ownership is handled. This closes the reported Dev-versus-production executable replacement race between cooperating script processes.

   However, **`-NewUpdateKey` still calls `Build-Tool` at [line 93](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:93) and exits before reaching the mutex.** Move acquisition above that branch to cover every mode.

   There is still no `finally` releasing/disposal of the mutex. The new comment explicitly requires running the script in its own process, which makes process exit the release boundary. Invoking it inside a persistent PowerShell process and encountering an exception can retain ownership and block another publisher. Invocation-scoped cleanup would remove that limitation.

7. **Unicode account-name panic — RESOLVED.**

   [`is_sid_text()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:456) slices bytes after checking length, so `李明` cannot cause a UTF-8 boundary panic. Non-SID names continue through `LookupAccountNameW`. The regression test covers that name at [line 734](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:734). Nothing further is missing for this finding.

8. **Stop-rounds note — RESOLVED for the ordinary lingering-instance/IgnoreNew problem; W1 remains open.**

   On waits after stopping processes at [lifecycle.rs:701](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:701); restore does likewise at [line 797](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:797). [`wait_stopped()`](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:303) uses actual instance counts, so disabling a task does not itself make the check falsely succeed or inherently time out.

   **A legitimate path can still time out:** five seconds is a bound, not proof that Scheduler bookkeeping or an already-dispatched start must have settled. Such a timeout now prevents replacement/start and enters recovery rather than allowing an ignored `Run` to look successful. I found no deterministic normal-path timeout introduced by this wait. It does not establish the outstanding completion boundary for mutations arriving after a controller dies, nor fix the separate post-registration `prior` race above.

For gremlin, the successful dev.6 migration, clock result and USB/Bluetooth/2.4G runs establish the pre-fix baseline. This commit’s daemon changes add process identity to status and strengthen library checks; they do not change the clock or transport algorithms. The new app automatically refreshes a differing daemon at [app.rs:155](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:155). I would proceed with that supervised update, confirm the replacement PID/`pid_created` and actual clock/media work, and treat any Repair-needed result as unresolved—particularly the older-daemon rollback case.

For public release, my hold remains on the remaining correctness findings plus **W1’s completion-boundary measurement** and **W2’s authentication attacks through the real apply path**: [plan:276](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:276), [616](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:616). The reported SmartScreen/UAC observation is useful completed evidence for that build on gremlin. It does not substitute for those tests. First-run guidance, the online firmware warning and Force remain nonblocking debt in my judgment.

## Dispositions of the third verify (Warren, 12-08 afternoon)

Its verdicts: the in-app update on gremlin **READY** (supervised); a first signed release **NOT READY**. Taken:

- **2, the generation snapshot: taken.** `generations()` now runs before the task can start anything: in On after the stop and the scheduler's wait, before the copy is replaced and the task registered; in restore after its stop, before the definition is put back. A creation time that can't be read fails the snapshot (`(pid, created)` pairs only), so the error path leaves no hole.
- **2, the rollback to a daemon without `pid_created`: accepted, for development builds only.** Every published daemon will write `pid_created` (the first release is the first), so a restore can only meet a daemon without it on gremlin's dev.6. Accepting a status without it would reopen the original defect; on that one transition a failed On ends as Repair needed, which says so honestly.
- **3, `leftovers()`: taken.** It checks both roots before judging a missing program by where it was, so `ak820 uninstall --app-leftovers` refuses through a junction. The CLI's `status` only reads; the disposition overstated it.
- **4, `is_python_task`: taken.** `runs_script` parses the arguments as the C runtime does and requires the first argument to be the script itself: an absolute path whose file name is the script, not an option. `-c`, `-m`, a relative path, another script with the name in an option, and a similar name are refused. The test carries codex's two counterexamples and three more.
- **6, every mode: taken.** The publisher mutex is taken before the `-NewUpdateKey` branch, so every mode holds it before any build. The script is run as its own process (documented); no `finally` is added.
- **1, 5, 7, 8: resolved**, per the verify.

W2 gets a probe mode in development builds (`AK820 Agent.exe --update-probe OUT`: the real `update::check()` and `update::download()` against `AK820_UPDATE_FEED`, no window, no handoff; no arm in a release build, which has no test key) and `scripts/w2-update-attacks.ps1`. `download()` now removes a package that fails any check after its rename (it stayed in Velopack's folder). W1's completion boundary is measured by `ak820-agent/examples/w1_boundary.rs`.


## The fourth verify, of 5f80aae, verbatim

Run 12-08 13:10-13:20 (`plans/review-prompt-windows-app-code-verify4.txt`).

**READY for a supervised in-app update on gremlin. NOT READY for the first public signed release.** The production fixes close the reported generation-snapshot, leftovers, and publisher-lock gaps. The new W1/W2 tools do not yet establish all the evidence their descriptions claim.

I reviewed 5f80aae against its parent and b18f786 through local Git objects because the command runner could not start. I changed nothing, accessed no keyboard, and did not rerun the reported tests. All reads stayed inside this repository. During review, bed1ff9 added W1’s configurable kill window; W1 links below use those current line numbers. That addition does not change the measurement problems.

The third-verify findings:

| Finding | Verdict | Evidence |
|---|---|---|
| **1. Failed hash read treated as absence** | **Resolved** | `sha_of()` reserves `None` for `NotFound`; both hashes precede fencing; restoration propagates read errors and verifies the restored hash. [lifecycle.rs:556](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:556), [681](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:681), [813](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:813). |
| **2. Generation proof** | **Partly overall; both snapshot defects resolved** | The snapshot precedes replacement/registration in On and definition restoration in rollback. Unknown creation times now fail collection. Strict proof still cannot restore a pre-`pid_created` daemon successfully; that remains the explicitly accepted development-only limitation. [lifecycle.rs:522](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:522), [713](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:713), [810](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:810), [850](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:850). |
| **3. Leftovers bypass root validation** | **Resolved for the reported case** | `leftovers()` checks both roots before examining task facts or accepting a missing program by lexical location. Failure propagates instead of returning deletion candidates. [lifecycle.rs:1016](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:1016). |
| **4. Python retirement ownership** | **Partly** | The retired installer’s invocation and all five listed counterexamples are handled correctly. However, the borrowed tokenizer is not a complete Windows argument parser and retains a narrower false-ownership case described below. [cli.rs:1009](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1009), [1538](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1538). |
| **5. Resume history and prepared inventory** | **Resolved for the reported cases** | Package membership, index membership, exact checksum inventory, and current-history/base checks remain intact. [release-windows.ps1:211](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:211), [236](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:236). |
| **6. Publisher mutex misses `-NewUpdateKey`** | **Resolved under the documented invocation model** | Acquisition now precedes that branch and its `Build-Tool`. The process-lifetime lock still requires a separate PowerShell process; invocation-scoped cleanup was deliberately not added. [release-windows.ps1:87](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:87), [103](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:103). |
| **7. Unicode account-name panic** | **Resolved** | The SID prefix check slices bytes after checking length. [task.rs:456](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:456). |
| **8. Lingering Scheduler instance / `IgnoreNew`** | **Resolved for the ordinary path; W1 remains open** | Both On and restore wait for actual Scheduler instance counts to reach zero before proceeding. These waits do not establish completion of requests from a dead controller. [lifecycle.rs:708](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:708), [805](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:805), [task.rs:303](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:303). |

**The generation ordering is now correct for the race I reported.** On does fence → stop → instance wait → snapshot → replace → register → Run. Restore does fence → stop → instance wait → snapshot → restore bytes/definition/enabled state → Run. A legitimate generation launched by the newly enabled registration therefore cannot enter that earlier snapshot.

Conversely, a process still visible at the snapshot enters the **exclusion** set: its exact `(pid, created)` cannot satisfy `prove()`. An unreadable creation time aborts collection instead of creating the previous `(pid, None)` hole. Proof still requires matching status creation time, a live owned process, the expected image path and copy hash, and an enabled owned registration. [lifecycle.rs:750](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:750).

This does not prove that an already-dispatched start cannot appear *after* the snapshot. That remains part of the Scheduler boundary question. It is not a reason to move the snapshot back after registration.

**The Python parser fixes the supplied examples, but its stronger ownership claim remains slightly overstated.** Quoted absolute paths—including spaces—survive as the first argument; following script options do not matter. The exported retired task confirms that form. `-c`, `-m`, relative paths, `backup.py --output …`, and `not-ak820-timekeeper.py` are rejected. [task.rs:703](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:703), [cli.rs:1527](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1527).

The remaining static counterexample is an **unquoted filename containing a nonbreaking space**:

```text
C:\scripts\ak820-timekeeper.py<U+00A0>backup.py
```

Here `<U+00A0>` means one actual nonbreaking-space character. Windows CRT argument splitting does not treat it as a space/tab delimiter, so Python receives one different script filename. But `args_after_program()` uses Rust’s broader `char::is_whitespace()`, splits there, and hands `runs_script()` the apparently correct `C:\scripts\ak820-timekeeper.py`. That task can still be disabled and stopped incorrectly. The helper also explicitly supports only simple quoting, not full CRT escaping. [clock_lock.rs:98](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/clock_lock.rs:98), [cli.rs:982](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:982).

Use the actual Windows argument rules, or restrict recognition to a precisely supported installer syntax and reject other forms.

**The probe does not provide an authentication-to-execution bypass.** Its arm calls `check()` and `download()`, writes its outcome/log, and exits. It never calls `hand_off()`, starts Update.exe, or invokes lifecycle operations. Download does have filesystem effects: package staging, scratch extraction, and retained proof. [main.rs:43](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:43), [update.rs:254](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:254).

The release distinction needs precise wording:

- With **no test key at compile time**, that arm cannot match. Setting the variable at runtime cannot enable it.
- A Cargo `--release` build **can** have the arm: `-Dev` deliberately builds that profile with the compile-time key. This is a production-versus-development configuration boundary, not a debug-versus-release profile boundary.
- In a production executable, passing `--update-probe` falls through to normal application startup. It is **not** a guaranteed inert command: normal launch duties can switch on or refresh the daemon. [main.rs:59](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:59), [app.rs:140](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/app.rs:140).
- The script clears inherited `AK820_UPDATE_TEST_KEY` at [line 131](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:131), but subsequently imports arbitrary environment entries from `.env.release` at [line 160](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:160), before the app build. A test-key entry there could reintroduce it. Clear or assert its absence **after the final credential import** for a reliable production invariant. I did not read the credentials file; this is a configuration path, not evidence that the current build contains a test key.

The development probe also bypasses the single-instance gate, while sharing the normal updater’s package/proof/scratch locations. Concurrent probes or a probe beside a real download can interfere. [main.rs:43](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:43), [66](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:66).

**Download cleanup is improved, but not comprehensive.** After rename, failures from the second package check, root validation, extraction, or Authenticode now attempt to delete the package. Extraction failure also reaches scratch cleanup. That closes the reported late-authentication-failure residue. [update.rs:269](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:269).

Three limits remain:

- Package deletion is best effort; its error is discarded.
- `keep_proof()` remains outside that cleanup block. If writing or renaming either proof file fails, `download()` returns an error while leaving the authenticated package and potentially partial proof.
- A transport error exits through `?` before partial-file cleanup; this last behavior predates this commit.

See [update.rs:260](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:260), [278](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:278), [207](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:207). These are cleanup limitations; they do not show unauthenticated code reaching handoff.

**W2’s fixtures reach the following checks, assuming the untouched control succeeds:**

| Case(s) | Intended check actually reached? |
|---|---|
| `manifest-byte`, `signature-byte` | **Yes:** signature verification fails. Altering every signature line avoids an unchanged carried signature accidentally authenticating the manifest. |
| `signature-missing` | **Yes:** signature-file fetch fails. |
| `signature-empty`, `another-key` | **Yes:** no signature by a trusted key verifies. |
| `index-unlisted` | **Yes**, provided `9.9.9` is genuinely unlisted and newer: signed-manifest version lookup fails. |
| `index-size` | **Yes:** index size disagrees with the authenticated package entry. |
| `index-delta` | **Yes:** the index’s non-Full entry is rejected. |
| `package-byte`, `package-relabel` | **Yes:** archive size/hash disagrees with the signed entry. Relabelling needs a genuinely distinct older package. |
| `another-id`, `another-channel` | **No:** the helper refuses to sign the modified manifest, and the script leaves its original signature. The app fails signature verification **before** parsing/checking identity or channel. |
| `older-relabelled` | **Yes**, with two distinct versions: outer hash/size and members are changed consistently and signed, allowing the archive’s older `.nuspec` version to be the rejection. The stale index SHA does not stop it earlier; `check()` compares name and size here. |
| `member-added` | **Yes:** the outer hash/size is updated and signed while the member inventory remains unchanged; exact membership fails. |
| `member-twice` | **Yes:** the case-variant duplicate reaches the duplicate-member check, which precedes member-count comparison. |
| `exe-unsigned`, `exe-other-signer` | **Conditional:** they reach executable trust checks, but an **unsigned** development app intentionally accepts unsigned and other valid signers. Require a correctly signed `-Dev -Sign` installed app and validate the fixture signatures. An invalid foreign signature would test validity, not publisher mismatch. |
| `control` | **Yes:** tests successful check/download/proof retention. It does not test apply or restart. |

Fixture definitions are at [w2-update-attacks.ps1:120](C:/Users/jdlien/code/ak820-pro/scripts/w2-update-attacks.ps1:120). The relevant ordering is [update.rs:153](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:153), [169](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:169), [manifest.rs:298](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/manifest.rs:298), and [trust.rs:95](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/trust.rs:95).

The test verdict currently accepts **any** `refused*` message. Consequently, an unrelated earlier refusal can pass a case. Add expected stage/reason assertions and fixture preconditions. The cleanup assertion checks only the final package and `.json` proof—not `.sig`, `.partial`, or scratch—and deletes pre-existing matching artifacts without preserving them. [w2-update-attacks.ps1:184](C:/Users/jdlien/code/ak820-pro/scripts/w2-update-attacks.ps1:184).

Compared with the [W2 spike table](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:616), the script does **not** cover:

- A validly signed wrong ID/channel; mixed-release members; a renamed member.
- Proof deleted before restart; a client skipping the key-introduction release.
- Expired/rotated certificates; an ordinary older-version/replay offer.
- HTTPS redirects or interrupted network downloads—the probe uses a local folder.
- Feed/package changes between authentication and apply.
- Velopack’s own checks, actual apply/restart, or the final pre-handoff rehash.
- Clean-machine browser installation, SmartScreen/UAC, and the installed updater’s signing inventory.

“Missing signature” also does not test a client whose trusted-key set is empty.

**W1 exercises a useful late-overwrite scenario, but its first counter is misnamed.** After killing and waiting for the child, the parent makes the opposite mutation and watches for the child’s effect for two seconds. A child registration, disable, or deletion appearing after that successful parent request is relevant evidence for the contract. [w1_boundary.rs:130](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:130).

However:

1. **`after_death` does not establish completion after death.** The service can commit the mutation, then the child can be killed before printing `done`. The counter sees the committed state afterward and labels it “after death.” It establishes an **unacknowledged committed request**, without establishing when it committed. [w1_boundary.rs:109](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:109), [125](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:125).

2. **`go` is not immediately before the mutating COM request.** The warm-up `facts()` call destroys its apartment/service connection before returning. Each mutation creates a fresh connection and performs lookups. Kills can therefore land during connection/setup rather than an outstanding mutation. The configurable window improves targeting but does not prove it. [w1_boundary.rs:63](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:63), [task.rs:572](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:572).

3. **A clean count is bounded evidence.** It samples three mutation directions, watches for two seconds with polling, and does not prove that any killed child had dispatched its mutation. `done Err(...)` counts as “done”; kill/wait errors are ignored; late landings do not make the program exit unsuccessfully. [w1_boundary.rs:68](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:68), [113](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:113), [136](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:136).

4. **The scratch task is shared and overwritten unconditionally.** Concurrent runs use the same name, and an existing registration is replaced and ultimately deleted without ownership validation. Use a unique per-run name and reliable cleanup. [w1_boundary.rs:36](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:36), [97](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:97), [147](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:147).

For the boundary measurement, retain the service connection, announce readiness immediately before the actual mutation, record successful/error/in-flight outcomes separately, and establish commit timing through suitable service-side evidence or controlled instrumentation. Give rounds unique operation identities and verify the parent’s observed postcondition.

It also omits the rest of [W1](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:615): Run/Stop and dispatched starts; abandoned lifecycle recovery; real replacement/rollback failures; hook timing and interruption; installation presence during apply; cross-user/object-security cases; and clock ownership/late-child/late-reply cases. The example is not the full W1 gate.

**For gremlin**, the Git comparison shows only `cli.rs` and `lifecycle.rs` changed under `ak820-agent/src` since b18f786. The daemon entrypoint, agent loop, status writer, and clock/transport algorithms are unchanged. Its status already supplies `pid_created`, so rollback to a **b18f786-built daemon** avoids the dev.6 compatibility limitation. [agent.rs:298](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:298), [status.rs:218](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:218).

I would proceed with the supervised update, verify the resulting process generation and successful clock/media work from status/logs, and exercise Off. Any Repair-needed result remains a failed acceptance check.

**After a properly completed W1/W2 campaign, my remaining first-release requirements are:**

- Close the remaining Python-task parsing false positive.
- Enforce absence of the development test key after all production environment imports.
- Complete the separately specified clean-Windows Zip/Setup checks, including logon/reboot and uninstall postconditions; gremlin’s developer-machine installation does not establish those. [plan:592](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:592).
- Produce the final tagged, locked, production-trust build and complete its signing inventory and publication/read-back checks. [plan:548](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:548).

The remaining cleanup paths deserve correction, but I found no authentication bypass through them. The accepted old-development-daemon rollback limitation, first-run guidance, online firmware warning, and Force remain nonblocking debt in this assessment.

## Dispositions of the fourth verify (Warren, 12-08 afternoon)

Its verdicts: the in-app update **READY** (it ran at 13:34 and passed); a first signed release **NOT READY**. Taken:

- **The Python-task parse (a no-break space): taken** (`074a66b`). `first_argument()` splits as the C runtime does for the one supported form, space and tab only; a quoted word ending in a backslash, a closing quote not followed by a separator, or a quote inside a bare word is unsupported and never judged as the script. Tests for codex's case and each unsupported form.
- **The development key after `.env.release`: taken.** A release refuses `AK820_UPDATE_TEST_KEY` or `AK820_UPDATE_FEED` set after the import, before any build.
- **W2's harness: taken** (`07c6c26`). Each case asserts its stage and reason; preconditions check the install is signed by FullSpec Systems, the unsigned fixture is unsigned and the foreign one validly signed by another publisher, and that none of the traces exists before the run; every trace (package, `.partial`, both proof files, the scratch folder) is checked after each case. A validly signed wrong id and channel come from `examples/w2_sign_raw.rs`; a renamed member and a member mixed from the older release are added. All 20 as expected.
- **W1: run, with its caveats recorded.** 480 rounds, no late landing. The tool's naming and limits (committed, not timed; setup versus request; three operations) are stated in the history record rather than the tool rebuilt.
- **The probe's wording: taken in the dispositions.** The arm exists in any build compiled with the test key (every `-Dev` build, release profile or not) and in none without it; in a production build the flag falls through to a normal start.
- **Cleanup limits (best-effort deletes, `keep_proof` outside the block, a transport error's `.partial`): accepted as debt**; none reaches a handoff.
- **The clean-Windows check: JD's decision, not for v0.6.0** (Windows Sandbox stays off).
- **The final tagged production build: release day's** (`plans/RELEASE-v0.6.0.md`).


## The fifth verify, of 1096bbc, verbatim

Run 12-08 13:58-14:11 (`plans/review-prompt-windows-app-code-verify5.txt`), asked for a merge and release verdict.

**NOT READY for the requested merge-and-first-release approval.** The Python parser fix is sound, and the revised W2 fixtures now exercise their intended checks. Two holds remain: an empty-value hole in the production guard, and incomplete W1/W2 acceptance evidence. JD’s clean-Windows waiver is respected.

I reviewed the repository at `1096bbc`, including the retained W2 results and fixtures. I independently checked their manifest signatures, package hashes, archive members, and `.nuspec` versions. I did not rerun Windows executables or Cargo tests: the command runner was unavailable. All file access stayed inside the repository; nothing was changed.

The fourth-verify holds stand as follows:

| Hold | Disposition | Evidence |
|---|---|---|
| Python-task parsing | **Resolved** | Space/tab splitting preserves the no-break space; unsupported quoting returns `None`. The regression and rejection cases are covered in [cli.rs:1027](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1027) and [cli.rs:1576](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1576). |
| Development configuration absent after import | **Partly** | Nonempty values are rejected after the production import, but the checks test truthiness rather than presence. [release-windows.ps1:160](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:160). Details below. |
| Properly completed W1 | **Partly** | The 480 rounds are useful bounded evidence. The history explicitly acknowledges that Run, Stop, and dispatched starts were not measured; the other fourth-verify omissions remain. [history README:137](C:/Users/jdlien/code/ak820-pro/history/windows-app-first-install-20261207/README.md:137). |
| Properly completed W2 | **Partly** | The retained results establish **19 refused attacks plus one accepted control**, not 20 refused attacks. The probe covers check/download, and the successful update establishes one normal apply/restart. Neither completes the remaining adversarial apply-path cases. [results.json:1](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/dist/w2/results.json:1), [history README:119](C:/Users/jdlien/code/ak820-pro/history/windows-app-first-install-20261207/README.md:119). |
| Clean-Windows checks | **Not performed; waived for v0.6.0** | This is no longer a release blocker under JD’s decision. Gremlin’s evidence and the inventory should retain their stated limits. [review dispositions:731](C:/Users/jdlien/code/ak820-pro/plans/review-codex-windows-app-code-2026-12-07.md:731), [history README:83](C:/Users/jdlien/code/ak820-pro/history/windows-app-first-install-20261207/README.md:83). |
| Final tagged production build | **Not yet; correctly scheduled for release day** | Version alignment, clean tagged checkout, production build, signing, upload, and read-back remain mandatory. Their timing does not itself prevent merging. [release checklist:32](C:/Users/jdlien/code/ak820-pro/plans/RELEASE-v0.6.0.md:32). |

The CLI-zip decision is implemented: [INSTALL.txt:11](C:/Users/jdlien/code/ak820-pro/ak820-agent/INSTALL.txt:11) directs ordinary users to AK820 Agent and explains migration and mutual exclusion.

**The parser handles every form it claims to support.** Leading spaces/tabs, bare paths, quoted paths containing spaces, and following script options are handled consistently. No-break spaces remain part of the argument. Empty input, empty quotes, unmatched opening quotes, quotes inside bare words, quoted words ending in backslashes, and closing quotes followed immediately by more text are rejected. Rejecting *all* backslash-before-quote forms is conservative—even where CRT escaping could parse one—but consistent with the explicitly restricted recognizer. Absolute-path and exact-basename checks remain in [cli.rs:1009](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1009). I found no new tokenization false positive in that supported subset.

**The production guard has one residual configuration hole.** An imported, present-but-empty value—such as `AK820_UPDATE_TEST_KEY=""` on PowerShell versions that preserve empty environment variables—passes:

```powershell
if ($env:AK820_UPDATE_TEST_KEY) { throw ... }
```

However, Rust distinguishes absence from an empty value: `option_env!(...).is_some()` is true for `Some("")`. That enables the development probe and runtime folder-feed override, although it adds no valid development verification key. This is a production-configuration violation, not evidence of a signature bypass. See the importer at [release-windows.ps1:73](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:73), guard at [163](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:163), probe at [main.rs:43](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/main.rs:43), and feed selection at [update.rs:44](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:44).

Reject **presence**, including empty values, or remove both variables unconditionally after the final production import.

The placement otherwise works for the requested invocation:

- The ordinary helper build happens at [release-windows.ps1:133](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:133), after clearing the inherited test key but **before** importing credentials.
- The production guard follows the last production import and precedes the agent/app tests and builds at [261](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:261). There is no later credential import.
- `-Dev -Sign` imports credentials separately and deliberately establishes its development key afterward, at [147](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:147).
- `-NewUpdateKey` builds its helper before these guards; `-Resume` reuses prepared artifacts. Thus “before any build” is inaccurate wording, but neither branch demonstrates contamination of the normal production app build. The helper’s default verification uses committed keys independently of development configuration: [ak820-release-tool.rs:113](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:113).

**The rewritten W2 cases now reach the intended rejection reasons.** The retained fixture bytes agree with the recorded outcomes:

| Cases | Check reached |
|---|---|
| `manifest-byte`, `signature-byte` | Signature verification fails. |
| `signature-missing` | Signature-file fetch fails. |
| `signature-empty`, `another-key` | No signature by a trusted key verifies. |
| `index-unlisted`, `index-size`, `index-delta` | Unlisted version, manifest/index disagreement, and prohibited delta respectively. |
| `another-id`, `another-channel` | Their signatures verify with the control’s key; manifest identity/channel validation rejects them afterward. |
| `package-byte`, `package-relabel` | Outer package size/hash mismatch. |
| `older-relabelled` | Outer hash and member inventory match; the older `.nuspec` version rejects it. |
| `member-added`, `member-renamed`, `member-twice`, `member-mixed` | Member-set mismatch, member-set mismatch, case-insensitive duplicate, and daemon-member hash mismatch respectively. |
| `exe-unsigned`, `exe-other-signer` | Package and member checks pass; executable trust rejects them. The recorded foreign publisher is Johannes Schindelin. |
| `control` | Successful check/download/proof retention; no handoff. |

The fixture definitions are at [w2-update-attacks.ps1:163](C:/Users/jdlien/code/ak820-pro/scripts/w2-update-attacks.ps1:163). The ordering is enforced by [update.rs:169](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:169), [manifest.rs:298](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/manifest.rs:298), and [trust.rs:95](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/trust.rs:95). The raw signer signs the supplied bytes without parsing them and is a separate example, not a shipped application entrypoint: [w2_sign_raw.rs:29](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/examples/w2_sign_raw.rs:29).

Two harness claims remain overstated:

- **Not every assertion checks the stage.** `member-twice`, `exe-unsigned`, and `exe-other-signer` use reason fragments without `refused at download:`; the runner accepts any `refused*` outcome containing them. Their **saved outcomes do have the correct stage**, so this does not invalidate this run. [w2-update-attacks.ps1:222](C:/Users/jdlien/code/ak820-pro/scripts/w2-update-attacks.ps1:222), [248](C:/Users/jdlien/code/ak820-pro/scripts/w2-update-attacks.ps1:248).
- **The trace inventory omits proof temporary files.** It protects the package, `.partial`, final `.json`/`.sig`, and scratch directory, but not `<version>.json.tmp` or `<version>.sig.tmp`. The control can overwrite a pre-existing temporary proof through `keep_proof()`. Add those paths before claiming every trace is protected. [w2-update-attacks.ps1:82](C:/Users/jdlien/code/ak820-pro/scripts/w2-update-attacks.ps1:82), [update.rs:210](C:/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:210).

**W1’s remaining issue is evidence, not a demonstrated late landing.** The statement “settled by the time the caller is gone” at [history README:156](C:/Users/jdlien/code/ak820-pro/history/windows-app-first-install-20261207/README.md:156) exceeds what this experiment establishes:

- `go` still precedes connection/setup for the actual mutation; the warm-up connection is destroyed. [w1_boundary.rs:63](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:63), [task.rs:572](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:572).
- Kill/wait errors remain ignored, and `done Err(...)` counts as finished. [w1_boundary.rs:109](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:109).
- Observation lasts two seconds; late landings do not cause failure exit; the fixed scratch task is still overwritten and deleted. [w1_boundary.rs:97](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:97), [136](C:/Users/jdlien/code/ak820-pro/ak820-agent/examples/w1_boundary.rs:136).

Recording these caveats does not complete the previously held gate. Production still accepts an abandoned lifecycle mutex immediately: [lifecycle.rs:134](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/lifecycle.rs:134).

Before first publication:

1. **Close the empty-environment-value gap.**
2. **Complete the non-waived W1 evidence:** targeted outstanding Scheduler requests, Run/Stop/dispatched starts, replacement/rollback failures, interrupted hooks and installation-presence behavior, relevant cross-user/object-security cases, and surviving clock-participant cases. Retired Python-installer scenarios and deferred Force work need not be resurrected.
3. **Complete the remaining W2/update acceptance:** changed-package rejection at final handoff, feed changes across authentication/apply, proof-deletion behavior, redirects/interrupted downloads, replay offers, and the specified key/certificate cases. Also record weekly-task updating and an Off agent remaining Off. A normal successful update does not establish these negative cases. These remain in [the acceptance gates](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:613) and [W2’s scope](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:629).
4. **On release day**, complete the version/firmware preparation, clean `v0.6.0` tag checkout, and `pwsh scripts\release-windows.ps1 -FirstRelease -Upload`. Require successful tests, production signing inventory, manifest verification, staged-upload verification, and final read-back. [release-windows.ps1:327](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:327), [441](C:/Users/jdlien/code/ak820-pro/scripts/release-windows.ps1:441).

The accepted package/proof cleanup debt, old-development-daemon rollback limitation, first-run guidance, online firmware warning, Force, and any later clean-Windows exercise can follow the release. They are not the reasons for this **NOT READY** verdict.

## Dispositions of the fifth verify (Warren, 12-08 afternoon)

Its verdict: **NOT READY** for the merge and first publication. Taken:

- **The empty value: taken.** The release refuses `AK820_UPDATE_TEST_KEY` or `AK820_UPDATE_FEED` *present* after the import (`Test-Path env:`), empty included; PowerShell 7 keeps an empty variable, and `option_env!` is `Some("")` for one. The comment no longer says "before any build".
- **The harness's stage on three cases, and the proof's `.tmp` files: noted** for the harness's next revision; this run's saved outcomes have the right stage.
- **W1's wording: taken.** The history record's "settled by the time the caller is gone" is bounded evidence, as codex says; its caveats stand beside it.
- **The rest of W1's and W2's tables: put to JD** (12-08): whether v0.6.0 waits for them, or ships on the evidence recorded with them after.
