# Firmware updates from AK820 Agent (2026-12-08)

**F1 BUILT 12-08, codex READY on code** after a review and seven verifies
([`review-codex-firmware-f1-2026-12-08.md`](review-codex-firmware-f1-2026-12-08.md);
`ak820-agent/src/firmware/`: `keymap`, `lighting`, `profiles` with its parity
corpus, `backup`, `feed`, `txn`, `pipeline`; `ak820 firmware
backup|restore|show|import` on the Mac): its fake-flasher gate passes, and
**the cross-restore with the Python tools on white passed 12-08**
([`history/firmware-f1-crossrestore-20261208/`](../history/firmware-f1-crossrestore-20261208/README.md)).
Not covered: a Windows-side profile (white had none). One finding, the same in
both tools and fixed in both: a restore kept the board's macros when the
backup had none. **S1 part one passed 12-08** (launchd: a `setsid` writer
outlives `kickstart -k` and `bootout`, one in the job's process group dies;
[`history/firmware-s1-launchd-20261208/`](../history/firmware-s1-launchd-20261208/README.md));
part two, on the installed app, runs the fork's harmless `--test-writer`
(it opens nothing) through two teardowns, before any real flash's teardown;
it waits for an app build with F2's code. **The flasher's fork** is
`jdlien/SonixFlasherC`'s `ak820pro` branch (pinned in `deps.lock`,
`ak820pro.10`), with `--location`, `--registry-id`, `--sha256`/`--length`,
`--reboot-only`, `--evidence`, `--not-after`, and the tests'
`--test-writer` and `--test-flip-byte`.
**F2 BUILT 12-08; PASSED ON WHITE 12-09, from the CLI and the agent**
([`history/firmware-f2-white-20261209/`](../history/firmware-f2-white-20261209/README.md)):
a dev build through its jump (18 s end to end), a forced checksum failure
flashed again from the verified image, a replaced image and a short one
refused before the erase, a Cancel in update mode sent back unerased, a
killed restore resumed by `retry`; and through the installed agent, its job
torn down mid-programming by `kickstart -k` and by the app's unregister and
register (the replacement saw the writer run on, programming went on after
it, one attempt, the replacement restored), and restarted with QMK back
before the restore (resumed at `flashed`). Each read back identical after a
restart. One finding (`retry`'s wording after recovery finished the update)
fixed. **S1 part two passed 12-09 on the installed app**
([`history/firmware-s1-part2-20261209/`](../history/firmware-s1-part2-20261209/README.md)).
Owed: a release build through `Fn`+`Esc` (JD at the board); QMK late to
return and a second keyboard in update mode (not arranged); F3 through the
window, which needs a signed feed on the latest release (v0.6.0's own feed
on v0.6.0 would serve: v0.6.0's app has no updater). Codex's review stopped
after seventeen verifies, every finding taken. The app offers an update only
with `defaults write com.jdlien.ak820pro.app FirmwareUpdatesEnabled -bool
YES` (off by default) until F3 passes.
([`review-codex-firmware-f2-2026-12-08.md`](review-codex-firmware-f2-2026-12-08.md)):
`firmware/evidence`, `finish`, `restore`; the Mac's `fw_hw` (registry
counts, power, the jump, the flasher under `setsid`, liveness by PID and
start time) and `fw_agent` (the request inbox, the worker thread, recovery
at the agent's start); `ak820 firmware update|status|cancel|check-feed`. On
white, a feed signed with another key and an image that isn't the feed's
each refused at `verified`.
**F3 begun 12-08:** the app's Firmware row and sheet, the bundled flasher
(built for macOS 15 with Homebrew's static libusb; libusb's own source
release beside the DMG is owed), the hands-off rules, and the signed feed in
`release-firmware.sh`. Not yet reviewed or run end to end.
**The plan:** revision 3 (after codex's review and its verify,
[`review-codex-firmware-update-plan-2026-12-08.md`](review-codex-firmware-update-plan-2026-12-08.md)).
The goal: the owner of a keyboard on an older release updates its firmware
from the app, without a clone, a terminal or `flash.sh`. Mac first; Windows
on the same core, in Warren's app, after.

Why now: v0.6.0's update guard says "this update needs keyboard firmware
v0.6.0", and then the only way to get it is `flash.sh` from a clone.

**Decided (JD, 12-08):** the firmware is signed (F-A); `sonixflasher` is
bundled, not rewritten (F-B), the repository being GPLv3 since `dbf4982`.
**Proposed here:** the agent verifies the signature itself, with
`ed25519-dalek` and `sha2`, the crates the Windows app already pins: the
agent's first dependencies on macOS.

## What `flash.sh` does, which is the spec

1. **Backups, while QMK runs, each fatal on failure:** the VIA keymap with
   the encoders and the macros (`ak820keymap.py`); the lighting
   (`ak820lighting.py`); the settings profiles and the live settings
   (`ak820profiles.py`, `HC_PROFILES`), with `fits` refusing a backup of more
   profiles than the new firmware keeps. A board already in the bootloader
   falls back to the last backup, with its age shown, and a missing keymap
   backup refuses.
2. **The battery log** (RAM, erased by a flash): dumped, fatal.
3. **Power:** refuses on battery once the RGB cut has fired (a pack that dies
   mid-write leaves the board erased; the ROM bootloader survives).
4. **The bootloader:** a dev build jumps on request (`HC_BOOTLOADER`,
   `ak820bootloader.py`, with a bounded retry while the board answers BUSY: a
   key in the last 2 s, or Bluetooth key releases not yet delivered); a
   release build answers "unhandled" and the owner presses `Fn`+`Esc`.
5. **The flash:** `sonixflasher --vidpid 0c45/7140`, detached, and refused
   unless it prints "Flash Verification Checksum: OK".
6. **Back to QMK:** waits for `0C45:8009`, then restores the keymap (retried;
   exit 3, the macros didn't fit, a warning), then the profiles and the live
   settings (the live record the one RGB restore; the lighting's own only
   where there is none or it failed), with older-firmware fallbacks; the
   agent syncs the clock when the board re-enumerates.

## What an update can't keep

Said before the owner starts, as `flash.sh`'s notes say it: the Bluetooth
slot in use, the saved battery level (shown as "Charge" on USB until a full
charge or 30 min unplugged), the clock's learned rate (back within minutes
on USB), and the battery log, which the app doesn't keep (a diagnostic for
the bench; `flash.sh` still dumps it). The keymap, the knob, the macros, the
lighting, the profiles and the live settings are kept, except macros too
big for the new firmware's buffer, which stay in the backup (said before the
start when the backup's macros exceed it).

## The design

### Who does it

**The agent, on the app's request.** It owns the board's raw HID
(exclusively on the Mac) and is the one clock owner, so no second process
flashes beside it. The CLI (`ak820 firmware status|backup|restore|update`)
runs the same core for testing and for a clone.

**One board-wide writer lock** (`firmware/board.lock`, flock, held from the
claim to the end of the restore): every entry point that talks to the board,
the agent's own clock, media, health, radio and lock-light traffic, and every
CLI command that opens it (`info`, `health`, `clock`, `lighting` among them),
takes or checks it, and refuses while a transaction holds it. Taking it,
the agent finishes its outstanding exchange, drains the queue, and holds the
clock's owner lock; releasing it, it resumes all of them, and the clock syncs
as the board re-enumerates. Its status file keeps its heartbeat throughout,
so the app never takes it for stale.

**One transaction, journaled.** Each is a directory, `firmware/<id>/`, made
with an exclusive `mkdir` (the claim: a second claim of the same ID fails),
holding `journal.json` written by write-then-rename and `fsync` at each
phase: `claimed`, `verified`, `backed-up`, `awaiting-bootloader`,
`authorized`, `flashing`, `flashed`, `restoring`, `done`, or
`failed:<phase>`. It records the request, the source board (token and USB
location), the target (tag, flavour, token, length, digest), the published
backup set, and the result.

**The writer and its evidence.** At `authorized` (the backup set published,
the power admitted, Cancel arbitrated: below) the agent starts the flasher.
The flasher records its own evidence in the transaction's directory, each by
write-then-rename: `writer.json` (its PID, start time and the image digest)
before it opens the device, and `writer-result.json` (the checksum line, its
exit status, the time) when it ends.

**A restart reconciles; it never guesses.** A restarted agent reads every
unfinished journal first and compares three things: the writer (alive, by
its PID and start time; or its result file), the evidence of this attempt,
and the device at the recorded location. Then:
- before `authorized`: the transaction is cancelled, and nothing has been
  erased. A board left in the bootloader by a cancelled transaction is told
  to go back (`--reboot-only`, below), or the window gives the cold power-off;
- the writer alive: wait for it;
- the writer's result a verified checksum, and the board on QMK at the
  location with the target's token: restore from the journal's set;
- the board in the bootloader at the location, and no verified result: hold
  (a resume never flashes again; only the live coordinator, soon after its
  own erase's authorization and on the board's own failure, flashes once
  more, as F2 built it);
- anything else (the board absent, at another location, with another token,
  or the evidence missing or contradictory): **hold**, say so in the window,
  and touch nothing until the owner chooses. Never a second backup after
  `authorized`: factory defaults can't replace the owner's snapshot.

**The writer outlives the agent: to be proven, not assumed.** The plan
starts it in its own session (`setsid`), but `setsid` changes the POSIX
session and process group, not what launchd tears down. **Spike S1, before
F2:** on the installed app, a harmless writer (a process that only writes
its evidence, a minute long) started by the agent, then the agent's job
killed by `launchctl kickstart -k`, then by the app's SMAppService
unregister and register: the same writer (PID and start time) must finish
and leave its result, and the restarted agent must reconcile it. If either
teardown kills it, the writer runs as a separately managed launchd job
instead (one the app registers for the flash), and S1 runs again on that.

**The app stays out of the way.** While the status file shows a transaction
past `claimed`, the app doesn't repair, restart or unregister the agent,
doesn't let the switch turn it off (it says why), and holds a Sparkle
installation until the transaction ends (the update's window waits; a
background check doesn't terminate the app mid-transaction).

### The request

The app writes `firmware/requests/<id>.json` by write-then-rename: the ID,
the source board as the app saw it (token and USB location), the target tag
and flavour, the signed manifest and its signature, an expiry (10 min), and
the staged image's path. The agent claims it with the exclusive `mkdir`
above, under the writer lock: a request whose ID already has a directory
gets that transaction's recorded result, never a second run; a second ID
while one runs gets `busy`; an expired or mismatched one gets `refused`. A
request claimed by an agent that then died before its journal is complete is
recovered at the next start as `claimed`, which cancels cleanly.

**Cancel** is `firmware/requests/<id>.cancel`. The agent decides between it
and the erase under the writer lock: it checks for the cancel file and
writes `authorized` in one step, so exactly one wins, and the result names
which (`cancelled` or `authorized`). After `authorized` a Cancel is refused,
and the window says the flash has started.

### Which build, and the firmware feed

- **The feed:** the latest release's `firmware-release.json` and its
  signature, `firmware-release.json.sig`, at `releases/latest/download/`. A
  new schema beside the existing manifest, which the release script never
  rewrites once it is published: the tag; each flavour's file name, token,
  length and SHA-256; the assets' CRC; and the **history**, every released
  build's token, tag and flavour (today's `firmware-releases.json`), so an
  older app learns of a newer firmware, and of every released token, without
  an app update.
- **The running build:** health page 6's token over USB, read fresh, looked
  up in the feed's history (and the bundled table). A released token gives
  the release and the flavour. **An unknown token** is a dev build or an
  unreleased one: the app says so, asks which panel (how to tell: the screen
  upside down or colour-inverted on the wrong one), and asks the owner to
  confirm that it may replace newer code with the latest release. A firmware
  addition for later: the panel variant in a health page.
- **What it refuses:** a feed with a bad or missing signature, a row that
  doesn't match, a released source newer than the target (no downgrades), a
  flavour the release doesn't ship (fpb is optional at release), and a target
  whose assets' CRC differs from the source release's (that flash stays
  `ak820ctl`'s; the app points to the release notes; an unknown source with
  a changed CRC is refused too).
- **Eligibility** starts with the first release that publishes
  `firmware-release.json`. v0.6.0 can be added after the fact under that
  name (its manifest omits the length and the assets' CRC, which
  `FIRMWARE.txt` and the files give), signed and uploaded beside it.
- **Reaching the updater app:** the first app release that can update the
  firmware names the oldest firmware it works with (v0.6.0's, or older if
  its guard allows) as its `minimumFirmware`, so Sparkle offers it without
  the firmware warning, and it then offers the firmware itself. An owner on
  a firmware older than that sees the guard's warning, and **Show the
  Update** installs the app anyway.

### The signature (F-A)

**Made:** after `release-firmware.sh --prepare` writes the release's
`firmware-release.json`, in JD's Terminal (the key is in his keychain;
`release-macos.sh`'s reason), `sign_update -p --account ak820-agent` over
its final bytes gives the Ed25519 signature, which the script verifies
against the public key before it uploads both. The key is Sparkle's: one key
authorizes both the app and the firmware.

**Checked by the agent, on both platforms,** with that public key pinned in
the agent (the Mac app's `SUPublicEDKey`; on Windows the same key, beside
the app's own update key, which stays for the app's updates). The agent
verifies the signature and the selected row itself: when it claims the
request, and again on every resume. The app's own check is only for its
window.

**The bytes programmed are the bytes signed.** The agent hands our fork of
the flasher the image's path, its length and the row's SHA-256. The fork
reads the whole file into memory, rejects a size or alignment the chip can't
take (no padding), hashes the buffer, compares it with the digest, and only
then erases, programming from that buffer and never reopening the file. A
replaced or truncated file fails before the erase.

### The backups

- **Ported to Rust from the three Python tools, formats unchanged,** so a set
  either side makes restores on the other.
- **One set per transaction**, in `firmware/<id>/backup/`: the keymap with
  the encoders and macros, the lighting, the profiles block and the live
  record, and a `set.json` naming the source token, the USB location, the
  time and each component's result. **Published (renamed into place) only
  when every part is written and read back,** and nothing past `backed-up`
  happens without a published set. A failed backup keeps the previous set
  and refuses the erase. The last three sets are kept.
- **Validated before the erase:** each profile record's CRC, and the
  profiles against the target's geometry (`fits`: seven profiles since
  10-27), so nothing that can't be restored is found out after the erase.
- **The rules,** testable one by one: an `HC_PROFILES` "unhandled" (a
  correlated reply) means a firmware before profiles, and the lighting is
  backed up the old way; a timeout is a failure, never "unhandled"; an
  unhandled geometry request (sub 7) means a four-slot P5a board, not a
  failure.

### The guards

- **The USB cable in,** the board answering on USB, and one AK820 on the bus.
- **Power: fresh, positive evidence.** The board's power state is read just
  before the bootloader request (the dev jump), and every minute while the
  window waits for a manual one, and the newest reading must be under a
  minute old when the bootloader appears (the board leaves QMK then, and
  can't be asked again). Admitted: on USB power, or on battery with the level
  known and the RGB cut not latched. Refused: battery with the cut latched,
  an unknown level, or no reading. The message says how to fix it: charge
  it, or move the slider to the cable position (a brown-out reset, before
  anything is erased).
- **The same keyboard, end to end:** the USB location (`locationID` on the
  Mac, the device tree's location path on Windows) is recorded at the backup.
  The bootloader must appear at that location, and the agent refuses when two
  `0C45:7140` or two `0C45:8009` devices are present. Our fork opens only the
  device at `--location`, and the board must come back as `0C45:8009` at the
  same location **with the target's token, read before the first restore
  write**, or the restore doesn't start.
- **Detection without enumerating HID:** an IORegistry match on the Mac, with
  the vendor and product on the same node (the bootloader can be in IOUSB with
  no IOHID service on Tahoe, which is why `sonixflasher` uses libusb there);
  the device tree on Windows (`flash.sh`'s reason: `hid_enumerate` once
  wedged a UPS).

### The bootloader

A dev build's jump when the board answers it, with `ak820bootloader.py`'s
BUSY retry. Otherwise the app asks, worded for the firmware the board runs:
- v0.6.0 and later: "Put the keyboard in update mode: press **Fn+Esc**, or
  press **Fn** and click the knob, then choose **Diagnostics › Bootloader**."
- v0.2.0 to v0.5.0: the same with **Bootloader** at the top of the menu's
  second page.
- Before the menu, or unknown: **Fn+Esc** alone.

Then the window says the keyboard will look off until the update finishes.
It waits ten minutes for the bootloader at the recorded location, with Cancel
open until `authorized`; a silent jump request still needs the bootloader
seen.

**A board found in the bootloader with no transaction** (one the owner put
there by hand) isn't touched at all: `0C45:7140` names a Sonix family, not
this keyboard, so not even `--reboot-only` goes to it. The window says a
keyboard is in update mode and gives the cold power-off (`cable`, then unplug
~10 s; it comes back on the firmware it has, nothing erased). Then the update
starts as normal, with its own backup. Nothing flashes a board it finds in
the bootloader on a resume (a hold, as F2 built it); `--reboot-only` goes
only to a board whose transaction put it there, proved untouched and alone.

### The flasher (F-B: bundled)

`sonixflasher` from our fork of the pinned `fpb/SonixFlasherC`
(`fix_for_macos_tahoe`), with four changes: `--location` (only that device);
`--sha256` and `--length` (the in-memory image, checked before the erase,
above); `--reboot-only` (back to user mode, nothing erased); and its evidence
files (`writer.json`, `writer-result.json`). Built with libusb on the Mac;
**libusb's dylib bundled and signed with it**, never Homebrew's; checked by
running the notarized app on a Mac without Homebrew. Success is all three of:
its "Flash Verification Checksum: OK", its exit status, and the board back on
QMK at the location with the target's token (it ignores its own reboot call's
result). **GPL:** the app ships `sonixflasher`'s and libusb's licences, and
each release publishes their exact source and the build script beside the DMG
(GPLv3 §6(d)); a release gate in `release-macos.sh`.

### Back to QMK, and the restore

Waits up to 45 s for `0C45:8009` at the location, lets it settle, opens a
fresh raw-HID handle, checks the token, then, in `ak820profiles.py`'s order
and `flash.sh`'s:
1. **The keymap,** with retries, read back (the keys and the encoders);
   oversized macros skipped with a visible warning, the rest restored.
2. **The profiles' pages staged,** the block left unpublished.
3. **The live settings applied, flushed and read back.**
4. **The profiles committed,** naming the live settings' Win/Mac side, and
   read back. A cut anywhere leaves either no profiles or an owner byte that
   names the live settings' side right. If the live settings landed and the
   profiles didn't (the Python's exit 4), the profile set is kept for a
   retry and the second RGB restore suppressed.
5. **The lighting's own restore** only where the live record is absent or
   its restore failed.

Every step's result goes to the journal and the window. A partial restore
says what landed and offers **Restore Again** from the same set, without
flashing.

### The window (Mac)

- **The Firmware row** reads "v0.6.1, update to v0.6.2" when the feed names
  a newer signed release, with an **Update Firmware…** button. Sparkle's
  firmware guard gains the same button.
- **Before the start:** what the update keeps and can't keep (above), the
  macros' warning when it applies, and the backup set's location.
- **The steps:**
  1. Checking: the download, its signature and its hash.
  2. Backing up.
  3. Update mode: the instruction for this firmware, the "looks off"
     warning, and Cancel.
  4. Flashing: don't unplug; a progress bar.
  5. Restoring.
  6. Done, naming the release. A failure says what happened and what to do:
     the backups are kept, and a hold says what the agent found and what it
     needs.
- **Reopened mid-transaction,** the window finds the same transaction in the
  status file and shows its phase or its result.

## Settled before F2 (codex's second verify, READY FOR F1)

- **Cancel and authorization, one atomic decision:** each side creates the
  same decision file (`firmware/<id>/decision`) with an exclusive create, the
  app writing `cancel`, the agent `authorize`; whichever exists first wins,
  and both read it back. Tested in F1 (the app's and the agent's attempts
  raced, counted). The lock is held by every board client for the whole of
  its I/O (the Mac transport opens per interaction, and non-seizing clients
  see each other's reports), not only checked.
- **Hold wins.** A bootloader at the location with no writer evidence for the
  current attempt is a hold, not a reflash. Evidence is per attempt
  (`attempt-<n>/writer.json` and `writer-result.json`); a retry needs the
  previous writer proven stopped (its PID gone, or its result written), and
  power admitted again after any interruption. A restore needs the result's
  verified checksum (exit zero, every chunk programmed, the erase begun, the
  run done, this image, the authorized device) and the target's token at the
  recorded location. The result is the authority (F2's review record, the
  seventh verify): a recorded exit status that disagrees with it holds; no
  exit record never does. S1's two teardowns pass first.
- **Assets, known or refused:** the feed's history carries each released
  build's assets CRC, signed; an unknown token's assets can't be known, so a
  target with any assets change is refused for it, and an unchanged one
  proceeds only with the owner's confirmation above.
- **An unclaimed bootloader gets the manual cold exit only** (above).

## Settled in F1's review (codex, 12-08), owed by F2

What F1's code does, and what it leaves for F2 by design
([`review-codex-firmware-f1-2026-12-08.md`](review-codex-firmware-f1-2026-12-08.md)):

- **The board lock on the Mac** is `/Users/Shared/ak820pro/board.lock`: an
  update, `ak820 firmware backup` and `restore` hold it exclusively; every
  other USB board open holds a share for the life of its handle. The 2.4G
  dongle's handle (`--radio`) and the lock lights over BLE take no share:
  neither talks to the board's USB interface, and a board in update mode
  answers neither. F2 runs the update inside the agent, which stops its own
  loops first.
- **Recovery's table** (`txn::classify`): each phase against the decision
  file and the attempt directories, in the order the agent writes them;
  every other combination, and anything unreadable, blocks new updates.
  `recover` takes the lock's guard as its witness.
- **Owed by F2:** the restore after a flash checks the journal's target token
  at the recorded location; an unfinished update in another macOS account
  is invisible to this account's CLI (the lock covers a live one; a dead
  one's marker in the shared directory is F2's); writer liveness, per-attempt
  results and the flasher's own length and SHA-256 check on the bytes it
  programs; the real `Hardware` (its wait honours its deadline and reads the
  power before any jump of its own).
- **F2 takes the board lock exclusively before it opens the board's USB
  handle**, and one guard serves recovery, the open, the pipeline and the
  handoff: `pipeline::run` today takes an open board and a lock path of its
  own, and a Mac `Device` opened first would hold a share the pipeline then
  waits on. The `Own` flag is process-wide: no board open may outlive the
  exclusive guard.

## Out of scope

The screen's assets (refused, above); dev builds and the bench (`flash.sh`
stays); going back to an older release; flashing over the dongle or
Bluetooth.

## Phases and gates (each must be able to fail, and prove its claim)

- **F1, the core and the CLI:** the feed and its signature, the image's
  checks, the three backups and restores in Rust, the guards, the journal and
  the writer lock. No flashing: the handoff calls an **instrumented fake
  flasher** that counts its invocations and records its arguments.
  - Cross-restore with the Python tools on white, comparing the decoded
    payloads (both stamp `saved`, so not the files), with non-default
    layers, knob mappings, macros and both profile sides.
  - A valid control first: a good request reaches the fake flasher exactly
    once, with the right location, length and digest. Then injected
    failures, each requiring **zero invocations** and the previous backup
    set intact: a corrupt profile record, eight occupied profiles, a failed
    keymap read, the reserve, an unknown power state, a bad signature, a
    wrong digest, a downgrade, two keyboards on the bus.
  - A duplicate request ID gets the recorded result and zero second runs; a
    second ID while one runs gets `busy`; Cancel before `authorized` gives
    `cancelled` and zero invocations, after it `authorized`.
- **S1, before F2:** the writer's survival (above), both teardowns, on the
  installed app.
- **F2, the flash, from the CLI and the agent on white:**
  - A release build through `Fn`+`Esc`, and a dev build through its jump.
  - The agent's job torn down mid-flash, by `kickstart -k` and by an
    unregister and register: exactly one writer through each, the flash
    completes, and the restarted agent restores from the journal's set. The
    app's switch refuses mid-update (its hands-off rule, rightly), so the
    test's unregister and register are the app's own SMAppService calls by a
    deliberate test route, `"/Applications/AK820 Agent.app/Contents/MacOS/AK820
    Agent" --test-reregister` from Terminal (it prints the job's status
    before and after, and quits); the production rule is left as it is.
    Each mid-flash teardown is accepted only with its timing shown: the
    writer's PID and start time (`writer.json`); `Flashing device` in its
    `flasher.log` before the teardown; the journal's note that the same
    writer runs on after its coordinator (the attempt's `coordinator`) is
    gone, seen by the replacement; that writer's matching result; exactly
    one attempt; the journal's `restoring by process PID` naming the
    replacement (the status file's PID agrees); and the cold read-back. A
    teardown after the writer has ended is a separate case (the restart
    restores) and doesn't count for this one. Mid-programming is shown by
    `flasher.log`'s `programming N of M bytes at T` lines (the wall clock):
    one with N above 0 before the teardown, and a strictly later one, with N
    still short of M, after the replacement's own observation (the journal's
    note, "seen by PID ... at ... ns": the old coordinator gone, the writer
    running on, its result not yet written). Programming went on under the
    replacement only if both hold.
  - The agent killed after the board returns to QMK and before the restore:
    the restart restores. Accepted only with QMK shown back at the port and
    the journal at `flashed` when the teardown is issued (both recorded with
    the time), the replacement's own log line that it resumed that
    transaction at `flashed` (not `restoring`: the old coordinator may have
    published `restoring` and begun writing before it died, which is the
    interrupted-restore case, not this one), its `restoring by process PID`
    note, and the cold read-back.
  - A replaced image (same length) and a short one: refused before the
    erase. Run on a build without the raw-HID jump (the daily the first
    flash puts on white), so the window waits for Fn+Esc; meanwhile the
    transaction's own kept copy, `firmware/<id>/image.bin` (not the staged
    download, which was already checked and copied), is replaced. Accepted
    only with that attempt's result at exit 2, stage `refused`,
    `erase_started` false, and the keyboard sent back. A forced checksum failure: no restore, and the board flashed again
    from the same verified image. Induced by a debug build's `ak820 firmware
    update --test-flip` (refused by a release build), bound to that one
    update and its first attempt, which passes the fork's `--test-flip-byte
    4096`: one byte
    flipped in what is sent, never in the checked image the expected
    checksum comes from (`ak820pro.7`; `.6` flipped both, so its board
    checksum would have matched the altered image), named in `writer.json`
    (`test_flip`); the board's own checksum fails (`cause` "board"), and
    attempt 2 flashes the image as signed. An attempt with `test_flip` is
    never accepted as a flash.
  - QMK late to return (held, then `ak820 firmware retry`); a second
    `0C45:7140` present (refused); the restore interrupted, then Restore
    Again; a Cancel in update mode, the transaction's own unerased board sent
    back by `--reboot-only` with its firmware intact (a board in update mode
    with no transaction gets the cold exit only, as settled above).
  - After each, a cold restart, then the non-default settings read back from
    the board.
- **F3, the Mac window, in a signed and installed app under SMAppService:**
  JD updates white. Also quit and reopen mid-update, a duplicate request (one
  run, counted), Cancel at the handoff (zero erases when it wins, counted),
  the app's stale repair and a Sparkle update arriving mid-transaction (both
  held), and the reopened window naming the same transaction and its result.
- **F4, Windows:** a clean standard-user install, the bootloader through the
  device tree with no HID enumeration, the helper opening only the target,
  foreign replies rejected, the coordinator (the agent's task) terminated and
  restarted mid-flash, and F2's read-back checks.
- **Codex on this revision before F1, and on each phase's code.**
