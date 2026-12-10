#!/usr/bin/env bash
# The morning's one Fn+Esc (JD at the board, 12-10): black from v0.6.0's daily
# release build (0xd9f6c353, no raw-HID jump) back to its dev build
# (0x265f9aef) through the debug CLI and feed C (v0.6.102, the tests' key).
# Three checks at once:
#   - a release build through Fn+Esc on Windows: the update asks for the
#     keys, waits, and goes on when they're pressed;
#   - the cold read-back owed by the window's run (J): after this flash's
#     restore, black restarted with no hands (the dev jump, then
#     --reboot-only) and its settings compared with this update's own backup;
#   - black back on dev, with the jump, for hands-free tests.
# The agent is paused for the run and started again after it.
#   run.sh            (prints "PRESS Fn+Esc NOW" when the update asks)
set -uo pipefail
ROOT=/c/Users/jdlien/code/ak820-pro
HERE=$ROOT/history/firmware-f4-fnesc-20261210
OLD=$ROOT/history/firmware-f4-black-20261209
FEED=$OLD/feed-c-b4e2960b4f0-dev.json
IMAGE=$ROOT/ak820pro-builds/out/via-dev-b4e2960b4f0-20261209-075741.bin
STATUS=/c/Users/jdlien/AppData/Local/ak820pro/ak820-agent.status
SID=$(powershell.exe -NoProfile -Command "[Security.Principal.WindowsIdentity]::GetCurrent().User.Value" | tr -d '\r')
TASK="AK820Agent-app-$SID"
LOG=$HERE/update.log
say() { echo "$(date +%H:%M:%S.%3N) $*" | tee -a "$HERE/run.log"; }
: > "$HERE/run.log"
say "before: $(grep '^health_build_token=' "$STATUS"); agent $(grep '^pid=' "$STATUS")"
say "Stop-ScheduledTask $TASK"
powershell.exe -NoProfile -Command "Stop-ScheduledTask -TaskName '$TASK'"
sleep 3
# The update, in the background: timed-update.sh with no action.
bash "$OLD/timed-update.sh" "$LOG" "$FEED" "$IMAGE" none > /dev/null 2>&1 &
upd=$!
until grep -q "Fn+Esc\|^EXIT" "$LOG" 2>/dev/null; do sleep 0.2; done
if grep -q "Fn+Esc" "$LOG"; then
  say "the update asks: $(grep -o 'Put the keyboard in update mode[^"]*' "$LOG" | head -1)"
  say "PRESS Fn+Esc NOW"
fi
wait $upd
say "the update's end: $(grep '^EXIT\|EXIT ' "$LOG" | tail -1)"
# J's restore, still what black held this morning: this update's backup
# (taken before the jump) against J's own (the window's run, 12-09).
FW=/c/Users/jdlien/AppData/Local/ak820pro/firmware
J=$(cat "$ROOT/history/firmware-f4-window-20261209/last-id")
NOW=$(ls -t "$FW" | grep '^cli-' | head -1 | tr -d '/')
for f in keymap.json lighting.json profiles.json; do
  if diff <(grep -v '"saved"' "$FW/$J/backup/$f") <(grep -v '"saved"' "$FW/$NOW/backup/$f") > /dev/null; then
    say "  $f: this morning's backup is J's ($J)"
  else
    say "  $f DIFFERS between J's backup and this morning's"
  fi
done
say "Start-ScheduledTask $TASK"
powershell.exe -NoProfile -Command "Start-ScheduledTask -TaskName '$TASK'"
sleep 8
say "after: $(grep '^health_build_token=' "$STATUS"); agent $(grep '^pid=' "$STATUS")"
# The cold read-back: the agent paused again for it, then back.
powershell.exe -NoProfile -Command "Stop-ScheduledTask -TaskName '$TASK'"
sleep 3
bash "$OLD/readback.sh" after-fnesc-cold 2>&1 | tee -a "$HERE/run.log"
powershell.exe -NoProfile -Command "Start-ScheduledTask -TaskName '$TASK'"
say "agent started again"
