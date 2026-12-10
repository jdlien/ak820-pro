# F4: the Windows firmware window's first real run, on black (12-09)

JD's go (after codex's first round on the Windows layer, verdict (a): READY
for this run). Black, gremlin's AK820 Pro, alone on USB at
`PCIROOT(0)#…#USBROOT(0)#USB(6)#USB(4)`, on its dev build of v0.6.0's source
(`0x265f9aef`, a token no release names).

## What ran

- **The window:** the debug app at `d07e239` plus `--fw-open` (the firmware
  window opened at start, over the main window, on the live model). It read
  v0.6.0's own feed and signature, downloaded from the release into a folder
  (`AK820_FIRMWARE_FEED`, a dev build's), and checked them with the release
  key as the agent does.
  - The installed app's window was closed for the run (one window per user)
    and reopened after.
- **The agent:** the installed 0.6.1-dev.12 agent (task
  `AK820Agent-app-<SID>`), with its flasher `2.0.8-ak820pro.12` beside it.
- **The window offered** "Replace the dev build with v0.6.0", Standard
  selected. `click.ps1` pressed **Replace with v0.6.0** (TDM_CLICK_BUTTON,
  as a click).
- **J:** `window-j.sh` stopped the agent's scheduled task after nonzero
  programming progress, then started it again (`run-j.log`).

## The evidence (codex's pass criteria)

| Criterion | Seen |
|---|---|
| Nonzero programming progress before the Stop | `programming 32768 of 262144` at 23:12:00.9 |
| The old coordinator dead | agent 32448 gone 23:12:03.4 |
| The same writer alive, by PID and start time | PID 29100, started 1796879510.152266: alive at the Stop, after it, and after the new agent (45340) started; `writer-result.json` names the same PID and start |
| A later progress line, short of the total | 49152 (after the Stop), 81920 (after the restart), then on to 245760 |
| The writer's own successful result | exit 0, stage done, erase started, programmed, checksum ok, rebooted, the release's SHA-256 |
| The restore by the replacement agent | 45340: "resuming at flashing", "the flasher's checksum is OK", "restoring the keymap, the profiles and the lighting", "done" |
| The daily token | `0xd9f6c353` (journal `target_token`, the agent's health read) |
| Read-back against this transaction's backup | keymap, lighting and profiles identical (`ak820 firmware backup --anyway`) |

- **The cold restart is still owed.** The read-back above is warm.
  - v0.6.0's daily build has no raw-HID jump, so `reset-black.ps1` can't
    restart black hands-free.
  - The board did reboot into the new firmware before the restore; what's
    owed is a restart after the restore.
  - JD's next Fn+Esc or unplug, followed by a read-back, covers it.
- **No exit status.** `exit-status` is absent because the writer's launcher
  (the stopped agent) never reaped it. That's expected: the result file is
  the evidence.
- **The request was answered twice, as designed.** The new agent found the
  request still in the inbox after its recovery finished the run, and
  answered it from its record ("already run: Recorded(Some(Done))"). There
  was no second run.

## What the window showed

It followed the agent through the stop and the restart, with the window open
throughout:
1. The steps page: "Installing the firmware". Cancel Update was greyed once
   the erase was decided.
2. Then "Your keyboard is updated": every step ticked, and "Your keyboard is
   updated to v0.6.0, and your settings are restored."

Black ends on **v0.6.0's daily release build (`0xd9f6c353`)**, its settings
kept. The way back to dev is Fn+Esc (JD), or the next release through the
window, which asks for Fn+Esc.
