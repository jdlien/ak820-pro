# Codex review: retiring the macOS fallback agents (2026-12-08)

The change: the bash now-playing agent and the Python timekeeper retired on
the Mac, as Warren did on Windows (`warren/windows-app`). Their script, the two
LaunchAgent templates and `install-agents.sh` are deleted; `ak820 install`
stops and removes a leftover of either whatever the flags; `ak820 uninstall`
starts nothing. `hostagent/ak820-timekeeper.py`, `docs/clock.md` and
CLAUDE.md are handled on Warren's branch or after it lands.

Reviewer: codex (gpt-6.2-astra, xhigh, read-only), against `7ccb73b` plus the
working tree. Verdict: NOT READY. Its report follows, then the dispositions.

## The review

## Must-fix

1. **The documented migration can restart both retired agents.** The guide tells an upgrader to run `~/Library/Application Support/ak820pro/bin/ak820 uninstall`. That is the **previously installed** CLI. At `HEAD`, its uninstall enables and bootstraps now-playing when its plist exists, and does the same for the timekeeper if the daemon owned the clock (`7ccb73b:ak820-agent/src/platform/macos/install.rs:389` and `:406`). A scripts-only installation may have no CLI at that path. Point both cases to the new app’s `Contents/MacOS/ak820 uninstall` or a freshly built CLI. [INSTALL-macos.txt:57](/Users/jdlien/code/ak820-pro/ak820-agent/INSTALL-macos.txt:57) · [bundled CLI location:31](/Users/jdlien/code/ak820-pro/scripts/build-macos-app.sh:31)

2. **A timekeeper transaction can still be interrupted.** `wait_no_ak820ctl` returns on the first process-table scan that sees zero children. Python remains runnable between that scan and `bootout`, and can start `ak820ctl clock` in that interval. This affects both install and uninstall. The second wait on a `--clock` install comes after teardown, too late to protect that transaction. The shutdown needs to prevent Python from starting another child before draining the current one. The daemon’s new manual `bootout` advice bypasses even the initial wait. [install.rs:76](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:76) · [install.rs:103](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:103) · [ak820-timekeeper.py:192](/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:192) · [daemon.rs:164](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:164)

3. **Cleanup can report success while a retired job is still loaded.** `launchd::print` converts every query error into `None`. `stop_retired` can therefore skip `bootout`, disable the job for future logins, and let uninstall delete its plist while its current process keeps running. `bootout` also discards the command error and uses the same unchecked query to confirm teardown. Separately, a loaded label gets disabled only when its plist exists at the expected path. Use `print_checked` for both decisions and disable a label that was found loaded. [launchd.rs:195](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:195) · [launchd.rs:226](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:226) · [install.rs:100](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:100) · [uninstall:350](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:350)

4. **A failed bootstrap leaves the wrong state for the next login.** On a first install, the new `RunAtLoad` plist is already in `~/Library/LaunchAgents`. If bootstrap fails, rollback leaves it there, so the daemon can start at the next login despite the reported failure. An existing but unloaded daemon plist is likewise overwritten. On reinstall, rollback saves only the loaded daemon’s plist text, silently accepts failure to read it, and has already replaced the installed binaries. “The previous daemon was started again” can therefore describe the new executable or even the new configuration. Preserve the prior files and loaded state separately, and remove the new plist on failure when none existed before. [install.rs:243](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:243) · [install.rs:253](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:253) · [install.rs:267](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:267) · [install.rs:302](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:302) · [RunAtLoad:110](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:110)

5. **`ak820 clock` allows an enabled, unloaded timekeeper.** The daemon checks both the loaded label and the enabled plist. The CLI checks only the loaded timekeeper, the manual daemon, and a currently running `ak820ctl`. With an enabled timekeeper plist alone, an ordinary `ak820 clock` proceeds without `--anyway`. It also misses the app’s separate daemon label, which always carries `--clock`. The CLI performs a read, but its reply can contaminate an active owner’s measurement. [cli.rs:354](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/cli.rs:354) · [cli.rs:379](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/cli.rs:379) · [daemon.rs:169](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:169) · [app plist:12](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/packaging/com.jdlien.ak820pro.app.agent.plist:12)

## Should-fix

- **Report partial retirement per label.** With no prior daemon, stopping bash and then timing out waiting for the timekeeper prints “nothing … syncs the clock” while the timekeeper is still loaded. If `bootout` succeeds but `disable` fails, the agent can return at login. A failed plist deletion also produces only a warning and uninstall returns success. [rollback message:260](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:260) · [retirement loop:278](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:278) · [plist deletion:120](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:120)
- **Correct the clock status messages.** After a successful install without `--clock`, the status file still says `python timekeeper (not this daemon)`. With `--clock`, install announces “owning the clock” immediately after bootstrap, before confirming the daemon acquired the lock or wrote fresh status. [status.rs:331](/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:331) · [install.rs:308](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:308) · [startup check:322](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:322)
- **One direct instruction to run a deleted file remains** in the requested search scope. The Mac app plan still prescribes `hostagent/install-agents.sh --uninstall`. Two new documentation claims also exceed this diff: the cross-platform plan says both macOS scripts were deleted, and the display doc says the Windows producer is in git history. The Python timekeeper and Windows producer both remain in the tree. [MAC-APP-PLAN.md:111](/Users/jdlien/code/ak820-pro/plans/MAC-APP-PLAN.md:111) · [cross-platform plan:8](/Users/jdlien/code/ak820-pro/plans/AK820-AGENT-CROSSPLATFORM-PLAN.md:8) · [display.md:618](/Users/jdlien/code/ak820-pro/docs/display.md:618)

## Note

- In the **new CLI**, both bootstrap call sites target the daemon plist. Uninstall starts nothing. On the normal install path, the bash lock wait precedes bootstrap, and both retired plist removals follow successful bootstrap. Status hides a retired label when both its loaded job and its plist are absent. [rollback:256](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:256) · [lock wait:284](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:284) · [bootstrap and removal:305](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:305) · [status filter:367](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:367)
- **For the checked-in daemon and timekeeper, I found no path to two simultaneous clock writers** across reinstall, rollback, or login. Both take the same machine-wide exclusive lock before syncing. That guarantee has a version boundary: a timekeeper from before `8f07a3d` enters its loop without the lock (`d4676c5:hostagent/ak820-timekeeper.py:262`). Such a copy running under another logged-in user falls outside the current user’s launchd query and can sync beside the daemon. [daemon.rs:132](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:132) · [ak820-timekeeper.py:305](/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:305) · [launchd domain:37](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:37)

Read-only review against `HEAD`. Diff and script syntax checks passed. LaunchAgent transitions were traced in source without running them on the host.

**NOT READY**
## Dispositions

**Must-fix**

1. **Fixed.** INSTALL-macos.txt and MAC-APP-PLAN.md now name the app's
   bundled CLI (`/Applications/AK820 Agent.app/Contents/MacOS/ak820
   uninstall`) and say the older installed copy starts the retired agents
   again.
2. **Fixed in part, the rest stated.** `stop_retired` now disables the
   timekeeper first (so neither KeepAlive nor the next login brings it back),
   waits for no `ak820ctl`, boots it out, then waits again for an orphaned
   `ak820ctl` to finish before anything else touches the clock. A sync that
   starts in the moment between the first wait and the bootout can still be
   cut off. That costs one sync and nothing more: the set is a single report,
   so the board's clock is never left half-written, and the learner it would
   have fed is retired with it. The comment says so. Freezing the Python
   first (SIGSTOP) would close the window, but the cost does not justify it
   for a one-time cleanup of a retired agent that, once Warren's branch
   lands, refuses to start at all.
3. **Fixed.** `stop_retired` asks with `print_checked`, so "could not ask"
   is an error, never "not loaded". It disables a label that is loaded
   whether or not its plist is at the expected path. `launchd::bootout`
   now uses `print_checked` for its first check and its wait, and keeps
   `bootout`'s own error for the timeout's message.
4. **The first-install half fixed; the reinstall half left as it was.** A
   failed install with no previous daemon removes the plist it wrote, so
   nothing starts at the next login. On a reinstall, rollback brings back
   the previous plist with the binaries already replaced. That predates this
   change, and is unchanged by it.
5. **Fixed for the app; the unloaded timekeeper left.** `ak820 clock` now
   refuses beside AK820 Agent.app's job (always `--clock`), paused or not;
   `--anyway` is the answer for a deliberately paused agent, and G2's cable
   read in RADIO-CLOCK-PLAN.md says so. An enabled but unloaded timekeeper
   is not running, so it cannot take this read's reply; the daemon's own
   check, which guards the next login, covers it.

**Should-fix**

- **Partial retirement: fixed.** A failed install names any retired label
  still loaded, and says the retired agents stay off only when none is. A
  failed `disable` says the agent may load again at the next login. A failed
  plist removal now fails `uninstall`; after a successful install it stays
  a warning, since the label is disabled and the daemon is running.
- **Status text: fixed in part.** The status file's `clock` without
  `--clock` now reads `not synced (this daemon runs without --clock)`. The
  install's "owning the clock" line is printed before `status()` shows what
  the daemon actually took. That is unchanged and predates this.
- **Docs: fixed.** MAC-APP-PLAN.md (above). The cross-platform plan now says
  what was deleted and that `ak820-timekeeper.py` stays as the oracle. The
  display doc no longer says the Windows producer is in git history.

**Note:** the version boundary (a timekeeper from before `8f07a3d`, running
under another user, outside this user's launchd) is outside what a per-user
installer can see. The agent is retired; recorded, not acted on.

Checks after the fixes: a clean build and 632 agent tests.

## Verify 1

Codex again, on the fixes above (`mac-retire-v2.diff`). Verdict: NOT READY.

## Must-fix

1. **A failed reinstall can delete an existing daemon plist.** Prior finding 4 is fixed for a genuine first install. An existing but unloaded plist also sets `previous = false`, so install overwrites it and `put_back` deletes its replacement when bootstrap fails. The user loses their prior configuration. On a loaded reinstall, the binary replacement does predate this change, but a failed plist read is still silently accepted and rollback can report “the previous daemon was started again” with the new files. Capture the plist and loaded state independently before teardown. [install.rs:255](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:255) · [rollback:264](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:264) · [binary replacement:294](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:294) · [plist replacement:328](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:328)

2. **Uninstall can still delete the manual daemon’s plist while its job is loaded.** Prior finding 3’s specific fixes are present. `stop_retired` uses `print_checked` and disables a loaded retired label even when its plist is elsewhere. `bootout` checks both before and after the command. But uninstall guards its call with the old `print(AGENT)`, which turns every query error into `None`. A transient error skips teardown, prints “was not loaded,” and permits plist deletion. Call the idempotent, checked `bootout` directly. [install.rs:100](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:100) · [launchd.rs:195](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:195) · [launchd.rs:227](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:227) · [uninstall:370](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:370)

3. **The app still gives the unsafe migration command.** Prior finding 1 is fixed in the install guide, and the build puts the new CLI at the documented path. The app window still tells an upgrader to run bare `ak820 uninstall`, which can invoke the old CLI and restart the retired jobs. For a scripts-only installation, the app checks only the manual daemon plist, so it can auto-register and then have its daemon refuse the loaded timekeeper without showing the migration warning. Check the retired agents and display the command for the running app bundle. [INSTALL-macos.txt:57](/Users/jdlien/code/ak820-pro/ak820-agent/INSTALL-macos.txt:57) · [build-macos-app.sh:31](/Users/jdlien/code/ak820-pro/scripts/build-macos-app.sh:31) · [Model.swift:236](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:236) · [auto-registration:72](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:72) · [daemon.rs:158](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:158)

## Should-fix

- **`bootout` has three callers.** None requires a query error to count as successful teardown. A confirmed missing label still succeeds, and a timeout now retains the command error. There is one new failure path for reinstall. If the unload succeeds and its confirmation query errors, `install` returns through `?` before rollback, potentially leaving the previous daemon stopped. Retry the confirmation before deciding whether restoration is needed. The other callers are retired-agent cleanup and uninstall. [launchd.rs:228](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:228) · [retired cleanup:117](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:117) · [reinstall:292](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:292) · [uninstall:371](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:371)
- **Partial-retirement reporting is still incomplete.** The flag is set only after `stop_retired` returns `Ok`, so a timekeeper-only install that disables the label and then times out can omit its still-loaded state. `put_back` also uses unchecked `print` and can say both agents “stay off” after an unanswerable query or a failed disable on an unloaded plist. Actual unlink errors now propagate from uninstall and warn after install, as claimed. The `is_file()` precheck still treats metadata errors and dangling symlinks as absence. [install.rs:107](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:107) · [removal:129](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:129) · [rollback report:281](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:281) · [flag update:305](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:305) · [uninstall:380](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:380)
- **The remaining timekeeper race can cost the learned calibration.** Prior finding 2’s disable and both waits are present. The board SET is one report, but `ak820ctl` subsequently opens the shared calibration cache with `"w"`. Killing it before close can discard the lead and bias used by the new daemon. The earlier audit explicitly accepted the roughly 15-minute reseed, which makes deferring a more elaborate shutdown reasonable. Correct the “one sync only” claim and the direct `launchctl bootout` advice, which bypasses both waits. [install.rs:110](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:110) · [ak820ctl.c:329](/Users/jdlien/code/ak820-pro/time-util-ak820pro/ak820ctl.c:329) · [post-SET save:463](/Users/jdlien/code/ak820-pro/time-util-ak820pro/ak820ctl.c:463) · [earlier disposition:19](/Users/jdlien/code/ak820-pro/plans/review-fable-4b-2026-09-16.md:19) · [daemon.rs:164](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:164)
- **Clock status still overstates what is known.** The new no-`--clock` text fixes the macOS fallback claim, but the renderer is shared and Windows in this tree can still leave Python syncing. “This daemon runs without `--clock`” is accurate on both. Install also announces ownership and removes the retired plists before checking for fresh status. A daemon that loses the machine-wide clock lock can exit, and install can still print the previous status and return success. [status.rs:331](/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:331) · [Windows cli.rs:939](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:939) · [install.rs:332](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:332) · [status timeout:352](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:352) · [daemon.rs:133](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:133)
- **The docs disposition still depends on unmerged work.** The app plan removed the deleted installer command, and the display doc removed the git-history claim. The cross-platform plan now says the Python oracle refuses to start on macOS. This tree enters its sync loop. I also checked the local `origin/warren/windows-app` ref at `29b95e3`. Its refusal at `hostagent/ak820-timekeeper.py:304` is gated by `_WIN`, so merging that revision alone would leave the macOS claim false. [MAC-APP-PLAN.md:109](/Users/jdlien/code/ak820-pro/plans/MAC-APP-PLAN.md:109) · [display.md:616](/Users/jdlien/code/ak820-pro/docs/display.md:616) · [cross-platform plan:8](/Users/jdlien/code/ak820-pro/plans/AK820-AGENT-CROSSPLATFORM-PLAN.md:8) · [ak820-timekeeper.py:302](/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:302)

## Note

- **Prior finding 5 is fixed for the current user’s app.** The packaged job always passes `--clock`. The CLI checks its loaded label before opening the board, refuses on a query error, and honors explicit `--anyway`. That matches the documented paused-agent cable read. Allowing an unloaded timekeeper plist is reasonable for a one-shot read. The remaining limit is that the CLI takes no machine-wide lock across the read, so a concurrent start or another user’s app can escape its snapshot. The separate observation about pre-`8f07a3d` writers also stands. [app plist:12](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/packaging/com.jdlien.ak820pro.app.agent.plist:12) · [cli.rs:318](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/cli.rs:318) · [app check:377](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/cli.rs:377) · [launchd domain:37](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:37) · [radio clock plan:229](/Users/jdlien/code/ak820-pro/plans/RADIO-CLOCK-PLAN.md:229)

Read-only verification against `7ccb73b`. Six relevant tests passed in the existing test binary. `git diff --check`, shell syntax checks, and Python parsing passed. LaunchAgent transitions were traced in source. The full 632-test run is the prior report’s result.

**NOT READY**
### Dispositions

**Must-fix**

1. **Fixed.** The plist's text is captured whenever the file exists, loaded
   or not, and an unreadable one stops the install before anything is
   touched. Rollback writes that text back, or removes the new plist only
   where there was none. The reinstall's binaries can still be the new ones,
   which predates this change; the rollback message now says the previous
   daemon's *plist* was put back.
2. **Fixed.** `uninstall` asks with `print_checked` before deciding the
   daemon was not loaded, so a launchd that cannot be asked stops it before
   the plist is removed.
3. **Fixed.** AK820 Agent's window now also looks for a leftover nowplaying
   or timekeeper plist, keeps the switch off beside one (the first-launch
   registration already waits on the warning), and names its own bundled
   CLI by path, quoted. `swift build` passes.

**Should-fix**

- **Reinstall's bootout: fixed.** A failed confirmation after `bootout(AGENT)`
  now goes through rollback.
- **Partial retirement: fixed.** Rollback asks launchd (checked) about each
  retired label whenever one was present at the start, and names any still
  loaded or unknown; it says they are stopped only when it saw neither. The
  `is_file()` precheck treating a dangling symlink as absent is left.
- **The race: comment corrected.** A cut-off sync can also lose
  `ak820ctl`'s calibration cache, which costs the daemon a reseed of about
  15 min, accepted in the 4b audit. The daemon's refusal no longer offers a
  bare `launchctl bootout`; it names `ak820 install --clock` or the app's
  own CLI, which wait between syncs.
- **Status text: fixed** to `not this daemon (it runs without --clock)`,
  true on both platforms. The install's success before the daemon proves it
  took the lock predates this and is left.
- **Docs: fixed.** The cross-platform plan names Warren's `fd9936e` (pushed
  after this verify read `29b95e3`), whose refusal covers every platform.

Checks: a clean build, 632 agent tests, `swift build` of the app.

## Verify 2

Codex on the Verify 1 fixes (`mac-retire-v3.diff`). Verdict: NOT READY.

**Must-fix**

- Rollback can still leave the previous daemon stopped. A `bootout` confirmation error triggers an immediate bootstrap while teardown may still be underway. `put_back` also rewrites an existing plist when `wrote_plist` is false, so an untouched, readable but read-only plist can block restart. Retry confirmation and restore the file only after a successful replacement. [launchd.rs:235](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/launchd.rs:235) · [install.rs:273](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:273) · [install.rs:305](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:305)
- `olderAgent()` correctly quotes the running bundle’s CLI and detects all three standard plist paths. It still misses a loaded timekeeper whose plist was moved or deleted. First launch then registers the app agent without a migration warning, and the daemon refuses to start. [Model.swift:242](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:242) · [Model.swift:72](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:72) · [daemon.rs:158](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:158)

**Should-fix**

- `retired_present` still uses unchecked `print`. A query error for a loaded label with no plist can suppress the entire rollback report. When the report does appear, its bare `ak820 uninstall` can select the older CLI after a failed reinstall. [install.rs:265](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:265) · [install.rs:297](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:297)
- The dangling-symlink deferral can affect the next login. Uninstall skips both disable and unlink for an unloaded retired label with a dangling plist. Restoring the target can make the job eligible to load again. [install.rs:101](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:101) · [install.rs:132](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:132)

**Note**

- Prior plist text is now captured for loaded and unloaded regular files. First-install removal is gated on a successful rename. Uninstall propagates launchd query errors before deleting the manual plist. [install.rs:260](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:260) · [install.rs:274](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:274) · [install.rs:345](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:345) · [install.rs:386](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:386)
- The calibration-reseed tradeoff is sound and the daemon advice is corrected. The module header still promises uninterrupted syncs. The shared status text and `fd9936e` attribution check out on the stated premise. The binary-replacement and early-success deferrals match HEAD. [install.rs:12](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:12) · [install.rs:110](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:110) · [daemon.rs:163](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/daemon.rs:163) · [status.rs:331](/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:331) · [cross-platform plan:10](/Users/jdlien/code/ak820-pro/plans/AK820-AGENT-CROSSPLATFORM-PLAN.md:10)

Seven tests passed from the existing binary. I traced launchd transitions in source.

**NOT READY**
### Dispositions

- **Rollback's bootout: fixed.** `launchd::bootout` asks again after a
  failed query until its timeout; only a confirmed absence ends the wait,
  and a timeout says whether the label was still loaded or unknown. The
  rollback restores the plist's text only after the new plist replaced it,
  so an untouched plist is never rewritten.
- **The app and a loaded timekeeper with no plist: left.** That needs the
  plist moved or deleted by hand while the job is loaded. launchd loads it
  from that plist, so it is gone at the next login. Until then the daemon
  refuses `--clock` and its log names the removal command, and the window
  shows "Not syncing".
- **`retired_present`: fixed.** It asks launchd checked, and "could not
  ask" counts as present, so the report runs and asks again. The report
  names this CLI by its own path, not a bare `ak820`.
- **The dangling plist symlink: left.** A dangling LaunchAgent symlink to a
  deleted repository template is not a state any installer here made.
- **The module header: fixed** to say "between syncs where it can".

Checks: a clean build and 632 agent tests. Not re-verified by codex after
these last fixes; a verify on the commit follows.

## Verify 3

Codex on commit `b48d75d`, the Verify 2 fixes. Verdict: NOT READY, with no
must-fix.

**Must-fix** — None.

**Should-fix** — The rollback report names the running CLI but leaves its path unquoted. With the standard app bundle, pasting the command into zsh tries to run `/Applications/AK820`, so cleanup never starts. Shell-quote the executable path. [install.rs:300](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/install.rs:300)

**Note** — Source review confirmed that `bootout` retries failed confirmation queries until timeout, `retired_present` treats query errors as present, and `put_back` changes the plist only after a successful replacement. The module header accurately qualifies the between-sync shutdown. I verified the shell parsing without running any LaunchAgent transitions.

**NOT READY**
### Disposition

- **Fixed.** The rollback report shell-quotes the CLI's path
  (`sh_quoted`), with a test for the app bundle's path and for a quote
  inside one. 633 agent tests.

That closes the review: every finding is fixed or left with its reason
above.
