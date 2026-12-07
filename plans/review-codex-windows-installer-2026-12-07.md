# Codex's review of WINDOWS-INSTALLER-PLAN.md (2026-12-07)

Reviewed `7608f03` (gpt-6-astra, xhigh, read-only; prompt
`review-prompt-windows-installer.txt`): **NOT READY**. The plan was revised
the same day (revision 2); the dispositions below say where.

## Dispositions

| # | Rating | Finding | Disposition |
|---|---|---|---|
| 1 | P0 | The uninstall hook would signal the machine-wide `Global\ak820pro-agent-stop`, stopping a CLI install's daemon it doesn't own; an old CLI can signal the app's | **Accepted:** ownership by image path under the user's `current\`; a `--managed` daemon creates a per-user stop event (`...-stop-<SID>`, the user's DACL, refusing a name with another owner) and never the shared one, so no CLI can signal it; the app stops only path-verified processes ("The package", "The lifecycle") |
| 2 | P0 | `ak820 clock` checks only the old task names; a lifetime mutex can't exclude `ak820ctl`, and the timekeeper's child would deadlock on its parent's lock | **Accepted:** two locks, a lifetime owner lock and a per-transaction lock; `ak820 clock` takes the transaction lock and refuses beside the owner lock or any app task, failing closed; `ak820ctl` and shipped CLIs declared non-participating, the daemon's `ak820ctl.exe` check kept and the window flagging one ("The clock's ownership") |
| 3 | P1 | Stop-then-update races restarts and launches; `wait_released` proves nothing; `ak820.exe` can hold `current\` | **Accepted:** one serialized lifecycle (a per-user lifecycle mutex, the wanted state recorded, the task disabled, a confirmed stop, nothing of ours left in `current\`, put back on failure), bounded at 20 s; hooks idempotent; `--veloapp-updated` verifies before it starts anything ("The lifecycle") |
| 4 | P1 | `\ak820pro\AK820Agent-app` is one machine-wide task path | **Accepted:** `AK820Agent-app-<user SID>`, the user's principal, limited privilege; never another user's; two users measured in W1 |
| 5 | P1 | Creating a `Global\` name isn't a security policy: default DACLs, an existing event accepted unchecked, the clock mutex's semantics undefined | **Accepted:** the new per-user objects carry the user's DACL and refuse a foreign owner; the owner lock's semantics (existing or denied means another owner; the daemon refuses, Python waits) and the transaction lock's (2 s wait, abandoned counts as acquired); the squatting cases in W1 |
| 6 | P1 | Removing the legacy agents doesn't prove they're gone; the PowerShell installer isn't fenced against the app; Python's lock is non-Windows; the daemon's startup refusal | **Accepted:** the window checks live owners as well as registrations; the PowerShell installer fenced against the app's tasks and failing closed, its `-Uninstall` stopping processes first; the timekeeper's owner lock on Windows; the startup refusal kept; commands shown with full paths |
| 7 | P1 | Update trust, downgrades, malformed feeds and the URL's continuity unspecified | **Accepted:** an exact crate pin, HTTPS only, newer only; an Authenticode publisher check of the new daemon before it starts; W2 measures what Velopack itself rejects; a continuity policy in place of "never moves", O1 before the first install ("Updates") |
| 8 | P1 | A release could skip signing; no `.gitignore` rule for credentials | **Accepted:** `-Dev` (unsigned, local only) apart from a release (signing and verification required before any upload); the ignore rule added and checked first; credentials parsed as data, passed by environment, never logged; the zip's signing becomes required once the secrets exist ("The release") |
| 9 | P1 | Release order, the token manifest and checksum ownership need one contract | **Accepted:** CI's release first, the firmware with a manifest from the uploaded binaries (O3, with Hutch), then Windows, the feed last; a separate installer checksum file over the final signed bytes; provenance checks at the tag |
| 10 | P1 | The firmware guard's unknown and stale cases; a failed health read keeps the old sample | **Accepted:** the Mac's explicit cases; the token shown only when read over USB after the board's last arrival (`board_changed_at`, a new status key) and within 10 min |
| 11 | P2 | Window lines claim more than the status file holds | **Accepted:** `clock_last_offset_ms` and `pid` added, the attempt labelled as one, Bluetooth "frames sent", health "not known" when stale, liveness by our pid and `started`; `ak820 status` lists the app's task |
| 12 | P2 | Build settings, resource validation, and the weekly check's boundaries | **Accepted:** the app's own lockfile and static-CRT config; a release refuses a PE without its resources; the weekly check from managed daemons only, by absolute path, non-blocking, one instance, timed out |
| 13 | P2 | Replacing the Sandbox test loses the zip's coverage; it doesn't assert | **Accepted:** `-Zip` and `-Setup` modes, every check failing the run; logon and reboot in a VM; SmartScreen through a real browser download |
| 14 | P3 | SmartScreen overpromised; retained data incomplete | **Accepted:** the goal promises a verifiable signature and records what SmartScreen does; "What stays on disk" lists the health history, the calibration cache and an old CLI's binaries |

## Verbatim

The plan needs revision before implementation. The task names, default paths, daemon flags, and separate dependency strategy broadly match the code. **The separate task name does not isolate lifecycle control, and the proposed clock lock does not cover all existing clock clients.**

I read only repository files, wrote nothing, and treated the Blaze Viewer facts as given. This is a code and plan review; no installation or runtime tests were performed.

1. **P0 — Uninstall can stop a daemon the app does not own.**

   The plan’s claim that the CLI never touches the app’s agent is too strong. Task operations use names, but graceful shutdown uses the shared `Global\ak820pro-agent-stop` event. The proposed app uninstall hook signals that event unconditionally. Install the app beside an existing CLI installation, leave the app switched off, then uninstall it: the hook would signal the CLI’s running daemon. Conversely, an old CLI operation can signal the app’s daemon whenever its old task registration remains. See [instance.rs:94](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:94), [cli.rs:986](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:986), and [cli.rs:996](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:996).

   **Change:** Give app-managed daemons an owner-specific control endpoint, separate from the machine-wide exclusion mutexes. Before stopping anything, establish the task’s principal, executable path, and running instance. Uninstalling an app that was never enabled must leave other installations untouched. Cover already-shipped CLIs, not just the newly fenced one.

2. **P0 — The new task bypasses the existing clock-read safety check.**

   `ak820 clock` checks only `AK820Pro-agent` and the Python task, then opens the board and performs its transaction. With only `AK820Agent-app` running, it concludes there is no owner. Adding the proposed fence to `install` does not fix this. See [cli.rs:622](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:622), [task.rs:116](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:116), and [cli.rs:217](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:217).

   The new mutex also cannot exclude direct `ak820ctl` invocations: that utility opens the device and dispatches clock commands without participating in it. The daemon’s process-name check happens only at startup. See [ak820ctl.c:558](C:/Users/jdlien/code/ak820-pro/time-util-ak820pro/ak820ctl.c:558) and [daemon.rs:152](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:152).

   **Change:** Extend ownership protection to every supported clock reader and writer, including the bundled diagnostic CLI and the pinned C utility. Specify how Python’s child participates without deadlocking against its parent’s lifetime lock. Account for a surviving `ak820ctl` child after Python dies; that hazard is already documented in [process.rs:4](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/process.rs:4). Explicitly limit guarantees for older, nonparticipating tools and require stopping the agent before using them.

3. **P1 — Update and uninstall need a serialized lifecycle protocol.**

   “Stop the daemon, then update” leaves restart and launch races. The existing task permits logon starts and repeated failure restarts. `task::stop` is asynchronous, and `wait_released` briefly creates the same mutex itself—it is neither a lifecycle lock nor proof that every executable in `current\` is closed. See [task.rs:172](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:172), [task.rs:288](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:288), and [cli.rs:961](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:961). The current installer has a substantial interval between checking the old task and registering the replacement: [cli.rs:774](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:774).

   **Change:** Define a transaction shared by new CLI operations, GUI controls, and hooks: serialize; record desired enabled state; prevent task starts; stop the owned process; verify termination; apply or delete; restore state on failure. Include concurrent `install`, startup before the daemon creates its event/mutex, and a second GUI instance. A running bundled `ak820.exe` can also hold an executable in `current\`; stopping the daemon alone does not establish the plan’s “no file held open” claim.

   Specify bounded, idempotent hook behavior and failure recovery compatible with Velopack’s quick-exit requirement. Establish whether `--veloapp-updated` occurs late enough to restart the daemon safely. Preserve disabled/off state, and do not report successful uninstall after an unverified stop.

4. **P1 — A per-user package currently proposes a machine-wide task name.**

   `\ak820pro\AK820Agent-app` is one Task Scheduler path, not a namespace automatically partitioned by user. The existing API creates a shared folder and registers with `TASK_CREATE_OR_UPDATE`. A second user can encounter access denial or, where permitted, replace the registration. See [task.rs:29](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:29) and [task.rs:228](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:228).

   **Change:** Choose an explicit account model: SID-qualified app tasks with appropriate ACLs, or a clearly enforced single-account installation policy. Keep hardware exclusion machine-wide, but never let one user’s uninstall manage another user’s task. Define what the second logged-in user sees and how ownership passes after logout.

   The writable executable location is **already today’s model**: the CLI copies into `%LOCALAPPDATA%\ak820pro\bin` and registers an interactive-user task ([cli.rs:757](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:757), [task.rs:166](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:166)). It is not inherently a new elevation vulnerability. Explicitly preserve limited privilege, owner-only modification, and absolute executable paths; never reuse an elevated task to execute this writable installation.

5. **P1 — Global object creation is not an ownership or security policy.**

   The privilege measurement establishes that an ordinary process can create these names; it does not establish safe cross-user access. `CreateMutexW` uses default security and rejects any existing object. `CreateEventW` also uses default security, but accepts an existing event without checking who created it or its state. The daemon creates that event before claiming its instance mutexes. See [instance.rs:34](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:34), [instance.rs:108](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:108), and [daemon.rs:114](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:114).

   **Change:** Specify security descriptors, existing-object handling, and error reporting. Test precreated mutexes/events, an already-signalled event, wrong object types, access denial, retained handles, and owner death. Preserve fail-closed hardware ownership while distinguishing contention from permission failure. Scope stop control to its owner; do not solve cross-user coordination by granting everyone stop permission.

   Also define the new clock mutex’s acquisition semantics. Today’s `Instance::claim` tests object existence; it does not wait for mutex ownership. Python’s proposed “wait on the same name” needs a deliberately compatible implementation.

6. **P1 — The legacy-agent removal instructions do not prove the old processes are gone.**

   The PowerShell `-Uninstall` branch unregisters tasks without explicitly stopping or draining Python and its children: [install-agents-windows.ps1:97](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:97). Its installation fence recognizes only `AK820Pro-agent`: [install-agents-windows.ps1:117](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:117). Python’s implemented clock lock currently runs only on non-Windows systems: [ak820-timekeeper.py:302](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:302).

   There is another lifecycle trap: even if the revised Python waits harmlessly on the clock mutex, its registered task makes the Windows daemon refuse its next startup with `--clock` ([daemon.rs:138](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:138)).

   **Change:** Fence the PowerShell installer against the app registration, fail closed on scheduler-query errors, and make removal stop and drain processes before unregistering. Check live owners as well as registrations before enabling the app. Keep the existing startup refusal unless an explicitly designed replacement provides equivalent protection. Supply executable commands with usable absolute paths—the old CLI is not automatically on `PATH`.

7. **P1 — The update trust and rollback policy is unspecified.**

   Signing during packing and running release-time `signtool` checks do not establish what the installed updater authenticates. The plan specifies neither package authentication nor expected publisher/product identity, downgrade behavior, or malformed-feed handling. The supplied template facts do not settle those questions.

   **Change:** Pin Velopack 0.0.70 and document the binding/updater’s verified trust behavior. Require HTTPS and authenticated update payloads with an appropriate product/publisher/version binding. Test altered metadata and packages, unsigned or differently signed payloads, older versions, interrupted downloads, and expired/rotated signing identities. Keep firmware metadata advisory, as the revised Mac decision requires.

   Replace “the URL can never move” with a continuity policy: old installations need their compiled endpoint to remain usable through a durable endpoint or supported migration. Retain usable older releases and define monotonic version/channel selection. Settle O1 before distributing the first install.

8. **P1 — Shipping signed installers must fail closed, and credentials need a concrete handling contract.**

   Release step 3 permits signing to be skipped, contradicting the signed-installer goal and leaving step 4’s mandatory verification ambiguous. O2 proposes a “gitignored” local credential file, but the repository’s current [.gitignore](C:/Users/jdlien/code/ak820-pro/.gitignore:1) contains no such rule.

   **Change:** Separate unsigned development packaging from publishable releases. Publishing an installer or update package must require successful signing and verification of the final payload, Setup, and Update executables. Decide explicitly whether an unsigned CLI zip remains an allowed release product.

   Before introducing credentials, add and verify the ignore rule; define parsing as data, secret masking, temporary-file cleanup, and exclusion from staging/upload artifacts. Scope CI signing access appropriately and avoid embedding credentials in command lines or logs. Missing credentials must not silently produce a release advertised as signed.

9. **P1 — Release provenance, publication order, and checksum ownership need one coordinated contract.**

   CI currently **creates** the GitHub release with the zip and `sha256sums.txt`; it does not merely upload into an existing release. The firmware script waits for that release and then uploads. See [release.yml:31](C:/Users/jdlien/code/ak820-pro/.github/workflows/release.yml:31), [release.yml:46](C:/Users/jdlien/code/ak820-pro/.github/workflows/release.yml:46), and [release-firmware.sh:111](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:111).

   The firmware uploader does not currently publish the token manifest required by either app. Tokens are randomly generated per build, while the build’s JSON records the token and binary hash: [build.sh:47](C:/Users/jdlien/code/ak820-pro/build.sh:47), [build.sh:235](C:/Users/jdlien/code/ak820-pro/build.sh:235). A rebuild of the same commit is not a substitute for the selected artifact’s token.

   **Change:** Specify this order: CI creates the tagged release and zip; upload firmware plus a manifest derived from the exact uploaded binaries; upload each platform’s completed payloads; publish each corresponding feed only after its payloads and metadata are available. Windows need not wait for the DMG, but its Pages deployment must preserve the Sparkle feed and Mac manifest. Avoid `latest/download`, as the Mac review already concluded.

   Require exact checkout-at-tag verification, agreement among all product versions, committed lockfiles, locked dependency resolution, and clean-tree checks covering staged, unstaged, and relevant untracked inputs. If `cargo metadata` changes a lockfile, stop for a committed correction. Version-string agreement alone does not prove release provenance; [build.rs:21](C:/Users/jdlien/code/ak820-pro/ak820-agent/build.rs:21) merely supplies a descriptive string.

   Keep CI’s zip sums intact. Use a separately named installer checksum manifest: independently signed copies of `ak820.exe` can have different bytes. Hash the **final distributed** signed executables, final Setup, and final packages after packing/signing; upload the installer sums too. Upload packages before switching `releases.win.json`, retaining packages referenced by existing feeds.

10. **P1 — The firmware guard needs the Mac plan’s explicit unknown/stale cases.**

    `health_build_token` **already exists** in the current renderer; another token-field implementation is unnecessary. It is emitted with `health_read_at` from USB health data: [status.rs:200](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:200). However, failed health reads retain the previous sample while subsequent cycles continue refreshing `updated`: [agent.rs:513](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:513), [agent.rs:591](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:591).

    **Change:** Carry over the Mac plan’s explicit handling of unknown tokens, missing manifests, old firmware without tokens, stale readings, and wireless-only operation. A fresh heartbeat must not authenticate the displayed board identity. Define freshness and connection-change invalidation, including a board replacement followed by a failed health read. Keep the guard an informed user choice, not an inferred compatibility guarantee.

11. **P2 — Several proposed UI statements exceed the status file’s evidence.**

    `clock_last_line` describes the latest **attempt**, while `clock_last_sync` advances only on success. There is no structured last-successful-offset field; `clock_lead_ms` is calibration lead, not clock offset. See [status.rs:155](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:155) and [agent.rs:980](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:980). Bluetooth frames are explicitly unacknowledged ([status.rs:55](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:55)).

    **Change:** Either add structured successful-sync measurements or label the existing attempt text accurately. Show Bluetooth transmission separately from USB synchronization. Treat missing/stale health as unknown; zero consecutive watchdog resets is not proof that no reset ever occurred.

    Also correlate liveness with the expected daemon instance. A leftover file younger than one minute can describe a stopped predecessor. The existing installer already waits for a changed `started` stamp ([cli.rs:835](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:835)). Extend `ak820 status` to include the app task; it currently lists only the three old task names ([cli.rs:1025](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1025)).

12. **P2 — Build and background-update behavior need explicit boundaries.**

    Static CRT is supplied by the agent directory’s Cargo configuration, not `Cargo.toml`: [.cargo/config.toml:8](C:/Users/jdlien/code/ak820-pro/ak820-agent/.cargo/config.toml:8). The new app’s release invocation must demonstrably inherit equivalent settings. Missing resources may be tolerable for development, but W3’s “warning, never failure” should not permit a release missing promised icons/version information.

    **Change:** Specify independent app manifest/lockfile handling, build working directories, target settings, and resource validation for all three binaries. Preserve the daemon/CLI dependency limit.

    Scope weekly launches to app-managed installations, using an absolute updater path and a nonblocking launch. Define persisted cadence, one updater instance, network timeouts, and exit after a no-update check or window close. The daemon currently rejects unknown arguments ([daemon.rs:57](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:57)); any managed-install marker needs an explicit parser change. Hooks must be matched before normal Velopack initialization and GUI singleton handling.

13. **P2 — Reworking the Sandbox test must preserve zip coverage and turn observations into assertions.**

    The zip remains a supported product, so replacing its gate with an installer-only test loses coverage. Today the script prints a checksum mismatch and continues, prints native exit codes without enforcing them, and emits `Done` regardless of those outcomes: [sandbox-6b.ps1:74](C:/Users/jdlien/code/ak820-pro/scripts/sandbox-6b.ps1:74), [sandbox-6b.ps1:82](C:/Users/jdlien/code/ak820-pro/scripts/sandbox-6b.ps1:82), [sandbox-6b.ps1:97](C:/Users/jdlien/code/ak820-pro/scripts/sandbox-6b.ps1:97).

    **Change:** Retain separate zip and Setup modes with explicit pass/fail results for hashes, process exits, advancing heartbeat, task ownership, update outcome, and uninstall cleanup. Test logon/reboot in a suitable VM. Use an actual browser-downloaded installer for SmartScreen testing; the mapped-file Sandbox path alone does not establish that experience.

14. **P3 — Qualify the SmartScreen promise and enumerate retained data.**

    “No SmartScreen block” overstates what signing and one successful trial establish; W2 itself acknowledges reputation. Promise a verifiably signed installer and record the observed first-download behavior.

    The retained-data list should include health history, calibration, and migration leftovers—not only log/status. Relevant paths include `ak820-health.csv`, `%USERPROFILE%\.ak820ctl-cap`, and the old CLI binaries that uninstall intentionally retains: [history.rs:20](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/history.rs:20), [cache.rs:305](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/clock/cache.rs:305), [cli.rs:1011](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:1011). Define retention explicitly and avoid deleting shared lock files or another installation’s data.

W1–W3 are useful starting points, but their current measurements are insufficient:

| Spike | What must be measured to settle it |
|---|---|
| **W1** | Record hook arguments, executable path/version, timing, timeout and failure behavior. Observe exactly when `current\` becomes usable and when restart is safe. Exercise running daemon **and CLI**, enabled/disabled/off states, concurrent CLI install and GUI controls, startup races, failed replacement, rollback, interrupted uninstall, reinstall, and two standard users. Verify task XML, principals, actual process exit, and fresh replacement status—not just successful API returns. Include old CLI/Python clients and orphaned `ak820ctl` children. |
| **W2** | Download the actual first signed Setup through a browser on a clean standard-user machine. Record SmartScreen/UAC results and verify expected publisher, timestamps, and signatures on Setup, Update, and all packaged executables. Separately establish what the installed updater rejects when feed/package bytes, signer, product, or version are wrong. |
| **W3** | Build from the documented directories on gremlin and CI, plus verify macOS remains unaffected. Inspect all three final PEs for resources, versions, subsystem, architecture, and runtime imports. Verify resource changes trigger rebuilding. Development fallback may warn; release validation must reject missing required resources. |

The Mac decisions about separate registration, advisory firmware compatibility, fresh status, and publishing feeds last are appropriate here. Their Windows equivalents require the additional ownership and lifecycle work above.

**NOT READY**
# Codex's verify of revision 2 (2026-12-07)

Verified `180d29f` (gpt-6-astra, xhigh, read-only; prompt
`review-prompt-windows-installer-verify.txt`): **NOT READY**. Of the
fourteen, 1, 8, 10, 11, 13 and 14 resolved, the rest partly. Revision 3
takes every new finding:

| # | Rating | Finding | Disposition |
|---|---|---|---|
| V1 | P0 | Python joined only the owner lock: a new `ak820 clock` could interleave with its `ak820ctl` child; the orphan case | **Accepted, by removing Python from the protocol:** the timekeeper and `ak820ctl` are legacy on Windows, kept out by the daemon's startup refusals, the window and the PowerShell installer, a manual start documented as unsupported; one transaction lock for the supported participants, held across measure, SET and verify and every separate RTC read ("The clock") |
| V2 | P1 | The clock mutexes' acquire, release and recovery contract; `Instance` isn't a reusable lock | **Accepted:** one lock, opened or created not-owned with a DACL, a timed wait, same-thread release, `WAIT_ABANDONED` followed by a drain and the resync before any RTC I/O; the owner lock dropped (one daemon per machine already) |
| V3 | P1 | No updater handoff or complete lock order | **Accepted:** a persisted operation record; the single-instance mutex taken without waiting, before the lifecycle mutex; the lifecycle mutex never held while waiting for a process; the handoff releases everything and the new version's hook continues from the record; the managed daemon and the update check honour an open record |
| V4 | P1 | 10 + 8 + 2 = 20 s left no time; recovery overwrote the state it restores; uninstall skipped the `current\` check | **Accepted:** one monotonic deadline with budgets (2 + 6 + 3 + 2 s and the rest for scheduler and state work, the scheduler on a worker thread), the previous state recorded before any change, recovery by phase, an unverified replacement never started, uninstall under the same checks |
| V5 | P1 | The event still created before the instance mutexes; an existing same-owner event | **Accepted:** a per-generation event (`...-<SID>-<pid>`) created after the mutexes, an existing name refused; controllers only open it |
| V6 | P1 | "Under `current`" undefined: case, components, short names, reparse points; unopenable processes; `--in-place` | **Accepted:** a trusted root from the known folder and final paths, refusal on reparse points, a component-boundary comparison, the token's SID, the same handle to wait and terminate, unknown means refuse; the CLI refuses `install` from inside an app root |
| V7 | P1 | The PowerShell installer outside the serialisation; removal order; suppressed errors | **Accepted:** it takes the lifecycle mutex, rechecks under it, fails on scheduler errors, and removes by disabling, stopping identified processes and their children, then unregistering |
| V8 | P1 | The daemon check in `--veloapp-updated` runs after replacement code | **Accepted:** the trusted old app authenticates the downloaded package (id, version, every executable's signature and subject) before the handoff; W2 accepted only if no replacement code runs unauthenticated; the hook's check a second layer |
| V9 | P1 | Fail-closed prerequisites, whole-repo cleanliness, manifest validation, immutable publication | **Accepted:** every exit checked, the whole tree clean, a signing inventory, no replacement of published bytes, the feed's packages fetched back and hashed before the index; the manifest validation and `--clobber` asked of Hutch, whose script it is; `SIGNING_REQUIRED` for the zip |
| V10 | P2 | Shared-folder ACLs | **Accepted:** the app's tasks in the root folder; W1 tries both creation orders beside a legacy `\ak820pro` and checks neither user can replace or delete the other's |
| V11 | P2 | The weekly check's state writes and process lifetime; the scope statement | **Accepted:** the weekly check is its own scheduled task, off the daemon's process tree, with nothing written between checks; "Shared seams" names the clock guard's `Platform` method in `agent.rs` |

## Verify, verbatim

Revision 2 is **not yet ready for implementation**. I count **six findings resolved and eight partly resolved at the plan level**. “Resolved” means the plan specifies an adequate fix; I am not treating the absence of implementation as a defect.

I read only repository files, wrote nothing, and treated the supplied Velopack/Blaze Viewer facts as given. W1–W3 can settle their assigned unknowns; the blockers below are missing or contradictory requirements.

| # | Verdict | Verification |
|---|---|---|
| 1 | **Resolved** | The separate managed stop event fixes the original cross-install shutdown route. Old CLI operations signal only the shared event and stop only `AK820Pro-agent`; they do not kill arbitrary daemon processes. See [cli.rs:986](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:986). Event initialization and path ownership introduce separate gaps below. |
| 2 | **Partly resolved** | The new CLI refusal and transaction lock protect against the managed daemon. Declaring old CLIs and direct `ak820ctl` unsupported during daemon operation is an explicit, reasonable limitation. But the **updated Python timekeeper participates only in the owner lock**, leaving a supported handoff race with the new CLI. |
| 3 | **Partly resolved** | Task disabling, process-handle waits, and checking the bundled CLI are improvements. The lifecycle still lacks lock ordering, updater handoff, startup fencing, a coherent rollback record, and an achievable total deadline. See [plan:134](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:134). |
| 4 | **Partly resolved** | SID-qualified names fix task-name collisions. They do not establish permission to create a task under another user’s existing `\ak820pro` folder. The current API supplies default security descriptors for both folder and task creation: [task.rs:228](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:228). W1 can settle the namespace choice. |
| 5 | **Partly resolved** | Per-user DACLs and foreign-owner rejection improve control isolation. Existing same-owner events, startup ordering, retained handles, and the distinction between mutex existence and ownership remain unspecified. The existing implementation illustrates both problems: [instance.rs:41](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:41), [instance.rs:108](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:108). |
| 6 | **Partly resolved** | Live-owner checks, PowerShell fencing, and stopping Python children are now required. However, the PowerShell operation is not included in the serialized lifecycle, and its removal sequence does not explicitly disable restarts before draining. Its current query also suppresses errors: [install-agents-windows.ps1:69](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:69). |
| 7 | **Partly resolved** | HTTPS, newer-only selection, exact dependency pinning, continuity, and W2’s adversarial cases address much of this. Checking the daemon’s signature **inside the new app’s updated hook** cannot authenticate that app before it executes. W2 needs an explicit pre-execution acceptance requirement, not merely a report of what Velopack does. |
| 8 | **Resolved** | The plan clearly separates unsigned local development from mandatory signed releases, requires verification before upload, and puts the credential ignore check before credential creation. The temporarily unsigned zip is now an explicit product policy: [plan:289](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:289), [plan:321](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:321). |
| 9 | **Partly resolved** | Publication order and separate installer checksums are corrected. Missing pieces are executable prerequisite gates, complete release-input cleanliness, manifest-to-binary verification, and immutable publication. Today the firmware uploader checks the firmware checkout and tag, then uploads with `--clobber`: [release-firmware.sh:43](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:43), [release-firmware.sh:118](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:118). |
| 10 | **Resolved** | The arrival boundary, ten-minute sample age, and explicit unknown cases address the stale-token defect. This correctly uses `health_read_at`, rather than the heartbeat that continues advancing after failed health reads: [agent.rs:521](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:521), [agent.rs:591](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:591). |
| 11 | **Resolved** | Structured successful offset, instance-correlated liveness, “last attempt,” unacknowledged Bluetooth wording, and stale-health handling correct the original overclaims. These match the distinctions in [status.rs:55](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:55), [status.rs:155](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:155), and [agent.rs:980](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:980). |
| 12 | **Partly resolved** | Separate lockfiles/configuration, release resource validation, explicit `--managed` parsing, absolute launches, and network timeout are specified. The weekly check still needs synchronized state updates, shutdown behavior, and participation in maintenance/startup fencing. |
| 13 | **Resolved** | Separate zip/Setup modes, assertions, VM logon/reboot testing, and browser-based SmartScreen testing address the original finding. These replace the current print-and-continue behavior explicitly: [sandbox-6b.ps1:74](C:/Users/jdlien/code/ak820-pro/scripts/sandbox-6b.ps1:74). |
| 14 | **Resolved** | SmartScreen is no longer guaranteed, and retained health history, calibration, and old CLI binaries are enumerated: [plan:17](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:17), [plan:374](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:374). |

The new and remaining findings, ranked:

1. **P0 — Python’s owner lock does not close the clock transaction race.**

   A new `ak820 clock` can establish that no owner exists and begin its transaction. A manually started, updated Python timekeeper can then acquire the owner lock and launch `ak820ctl`, without taking the transaction lock. The reverse transition after Python dies also needs protection from its surviving child.

   The relevant execution paths are concrete: the CLI checks ownership before opening the board ([cli.rs:217](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:217)); Python launches the C utility through `subprocess.run` ([ak820-timekeeper.py:139](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:139)); C opens the device without either lock ([ak820ctl.c:563](C:/Users/jdlien/code/ak820-pro/time-util-ak820pro/ak820ctl.c:563)). Orphaned children are already documented in [process.rs:4](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/process.rs:4).

   **Change:** Make supported Python transactions participate in transaction exclusion for the child’s entire execution, and specify orphan-child containment or detection before another client proceeds. The new diagnostic CLI needs that protection too; the daemon’s startup process check alone is insufficient. Require protection for the whole measure/SET/verify operation and every separate RTC read, including [agent.rs:1055](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:1055) and [agent.rs:1124](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:1124).

   Holding the owner lock for the daemon’s lifetime while taking the transaction lock per operation is valid. The missing participant and handoff rules are the problem.

2. **P1 — The clock mutex acquisition, release, and recovery contract is still inconsistent.**

   [Plan:210](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:210) defines an existing owner-lock name as another owner, but also says Python waits for ownership. A waiter retains the object after its original owner exits; object existence no longer establishes a live owner. Access denial also supplies no handle on which Python can wait.

   Do not reuse `Instance` unchanged for the transaction guard: it checks `ERROR_ALREADY_EXISTS` and its destructor only closes handles ([instance.rs:34](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:34), [instance.rs:54](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:54)). That is not a reusable acquire/release mutex implementation.

   **Change:** Define actual wait outcomes, same-thread `ReleaseMutex` followed by handle closure, minimal access rights, and DACLs for both global clock objects. Specify cancellable behavior for a second user receiving access denied. Fix the lock order: owner before transaction for learners; a diagnostic must never wait for the owner while holding the transaction lock.

   `WAIT_ABANDONED` grants ownership, but does not prove the hardware transaction finished. Require recovery of outstanding traffic and orphan checks before new RTC I/O. The existing resynchronization logic is local to a daemon’s own failed operations ([agent.rs:932](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:932)); it does not automatically cover another process’s abandonment.

3. **P1 — Lifecycle serialization has no safe updater handoff or complete lock order.**

   The window acquires the lifecycle mutex and hands work to `Update.exe`; hooks use the same procedure. If the window retains that mutex while waiting for an updater/hook result, the hook waits on its caller. Skipping the singleton check in hooks is correct, but does not solve this lifecycle dependency.

   Conversely, simply releasing the mutex before replacement permits another window or daemon-launched update check to enter the gap. Disabling the task does not fence direct launches or necessarily dispose of an already-starting instance. See [plan:134](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:134) and [plan:169](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:169).

   **Change:** Specify a persisted maintenance operation/generation and an explicit handoff to the updater. Hooks must be able to continue that operation without waiting for a lock held by their caller. Acquire the GUI singleton nonblockingly before lifecycle work; never wait for it while holding lifecycle. Managed daemon startup and update-check startup must honor the maintenance state. Do not hold lifecycle while awaiting a daemon whose startup needs lifecycle.

   Already-shipped CLIs cannot join this protocol. Keep machine-wide exclusion authoritative and recheck for foreign owners after update handoff.

4. **P1 — The 20-second bound and failure recovery are not implementable as written.**

   The maximum mutex wait plus graceful-stop and task-stop waits already consume **10 + 8 + 2 = 20 seconds**. Nothing remains for scheduler calls, state I/O, final termination confirmation, signature verification, or recovery. Current scheduler connection and task operations are synchronous without a specified deadline ([task.rs:335](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:335)); the existing CLI’s fresh-status wait alone permits twenty seconds ([cli.rs:846](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:846)).

   Recovery is also ambiguous: step 2 overwrites wanted state, then step 7 restores “the recorded state.” There is no separate snapshot of the previous state/task definition. Blindly restarting after every failure conflicts with leaving an unauthenticated replacement off. The uninstall hook explicitly omits step 5’s bundled-CLI check.

   **Change:** Use one monotonic deadline with remaining-time budgets and a defined outcome for operations that cannot finish within it. Record previous desired state, actual registration/enabled state, and operation phase before mutation. Define phase-specific recovery, including crashes and interrupted uninstall. Never restart an unverified replacement. Make uninstall apply the same relevant-process checks as update.

   W1 should determine the real hook timeout and failure semantics; it should not be asked to validate the current impossible arithmetic.

5. **P1 — `--managed` fixes event isolation but leaves event initialization unsafe or unreliable.**

   Current startup creates the event **before** claiming instance mutexes ([daemon.rs:116](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:116), [daemon.rs:126](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:126)). Revision 2 changes the name and checks its owner, but does not change this order or specify what happens when a same-owner event already exists.

   `CreateEventW` does not reset an existing manual-reset event merely because the requested initial state is false. An already-signalled event can make the daemon exit immediately; blindly resetting it can erase a legitimate stop request. Owner identity alone also does not validate an existing event’s DACL.

   **Change:** Claim instance exclusion before creating or modifying the control endpoint. Define whether unexpected pre-existing events are refused or handled through an explicit generation protocol; validate security and distinguish wrong type, denial, and contention. Controllers should not accidentally create persistent endpoints when no daemon exists.

   With this separation implemented correctly, an old CLI’s install/uninstall does **not** stop the app daemon. Its install can instead time out on the app-held instance/now-playing mutexes ([cli.rs:788](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:788), [cli.rs:884](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:884)). Document and test that actual outcome.

6. **P1 — “Image path under `current`” is not yet a sufficient ownership test.**

   [Plan:123](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:123) does not define case handling, component boundaries, extended/DOS path forms, short names, or reparse points. A textual prefix can misclassify a sibling directory; a junction or symlink can make a lexical location disagree with the executable’s real identity.

   Nor does the existing process helper supply this machinery: it counts matching image names, without opening processes or returning image identities ([process.rs:20](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/process.rs:20)).

   **Change:** Specify normalized, component-aware identity checks against a trusted installation root, with an explicit policy for junctions/symlinks and short-name aliases. Verify account SID and task principal/action before task control. Use the same verified process handle for waiting/termination, avoiding PID reuse.

   A relevant process that cannot be opened or identified must produce **unknown/refusal**, not “nothing of ours remains,” and must never be killed speculatively. Also handle CLI `--in-place` registrations targeting `current`; the existing installer permits them ([cli.rs:754](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:754)).

7. **P1 — The PowerShell fence still has a check-then-register race.**

   The lifecycle participant list names the window, update path, hooks, and new CLI, but not the PowerShell installer. Adding a task query before its existing unregister/register/start sequence does not serialize it against app enablement.

   Its current mutation sequence is at [install-agents-windows.ps1:157](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:157); its uninstall currently just unregisters tasks at [install-agents-windows.ps1:97](C:/Users/jdlien/code/ak820-pro/hostagent/install-agents-windows.ps1:97).

   **Change:** Include supported PowerShell installation/removal in the coordination protocol and repeat ownership checks under that coordination. For removal: disable triggering/restarts, stop and confirm the identified Python processes and their children, then unregister. Distinguish missing tasks from scheduler errors. Do not substitute killing every process named `ak820ctl.exe` for identifying the timekeeper’s children.

8. **P1 — The update-authentication requirement must precede execution of replacement code.**

   The supplied template executes the new main application as `--veloapp-updated`. Therefore that hook’s daemon-signature check happens after replacement application code has already run. It also does not by itself bind the application, CLI, package identity, and version to the expected release.

   **Change:** Make W2’s acceptance criterion explicit: the trusted old updater must authenticate the selected package/product/version before executing replacement code. If Velopack does not provide the required check, the old application must provide it before handoff, or the trust policy must be explicitly revised. Include redirects, product mismatch, signer rotation/expiry, and the actual apply path—not just the offered-version list.

   Whether Velopack already satisfies this is properly a **W2 question**, not a reason to block that spike. The daemon-only check must not be presented as sufficient regardless of W2’s result. See [plan:159](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:159) and [plan:260](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:260).

9. **P1 — Release order needs enforceable fail-closed prerequisites and immutable artifacts.**

   Revision 2 fixes the sequence but does not fully define refusal conditions. Its untracked-input check is limited to `ak820-agent/`, although release tooling and inputs also live elsewhere. The firmware uploader’s existing tag check does not check the parent checkout’s cleanliness, and its artifact selection relies on filenames ([release-firmware.sh:48](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:48), [release-firmware.sh:55](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:55)).

   **Change:** Require clean, committed release inputs wherever they reside. Before publishing the token manifest, validate each selected JSON’s binary hash, commit, flavour, and clean-build status against the staged/uploaded binary. The available JSON already carries these fields ([build.sh:242](C:/Users/jdlien/code/ak820-pro/build.sh:242)).

   Installer/feed publication must refuse missing prerequisites, failed native-tool exits, incomplete signing inventories, or unsuccessful uploads. Publish the feed only after verifying every referenced artifact exists. Refuse replacement of published bytes with different bytes under the same version; the current firmware `--clobber` behavior needs an explicit exception or removal.

   Keep the zip’s deliberate unsigned transition explicit, but once signing is required, missing configuration must not silently return it to unsigned mode. CI currently signs nothing before compression ([release.yml:31](C:/Users/jdlien/code/ak820-pro/.github/workflows/release.yml:31)).

10. **P2 — W1 must settle shared-folder ACLs, not just SID-qualified task names.**

    A second user’s unique task name does not grant access to a folder created by the first user or an older installer. Task ACLs and parent-folder creation permissions are separate concerns.

    **Change:** Require W1 to exercise both creation orders, including a legacy-created `\ak820pro`, and record folder/task descriptors as well as principals. Choose a namespace or explicit supported failure policy that works without elevating or modifying another user’s task permissions. Test that one user cannot replace/delete the other’s registration.

    This can remain a spike decision; its unknown outcome does not itself block building W1.

11. **P2 — The weekly check needs a state-writing and process-lifetime contract.**

    `app.state` contains both wanted state and update cadence ([plan:103](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:103)). Concurrent whole-file writes by the daemon and lifecycle controller can restore stale wanted state or recreate the file during uninstall. Having the daemon wait for lifecycle while the controller holds lifecycle and waits for daemon exit creates another shutdown dependency.

    **Change:** Give cadence a separate atomic store, or define synchronized field-preserving updates that never block the daemon’s stop path. Record attempts consistently, bound failure retries, suppress launches during maintenance, and specify exit on decline/window close. Validate the installed executable location before treating `--managed` as authorization to launch its sibling app.

    W1 must also exercise **the daemon-launched updater process chain**: establish whether ending the scheduled task affects that child, and ensure the update coordinator survives the daemon stop it initiates.

    Finally, correct the “Windows-only except status keys” scope statement. Transaction guards and periodic launch integration need deliberate seams in the shared loop/platform interface, whose relevant calls are in [agent.rs:484](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:484) and [platform/mod.rs:39](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/mod.rs:39).

The spikes can proceed once their acceptance criteria reflect these requirements. The plan should not proceed to production lifecycle and clock implementation with the present contracts.

**NOT READY**
# Codex's second verify, of revision 3 (2026-12-07)

Verified `e4dd086` (gpt-6-astra, xhigh, read-only; prompt
`review-prompt-windows-installer-verify2.txt`): **NOT READY**. Now resolved:
4, 12, V5, V6, V10, V11. Revision 4 takes every open finding:

| # | Rating | Finding | Disposition |
|---|---|---|---|
| N1 | P1 | The operation record isn't a safe fence: 10 min grants overlap; the updated hook starts the daemon before clearing the record; missing and off states undefined | **Accepted:** `app.state` as a state machine (`wanted`, `eligible`, an open operation with its processes' identities, the previous running state and the installed version); an operation ends only when its processes are proven gone, age only reports; the daemon starts only on a parsed, eligible state with no open operation; commit before start, nothing waiting on the heartbeat under a lock; recovery observes the version actually installed |
| N2 | P1 | A deadline doesn't cancel a scheduler call; other app processes and a long-running CLI | **Accepted:** scheduler calls are never abandoned (the controller outlives them, the operation stays open), recovery reconciles by observing the tasks and processes; other app processes are asked to exit and waited for; a CLI refuses an update or an off, and is terminated by an uninstall; W1's uninstall gate is nothing left running |
| N3 | P1 | Legacy detection incomplete; the new CLI and PowerShell outside the lifecycle; cross-user race; parent pid alone | **Accepted:** one fail-closed legacy preflight for the daemon's start, the window and `ak820 clock`; the revised timekeeper holds the owner lock on Windows, which is its announcement and settles the cross-user race atomically; the new CLI joins the lifecycle; PowerShell locks only around checks and changes, its `-Uninstall` always allowed, children by parent pid and creation time with handles; an unprovable orphan blocks, never killed |
| N4 | P1 | A normal timed-out release hands the next holder a late reply; minimum-access opening; `--anyway` | **Accepted:** every acquisition starts clean (drain, `RESYNC_SETTLE`, drain; input still arriving refuses); `OpenMutexW` with the minimum rights first, created only if absent; acquisition failures mean no RTC I/O, and `--anyway` never covers them |
| N5 | P1 | Authenticode on members doesn't authenticate the package's id, version and contents | **Accepted:** a manifest of id, channel, versions, package hashes and member hashes, signed with JD's Ed25519 key; the old app checks it, the file, the exact member set and the nuspec before any handoff; full packages only (`--delta None`); W2 adds relabelled older packages, mixed releases and extra members; the same-user attacker stated out of the threat model |
| N6 | P1 | `release-firmware.sh` writes `firmware-releases.json` after the tag | **Accepted, asked of Hutch:** the firmware rows written, validated and committed before the tag; the upload step read-only against them |
| N7 | P2 | The weekly task's settings and the apply from it | **Accepted:** interactive limited token, weekly, start when available, battery allowed, new instance ignored, no time limit, no logon trigger or restarts; it recovers before it exits on an open operation; W1 applies an update from it |
| N8 | P2 | `\\?\` isn't removed by `GetFinalPathNameByHandleW`; unknown must not become `cli` | **Accepted:** one final-path form (prefix stripped, UNC refused, component comparison); the daemon refuses to start when it can't establish `managed` |
| N9 | P2 | An old CLI's failure doesn't restore | **Accepted:** the plan promises isolation only, and states that `AK820Pro-agent` can be left stopped; W1 runs both cases |

## Second verify, verbatim

Revision 3 is **not ready as written**. It resolves the stop-event design and task-namespace problems, and removing Python from the supported locking protocol is a reasonable boundary. The remaining blockers are concrete contradictions in recovery, incomplete coordination with legacy installers, clock handoff after failures, package authentication, and release ordering.

I read only repository files and wrote nothing. This is plan-level verification; “resolved” means adequately specified, not already implemented or tested. I treated the supplied Velopack and Blaze Viewer facts as given.

The new status fields are present in [status.rs:15](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/status.rs:15), populated through [agent.rs:276](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:276), and backed by the default `Platform::managed()` seam in [platform/mod.rs:128](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/mod.rs:128). Windows classification remains planned work. The firmware table and manifest generation also exist.

The eight previously partial findings now stand as follows. N1–N9 refer to the ranked findings below.

| Finding | Verdict | What remains |
|---|---|---|
| **2 — Clock ownership** | **Partly** | Removing Python’s partial participation eliminates that design error. Legacy detection is still incomplete in the supported CLI and daemon paths, and normal failed-transaction handoff remains unsafe. **N3, N4.** |
| **3 — Lifecycle serialization** | **Partly** | Releasing locks before updater handoff is correct. Record reclamation, restart ordering, scheduler-call timeout handling, and all-process shutdown remain incomplete. **N1, N2.** |
| **4 — Per-user tasks** | **Resolved** | SID-qualified tasks in the root folder avoid the inherited `\ak820pro` folder problem. W1 appropriately gates creation permissions and cross-user isolation. Its outcome need not be known before beginning the spike. |
| **5 — Named-object security and semantics** | **Partly** | Stop-event creation is adequately specified. The transaction DACL is suitable for cooperative exclusion, subject to requesting the permitted access rights. Failed-operation handoff needs more than `WAIT_ABANDONED`. **N4.** |
| **6 — Legacy removal and fencing** | **Partly** | Disable–stop–confirm–unregister is the right sequence. Installer coordination, safe child identification, and the scope of the refusal during `-Uninstall` need correction. **N3.** |
| **7 — Update trust** | **Partly** | Authentication now occurs in the old app, before replacement code executes. Individual Authenticode signatures do not authenticate the package’s claimed product/version or complete contents. **N5.** |
| **9 — Release contract** | **Partly** | The proposed provenance checks and immutable publication policy are adequate requirements. The newly added uploader mutates a tracked input before the next release step requires a clean tagged checkout. **N6.** |
| **12 — Build and weekly-check boundaries** | **Resolved** | Separate build configuration, resource checks, no new daemon flag, and a separate weekly task address the original finding. The task’s detailed scheduling policy remains a smaller new specification gap. **N7.** |

| Verification finding | Verdict | What remains |
|---|---|---|
| **V1 — Python’s incomplete participation** | **Partly** | The parent-lock/child-lock problem is removed by the scope change. The replacement detection and installer boundary is incomplete. **N3.** |
| **V2 — Clock mutex contract** | **Partly** | Actual ownership, same-thread release, bounded waits, and abandonment recovery are specified. Ordinary failed releases and disappearance of the mutex object are not covered. **N4.** |
| **V3 — Handoff and lock order** | **Partly** | Singleton-before-lifecycle and handoff with nothing held are correct. The record cannot safely replace the held lock under its present reclamation rules; PowerShell also contradicts the stated lock discipline. **N1–N3.** |
| **V4 — Deadlines and rollback** | **Partly** | One remaining-time budget and a previous-state snapshot fix the arithmetic and overwrite problems. A timed-out worker can still mutate tasks; startup races the uncleared record; previous running state is not among the listed fields. **N1, N2.** |
| **V5 — Stop-event initialization** | **Resolved** | Claiming instance exclusion first, using `SID–pid`, rejecting every pre-existing name, and making controllers open-only is a sufficient fail-closed design. A nonce is not necessary for safety under that rejection policy. |
| **V6 — Process identity** | **Resolved** | Known-folder root, component-aware final-path comparison, reparse refusal, token SID, retained process handle, and unknown/refusal establish the intended ownership boundary. The path-normalization description needs one correction. **N8.** |
| **V7 — PowerShell coordination** | **Partly** | It now participates, but its lock scope and migration/refusal rules remain contradictory, and per-user locking alone does not serialize cross-user legacy starts. **N3.** |
| **V8 — Authentication before execution** | **Partly** | The ordering defect is resolved. The proposed authentication mechanism still lacks authenticated package/product/version binding. **N5.** |
| **V9 — Release prerequisites** | **Partly** | Fail-closed checks, whole-tree cleanliness, signing inventory, and immutable publication are specified. The new manifest-writing behavior conflicts with the release sequence. **N6.** |
| **V10 — Shared-folder ACLs** | **Resolved** | Root-folder tasks plus the explicit two-user W1 gate address this. |
| **V11 — Weekly state/process lifetime and shared seams** | **Resolved** | The daemon no longer writes cadence state or launches the updater. The shared clock-guard seam is explicitly acknowledged. W1 must still exercise an actual update initiated by the weekly task. |

The open findings, ranked:

1. **N1 — P1: The operation record is not yet a safe maintenance fence.**

   [Plan:159](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:159) permits daemon startup once an operation is ten minutes old. [Plan:201](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:201) permits recovery when its process disappears. Neither proves maintenance has ended: the initiating app deliberately exits while `Update.exe` continues, and a slow or suspended updater can exceed ten minutes. The listed record fields do not identify the owning process generation or its updater successor.

   There is also a direct restart contradiction: the updated hook starts the daemon and **then** clears the record, while daemon startup exits successfully on seeing that record. Depending on scheduling, the requested restart either works or silently exits. Missing state and wanted-off state are not defined as startup refusals.

   **Change:** Define a generation-checked state machine with controller/updater identities, PID creation times or equivalent generation identity, previous actual-running state, and observed installed version. Ten minutes may trigger investigation, never permission to overlap a live operation. Treat missing/malformed state and wanted-off as explicit startup cases. Commit an eligible-to-start state before starting the daemon, without holding lifecycle while awaiting its heartbeat. Recovery must verify what actually remains installed and recheck foreign owners; “failed update means the old version remains” must be established by W1, not assumed. Apply the same rules to interrupted uninstall and reinstall.

2. **N2 — P1: A deadline on waiting does not cancel a Task Scheduler mutation.**

   [Plan:196](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:196) says scheduler work runs on a worker joined against the remaining budget, then “the step stops” on overrun. The waiting thread can stop waiting while the worker—or its outstanding service request—continues. Recovery could restore a task, followed by the old request disabling or deleting it. The existing COM calls are synchronous, including [task.rs:241](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:241) and [task.rs:335](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:335).

   The process check also needs an explicit controller exception and a shutdown path for other window/update-check processes. Literally “nothing of ours runs” includes the executing hook or window itself. Stopping the daemon alone does not close another app window or a bundled CLI.

   **Change:** Distinguish *timed out with unknown outcome* from *cancelled*. Keep subsequent conflicting mutations fenced until the outstanding action is completed or safely reconciled. Specify which controller remains alive until handoff, how other app processes close, and what happens when a CLI outlives the budget. W1 must establish a passing uninstall outcome despite the hook’s ignored failure status; merely recording that a process survives does not satisfy the goal.

3. **N3 — P1: The legacy boundary is acceptable, but its detection and installer rules are incomplete.**

   Declaring manually launched legacy tools unsupported beside an active agent is reasonable. It avoids promising exclusion that those binaries cannot enforce. It does **not** justify missing an already-running legacy client when a supported operation begins.

   The window promises live timekeeper and `ak820ctl` detection. The daemon retains only the registered-timekeeper and `ak820ctl.exe` checks in [daemon.rs:138](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:138). A sleeping, unregistered Python timekeeper can therefore escape a later task/logon restart check. The diagnostic CLI’s proposed rule still omits live timekeeper and orphaned `ak820ctl` detection; today it checks task state in [cli.rs:622](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:622). Python can launch another child later through [ak820-timekeeper.py:139](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:139).

   Further coordination gaps remain:

   - The new CLI’s fence is specified as checks, without explicitly joining the lifecycle protocol. Its existing check-to-registration interval spans [cli.rs:774](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:774) through registration.
   - Two users’ lifecycle mutexes do not serialize a legacy installer against another user’s daemon startup. Both can pass their checks before either publishes its presence.
   - PowerShell takes lifecycle “around its checks and changes,” including waiting for processes, contradicting the short-critical-section rule.
   - If “refuses while an app install exists” includes `-Uninstall`, the migration command displayed by the already-installed app cannot work.
   - Raw parent PID alone is insufficient authority to terminate a child: capture and validate process generations and retain handles. An orphan with unprovable ancestry should block, not be killed speculatively. The orphan hazard is explicitly documented in [process.rs:4](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/process.rs:4).

   **Change:** Define one fail-closed legacy preflight used by daemon startup, app enable/recovery, and new diagnostic CLI. Include live Python and orphaned C clients. Explicitly coordinate the new CLI and supported PowerShell mutations; add a machine-wide reservation or equivalent startup protocol for the cross-user legacy-install race. Keep process waits outside lifecycle critical sections. Scope installation refusals separately from safe legacy removal.

4. **N4 — P1: Clock recovery must cover ordinary failed handoffs, not only abandoned mutexes.**

   A supported CLI can transmit a GET, time out, release its transaction mutex normally, and exit. The next participant acquires successfully—not with `WAIT_ABANDONED`—and can receive the earlier command’s late reply. The repository describes precisely this failure in [exchange.rs:124](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/hid/exchange.rs:124). The daemon’s current recovery flag is private to its own `ClockLoop`, checked in [agent.rs:953](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:953). It does not convey another process’s unresolved transaction. Abandonment is also unavailable if the last handle disappears and a later participant creates a fresh mutex.

   **Change:** Specify a safe ownership-transfer boundary for every participant—for example, conservative drain/settle/drain under the lock before RTC traffic on a new ownership interval, with failure refusing I/O. Cover normal timeout/error release, process death, and mutex destruction/recreation.

   The proposed **Authenticated Users `SYNCHRONIZE | MUTEX_MODIFY_STATE` DACL is appropriate** for this cooperative lock. It does not let another user release a mutex owned by another thread. Squatting or indefinite holding remains denial of service, which the plan explicitly accepts. Specify minimum-access opening/creation: reusing `CreateMutexW` against an existing object requests more access than that cross-user grant. The current helper uses that API in [instance.rs:41](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/instance.rs:41).

   The **2 s/5 s acquisition timeouts are acceptable** if timeout/access denial/wrong type/failed wait always prevent RTC I/O. They are not transaction-duration limits: a sync can contain eight requests, each with its own budget, as [transaction.rs:340](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/clock/transaction.rs:340) states. `--anyway` must never bypass lock-acquisition failure.

5. **N5 — P1: Authenticode checks do not authenticate the assembled update package.**

   The old-app placement in [plan:339](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:339) fixes V8’s execution-order defect. However, an attacker can repack older, legitimately JD-signed binaries inside a package whose unsigned metadata claims a newer `AK820Agent` version. Every described executable-signature check can pass while the claimed version is false. Individually signed files also do not authenticate archive layout or other behavior-affecting contents.

   **Change:** Authenticate the complete package digest together with product/version, or use an authenticated manifest binding every permitted member and relevant metadata. Verify the exact payload subsequently handed to the updater, including any reconstructed delta result; reject unexpected members and extraction ambiguities. Keep Authenticode publisher/timestamp checks as an additional layer. W2 must include **older signed binaries relabelled as newer**, mixed releases, and modification between verification and apply.

6. **N6 — P1: Manifest generation conflicts with the clean-tag release sequence.**

   The new uploader writes `ak820-agent/firmware-releases.json` and asks that it be committed afterward: [release-firmware.sh:128](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:128). Revision 3 then runs Windows packaging, which requires the entire checkout clean and `HEAD` at the tag: [plan:380](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:380). For a new release whose rows are being added, those requirements conflict.

   **Change:** Prepare and validate the selected firmware records and token-table additions **before creating the release tag**. Make the upload phase read-only with respect to tracked release inputs, verifying the frozen records against the staged binaries.

   The other script changes remain correctly specified future work: current manifest generation checks flavour/token and computes a staged hash, but does not compare the record’s `bin_sha256`, clean flag, and expected commit; see [release-firmware.sh:116](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:116). Upload still uses `--clobber` at [line 147](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:147). Their absence is not itself a new plan finding.

7. **N7 — P2: Specify the weekly task’s own settings and full apply path.**

   A separate scheduled task is a sound simplification. It removes daemon cadence writes and the daemon-parent shutdown dependency.

   **Change:** Explicitly require an interactive, limited user token; weekly trigger; missed-run behavior; battery policy; multiple-instance policy; and an execution limit that cannot kill a consenting user’s apply operation. Do not inherit the daemon task’s logon trigger and 999 one-minute failure retries from [task.rs:157](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:157). W1 should apply an update **from the scheduled check**, not merely launch it alongside a window. Recovery must run before treating every leftover operation record as a reason to exit forever.

8. **N8 — P2: Correct the normalization claim without weakening the identity policy.**

   Rejecting reparses from the profile downward is a strict but acceptable supported-layout boundary. Token SID verification and using the same process handle for waiting/termination are also appropriate.

   `GetFinalPathNameByHandleW` does not automatically remove the `\\?\` form as [plan:125](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:125) implies.

   **Change:** Specify a common final-path representation and explicit normalization for both sides, followed by component-aware comparison. An identity-query failure must remain unknown/refusal, never become a fallback `cli` classification. W1 should confirm that the real Velopack installation layout satisfies the chosen reparse policy.

9. **N9 — P2: The promised old-CLI rollback is factually too strong.**

   [Plan:150](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:150) says the old CLI times out and restores its previous state. In the existing code, errors from stopping, waiting, or claiming the released instance mutex propagate directly through `?` at [cli.rs:788](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:788). Those paths do not invoke the `restore` closure.

   **Change:** Promise only the isolation established by the separate stop event and task identity. Describe the old CLI’s actual failure outcomes, including a legacy task left stopped, and test both prior-registration cases in W1.

W1–W3 do not need to have passed before building begins. The question is whether they have adequate requirements to test:

| Spike | Assessment |
|---|---|
| **W1** | **Partly sufficient.** Its hook, task-ACL, event-squatting, and real-process observations are well chosen. Add explicit acceptance cases for updater ownership transfer, an operation exceeding ten minutes, clock changes/reboot, startup before record clearance, late scheduler completion, concurrent new CLI/PowerShell operations across users, ordinary failed clock handoff, GUI-open uninstall, and update initiated by the weekly task. Require safe outcomes, not merely observations. |
| **W2** | **Partly sufficient.** Pre-execution authentication is now an explicit gate. Add authenticated product/version/content binding, relabelled older signed payloads, mixed packages, and verification-to-apply continuity. Discovering Velopack’s behavior remains legitimate spike work. |
| **W3** | **Sufficient at plan level.** Read together with the release requirements, it covers the three PEs, build directories, resources, static CRT, rebuild triggers, and macOS isolation. No prior spike result is needed to begin it. |

The blockers are the contracts above, not the absence of spike results. Amend those contracts and their acceptance cases before treating the plan’s initial spike work as an approved implementation baseline.

**NOT READY**
# Codex's third verify, of revision 4 (2026-12-07)

Verified `b702c1c` (gpt-6-astra, xhigh, read-only; prompt
`review-prompt-windows-installer-verify3.txt`): **NOT READY**. Now resolved:
N4-N9, 5, 7, 9 (at plan level), V2, V8, V9. Revision 5 answers R1-R4 by
removing their cause rather than adding protocol:

| # | Rating | Finding | Disposition |
|---|---|---|---|
| R1 | P0 | The owner lock let a revised timekeeper start under an `ak820 clock` read holding only the transaction lock | **Accepted:** one lock, the owner lock, taken without waiting by every supported participant, `ak820 clock` included for its whole read; `ak820ctl` checked after taking it; `--anyway` gone on Windows; the transaction lock and its seam dropped |
| R2 | P1 | `app.state` could leave the agent unable to start with no repair; the updater's identity not crash-safe | **Accepted, by removing the record:** the daemon runs from its own copy (`ak820pro\app\`), installed by the CLI's audited procedure; the task's existence is the wanted state; every operation is idempotent and starts from observation, and On is the repair for every state the window shows; an update never stops the daemon, the restarted app refreshes the copy |
| R3 | P1 | A killed hook's scheduler request can land later; critical sections vs unbounded calls; killing a CLI mid-mutation | **Accepted:** no fence state for a late request to contradict, since the next operation observes and converges (W1 measures the late effect); the lifecycle mutex held for whole operations, others shown "busy"; the bundled `ak820.exe` is diagnostic-only (its `install`/`uninstall` refuse under the app's root), so ending it at uninstall cuts no task change; the daemon's own cleanup ends a cut-short uninstall |
| R4 | P1 | The preflight needs roles; it omitted old diagnostics and a recognisable timekeeper | **Accepted:** a preflight table by caller (managed daemon, CLI daemon, the window's On, `ak820 clock`), each recognising its own registration; the window's On refuses on a recognisable timekeeper process and on an `ak820.exe` from outside our roots; the guarantee narrowed consistently in "Decided" |
| R5 | P2 | The manifest's member set, exact-bytes signing, key checks and continuity, full packages on the client | **Accepted:** every member by normalised path, the signature over exact bytes before a strict parse, key derivation and signature checked at release, no implicit key generation, JD's backup, a key list for transition, delta entries refused, the authenticated file itself handed to `Update.exe` |
| R6 | P2 | The firmware script's baseline and remaining fixes | **Accepted:** "What exists" now describes `bc7d9df` (pre-tag rows, upload writing nothing tracked); asked of Hutch: a failed asset download must stop rather than fall through to `--clobber`, and untracked inputs counted |

## Third verify, verbatim

Revision 4 is **not ready as written**. It fixes several earlier requirements, but restoring Python’s owner lock reintroduces V1’s supported-client clock race. Recovery also still lacks a complete path out of blocked states and does not establish that a dead scheduler caller’s request has finished.

This is plan-level verification: an adequate specified change counts as resolved even when implementation remains outstanding. I read only inside the repository, wrote nothing, and treated the supplied Velopack/Blaze Viewer facts as given.

The N findings now stand as follows. R1–R6 below rank the remaining problems and specify changes.

| Finding | Verdict | Verification |
|---|---|---|
| **N1 — Operation fence and recovery** | **Partly** | Process-generation identities, no age-based override, explicit startup refusal, and commit-before-start are improvements. Missing: complete failure/repair transitions, crash-safe updater registration, and proof that process death ends outstanding work. **R2, R3.** [Plan:173](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:173) |
| **N2 — Scheduler completion and process shutdown** | **Partly** | Keeping the caller alive through a slow call fixes voluntary abandonment. It does not address a hook being killed while its service request remains outstanding. Uninstall’s unconditional CLI termination creates that same possibility. **R3.** [Plan:219](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:219) |
| **N3 — Legacy detection and installer coordination** | **Partly** | Shared checks, explicit PowerShell removal permission, short lock scopes, and child-generation checks address substantial parts. The preflight still omits old diagnostic CLIs, needs caller-specific exceptions, and the owner announcement does not serialize Python against diagnostics. **R1, R4.** [Plan:333](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:333) |
| **N4 — Failed clock handoffs** | **Resolved** | Every transaction acquisition now requires cleanup, including normal release, abandonment, and mutex recreation. Minimum-access opening and refusal on acquisition failure are explicit; `--anyway` cannot bypass them. This addresses the cross-process gap around the existing handle-local recovery. [Plan:307](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:307), [agent.rs:953](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:953) |
| **N5 — Authenticated package identity and contents** | **Resolved** | A signed binding of product, channel, version, size and complete package digest closes the repackaging attack. Verification occurs in the old app before handoff; full packages avoid reconstruction. New schema/key-handling details need tightening under **R5**. [Plan:410](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:410) |
| **N6 — Firmware rows after tagging** | **Resolved at plan level** | Preparing, validating and committing rows before tagging, followed by a tracked-file-read-only upload, is the required correction. It is explicitly future work. The current script and its description need the corrections in **R6**. [Plan:464](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:464) |
| **N7 — Weekly task** | **Resolved** | Its principal, privilege, triggers, missed runs, battery policy, instance policy and lifetime are specified. Recovery precedes refusal, and W1 includes applying from this task. Recovery’s underlying defects remain N1/N2. [Plan:149](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:149), [Plan:432](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:432) |
| **N8 — Path normalization and unknown identity** | **Resolved** | Explicit prefix handling, UNC refusal, component comparison and refusal rather than fallback `cli` classification correct the finding. [Plan:125](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:125) |
| **N9 — Old-CLI rollback claim** | **Resolved** | The plan correctly promises isolation and acknowledges that the old task can remain stopped. That matches the early `?` returns outside the restore closure. [Plan:163](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:163), [cli.rs:788](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:788) |

The earlier findings requested for re-verification map as follows:

| Finding | Verdict | What remains |
|---|---|---|
| **2 — Clock ownership** | **Partly** | Diagnostic/Python exclusion is unsafe again; preflight coverage is incomplete. **R1, R4.** |
| **3 — Lifecycle serialization** | **Partly** | Repair, updater launch, scheduler completion and interrupted uninstall remain incomplete. **R2, R3.** |
| **5 — Named-object security and semantics** | **Resolved** | The event rejection policy, transaction rights/acquisition/release, and cleanup on every acquisition now specify the required fix. Python’s higher-level arbitration defect is **R1**. |
| **6 — Legacy removal and fencing** | **Partly** | Removal order and permission are corrected; preflight roles and coverage still need correction. **R4.** |
| **7 — Update trust** | **Resolved** | Complete-package authentication now precedes replacement execution. **R5** covers details introduced by the chosen mechanism. |
| **9 — Release contract** | **Resolved at plan level** | Pre-tag inputs, final-byte hashes, immutable publication and feed-last ordering are adequate requirements. Current uploader discrepancies remain explicit implementation work under **R6**. |
| **V1 — Python’s incomplete participation** | **Not resolved; regressed** | Revision 4 restores the original owner-only Python design and its diagnostic race. **R1.** |
| **V2 — Clock mutex contract** | **Resolved** | Refusal rather than waiting makes owner-lock existence semantics consistent; transaction cleanup now covers ordinary failures and object disappearance. |
| **V3 — Handoff and lock order** | **Partly** | Lock ordering is improved, but durable ownership transfer and reclamation remain incomplete. **R2, R3.** |
| **V4 — Deadlines and rollback** | **Partly** | Previous running state is recorded, but timeout, process death and repair do not yet have complete safe outcomes. **R2, R3.** |
| **V7 — PowerShell coordination** | **Partly** | Lock scope and migration permission are corrected. The claimed cross-user startup solution covers learners, not all supported clock clients; caller-specific preflight rules remain necessary. **R1, R4.** |
| **V8 — Authentication before execution** | **Resolved** | The old app authenticates the signed package binding before handoff. The updated hook is correctly only a second layer. |
| **V9 — Release prerequisites** | **Resolved at plan level** | The required frozen-input sequence is coherent now. Do not treat the current uploader as already satisfying all of it. **R6.** |

1. **R1 — P0: The revised timekeeper can overlap a supported diagnostic.**

   The owner lock excludes two learners, but `ak820 clock` does not hold it. This sequence remains permitted:

   - The diagnostic passes preflight while no owner exists and acquires the transaction mutex.
   - The revised timekeeper creates the owner mutex successfully.
   - Python launches `ak820ctl`, which does not participate in the transaction mutex.
   - Both perform RTC traffic.

   Even a second ownership check after transaction acquisition leaves a check-to-start interval unless Python uses the same arbitration. The current diagnostic checks ownership before opening the device; Python launches C through `subprocess.run`; C opens the board without either lock. These are the same relevant paths as V1: [cli.rs:217](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:217), [ak820-timekeeper.py:139](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:139), [ak820ctl.c:563](C:/Users/jdlien/code/ak820-pro/time-util-ak820pro/ak820ctl.c:563).

   **Change:** Either make Python/C transactions participate in common transaction exclusion, including surviving children, or introduce a common reservation that excludes their entire active lifetime from diagnostics. Keep owner acquisition nonblocking. Require orphan checks at the protected boundary, not just an earlier snapshot.

   The returning owner lock **does** solve the daemon-versus-timekeeper startup race and provides a sleeping revised timekeeper’s announcement. Refusing rather than waiting also removes the old retained-waiter inconsistency. Neither establishes diagnostic exclusion.

2. **R2 — P1: `app.state` can leave the agent indefinitely unable to start, without a specified repair path.**

   The startup rule is safely conservative, but recovery is only substantially described for a *parseable open operation whose recorded processes are gone*. There is no complete transition for missing/malformed state, `wanted=on` with `eligible=false` and no operation, or an operation whose controller remains alive but has stopped making progress. Logging refusal and displaying processes do not provide recovery. Repeated logons cannot repair these states because the daemon only refuses. [Plan:186](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:186), [Plan:191](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:191), [Plan:270](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:270).

   Thus, **the plan does not establish that the agent can always recover through supported product actions**. A live hung controller may appropriately keep the fence closed indefinitely; the missing part is an actionable, safe way to resolve that condition.

   The updater handoff also needs a crash-safe launch sequence. “Records `Update.exe` … launches it” does not specify how its PID and creation time are obtained before execution, or cover a crash after process creation but before its identity is durably recorded. An unrecorded updater can outlive the controller that recovery believes was the sole owner. [Plan:241](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:241).

   **Change:** Define the actual phases and transitions for success, refusal, failure and crash, including interrupted uninstall/reinstall. Specify:

   - Visible **blocked/repair-required** states and the exact recovery action.
   - Safe initialization of missing/corrupt state, normally to off after verifying installation/process/task conditions.
   - An explicit abort path for the current controller.
   - Crash-safe updater creation, identity persistence and execution handoff.
   - How a hung owner is cancelled or otherwise resolved without reclaiming solely because of age.

   “Ending an operation is proven, never timed” is a sound safety principle. It needs both a complete definition of completion and a liveness/recovery contract.

3. **R3 — P1: Caller death plus observation does not prove a scheduler mutation has ended.**

   Keeping a controller alive until its scheduler call returns addresses the earlier abandoned-worker defect. But revision 4 explicitly permits Velopack to kill a hook mid-call and then recover once recorded processes disappear. Reading the task’s present state does not establish that an outstanding service request cannot subsequently modify it. The current calls are synchronous COM operations, with no completion/cancellation mechanism specified beyond their return: [task.rs:241](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:241), [task.rs:320](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:320), [task.rs:335](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:335).

   The plan also calls lifecycle critical sections “short” while placing scheduler calls inside them and allowing those calls to run indefinitely. This can block every subsequent controller’s two-second acquisition. [Plan:202](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:202), [Plan:230](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:230).

   **Terminating a verified bundled CLI during uninstall is reasonable for an ordinary diagnostic**, but cannot be unconditional under the “never abandon scheduler calls” promise. The bundled CLI may be performing `uninstall`, which remains allowed and invokes scheduler stop/delete operations. Killing it can create exactly the outstanding-request case above. [Plan:222](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:222), [Plan:354](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:354), [cli.rs:996](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:996).

   **Change:** Establish a completion/ordering mechanism that survives hook termination, or keep the fence closed until a defined recovery boundary guarantees the request cannot land later. A durable coordinator is one possible design. Reconcile scheduler critical-section policy with potentially unbounded calls. Distinguish killable diagnostics from mutation-owning CLIs.

   W1 must establish a viable uninstall design under those conditions. Returning zero because Velopack proceeds regardless cannot substitute for completing cleanup.

4. **R4 — P1: The shared preflight needs roles and additional legacy coverage.**

   As written, it checks the registered CLI task on *every daemon startup*. A newly installed CLI daemon would encounter its own valid `AK820Pro-agent` registration and refuse. The CLI registers that task before starting the daemon today. [Plan:335](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:335), [cli.rs:826](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:826).

   Similarly, the preflight treats an owner held by anyone but “this daemon” as a finding. For a diagnostic, that includes the supported daemon owner that `--anyway` supposedly permits—but `--anyway` cannot bypass preflight. [Plan:326](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:326), [Plan:342](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:342).

   Coverage also omits already-running old `ak820.exe` diagnostics. They need neither an agent task nor an owner mutex; the existing clock command demonstrates that path. The lifecycle’s `current\` scan covers bundled processes, not old CLIs elsewhere. [cli.rs:203](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:203).

   Finally, [Plan:48](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:48) promises detection of running legacy participants, while [Plan:348](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:348) explicitly excludes an unrevised hand-started timekeeper. Calling it invisible does not reconcile that promise; the proposed PowerShell removal already relies on Python command-line identification.

   **Change:** Define caller-specific preflight rules: managed daemon, CLI daemon, app enable/recovery and diagnostic. Recognize a verified caller’s own registration; separate supported-owner policy from non-bypassable legacy hazards. Detect already-running old diagnostics and recognizable unrevised timekeepers, or explicitly narrow the guarantee consistently. Keep unidentifiable relevant processes as unknown/refusal.

5. **R5 — P2: Finish the signed-manifest schema and key-continuity contract.**

   The cryptographic binding is now adequate: authenticating the complete package digest binds non-executable contents too. However, the manifest description lists only executable members, while verification requires the package’s *entire member set* to equal the manifest—including its nuspec. Those descriptions cannot both be implemented literally. [Plan:410](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:410).

   **Change:** Define all archive members and normalized paths in the signed schema, with executable-specific signature checks as an additional property. Specify signing/verifying the exact manifest bytes and rejecting ambiguous JSON.

   The proposed private-key handling is sensible within the stated threat model: ignore-before-create, parse as data, environment rather than command line, and no staging/logging. Add a release check that the private key derives the intended committed public key and that the produced signature verifies. Missing keys must fail, not generate replacements implicitly. Document backup and deliberate key-transition recovery. [Plan:454](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:454), [Plan:561](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:561).

   Also make client-side **full-package-only selection** explicit and require the exact authenticated artifact to reach `Update.exe`, without re-selection or reconstruction from unauthenticated feed metadata. Preserve the selected version/hash and authenticated manifest through handoff.

6. **R6 — P2: Correct the firmware-script baseline and retain its remaining fixes explicitly.**

   `ed9a6d9` does add useful validation: staged binary hash, clean flag, pinned commit, flavour and token are checked. [release-firmware.sh:122](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:122).

   Three qualifications matter:

   - The plan says rows are appended **after upload**. They are written at lines 143–153, **before** release waiting and upload. A failed upload can therefore leave the tracked table modified. [release-firmware.sh:143](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:143).
   - Existing `(tag, flavour)` rows are skipped without comparing their token against the selected build. The proposed pre-tag/upload split must validate existing rows too. [release-firmware.sh:148](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:148).
   - Immutable publication fails open on a download-check error: any failed `gh release download` falls through to `--clobber`. A transient download failure is not proof that the asset is absent. [release-firmware.sh:167](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:167).

   **Change:** Correct “What exists”; implement the explicitly planned pre-tag preparation/read-only upload split; distinguish confirmed absence from query/download failure. Skip identical existing assets and upload new assets without replacement. The parent cleanliness check also currently excludes untracked files, unlike the Windows release requirement. [release-firmware.sh:56](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:56).

   These are remaining release implementation obligations, not a reason to reject the now-correct pre-tag design.

W1–W3 are substantially better, but their acceptance cases do not yet settle every deferred question.

| Spike | Assessment |
|---|---|
| **W1** | **Partly sufficient.** The new long-operation, late-call, weekly-apply, cross-user, old-CLI and failed-clock-handoff cases address the previous requests. Add recovery—not just refusal—from missing/malformed/inconsistent state; crash injection around updater creation/recording; completion after the scheduler caller dies; uninstall while a bundled CLI owns a scheduler mutation; and a revised Python startup racing a diagnostic, including parent death with a surviving child. Require a usable recovery outcome as well as absence of unsafe overlap. Specify the fallback if Velopack’s hook lifetime cannot support the required cleanup. |
| **W2** | **Substantially sufficient, with R5 additions.** The real-apply, relabelled-old-package, mixed-content, signer and metadata attacks now test the central trust requirement. Add wrong/missing signing key, the finalized complete-member schema, delta/reconstruction refusal, and feed changes or re-selection between authentication and apply. The same-user file-modification attack is explicitly outside scope; that is a coherent boundary. |
| **W3** | **Sufficient at plan level.** Together with release validation, it covers build directories, all three executables, resources, architecture/subsystem, static CRT, rebuild triggers and macOS isolation. Its results need not exist before beginning the spike. |

The blockers are R1–R4’s contracts and the corresponding W1 acceptance gaps, not the absence of completed spike results. Amend those before using revision 4 as the baseline for building, with W1–W3 first.

**NOT READY**
# Codex's fourth verify, of revision 5 (2026-12-07)

Verified `22a4b9d` (gpt-6-astra, xhigh, read-only; prompt
`review-prompt-windows-installer-verify4.txt`; the first attempt read
nothing, its sandbox refusing to start a shell, and was rerun): **NOT
READY**, the design kept ("the separate-copy architecture is worth
keeping"). Now resolved: R1, R6 (at plan level), V1. Revision 6 writes the
contracts asked for and makes the machine-only questions W1's pass
conditions; JD then moved to the spikes ("six rounds with codex is probably
fine by now unless you're thinking we still have serious unresolved
issues"), codex to review again with the spikes' data.

| # | Rating | Finding | Disposition |
|---|---|---|---|
| F1 | P1 | The CLI's install can't simply be parameterised: it copies `current_exe()` as `ak820.exe`, uses `\ak820pro`, retires Python, stops by the shared event, and its restore doesn't put back the old bytes or task | **Accepted:** one procedure with explicit sources, destination, data directory, task folder and name, stop method and migration policy; the app's On fences (task disabled), keeps the old copy and task definition, proves success by a fresh status, and puts both back on failure or shows Repair needed |
| F2 | P1 | A dead caller's scheduler request can land after a later operation succeeded; a live stuck controller | **Accepted as W1's to measure:** if a request can complete after its caller's death, a completion boundary (the operation's id in the task, checked stable) goes in before anything ships; Force ends a stuck controller of ours |
| F3 | P1 | Daemon self-cleanup can't finish an uninstall with no daemon; other app processes at uninstall | **Accepted:** the hook's order leaves least when cut short; leftovers without a daemon are inert, listed by `ak820 status` and removed by `ak820 uninstall --app-leftovers`; the window and update check closed by message, then handle |
| F4 | P1 | A missing `current\` may be an update, not an uninstall | **Accepted:** the presence fact is W1's to choose from what survives an apply (the candidate: Velopack's uninstall entry), checked twice, errors counting as present, rechecked under the lifecycle mutex; mixed versions after a failed refresh tested |
| F5 | P1 | Legacy checks only at On; a sleeping old timekeeper or old diagnostic already running; the process walk fails open | **Accepted:** clock-entry checks after taking the lock for every caller (an `ak820ctl`, a timekeeper by command line, an `ak820.exe` `clock` read); a fail-closed walk; the legacy boundary restated as "switch off and keep the task disabled" |
| F6 | P1 | PowerShell removal's split lock admits an install between drain and delete | **Accepted:** the whole removal under the lifecycle mutex |
| F7 | P2 | The manifest across the copy refresh; a client that skips the key's bridge release | **Accepted:** the proof written under the target version before the handoff, re-verified at On, a missing proof falling back to the signer with a visible note; dual signatures from the new key's arrival |
| F8 | P2 | Refusal outcomes; Python's clean boundary | **Accepted:** status 2 and the task's finite retries, shown as waiting; the timekeeper's non-zero exit; it waits `RESYNC_SETTLE` before its first child; W1 with Python as the next holder |
| F9 | P2 | The firmware script's two fixes | **Done** by Hutch in `6483520`, after the verified tree |

## Fourth verify, verbatim

Revision 5 removes two real hazards: Velopack no longer replaces the running daemon’s executable, and the common clock lock excludes supported diagnostics from both learners. **It still has P1 gaps in installation, recovery, and cleanup.** Those gaps do not require restoring the old `app.state` design, but observation alone does not resolve them.

This is plan-level verification: specified fixes count even before implementation. I read only repository files, wrote nothing, and treated the supplied Velopack/Blaze Viewer facts as given.

| Finding | Verdict | What remains |
|---|---|---|
| **R1 — Diagnostic/timekeeper overlap** | **Resolved** | All supported participants now claim the same nonwaiting reservation. The protected orphan check closes the surviving-child case. Retry and recovery acceptance details remain **F8** below. |
| **R2 — Unrecoverable state and updater ownership** | **Partly** | Removing the operation record and separating the daemon copy eliminate the original record-reclamation and updater-handoff problems. Repair still depends on an unsuitable rollback procedure and incomplete cleanup. **F1–F4.** |
| **R3 — Late scheduler mutations** | **Partly** | Whole-operation locking resolves the contradictory short-critical-section rule; diagnostic-only mode removes the bundled CLI’s mutation hazard. A dead caller’s outstanding scheduler request can still contradict a later operation. **F2–F3.** |
| **R4 — Preflight roles and legacy coverage** | **Partly** | Own-registration exceptions and removal of `--anyway` fix the role contradictions. Visible legacy checks remain confined to On, leaving other supported startup paths exposed. **F5.** |
| **R5 — Manifest and key contract** | **Partly** | Exact-byte signing, strict parsing, complete membership, full packages, key validation and exact-artifact handoff are adequate. Manifest retention across the new copy-refresh boundary and skipped key-transition releases need explicit treatment. **F7.** |
| **R6 — Firmware-script baseline** | **Resolved at plan level** | The description now matches `bc7d9df`: pre-tag preparation, comparison of existing rows, and upload without tracked writes. The two remaining script fixes are correctly acknowledged. **F9.** |
| **2 — Clock ownership** | **Partly** | Supported-client exclusion is resolved; the remaining legacy-start ordering is **F5**. |
| **3 — Lifecycle serialization** | **Partly** | Updating independently of the daemon is sound. Copy replacement, late mutations, and interrupted uninstall remain **F1–F4**. |
| **6 — Legacy removal and fencing** | **Partly** | The removal sequence and permission to migrate are correct, but its split lock scope admits another installer between draining and unregistering. **F6**, plus **F5**. |
| **V1 — Python’s incomplete participation** | **Resolved** | The single reservation excludes diagnostics throughout Python’s lifetime without making its C child acquire its parent’s lock. |
| **V3 — Handoff and lock order** | **Partly** | Durable updater ownership transfer is no longer needed for daemon-file safety. Outstanding scheduler work and controller/daemon dependencies remain. **F1–F4.** |
| **V4 — Deadlines and rollback** | **Partly** | The former deadline arithmetic is gone, but the extracted installer cannot deliver the promised restoration, and daemon cleanup does not replace a complete uninstall. **F1–F3.** |
| **V7 — PowerShell coordination** | **Partly** | The common clock reservation resolves cross-user supported clock overlap. Removal can still race a fresh installation between lifecycle critical sections. **F6.** |

The open findings, ranked:

1. **F1 — P1: Extracting `install` with a task name and directory is not enough to implement the app’s operation.**

   The relevant behaviors are concrete:

   - It copies `current_exe()` as **`ak820.exe`**. Called from the window executable, that would copy the window under the CLI’s name. It also derives `bin` beneath the directory used for shared logs and status, whereas the proposed layout separates those locations. [cli.rs:734](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:734), [cli.rs:746](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:746), [cli.rs:760](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:760)
   - Registration still selects the hard-coded `\ak820pro` folder. Parameterizing only the task name does not put the app’s task in the root folder. [task.rs:228](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:228)
   - It calls `retire_python`, which stops and deletes Python registrations. That is CLI takeover policy, conflicting with the app’s refusal policy. Its live-owner waits also require reconsideration when repairing an owned daemon without a task. [cli.rs:812](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:812), [cli.rs:884](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:884)
   - It stops the daemon only when the old registration exists, and its stop helper signals the shared event. The app needs verified-process stopping even when its registration is missing. [cli.rs:788](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:788), [cli.rs:986](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:986)
   - **Its restore closure does not restore the previous binary or registration.** It starts whatever is registered at that moment. After replacement, that can be the new executable; after registration, it can be the new task definition. Earlier stop/wait errors bypass restoration, and a missing fresh heartbeat merely prints a warning. [cli.rs:774](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:774), [cli.rs:793](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:793), [cli.rs:826](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:826), [cli.rs:843](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:843)

   **Change:** Specify a shared mechanism with explicit source files, destination, data directory, task folder/name, identity-aware stopping, and separate CLI/app migration policies. Define rollback using retained old bytes and task configuration, or explicitly choose a recoverable failed state instead of promising restoration. A start without verified fresh status must not count as success.

   Also define startup fencing during copy replacement. The current stop/wait sequence does not disable future launches; task restarts remain enabled. Holding lifecycle throughout On is workable **provided the daemon does not need that mutex to acknowledge shutdown or publish the startup status On is awaiting**. [task.rs:177](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:177), [cli.rs:961](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:961)

2. **F2 — P1: “Idempotent and starts from observation” does not order outstanding scheduler requests.**

   The separate copy removes the updater’s dependency on stopping the daemon. It does not remove this sequence:

   1. An old Off issues a task deletion and its caller dies.
   2. A new On observes the task, registers/starts the daemon, verifies status, and reports success.
   3. The old deletion completes afterward.

   The registration—the plan’s wanted-on state—has now disappeared. Conversely, a late registration after Off can resurrect wanted-on. No operation record is needed for either failure. The existing registration and deletion are synchronous service calls; their caller’s disappearance supplies no completion evidence. [task.rs:241](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:241), [task.rs:320](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:320)

   A later explicit Repair may help **after** outstanding work has settled. That is weaker than the plan’s claim that the next observing operation converges safely. [Plan:182](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:182)

   **Change:** Require W1 to establish a completion/ordering boundary before a conflicting operation can report success. If Windows cannot provide that boundary after caller death, use an independent coordinator or another explicitly justified recovery boundary. The plan need not prescribe a journal, but it must stop treating a snapshot as proof of quiescence. Define a usable cancellation/recovery action for a live controller stuck holding lifecycle, too; repeated “busy” is not that action.

3. **F3 — P1: Daemon self-cleanup cannot complete every interrupted uninstall.**

   Two ordinary counterexamples defeat the proposed fallback:

   - The app was never switched on: the update task exists, but there is no daemon to clean it up.
   - Off stops the daemon and deletes its task; the uninstall hook then dies before deleting the update task. No daemon remains, and no daemon task can start one.

   If the hook dies after stopping the daemon but before deleting its task, cleanup may wait for another logon rather than one hour. Therefore the claimed completion bound and “both tasks gone” outcome do not follow. [Plan:205](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:205), [Plan:218](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:218)

   The plan also explicitly terminates the bundled diagnostic but does not specify how a separately running window/update-check process is closed during uninstall. The singleton does not do that: hooks intentionally bypass it. [Plan:212](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:212), [Plan:228](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:228)

   **Change:** Provide cleanup that can finish when the daemon is absent and the package directory has disappeared. W1 must establish whether Velopack supplies enough guaranteed cleanup lifetime; otherwise specify an independent cleanup mechanism. Define shutdown of every owned app process, excluding the executing uninstaller/controller, and distinguish immediate uninstall completion from any explicitly accepted delayed cleanup.

   Making bundled `install` **and** `uninstall` refuse before mutations is a valid fix for the old “kill a mutating CLI” problem. Keep that change.

4. **F4 — P1: Missing `current\AK820 Agent.exe` is not yet proven to mean uninstall.**

   The daemon now survives package replacement, but its hourly check deletes both tasks when the main executable is absent. If `current` is temporarily unavailable during apply, an old daemon can mistake an update for removal. The restarted app then finds no app task and preserves “off,” losing the previous wanted-on state. Whether Velopack exposes that interval is precisely an unknown W1 must settle. [Plan:207](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:207), [Plan:221](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:221)

   Cleanup also needs serialization with reinstall and On. It must recheck absence after acquiring lifecycle, avoid treating an inspection error as absence, and remain able to service a controller’s stop request.

   **Change:** Identify an installation-presence fact that W1 proves survives an update, or otherwise distinguish package replacement from completed removal. Exercise cleanup precisely during apply and reinstall, including a suspended updater. An arbitrary longer delay would not establish the distinction.

   **Keeping the old daemon running meanwhile is otherwise a sound design.** Test failed refresh as an intentional mixed-version state: accurate version/liveness display, toleration of older status fields, and a working Repair path.

5. **F5 — P1: Caller-specific preflight fixes the self-refusal, but leaves a legacy-start ordering gap.**

   Only On checks a recognizable timekeeper command line and an external `ak820.exe`. Managed/CLI daemon startup and the new diagnostic omit those checks. A sleeping, unregistered old timekeeper can already be present when a supported participant starts; an old diagnostic can already be reading when a scheduled daemon starts. That ordering is not the stated exception of starting legacy software *beside an already-running agent*. [Plan:54](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:54), [Plan:299](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:299)

   The existing daemon checks the Python registration and `ak820ctl.exe`, while the diagnostic checks old task ownership. Neither detects the sleeping parent or old diagnostic. [daemon.rs:138](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/daemon.rs:138), [cli.rs:622](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/cli.rs:622)

   **Change:** Carry the visible legacy checks into supported clock-entry paths, with verified caller/installer exceptions. Alternatively narrow support explicitly to require disabling all relevant scheduled starts during legacy use; “switch off first” must describe that boundary accurately.

   Preserve fail-closed process inspection too. The current process helper treats unsuccessful `Process32FirstW`/`Process32NextW` calls as enumeration termination without distinguishing errors. Reusing it unchanged does not establish absence. [process.rs:28](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/process.rs:28)

6. **F6 — P1: PowerShell removal’s split critical section permits installation between drain and deletion.**

   The proposed sequence disables under lifecycle, releases lifecycle to stop processes, then reacquires it to unregister. Another installer can register and start fresh Python tasks after the old processes are gone but before the remover reacquires lifecycle. The remover can then delete the new registrations while their new processes remain alive. [Plan:314](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:314)

   **Change:** Either hold lifecycle through disable–stop–confirm–delete, consistent with revision 5’s whole-operation policy, or revalidate the exact registration/process generation after reacquisition and refuse to delete replacements. Test removal racing installation, not only two installations. The common clock lock prevents two supported clock owners here; it does not make the installation result correct.

7. **F7 — P2: Finish manifest continuity across copy refresh and key rotation.**

   The package authentication design is now adequate against the named network/feed attacks. First-install signature verification is also coherent with the stated threat model.

   Two continuity cases remain:

   - The authenticated manifest must survive apply **before** the restarted app refreshes the copy. “Kept beside the copy after an update” does not define the crash boundary, selection when copy A remains while app B is installed, or recovery when B’s proof is missing. [Plan:195](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:195), [Plan:380](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:380)
   - Adding K2 in a K1-signed bridge release helps clients that install that release. A client that skips it still knows only K1 and cannot authenticate a later manifest signed only by K2. Retaining the bridge package alone does not help if its discoverable manifest is no longer verifiable. [Plan:385](C:/Users/jdlien/code/ak820-pro/plans/WINDOWS-INSTALLER-PLAN.md:385)

   **Change:** Persist and identify authenticated proof for the target app version before handoff, with an explicit missing-proof recovery path. Define an old-key-verifiable bridge/discovery path or overlapping signatures for skipped releases. Add both cases to W2. No additional same-user attacker model is needed.

8. **F8 — P2: Specify contention outcomes and test every receiving clock participant.**

   A daemon retrying every minute while `ak820 clock` holds the reservation is **safe**: each attempt must exit before RTC traffic. Removing `--anyway` is consistent with that policy. However, refusal must produce the exit status that actually requests task retry, failed claimants/probes must promptly close handles, and the window must distinguish contention from successful startup. The retry policy is finite—999 retries—not an unlimited recovery guarantee. [task.rs:177](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/windows/task.rs:177)

   Starting `ClockLoop` unresolved is an appropriate small change. Both sync and status reads use its guarded `open`; failed opens preserve the flag, and successful resynchronization clears it. [agent.rs:936](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:936), [agent.rs:953](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:953), [agent.rs:1151](C:/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:1151)

   **Change:** Define refusal/retry behavior for both daemon and Python, including manual invocation. Extend W1’s late-reply case to **Python as the next owner**, and make explicit how its first child gets the required clean boundary. Python currently launches C directly, and C writes before its first read without resynchronization. [ak820-timekeeper.py:139](C:/Users/jdlien/code/ak820-pro/hostagent/ak820-timekeeper.py:139), [ak820ctl.c:73](C:/Users/jdlien/code/ak820-pro/time-util-ak820pro/ak820ctl.c:73)

9. **F9 — P2: Keep the acknowledged firmware publication fixes as release gates.**

   The pre-tag/upload split and existing-row comparison are implemented. [release-firmware.sh:155](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:155)

   The uploader still excludes untracked files from cleanliness checks, and a failed asset download still falls through to unconditional `--clobber`. [release-firmware.sh:65](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:65), [release-firmware.sh:190](C:/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:190)

   **Change:** Enforce the already-planned relevant-untracked-input check and confirmed-absence-versus-download-failure distinction; skip identical assets and upload absent assets without replacing existing bytes. This is outstanding implementation work, not a defect in the revised release ordering.

W1–W3’s acceptance coverage stands as follows:

| Spike | Assessment |
|---|---|
| **W1** | **Partly sufficient.** It now covers many important boundaries and correctly requires usable outcomes. Add late mutations arriving **after a subsequent operation succeeds**; failure after each copy/register/start step; restart during replacement; uninstall when never enabled and after the daemon has already stopped; cleanup during update/reinstall; window/update-check shutdown; PowerShell removal racing installation; diagnostic-held reservation across daemon retries; and late-reply handoff to Python. The current daemon-cleanup fallback cannot satisfy all these cases. |
| **W2** | **Substantially sufficient for authentication.** The real-apply attack cases settle the principal trust unknowns. Add retained-manifest crash/recovery and skipped key-transition releases. Preserve the exact-file handoff requirement and the prohibition on unauthenticated replacement execution. |
| **W3** | **Sufficient at plan level.** Together with release validation, it covers the three PEs, build directories, resources, static CRT, rebuild triggers and macOS isolation. No completed result is required before starting it. |

The blockers are the missing P1 contracts and corresponding W1 outcomes, **not the absence of completed spikes**. The separate-copy architecture is worth keeping; amend those contracts before using revision 5 as the implementation baseline, with W1–W3 first.

**NOT READY**