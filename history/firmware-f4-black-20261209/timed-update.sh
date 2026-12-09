#!/usr/bin/env bash
# One CLI update on black with an action fired at a set moment (Git Bash on
# gremlin; the Windows twin of ../firmware-f2-white-20261209/timed-update.sh):
#   timed-update.sh LOG FEED IMAGE none [--test-flip]
#   timed-update.sh LOG FEED IMAGE replace REPLACEMENT.bin
#   timed-update.sh LOG FEED IMAGE cancel           (when the jump is logged: its reply wait, up to 2.5 s, comes first)
#   timed-update.sh LOG FEED IMAGE cancel-late      (once the flasher has started: after the decision)
#   timed-update.sh LOG FEED IMAGE cancel-early     (at the journal's awaiting-bootloader)
#   timed-update.sh LOG FEED IMAGE kill-at-restore  (the CLI killed at "restoring the keymap")
# The agent must be paused. Every line is stamped with the wall clock.
set -uo pipefail
ROOT=/c/Users/jdlien/code/ak820-pro; cd "$ROOT"
LOG=$1 FEED=$2 IMAGE=$3 ACTION=$4 EXTRA=${5:-}
A=ak820-agent/target/debug/ak820.exe
FW=/c/Users/jdlien/AppData/Local/ak820pro/firmware
stamp() { while IFS= read -r l; do printf "%s %s\n" "$(date +%H:%M:%S.%3N)" "$l"; done; }
FLIP=(); [[ $ACTION == none && $EXTRA == --test-flip ]] && FLIP=(--test-flip)
: > "$LOG"
( $A firmware update --feed "$FEED" --sig "$FEED.sig" --image "$IMAGE" --confirm-unknown --test-key \
    --flasher SonixFlasherC/sonixflasher.exe "${FLIP[@]}" 2>&1 | stamp; echo "EXIT ${PIPESTATUS[0]}" ) >> "$LOG" &
id_of() { sed -n 's/.*to v[0-9.]* (\(cli-[0-9-]*\))$/\1/p' "$LOG" | head -1; }
case $ACTION in
  cancel-early)
    until id=$(id_of); [[ -n $id ]] || grep -q "^EXIT" "$LOG"; do sleep 0.01; done
    until grep -q '"phase": "awaiting-bootloader"' "$FW/$id/journal.json" 2>/dev/null || grep -q "^EXIT" "$LOG"; do sleep 0.005; done ;;
  kill-at-restore)
    until grep -q "restoring the keymap\|^EXIT" "$LOG"; do sleep 0.005; done
    id=$(id_of) ;;
  cancel-late)
    until grep -q "the flasher started\|^EXIT" "$LOG"; do sleep 0.01; done
    id=$(id_of) ;;
  replace|cancel)
    until grep -q "asked the keyboard to enter update mode\|^EXIT" "$LOG"; do sleep 0.01; done
    id=$(id_of) ;;
esac
case $ACTION in
  replace)
    cp "$EXTRA" "$FW/$id/image.bin.new" && mv -f "$FW/$id/image.bin.new" "$FW/$id/image.bin"
    echo "$(date +%H:%M:%S.%3N) TEST: $id's image.bin replaced by $(basename "$EXTRA") ($(sha256sum "$FW/$id/image.bin" | cut -c1-16)..., $(stat -c %s "$FW/$id/image.bin") bytes)" >> "$LOG" ;;
  kill-at-restore)
    powershell -NoProfile -Command "Get-Process ak820 -ErrorAction SilentlyContinue | Stop-Process -Force"
    echo "$(date +%H:%M:%S.%3N) TEST: the update's ak820 killed at its restore: phase $(grep -o '"phase": *"[a-z-]*"' "$FW/$id/journal.json")" >> "$LOG" ;;
  cancel|cancel-early|cancel-late)
    echo "$(date +%H:%M:%S.%3N) TEST: ak820 firmware cancel $id: $($A firmware cancel "$id" 2>&1)" >> "$LOG" ;;
esac
wait
cat "$LOG"
