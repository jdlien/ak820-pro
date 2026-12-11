# The settings window's firmware on white (2026-12-10)

## 15:39: the jump build of `b87163dde4` (`0xf50df97c`)

`via-jump-b87163dde4-20261210-153820.bin` (`artifact.sha256`): the
`settings-window` branch's first commit, W2 of plans/SETTINGS-WINDOW-PLAN.md
(sub 9, the orientation). Built as `build.sh jump`, daily plus the
bootloader jump alone: the dev build has no room for it (it had 358 B to
spare). So white has no dev hooks for now: no `Fn`+`D` probe ops, no op 27.

`flash.sh`, with the app's agent paused around it (SIGSTOP/SIGCONT;
`flash.log`): the keymap, the profiles and the live settings backed up,
then restored and read back. The clock was left to the daemon.

Checked through the installed agent (AK820 Agent built from `2d4f44e`):
`ak820 settings set screen 99`, then `100`, each read back; `settings
flush`, done; `settings set screen 101`, refused as invalid, nothing
changed. This build's sub 7 has bit 3 but not `[11]`, so the window shows
no orientation row; `48b767fb72` adds `[11]`.

## 15:56: the jump build of `c5f7068ccb` (`0x0a974348`)

The branch with sub 7's `[11]` and codex's first-round fixes (sub 9 busy
while a flip settles, sub 4's look, the menu's full redraw at a flip).
`flash.sh` with the agent paused (`flash2.log`): every setting restored and
read back. The app and agent from `f93fba5` installed after it.

Through the installed agent: `settings get` shows Troubleshooting, Screen
orientation Standard (sub 7's `[11]`). `settings set orientation 2`, read
back Flipped; three seconds later `settings set orientation 1`, read back
Standard. The health counters before and after the pair are the same: no
blit timeout, never-started, stall, lost IRQ or unknown. Whether the panel
repainted the right way up each time needs JD's eye (owed).

## 16:06: the jump build of `fc6f70f819` (`0xdd1bd7a1`)

Codex's second round taken: an orientation change keeps each menu page's
place (`menu_reclear()`). `flash.sh` with the agent paused (`flash3.log`):
every setting restored and read back. The app and agent from `36741b1`.

Through the socket: a change sent 9 s ago is refused ("came too late to
apply"), one without its time refused, the screen level unchanged at 100%.

## 16:20: the app and agent from `2e1bf56`

Codex's third round taken (host only; the firmware stays `fc6f70f819`). A
look (`{"op":"describe","look":true}`) reads white as before, the screen
100%, the orientation Standard; a look-only flush answers ok.

## 16:53 and 17:01: `c3f86d4763` (`0xdb4d2c30`), then `dce07efebe` (`0x61a0759a`)

The window's changes named in the status band as their Fn keys name them
(the clock, Music, the screen's level, the power mode); then Jellybean's
drops under the Saturation setting (between half of it and it). Each by
`flash.sh` with the agent paused (`flash4.log`, `flash5.log`), every setting
restored, JD's own changes from the window among them (Jellybean, the
screen 77%, the clock 12h). The app from `29c2914` after them: JD's copy
edits (one line each, the clock's and Music's options named in full, the
power modes as a list with the ladder's numbers).

## 17:19: `d7ee63156c` (`0xf217490d`)

Two fixes from JD's use: Jellybean painted afresh at a saturation change
(it repaints one key a drop, so the change crept in over minutes), and a
flip of the Win/Mac switch names its profile with the menu's `*` when the
settings it brings back differ from it (JD saw "Purple/Blue" over the
window's Jellybean: the side's settings as left, by the 10-27 design).
`flash6.log`: JD moved the switch to Windows during the flash, so the
restore put the Mac's live settings back and the board, reading Windows,
loaded Windows' Rainbow Slow; the Mac's settings as left are kept (Alphas/
Mods at value 208 against the profile's 125, so a flip back reads
"Purple/Blue*").

## 17:31: `f0ac00d0bb` (`0x60e3e196`), profiles' P1

Sub 10 (load a profile) and sub 7's generation; the app and agent from
`6f764cc` with the window's Profiles section. `flash7.log`: every setting
restored. Through the agent: `settings get` lists Purple/Blue (the Mac's,
starred: its brightness 208 against the profile's 125), Rainbow Slow, Bright
White; `settings load 1` loaded Purple/Blue, the * gone and the brightness
125; `settings set brightness 208` put JD's back, the * back. No blit stall.

## 17:38: `770ba1e5d1` (`0xb9c86337`)

Codex's P1 review taken: sub 10 refuses a load for a side the switch has
left; the agent checks the block's first page before trusting its cache
(two keyboards fresh from a boot share generation 0); a block without a
known header lists no profiles; the window's queue keeps the order of the
user's actions. JD's look: the section titled by the switch's side
("Profiles (Mac)"), "(modified)" in grey for the menu's `*`, the other
side's profile tagged, no note. `flash8.log`: every setting restored. The
agent read: Bright White the Mac's (modified, JD's own use), Rainbow Slow
tagged Windows.

## 21:22: `65b249ffb1` (`0xb5c80891`), profiles' P2

Sub 11, a profile's write (save, rename, delete, Reset settings); the app
and agent from `9a98b36` with Save, Save as New, Rename, Delete and Reset in
the window. `flash9.log`: every setting restored. Checked through the agent,
leaving JD's profiles as they were: slot 3 renamed "BW test" and back to
"Bright White"; a rename sent for the Windows side while the switch is on
the Mac refused ("the Win/Mac switch moved since: not done"); no blit
stall. Save, Save as New and Delete were not run on white (each would move
the Mac side's profile); host tests cover them, JD's use owed.

## 21:31: `ebabf5f4cf` (`0xa7b27c41`)

Codex's P2 round taken (one round; its high finding now checked in the
firmware): sub 11 refuses a write to a slot whose crc isn't the one the
host showed; the menu steps back from a deleted profile's page or confirm.
The app and agent from `c5aa26c`. `flash10.log`: every setting restored.
Through the socket: a rename of slot 3 sent with a wrong crc refused ("that
profile has changed since it was shown"), Bright White unchanged. Warren
told to put black on this build, and of the crc field.
