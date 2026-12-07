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