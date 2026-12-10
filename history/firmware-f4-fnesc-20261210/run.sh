#!/usr/bin/env bash
# The morning's two Fn+Esc presses (JD at the board, 12-10), one at a time:
#   1. J's cold read-back (codex, F4's third round): black on v0.6.0's daily
#      build (0xd9f6c353, no raw-HID jump) is put in update mode by JD's
#      Fn+Esc with no update running, sent back with nothing erased
#      (send-back.ps1: a cold start), and its settings compared with the
#      window's run's own backup (J), before anything restores over them.
#   2. A release build through Fn+Esc on Windows: the debug CLI updates black
#      back to its dev build (0x265f9aef) from feed C (v0.6.102, the tests'
#      key); the update asks for Fn+Esc and waits for JD's second press. Then
#      the dev build's hands-free cold restart (its jump, --reboot-only) and
#      a read-back against this update's own backup.
# The agent is paused throughout and started again at the end.
#   run.sh 1     (prints "PRESS Fn+Esc NOW (1 of 2)")
#   run.sh 2     (prints "PRESS Fn+Esc NOW (2 of 2)" when the update asks)
set -uo pipefail
ROOT=/c/Users/jdlien/code/ak820-pro
HERE=$ROOT/history/firmware-f4-fnesc-20261210
OLD=$ROOT/history/firmware-f4-black-20261209
FEED=$OLD/feed-c-b4e2960b4f0-dev.json
IMAGE=$ROOT/ak820pro-builds/out/via-dev-b4e2960b4f0-20261209-075741.bin
STATUS=/c/Users/jdlien/AppData/Local/ak820pro/ak820-agent.status
FW=/c/Users/jdlien/AppData/Local/ak820pro/firmware
D=/c/Users/jdlien/Documents/ak820pro-f4-black-20261209
A=$ROOT/ak820-agent/target/debug/ak820.exe
SID=$(powershell.exe -NoProfile -Command "[Security.Principal.WindowsIdentity]::GetCurrent().User.Value" | tr -d '\r')
TASK="AK820Agent-app-$SID"
say() { echo "$(date +%H:%M:%S.%3N) $*" | tee -a "$HERE/run.log"; }
pause_agent() { say "Stop-ScheduledTask $TASK"; powershell.exe -NoProfile -Command "Stop-ScheduledTask -TaskName '$TASK'"; sleep 3; }
start_agent() { say "Start-ScheduledTask $TASK"; powershell.exe -NoProfile -Command "Start-ScheduledTask -TaskName '$TASK'"; }
same_as() { # same_as LABEL BACKUP_DIR READBACK_DIR
  local ok=1
  for f in keymap.json lighting.json profiles.json; do
    if ! diff <(grep -v '"saved"' "$2/$f") <(grep -v '"saved"' "$3/$f") > /dev/null; then say "  $f DIFFERS from $1"; ok=0; fi
  done
  [[ $ok == 1 ]] && say "  keymap, lighting and profiles identical to $1"
}
case ${1:-} in
1)
  say "before: $(grep '^health_build_token=' "$STATUS"); agent $(grep '^pid=' "$STATUS")"
  pause_agent
  say "PRESS Fn+Esc NOW (1 of 2)"
  pwsh -NoProfile -File "$HERE/send-back.ps1" 2>&1 | tee -a "$HERE/run.log"
  sleep 3
  J=$(cat "$ROOT/history/firmware-f4-window-20261209/last-id")
  "$A" firmware backup "$D/after-j-cold" 2>&1 | head -1 | sed 's/ at USB location.*->/ ->/' | tee -a "$HERE/run.log"
  same_as "J's own backup ($J), after a cold start" "$FW/$J/backup" "$D/after-j-cold"
  say "step 1 done; the agent stays paused for step 2"
  ;;
2)
  pause_agent
  # The update, in the background: timed-update.sh with no action.
  LOG=$HERE/update.log
  bash "$OLD/timed-update.sh" "$LOG" "$FEED" "$IMAGE" none > /dev/null 2>&1 &
  upd=$!
  until grep -q "Fn+Esc\|^EXIT" "$LOG" 2>/dev/null; do sleep 0.2; done
  if grep -q "Fn+Esc" "$LOG"; then
    say "the update asks: $(grep -o 'Put the keyboard in update mode[^"]*' "$LOG" | head -1)"
    say "PRESS Fn+Esc NOW (2 of 2)"
  fi
  wait $upd
  say "the update's end: $(grep 'EXIT' "$LOG" | tail -1)"
  # The dev build's hands-free cold restart, and its read-back against this
  # update's own backup (readback.sh: reset-black.ps1, then the comparison).
  bash "$OLD/readback.sh" after-fnesc-cold 2>&1 | tee -a "$HERE/run.log"
  start_agent
  sleep 8
  say "after: $(grep '^health_build_token=' "$STATUS"); agent $(grep '^pid=' "$STATUS")"
  ;;
*)
  echo "run.sh 1|2" >&2
  exit 2
  ;;
esac
