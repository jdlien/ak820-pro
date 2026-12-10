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
