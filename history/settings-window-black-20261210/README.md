# The settings window on Windows, on black (12-10, 21:40-21:56)

Warren's Windows half of the settings window
([`plans/SETTINGS-WINDOW-PLAN.md`](../../plans/SETTINGS-WINDOW-PLAN.md)):
the agent's named pipe (`7efdf2f`) and the window (`51e3f29` and after),
tested live on black, hands-free, while JD slept. Hutch asked for it; JD's
standing go on gremlin covered the flash.

## The firmware

`settings-window` at `ebabf5f4cf` (codex's P2 round, the build white runs as
`0xa7b27c41`), built on gremlin as `build.sh jump`:
`via-jump-ebabf5f4cfa-20261210-214053.bin`, token `0xfdfbc1f7`, heap gap
1760 B, the image 23,612 B below the settings store.

Flashed at 21:41 from black's dev build `0x265f9aef` through its raw-HID
jump, the agent paused (`flash.log`): the keymap (720 B), the seven
profiles and the live settings restored and read back. Black now has no
dev hooks (`ak820 rowisr` and the like answer "unhandled"); `flash.sh`
still jumps.

## The agent, swapped in for the test

The daemon refuses to run beside the app's task, so the debug agent
(`v0.6.2-54-g51e3f294`) went in as the app's own copy:

1. The installed 0.6.2 agent backed up (its SHA-256 `fafb4ef2...`, the same
   as Velopack's `current\`).
2. The debug build copied over `%LOCALAPPDATA%\ak820pro\app\ak820-agent.exe`
   and the task started: managed `app`, the board present, the clock
   synced at once.
3. At 21:56 the installed binary put back (byte for byte, checked), the
   task started: `0.6.2 (v0.6.2)`, the board present, the clock synced
   within 3 s. The installed app's window, closed for the test, opened
   again.

## Through the pipe (the CLI)

- `ak820 settings get`: every section, the profiles numbered 1-7, black's
  values as `flash.sh` printed them; `editable`, `profile_writes`, side 1.
- `settings set lock_lights 5`, then 1, then `flush`: each answered with
  the settings read back.

## The window, live

The debug app with `--settings-open`. The screen was locked, so input was
posted to the window (a per-monitor-aware PowerShell: an unaware one has
its coordinates scaled by Windows a second time) and each change read back
through the CLI. `clicks.log` is the window's own record of what each
click hit.

| Check | Result |
|---|---|
| Brightness: a click, then a drag down and back | 62%, 18%, 70%; the CLI's 175 then shown by the window's poll without a fight |
| Lights: the switch twice | Off, On |
| Profile 7's "…" menu, Rename… (by keys), the name dialog | The field filtered as typed ("Test ☾ name, too long" kept as "Test  name, "), renamed, then renamed back to "Bright Magen" |
| Profile 7's Delete…, Cancel | Nothing deleted |
| Profile 1's Reload | Loaded (in use, no longer modified: hue 138, its second colour, screen 68%, readout Hours of use); the live settings then put back exactly (compared field by field with a dump from before) |
| Scrolled five notches, the Clock menu, the second item | "24-hour", then set back |
| Escape | The window hidden, its closing flush sent, no save-failure dialog; the app then closed cleanly |

## Drawn offscreen

`--settings-snapshot PATH [--dark|--light]` (debug builds) renders the
window's content whole into a PNG at 1.5x once it has read the keyboard,
for review without a screen; with `--describe FILE` it draws a saved
answer (`ak820 settings get --json`) instead, with no agent and no window.
`window-dark.png` and `window-light.png` are black's answer from after the
checks, drawn that way at 22:00 with the note's fix in. The first renders,
at 21:49, showed the Save as New row's note cut off with all seven
profiles saved ("Delete one to save an…"); it now wraps beside the button.

## Found and fixed on the way

- `ui::wide` has no terminating NUL (it feeds `DrawText` with lengths). The
  window used it for the menus' labels and the snapshot's path; both take a
  `wz` that has one.
- The full-profiles note, above.

## For JD's try: 0.6.3-dev.1 installed on gremlin (23:06)

After codex's second round (READY), JD asked to try the window before the
release. `pwsh scripts/release-windows.ps1 -Dev -Sign -DevVersion
0.6.3-dev.1` from `cef358b`: every executable and Setup.exe signed by
FullSpec Systems. `AK820Agent-win-Setup.exe --silent` installed it over
0.6.2 (`sq.version` 0.6.3-dev.1), and the app's first launch refreshed the
agent (`v0.6.2-63-gcef358b5`, managed `app`, the board present), the
flasher beside it. The agent's first sync met the board lock the app held
for the flasher's copy; the periodic one 15 s later set the clock (after
-5.9 ms). The installed `ak820 settings get` reads black: editable, with
profile writes. A dev build trusts the release key too, so the next
release (newer than 0.6.3-dev.1) updates it as usual.
