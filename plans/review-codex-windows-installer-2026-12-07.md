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