#!/usr/bin/env bash
# The morning's two Fn+Esc presses (JD at the board, 12-10), one at a time,
# each passing only on its own evidence (codex, F4's fourth round):
#   run.sh 1   J's cold read-back. Black, on v0.6.0's daily build
#              (0xd9f6c353, no raw-HID jump) at J's port, is put in update
#              mode by JD's Fn+Esc with no update running, sent back with
#              nothing erased (send-back.ps1: a cold start), and its settings
#              backed up fresh and compared with J's own backup (the window's
#              run, 12-09) before anything restores over them.
#   run.sh 2   A release build through Fn+Esc on Windows. Only after step 1
#              passed, at J's port: the debug CLI updates black to its dev
#              build (0x265f9aef) from feed C (v0.6.102, the tests' key); the
#              update asks for Fn+Esc and waits for JD's second press; it must
#              exit 0. Then the dev build's hands-free cold restart (its jump,
#              --reboot-only) and a fresh backup compared with this
#              invocation's own transaction's backup, at the dev token.
# The agent is paused for each step and started again after it.
set -uo pipefail
ROOT=/c/Users/jdlien/code/ak820-pro
HERE=$ROOT/history/firmware-f4-fnesc-20261210
OLD=$ROOT/history/firmware-f4-black-20261209
FEED=$OLD/feed-c-b4e2960b4f0-dev.json
IMAGE=$ROOT/ak820pro-builds/out/via-dev-b4e2960b4f0-20261209-075741.bin
FLASHER=$ROOT/SonixFlasherC/sonixflasher.exe
STATUS=/c/Users/jdlien/AppData/Local/ak820pro/ak820-agent.status
FW=/c/Users/jdlien/AppData/Local/ak820pro/firmware
D=/c/Users/jdlien/Documents/ak820pro-f4-black-20261209
A=$ROOT/ak820-agent/target/debug/ak820.exe
J=$(cat "$ROOT/history/firmware-f4-window-20261209/last-id")
JLOC=$(sed -n 's/.*"location": *"\([^"]*\)".*/\1/p' "$FW/$J/journal.json" | head -1)
SID=$(powershell.exe -NoProfile -Command "[Security.Principal.WindowsIdentity]::GetCurrent().User.Value" | tr -d '\r')
TASK="AK820Agent-app-$SID"
say() { echo "$(date +%H:%M:%S.%3N) $*" | tee -a "$HERE/run.log"; }
fail() { say "FAILED: $*"; start_agent; exit 1; }
pause_agent() { say "Stop-ScheduledTask $TASK"; powershell.exe -NoProfile -Command "Stop-ScheduledTask -TaskName '$TASK'"; sleep 3; }
start_agent() { say "Start-ScheduledTask $TASK"; powershell.exe -NoProfile -Command "Start-ScheduledTask -TaskName '$TASK'"; }
at_j_port() { "$A" usb | grep -q "^keyboard	$JLOC	"; }
# fresh_backup NAME TOKEN: a new folder, its build that token; prints the folder.
fresh_backup() {
  local dir=$D/$1-$(date +%H%M%S) out
  [[ -e $dir ]] && return 1
  out=$("$A" firmware backup "$dir" 2>&1) || { say "  backup: $out"; return 1; }
  say "  $(echo "$out" | head -1 | sed 's/ at USB location.*->/ ->/')"
  echo "$out" | head -1 | grep -q "backed up build $2 " || { say "  not build $2"; return 1; }
  echo "$dir"
}
# same_payloads REFERENCE_DIR READBACK_DIR: the three payloads there,
# readable, identical but for their `saved` stamps.
same_payloads() {
  local f
  for f in keymap.json lighting.json profiles.json; do
    [[ -r $1/$f && -r $2/$f ]] || { say "  $f missing"; return 1; }
    diff <(grep -v '"saved"' "$1/$f") <(grep -v '"saved"' "$2/$f") > /dev/null || { say "  $f DIFFERS"; return 1; }
  done
}
[[ -n $JLOC ]] || { echo "J's location can't be read from $FW/$J/journal.json" >&2; exit 2; }
case ${1:-} in
1)
  rm -f "$HERE/step1-passed"
  at_j_port || { say "FAILED: black isn't the one keyboard at J's port"; exit 1; }
  say "before: $(grep '^health_build_token=' "$STATUS"); J is $J at its port"
  pause_agent
  say "PRESS Fn+Esc NOW (1 of 2)"
  pwsh -NoProfile -File "$HERE/send-back.ps1" -Location "$JLOC" 2>&1 | tee -a "$HERE/run.log"
  [[ ${PIPESTATUS[0]} == 0 ]] || fail "the send-back"
  sleep 3
  dir=$(fresh_backup after-j-cold 0xd9f6c353 | tail -1) || fail "the cold backup"
  [[ -d $dir ]] || fail "the cold backup"
  same_payloads "$FW/$J/backup" "$dir" || fail "J's settings after a cold start"
  say "STEP 1 PASSED: keymap, lighting and profiles after a cold start identical to J's own backup ($J)"
  touch "$HERE/step1-passed"
  start_agent
  ;;
2)
  [[ -f $HERE/step1-passed ]] || { say "FAILED: step 1 hasn't passed"; exit 1; }
  at_j_port || { say "FAILED: black isn't the one keyboard at J's port"; exit 1; }
  pause_agent
  LOG=$HERE/update.log
  : > "$LOG"
  ( "$A" firmware update --feed "$FEED" --sig "$FEED.sig" --image "$IMAGE" --test-key --flasher "$FLASHER" 2>&1 \
      | while IFS= read -r l; do printf "%s %s\n" "$(date +%H:%M:%S.%3N)" "$l"; done; echo "EXIT ${PIPESTATUS[0]}" ) >> "$LOG" &
  upd=$!
  until grep -q "Fn+Esc\|^EXIT" "$LOG" 2>/dev/null; do sleep 0.2; done
  grep -q "Fn+Esc" "$LOG" || { wait $upd; fail "the update never asked for Fn+Esc: $(tail -3 "$LOG")"; }
  say "the update asks: $(grep -o 'Put the keyboard in update mode[^"]*' "$LOG" | head -1)"
  say "PRESS Fn+Esc NOW (2 of 2)"
  wait $upd
  ID=$(sed -n 's/.* (\(cli-[0-9-]*\))$/\1/p' "$LOG" | head -1)
  say "the update ($ID): $(grep '^EXIT' "$LOG")"
  grep -q '^EXIT 0$' "$LOG" || fail "the update didn't exit 0"
  [[ -n $ID && -d $FW/$ID/backup ]] || fail "no transaction or backup for this update"
  # The dev build's hands-free cold restart: its jump, then --reboot-only.
  pwsh -NoProfile -File "$OLD/reset-black.ps1" 2>&1 | tee -a "$HERE/run.log"
  [[ ${PIPESTATUS[0]} == 0 ]] || fail "the cold restart"
  sleep 3
  dir=$(fresh_backup after-fnesc-cold 0x265f9aef | tail -1) || fail "the cold backup"
  [[ -d $dir ]] || fail "the cold backup"
  same_payloads "$FW/$ID/backup" "$dir" || fail "the settings after a cold start"
  say "STEP 2 PASSED: updated through Fn+Esc to 0x265f9aef ($ID); after a cold start identical to its own backup"
  start_agent
  ;;
*)
  echo "run.sh 1|2" >&2
  exit 2
  ;;
esac
