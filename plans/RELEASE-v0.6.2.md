# v0.6.2: the release checklist (draft, 12-10 morning)

**Released 12-10:** tagged at `94edcac`, the firmware feed on the release,
the Mac's DMG and appcast (Hutch, `ecda75c`), and Windows uploaded at
~08:53 and installed on gremlin through the app's own update
(`history/windows-v062-release-20261210/`).

Windows gets firmware updates from the app (F4 of
[`FIRMWARE-UPDATE-PLAN.md`](FIRMWARE-UPDATE-PLAN.md)): the Mac's v0.6.1
feature, through the same shared code.

**This is a draft.** Its version, and whether the Mac ships too, are JD's and
Hutch's decisions (below).

## Where it stands (Warren, 12-10 ~00:45)

- **The Windows layer** runs the shared update code. The work is in commits
  `d35604d` through `b2e5ce8`.
- **The window:** a task dialog in three pages (`windows-app/src/fw_dialog.rs`,
  `fw_update.rs`), with the Mac's text. It adds the Firmware row's button.
- **Proved on black** (gremlin's keyboard):
  - S1-W, parts one and two: a writer survives the agent's task stopping.
  - The CLI set, A to Z (`history/firmware-f4-black-20261209/`).
  - **The window's first real run, with the agent's task stopped and
    restarted mid-programming** (`history/firmware-f4-window-20261209/`):
    dev build to v0.6.0's daily build from v0.6.0's own signed feed. The
    settings read back identical.
- **Codex on the Windows layer:**
  - Round one (`plans/review-codex-firmware-f4-windows-r1-raw.md`): READY
    for the black run; NOT READY for a release.
  - Its Windows findings are fixed (`65aaa89`, `b2e5ce8`), plus one shared
    change with Windows-only behaviour (`737f377`, durable renames).
  - Round two (`plans/review-codex-firmware-f4-windows-r2-raw.md`): NOT
    READY. Its findings are fixed in `5ae8c18`, among them:
    - uninstall's and the agent's own cleanup under the board lock;
    - the bundled CLI never changing the keyboard;
    - the recovery start decided under the locks;
    - the fork's real limits.

    One shared change (`c3c39c2`): the request names the keyboard the
    window showed, checked by the agent before the claim. Requests without
    it (the Mac's) are unchanged.
  - Round three (`plans/review-codex-firmware-f4-windows-r3-raw.md`): NOT
    READY, its four must-fixes and should-fixes taken in `d9879fd` and
    `b76487e`.
  - Round four (`plans/review-codex-firmware-f4-windows-r4-raw.md`): NOT
    READY. Its four must-fixes are taken in `260fe30`:
    - one look at the model for the page and its choices;
    - the flasher judged by the file it resolves to;
    - under the board lock, only a running writer holds maintenance, never
      the agent's status;
    - Repair never starts a stale agent copy.

    The morning's scripts now pass only on their own evidence.
  - **That was the fourth round, Hutch's limit.** Each round has found
    less: round four's findings were a race between two reads, a relative
    path, and two recovery edge cases. **JD (12-10 08:20): more rounds only
    while they find serious issues.**
  - **Round five (`plans/review-codex-firmware-f4-windows-r5-raw.md`,
    12-10 morning): READY for Windows v0.6.2, no must-fixes.** It was narrow,
    on `260fe30`, counting only a realistic path to wrong bytes, a wrong
    device or a lost backup. All four round-four items AGREED. It found no
    finding serious enough for another round. Its two should-fixes are
    deferred (below).
- **The morning's two `Fn`+`Esc` presses passed** (12-10 08:20-08:22,
  `history/firmware-f4-fnesc-20261210/`):
  1. J's cold read-back: black, on v0.6.0's daily build, sent back from
     update mode with nothing erased; its settings after the cold start
     identical to the window's run's backup.
  2. A release build through `Fn`+`Esc` on Windows: the debug CLI updated
     black back to its dev build (exit 0, restored and read back), then a
     hands-free cold restart; its settings identical to that update's backup.
- **Black runs its dev build again** (`0x265f9aef`), with its settings and
  the clock synced.

## Decisions for JD and Hutch

1. **The version.** v0.6.1 is tagged (`976ce5e`, the Mac's release). Its
   GitHub release so far has only CI's zip: no firmware feed and no DMG.
   - Windows can't release from that tag: F4 came after it.
   - **JD (12-10 08:19): v0.6.2.** Proposed for both apps, from main. The Mac app's code
     changed only by the shared move (Hutch verified it, 768 tests) and
     `737f377` (Windows-only behaviour).
   - Or: Windows only at v0.6.2. The Mac stays 0.6.1, and its appcast item
     is unchanged.
2. **The flasher's pin moves to `.12`** (`9533cdd`).
   - It's in `deps.lock` and in both `FLASHER_VERSION`s (Windows has `.12`;
     the Mac's `macos/fw_hw.rs` has `.10`).
   - `.11` and `.12` change no Mac code path, except `.12`'s stricter parse
     of `-N` and `-I`.
   - The Mac's flasher must be rebuilt from `.12` and re-tested (Hutch).
     `release-windows.ps1` refuses a release that isn't on `deps.lock`'s pin.
3. **No new firmware** (as in v0.6.1). `deps.lock`'s firmware stays at
   v0.6.0's `b4e2960b4f`, and the feed names v0.6.0's builds.
4. **The deferred findings** (codex agreed in round two):
   - ~~A conservative end-stamp for a crashed run's journal.~~ Done after
     the release (Hutch, `365914e`): recovery stamps a finished journal's
     missing end with its own time, once, under the board lock.
   - The fork's `.13`, which brings three changes:
     - wide paths: for now, non-ASCII and over-long paths are refused before
       anything starts;
     - the device tree's failed lookups;
     - no non-strict open (only the agent runs it, always strict).
   - ~~The Mac app can send the keyboard's registry ID too (Hutch).~~ Done
     after the release (Hutch, `d20b163`), tested on white. The Mac still
     lacks Windows' check of the opened handle's USB device
     (`history/firmware-source-id-mac-20261210/`).
5. **The clean standard-user install** (F4's gate) needs Windows Sandbox,
   which is off on gremlin. It has been owed for every release since v0.3.0.
   **JD (12-10 08:19): it doesn't gate this one.** Still owed.

## The day (if v0.6.2 for both)

1. **The versions:** `ak820-agent/Cargo.toml` and
   `ak820-agent/windows-app/Cargo.toml` to 0.6.2, with both lockfiles.
   `windows-app/release-notes/0.6.2.md` (drafted). The Mac's
   `release-notes/0.6.2.html`.
2. **The pin and the Mac constant** to `.12`, after Hutch's re-test.
3. **The tag `v0.6.2` on main** (JD). CI builds the GitHub release and the
   CLI zip.
4. **`scripts/release-firmware-feed.sh v0.6.0 --to v0.6.2`** (JD's
   Terminal). From the moment v0.6.2 is the latest release, both apps read
   the feed from it, so this comes right after the tag.
5. **Windows:** `pwsh scripts\release-windows.ps1 -Upload` on gremlin
   (Warren), from a clean checkout at the tag.
6. **macOS:** `scripts/release-macos.sh v0.6.2 --min-firmware v0.6.0` (JD's
   Terminal). Then commit `site/appcast.xml` on main, push, and
   `--check-feed`.
7. **After it:** the installed Windows app on gremlin updates itself. Then
   black from v0.6.0's daily build:
   - The window says "up to date" (no new firmware). That's the expected
     answer.
   - A release build through `Fn`+`Esc` waits for the next firmware release.

## Owed, and not blocking

- Codex round five's should-fixes:
  - Repair's start-only branch should need the agent copy's hash
    positively equal to the bundled one; `copy_differs()` says "same" when
    the bundled source can't be read (`windows-app/src/app.rs`).
  - The installer's ten-minute wait for a keyboard update should be
    measured in elapsed time. Each lock attempt adds up to 2 s beyond the
    counted sleep, so it can stretch toward twenty minutes (`app.rs`
    `offer_install`, `main.rs` `weekly_check`).
- Round four's should-fixes: read the status file's contents and mtime from
  one handle for the recovery proof; record the ended page as shown only
  after its navigation succeeds.

- The clean-Windows install (Windows Sandbox is off on gremlin), as for
  every release since v0.3.0.
- The agent-path cases K and L on Windows: an app re-register mid-update,
  and a teardown with QMK back before the restore. The app's guards against
  K are reviewed; L's recovery is the shared code, proven on white.
