# Codex review: firmware updates from AK820 Agent (2026-12-08)

The plan: [`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md). Reviewer: codex
(gpt-6.2-astra, xhigh, read-only), on revision 1. Verdict: NOT READY.

## The review

## Must-fix

1. **Make the flash survive an agent restart.** The agent is the right coordinator, but the plan guarantees only that the app may quit. There is already a path that can kill a healthy updater. If a long operation stops status writes, the app considers the agent stale after 60 seconds and can unregister and register it again. A version mismatch calls `launchctl kickstart -k`. `KeepAlive` starts a new process with none of the old process’s in-memory state. Before erase, persist the target, verified image, backup set and phase. Give the flasher an independently owned lifetime and lock, and record its result in a per-update log. On restart, the agent must recognize an active writer, a board awaiting recovery, or a verified board needing only restore. Defer app repair, restart, switch-off and Sparkle installation during the operation. Test the actual launchd job. The shell’s `nohup` protects against a lost terminal and establishes no guarantee about launchd teardown. [Plan:49](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:49) · [flash.sh:270](/Users/jdlien/code/ak820-pro/flash.sh:270) · [agent plist:22](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/packaging/com.jdlien.ak820pro.app.agent.plist:22) · [Status.swift:25](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Status.swift:25) · [Model.swift:53](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:53) · [Model.swift:107](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:107) · [Model.swift:164](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:164) · [stop.rs:8](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/stop.rs:8)

2. **Make requests claimable exactly once and serialize board access.** A single replaceable `firmware-request.json` lets a second click overwrite the first request, a stale request run after login, or Cancel race bootloader arrival. Give each request an ID, expected source board/build, expiry and durable acknowledgement. Publish and claim it atomically, return busy for a distinct concurrent request, and make retries return the recorded result. The agent must arbitrate Cancel before authorizing erase. The CLI needs the same lock or request path. The Mac transport opens **per interaction**, with non-seizing IOKit options. A hidapi peer can seize it, and two non-seizing clients can receive each other’s replies. Finish outstanding work, suspend clock, media, health and wireless fallback traffic, reject contention, and resume the single clock owner after restore. [Plan:35](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:35) · [device.rs:8](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/device.rs:8) · [device.rs:396](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/device.rs:396) · [agent.rs:306](/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:306) · [agent.rs:520](/Users/jdlien/code/ak820-pro/ak820-agent/src/agent.rs:520) · [cli.rs:350](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/cli.rs:350)

3. **Bind backup, erase and restore to the same physical keyboard.** The plan gets passive discovery right. The Mac must match VID and PID on the same IOUSB node, and Windows can query its device tree without opening HID devices. The hole comes *after* detection. `7140` identifies the Sonix 29x family, and the bundled Mac helper opens the first matching VID/PID. A second board already in its bootloader can be erased while the intended keyboard is still running. Carry the USB port/location through `8009 → 7140 → 8009`, reject ambiguous or unexpected transitions, and make the helper open that selected device. Checking the count and then launching a first-match helper leaves a race. On return, open a fresh raw-HID handle and require the **expected manifest token before the first restore write**. The plan currently reads the token after restore. [Plan:74](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:74) · [Plan:90](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:90) · [flash.sh:63](/Users/jdlien/code/ak820-pro/flash.sh:63) · [discovery.rs:37](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/discovery.rs:37) · [discovery.rs:102](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/discovery.rs:102) · [Sonix device table:66](/Users/jdlien/code/ak820-pro/SonixFlasherC/README.md:66) · [hid_wrappers.c:28](/Users/jdlien/code/ak820-pro/SonixFlasherC/hid_wrappers.c:28)

4. **Make F-A mandatory and verify the exact file the helper will open.** The existing release manifest already binds tag, flavour, filename, token and SHA-256. Sign its exact bytes, pin a firmware verification key usable on both hosts, and reject missing signatures, mismatched rows, downgrades and unavailable flavours. The release script explicitly permits a release without fpb. Specify how existing unsigned releases become eligible. Sparkle currently signs the **DMG** with a Mac Keychain key, and the Windows signer parses its own package-manifest schema. Neither authenticates firmware today. Stage a private, durable, per-update image and check its signed digest, board format and length before starting the helper. On this chip the C program **erases before opening and size-checking the file** and can pad a misaligned file. A vanished or truncated download can therefore leave the board erased. Require the current invocation’s checksum success, exit result and expected QMK return. The helper ignores its reboot call’s result. [Plan:57](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:57) · [release-firmware.sh:82](/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:82) · [release-firmware.sh:139](/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:139) · [release-macos.sh:130](/Users/jdlien/code/ak820-pro/scripts/release-macos.sh:130) · [Windows signer:88](/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/bin/ak820-release-tool.rs:88) · [sonixflasher.c:838](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:838) · [sonixflasher.c:1048](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:1048)

5. **Define a recoverable backup set and the partial-restore outcomes.** Keep one complete, validated set per transaction, with source identity, time and component results. Publish it only after all required files are durable. A failed dump must preserve the previous set and prevent erase. A restart after erase must never back up factory defaults over the owner’s snapshot. The shell explicitly handles an already-bootloader board, shows the age of an existing backup and refuses when the keymap is missing. The app needs both a matching interrupted-update recovery path and a safe exit for an unrelated bootloader session. Before erase an intact board can return to QMK for a fresh backup by a cold power-off. After an interrupted erase it may need the verified image reflashed. [Plan:64](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:64) · [flash.sh:125](/Users/jdlien/code/ak820-pro/flash.sh:125) · [flash.sh:179](/Users/jdlien/code/ak820-pro/flash.sh:179) · [hardware.md:55](/Users/jdlien/code/ak820-pro/docs/hardware.md:55)

   Make the restore rules explicit enough to test. A correlated `HC_PROFILES` unsupported response permits the legacy lighting path. A timeout is fatal during backup. An unsupported *geometry subcommand* can still mean a valid four-slot profile board. `fits` currently counts against seven and checks occupied-record CRCs only later, during restore. Validate records and target geometry before erase. On return, settle and retry, read back keymap and encoders, and continue on oversized macros with a visible warning. Stage profile pages, apply/flush/read back live settings, then commit with the saved Win/Mac side and verify. Exit 4 means live settings landed but profiles did not, so preserve the profile file and suppress the second RGB restore. A genuinely failed live restore gets the separate lighting fallback. Show partial results and offer restore-only retry in the app. [ak820profiles.py:152](/Users/jdlien/code/ak820-pro/hostagent/ak820profiles.py:152) · [ak820profiles.py:682](/Users/jdlien/code/ak820-pro/hostagent/ak820profiles.py:682) · [ak820profiles.py:619](/Users/jdlien/code/ak820-pro/hostagent/ak820profiles.py:619) · [ak820keymap.py:248](/Users/jdlien/code/ak820-pro/hostagent/ak820keymap.py:248) · [flash.sh:285](/Users/jdlien/code/ak820-pro/flash.sh:285) · [flash.sh:308](/Users/jdlien/code/ak820-pro/flash.sh:308)

6. **Correct the power and data-preservation claims.** The reserve predicate is **on battery and RGB cut latched**. A USB data connection can exist on battery, and the later `reserve` stage can still be zero after the cut. Read fresh power evidence before handoff and define a refusal or verified external-power recovery path for unreadable telemetry. The shell silently tolerates a failed power query. The battery log is also present in release builds. `flash.sh` makes its dump fatal independently of the settings backups because a reset destroys it. Preserve it for parity, or explicitly disclose the loss before consent. “Loses nothing” also overstates what either procedure can restore for the BT slot, battery estimate and RTC trim. [Plan:18](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:18) · [flash.sh:219](/Users/jdlien/code/ak820-pro/flash.sh:219) · [battery.md:770](/Users/jdlien/code/ak820-pro/docs/battery.md:770) · [battery.c:1415](/Users/jdlien/code/ak820-pro/qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/battery.c:1415) · [CLAUDE.md:821](/Users/jdlien/code/ak820-pro/CLAUDE.md:821)

7. **Give each phase an observable failure condition.**

   | Phase | Gate needed |
   |---|---|
   | **F1** | Cross-restoring with Python is valuable. Compare decoded payloads or freeze the clock because both dump formats stamp `saved`. Use non-default layers, knob mappings, macros and both profile sides. Inject a corrupt record, eight occupied profiles, a failed backup, reserve and bad signature. Require zero bootloader or erase calls and an intact previous set. [Plan:115](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:115) · [ak820keymap.py:215](/Users/jdlien/code/ak820-pro/hostagent/ak820keymap.py:215) · [ak820profiles.py:575](/Users/jdlien/code/ak820-pro/hostagent/ak820profiles.py:575) |
   | **F2** | Manual and dev entry can genuinely fail. Quitting the app during a CLI-driven flash exercises no ownership boundary. Kill the coordinator while a test flasher is active, fail verification, delay QMK, substitute a second device and interrupt restore. Require one writer, no restore after failed verification, and recovery from the original backup. Verify non-default settings from the board after a cold restart. [Plan:119](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:119) |
   | **F3** | “JD updates white” catches a broken happy path. Add a signed, installed app under SMAppService. Exercise quit/reopen, duplicate requests, Cancel at handoff, stale repair and Sparkle replacement. Reopened UI must identify the same transaction and report its verified or partial result. [Plan:125](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:125) · [Model.swift:60](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:60) |
   | **F4** | There is no acceptance gate. Require a clean standard-user Windows install, native HID bootloader access, evidence that discovery and the helper open only the target, foreign-reply rejection, and the same interrupted-update and readback checks. [Plan:127](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:127) · [hardware.md:221](/Users/jdlien/code/ak820-pro/docs/hardware.md:221) · [ak820keymap.py:62](/Users/jdlien/code/ak820-pro/hostagent/ak820keymap.py:62) |

## Should-fix

- **Choose F-B(a) first, with packaging and source delivery as release gates.** Tahoe can expose `7140` in IOUSB with no IOHID service. The pinned fork with `USE_LIBUSB=1` claims interface 0 and sends USB class control transfers. A Rust implementation could also use libusb. Direct IOUSBHost code is optional. A replacement would need to reproduce the checked response lengths, command/ACK matching, erase verification, final-word check and checksum. The local arm64 flasher links `/opt/homebrew/opt/libusb/lib/libusb-1.0.0.dylib`. Bundle and sign the dependency and helper, then run the notarized app on a Mac without Homebrew. For the downloadable DMG, publish the exact corresponding source and build scripts with the binary or clear adjacent directions under GPLv3 §6(d). The written-offer route in §6(b) concerns physical products. A separate executable supports an aggregation argument, but §5 also requires independent works. [deps.lock:33](/Users/jdlien/code/ak820-pro/deps.lock:33) · [Makefile:24](/Users/jdlien/code/ak820-pro/SonixFlasherC/Makefile:24) · [hid_wrappers.c:32](/Users/jdlien/code/ak820-pro/SonixFlasherC/hid_wrappers.c:32) · [sonixflasher.c:426](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:426) · [sonixflasher.c:693](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:693) · [app signing:52](/Users/jdlien/code/ak820-pro/scripts/build-macos-app.sh:52) · [GPLv3 §5](/Users/jdlien/code/ak820-pro/SonixFlasherC/LICENSE:235) · [GPLv3 §6](/Users/jdlien/code/ak820-pro/SonixFlasherC/LICENSE:257)
- **Specify how an older app discovers a newer eligible firmware.** The bundled table ends at the app’s release, Swift currently discards flavour, and v0.1.x predates tokens. An unknown token can also belong to newer released firmware. Use fresh USB identification, authenticated target metadata and explicit panel selection where necessary. Refuse incompatible external-asset requirements while provisioning remains out of scope. Define the first updater-capable app’s installation path and defer the Sparkle cycle while the owner completes firmware entry. A background check currently terminates the app when its cycle ends. [firmware-releases.json:2](/Users/jdlien/code/ak820-pro/ak820-agent/firmware-releases.json:2) · [Model.swift:20](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:20) · [Updates.swift:36](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Updates.swift:36) · [Updates.swift:69](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Updates.swift:69) · [fonts-assets.md:11](/Users/jdlien/code/ak820-pro/docs/fonts-assets.md:11)
- **Give instructions for the firmware currently on the keyboard.** `Diagnostics › Bootloader` is the newer menu. Earlier versions put Bootloader at the top level. Preserve the bounded `BUSY` retry for recent input or undelivered Bluetooth key releases, the manual `Fn+Esc` path and the ten-minute timeout. A silent jump request still requires positive detection of the selected bootloader. [Plan:70](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:70) · [MUSIC-DISPLAY-PLAN.md:101](/Users/jdlien/code/ak820-pro/plans/MUSIC-DISPLAY-PLAN.md:101) · [ak820bootloader.py:39](/Users/jdlien/code/ak820-pro/hostagent/ak820bootloader.py:39) · [flash.sh:257](/Users/jdlien/code/ak820-pro/flash.sh:257)

## Note

An interrupted program operation can leave the application erased and the keyboard dark. The ROM bootloader survives, so the board can be reflashed once power and device identity are established. The owner’s settings have a different recovery limit. Once EEPROM is erased, their recovery depends on the pre-flash snapshot. That makes proving the backup set readable and keeping it through every retry as important as verifying the firmware checksum. This was a read-only repository review. [flash.sh:224](/Users/jdlien/code/ak820-pro/flash.sh:224) · [hardware.md:41](/Users/jdlien/code/ak820-pro/docs/hardware.md:41) · [CLAUDE.md:821](/Users/jdlien/code/ak820-pro/CLAUDE.md:821)

**NOT READY**
## Dispositions (revision 2)

1. **Surviving an agent restart: taken.** A journal per transaction, written
   at each phase; the flasher in its own session, with its lock, log and exit
   status; a restarted agent resumes from the journal, never backing up after
   the erase begins; the app holds repair, restart, switch-off and Sparkle
   during a transaction; F2 kills the agent's job mid-flash.
2. **One request, one board user: taken.** Requests with IDs, expiry, the
   source board, claimed by rename, results recorded, `busy` for a second;
   Cancel honoured only before the erase is authorized; the agent's other
   traffic and the CLI held off through the clock owner lock.
3. **The same keyboard: taken.** The USB location from the backup to the
   bootloader and back; two devices of either ID refused; `--location` in our
   fork of the flasher; the token checked before the first restore write.
4. **The signature mandatory: taken (JD decided it).** The manifest's exact
   bytes signed with the Sparkle key; verified by the apps with the key they
   embed; the staged image's SHA-256 checked by the agent right before the
   flash; downgrades, missing flavours and asset changes refused; the fork
   opens and checks the image before the erase; success needs the checksum
   line, the exit status and QMK back with the token. v0.6.0's manifest can
   be signed after the fact.
5. **The backup set and the restore rules: taken.** One set per transaction,
   published only when complete and read back, the previous kept on failure,
   validated (CRCs, `fits`) before the erase; the restore's order and its
   partial outcomes spelled out, with Restore Again; a bootloader found with
   no transaction has its own path.
6. **Power and what's kept: taken.** Fresh power evidence, unreadable power
   refused unless on the cable position; what a flash can't keep said before
   the start (the BT slot, the saved battery level, the clock's learned rate,
   the battery log, which the app doesn't keep).
7. **Gates that can fail: taken,** as the table asked, per phase.

**Should-fix:** F-B(a) with the libusb bundle and the source as release
gates, taken; the feed (the latest release's signed manifest) for an older
app, taken; the bootloader instruction per firmware version and the BUSY
retry, taken.

## Verify 1 (on revision 2)

## Must-fix

- **M1 — Restart recovery is incomplete.** The helper can verify, reboot into `8009`, and exit before the agent records `flashed`. The journal then says `flashing`, but its only writer-gone rule expects `7140`. Persist the backup and erase authorization before handoff. On restart, reconcile the writer lock, this attempt’s durable checksum and exit result, and the device at the recorded port. Restore a verified target already in QMK. Hold on missing or conflicting evidence. Also handle a pre-erase cancellation that leaves the board in ROM. [Plan:64](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:64) · [sonixflasher.c:1058](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:1058)
- **M1 — `setsid()` does not establish survival under launchd.** It changes the POSIX session and process group. The repository supplies no survival test for either `kickstart -k` or SMAppService unregister/bootout. Bootout also removes the coordinator until registration resumes. Gate both operations on the installed job with a harmless writer, identify the *same* writer through completion, then verify restore after restart or re-registration. Use a separately managed writer if either teardown kills it. [Plan:72](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:72) · [Model.swift:100](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:100) · [Model.swift:164](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Model.swift:164)
- **M2 — Rename claims one directory entry.** A repeated ID can replace a prior claim on macOS, distinct IDs can both be claimed, and a crash can strand a claim before its journal exists. Require exclusive creation per ID, recovery of claimed requests, and one board-wide writer lock. Serialize Cancel with durable erase authorization and acknowledge which won. Drain outstanding I/O and gate every board CLI entry point. Mac `info` opens directly, and non-seizing clients receive each other’s reports. [Plan:94](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:94) · [cli.rs:113](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/cli.rs:113) · [device.rs:16](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/device.rs:16)
- **M3/M5 — The normal identity chain is resolved. The unclaimed-bootloader path bypasses it.** Location-bound open and a fresh target token protect the normal restore. A lone `7140` identifies a Sonix family and supplies no source token, panel, asset CRC or backup provenance. The window offers erase even without a backup. Default to cold exit for identification and backup. Reserve interrupted-flash recovery for a matching transaction. [Plan:171](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:171) · [Plan:247](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:247) · [sonixflasher.c:118](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:118) · [flash.sh:125](/Users/jdlien/code/ak820-pro/flash.sh:125)
- **M4 — Authenticate the bytes actually programmed.** The agent must verify the manifest signature and selected row itself, including on resume. Its pathname hash followed by the helper’s size check still permits a same-size replacement. Have the helper hash a private buffer against the authenticated digest, reject invalid size or alignment, and program that buffer. The C code reopens the path and can pad it. [Plan:135](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:135) · [sonixflasher.c:628](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:628) · [sonixflasher.c:839](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:839)
- **M4 — The release contract needs a compatible schema and signer.** v0.6.0’s JSON omits image length and asset CRC. The CRC is in `FIRMWARE.txt`, and the uploader rejects changed published bytes. Backfill under a new signed filename or start eligibility later. Sign the final staged bytes in JD’s Mac Terminal after `--prepare`, using `sign_update -p --account ak820-agent`, and verify before upload. Pin the Sparkle public key in the agent on both platforms. Windows currently trusts a different key and signature format. [release-firmware.sh:118](/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:118) · [manifest fields:151](/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:151) · [immutability check:202](/Users/jdlien/code/ak820-pro/scripts/release-firmware.sh:202) · [release-macos.sh:131](/Users/jdlien/code/ak820-pro/scripts/release-macos.sh:131) · [Windows keys:25](/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/update.rs:25) · [signature parser:168](/Users/jdlien/code/ak820-pro/ak820-agent/windows-app/src/manifest.rs:168)
- **M5/M6 — Correct restore order and power admission.** Stage profile pages, apply/flush/read back live settings, then commit the saved side. Revision 2 reverses the first two operations. Keep the partial-result rules and disclose oversized macros before consent. The battery-log loss is now disclosed. For power, an unknown level cannot be compared to a threshold, and a failed telemetry read cannot establish slider position from that reply. Require fresh positive power evidence at bootloader handoff, accounting for the ten-minute manual wait. Refuse unresolved supply and battery-with-cut. [Plan:165](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:165) · [Plan:218](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:218) · [ak820profiles.py:628](/Users/jdlien/code/ak820-pro/hostagent/ak820profiles.py:628) · [ak820battery.py:195](/Users/jdlien/code/ak820-pro/hostagent/ak820battery.py:195) · [flash.sh:224](/Users/jdlien/code/ak820-pro/flash.sh:224)

## Should-fix

- **S1 resolved. S2 partial. S3 needs one wording correction.** Bundling, signed libusb, the clean-Mac check and corresponding-source delivery are specified. The latest signed manifest enables discovery, but choosing a panel cannot establish whether an unknown source would be downgraded. Define historical lookup or refusal, and document how a v0.6.0 user reaches the first updater-capable app through **Show the Update**. The bounded BUSY retry and `Fn+Esc` are correct. For v0.2–v0.5, Bootloader is on **page two of the top-level menu**. [Plan:200](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:200) · [Plan:106](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:106) · [Updates.swift:45](/Users/jdlien/code/ak820-pro/ak820-agent/macos-app/Sources/AK820Agent/Updates.swift:45) · [ak820bootloader.py:64](/Users/jdlien/code/ak820-pro/hostagent/ak820bootloader.py:64) · [menu evidence:62](/Users/jdlien/code/ak820-pro/plans/SETTINGS-PROFILES-PLAN.md:62)

## Note

**M7 — All four gates can fail, but several can pass without proving their claim.** F1’s cross-restore is observable. Its zero-erase check needs an instrumented handoff reachable by a valid control. F2 needs both teardown cases above, exactly one writer, and a crash after QMK returns. F3 needs counted outcomes for duplicate ID and Cancel, including zero erases when Cancel wins. F4 has observable clean-install, device-selection and foreign-reply checks. Specify a Windows coordinator termination and restart for its interruption test. This was a read-only review. No job or keyboard was exercised. [Phase gates:259](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:259)

**NOT READY**
### Dispositions (revision 3)

- **M1, restart recovery: taken.** An `authorized` phase written before the
  writer starts (the backup set published, power admitted, Cancel
  arbitrated); the writer's own evidence (`writer.json`, `writer-result.json`);
  a restart that reconciles the writer, its evidence and the device at the
  location, restores a verified target found on QMK, reflashes only a
  verified image onto the bootloader at the location, and holds on anything
  else; a cancelled transaction's bootloader left by `--reboot-only`.
- **M1, `setsid`: taken.** Survival is spike S1, on the installed app, under
  both `kickstart -k` and SMAppService's unregister and register, with the
  same writer identified through completion; a separately managed launchd
  job if either kills it.
- **M2, the claim: taken.** An exclusive `mkdir` per ID as the claim; a
  board-wide writer lock held by every entry point that opens the board (the
  agent's traffic and every board CLI command); a claimed request with no
  complete journal recovered as cancelled; Cancel and the erase decided in
  one step under the lock, with the result naming which won; the agent's
  outstanding exchange finished and the queue drained before it holds the
  lock.
- **M3/M5, the unclaimed bootloader: taken.** It isn't flashed; it's taken
  out (`--reboot-only`, or the cold power-off) and then updated as normal,
  with its own backup. Only a matching interrupted transaction flashes a
  board found in the bootloader.
- **M4, the programmed bytes: taken.** The agent verifies the signature and
  the row itself, at the claim and at every resume (`ed25519-dalek` and
  `sha2`, the Windows app's crates, pinned; proposed to JD as the agent's
  first macOS dependencies); the fork reads the image into memory, rejects a
  bad size or alignment, checks its SHA-256 and length, and programs that
  buffer without reopening the file.
- **M4, the release contract: taken.** A new signed schema,
  `firmware-release.json` (lengths, the assets' CRC, and the history of every
  released token), beside the manifest the script never rewrites; signed in
  JD's Terminal after `--prepare` with `sign_update -p --account
  ak820-agent`, verified before upload; the Sparkle public key pinned in the
  agent on both platforms. v0.6.0 can be backfilled under the new name.
- **M5/M6, the restore order and power: taken.** The pages staged, the live
  settings applied, flushed and read back, then the commit with the side, as
  `ak820profiles.py` does; the oversized macros said before the start; power
  admitted only on fresh positive evidence (on USB, or battery with a known
  level and no cut), read before the jump and every minute through the
  manual wait, the newest under a minute old when the bootloader appears.
- **S2: taken.** The feed's history resolves every released token; an
  unknown one is a dev or unreleased build, confirmed by the owner; the
  route to the first updater app through `minimumFirmware` and **Show the
  Update**. **S3: fixed,** Bootloader at the top of the second page for
  v0.2.0 to v0.5.0.
- **M7, the gates: taken.** F1's handoff an instrumented fake flasher with a
  valid control and counted zero invocations; S1 before F2; F2's teardown
  cases with exactly one writer and a crash after QMK returns; F3's counted
  duplicate and Cancel outcomes; F4's coordinator terminated and restarted.

## Verify 2 (on revision 3)

### Must-fix (before F1)

None. F1 can start with the instrumented fake flasher. Its valid control must reach the handoff exactly once, so a zero-call failure test can actually detect a broken guard. [Plan:329](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:329) · [Plan:336](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:336)

### Before F2

- **M1/M2 remain partial.** Put `awaiting-bootloader` before `authorized`. Checking a Cancel file and then writing the journal leaves a race with the app. Give Cancel and authorization one atomic decision and test it in F1. Every board client must hold the lock throughout its I/O. The Mac transport opens per interaction and permits other non-seizing clients. [Plan:62](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:62) · [Plan:75](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:75) · [Plan:134](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:134) · [device.rs:16](/Users/jdlien/code/ak820-pro/ak820-agent/src/platform/macos/device.rs:16)
- **M1/M6 recovery.** A bootloader with missing writer evidence matches both “flash again” and “hold.” Make hold win. Bind durable results to each attempt, prove the previous writer has stopped before retry, and re-establish safe power after an interruption. Restore only on checksum success, exit zero and the expected token at the recorded port. Pass both installed-job teardown tests first. [Plan:81](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:81) · [Plan:95](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:95) · [Plan:105](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:105) · [Plan:220](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:220) · [Plan:273](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:273)
- **S2 remains partial.** Signed history and the app-upgrade route are specified. History rows omit the source asset CRC, and an unknown token plus panel confirmation cannot establish asset compatibility. Supply signed historical CRCs or check the installed assets against the target. Refuse when compatibility is unknown. [Plan:145](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:145) · [Plan:157](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:157) · [Plan:167](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:167)
- **M3/M5 close the unclaimed erase path.** One residual issue is automatic `--reboot-only` on an unidentified `7140`. That PID identifies a Sonix family. Use the documented manual cold exit for an unclaimed device. [Plan:257](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:257) · [sonixflasher.c:118](/Users/jdlien/code/ak820-pro/SonixFlasherC/sonixflasher.c:118) · [hardware.md:55](/Users/jdlien/code/ak820-pro/docs/hardware.md:55)

### Note

**M4, M5’s restore order, M6’s initial power check, M7 and S3 are resolved in the plan.** The phase gates specify observable outcomes. This review assessed their design only. [Plan:183](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:183) · [Plan:220](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:220) · [Plan:248](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:248) · [Plan:285](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:285) · [Plan:345](/Users/jdlien/code/ak820-pro/plans/FIRMWARE-UPDATE-PLAN.md:345)

**READY FOR F1**
### Dispositions

READY FOR F1. The "Before F2" items are in the plan's "Settled before F2"
section: Cancel and authorization one exclusive-create decision (tested in
F1), `awaiting-bootloader` before `authorized`, the lock held through every
client's I/O; hold over reflash without the current attempt's evidence,
per-attempt evidence, the previous writer proven stopped, power admitted
again, a restore only on all three proofs; the assets' CRC in the signed
history, unknown compatibility refused; the unclaimed bootloader given the
manual cold exit only.
