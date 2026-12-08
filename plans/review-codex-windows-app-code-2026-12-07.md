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
