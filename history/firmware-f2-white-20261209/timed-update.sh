#!/usr/bin/env bash
# One CLI update on white with an action fired the moment the keyboard is
# asked into update mode (the window before the flasher starts):
#   timed-update.sh LOG FEED IMAGE replace REPLACEMENT.bin
#   timed-update.sh LOG FEED IMAGE cancel
#   timed-update.sh LOG FEED IMAGE kill-at-restore
#   timed-update.sh LOG FEED IMAGE cancel-early   (at the journal's awaiting-bootloader)
# The agent must be paused. Every line is stamped with the wall clock.
set -uo pipefail
ROOT=/Users/jdlien/code/ak820-pro; cd "$ROOT"
LOG=$1 FEED=$2 IMAGE=$3 ACTION=$4 REPL=${5:-}
A=ak820-agent/target/debug/ak820
FW="$HOME/Library/Application Support/ak820pro/firmware"
stamp() { while IFS= read -r l; do printf "%s %s\n" "$(gdate +%H:%M:%S.%3N 2>/dev/null || date +%H:%M:%S)" "$l"; done; }
: > "$LOG"
( $A firmware update --feed "$FEED" --sig "$FEED.sig" --image "$IMAGE" --confirm-unknown --test-key --anyway \
    --flasher SonixFlasherC/sonixflasher 2>&1 | stamp; echo "EXIT ${PIPESTATUS[0]}" ) >> "$LOG" &
if [[ $ACTION == cancel-early ]]; then
  # The moment the journal says it waits for update mode (before the jump).
  until id=$(sed -n 's/.*to v[0-9.]* (\(cli-[0-9-]*\))$/\1/p' "$LOG" | head -1); [[ -n $id ]] || grep -q "^EXIT" "$LOG"; do sleep 0.01; done
  until grep -q '"phase": "awaiting-bootloader"' "$FW/$id/journal.json" 2>/dev/null || grep -q "^EXIT" "$LOG"; do sleep 0.005; done
elif [[ $ACTION == kill-at-restore ]]; then
  until grep -q "restoring the keymap\|^EXIT" "$LOG"; do sleep 0.005; done
  id=$(sed -n 's/.*to v[0-9.]* (\(cli-[0-9-]*\))$/\1/p' "$LOG" | head -1)
else
  until grep -q "asked the keyboard to enter update mode\|^EXIT" "$LOG"; do sleep 0.02; done
  id=$(sed -n 's/.*to v[0-9.]* (\(cli-[0-9-]*\))$/\1/p' "$LOG" | head -1)
fi
case $ACTION in
  replace)
    cp "$REPL" "$FW/$id/image.bin.new" && mv -f "$FW/$id/image.bin.new" "$FW/$id/image.bin"
    echo "$(date +%H:%M:%S) TEST: $id's image.bin replaced by $(basename "$REPL") ($(shasum -a 256 "$FW/$id/image.bin" | cut -c1-16)...)" >> "$LOG" ;;
  kill-at-restore)
    pkill -KILL -f "target/debug/ak820 firmware update"
    echo "$(date +%H:%M:%S) TEST: the update's ak820 killed (SIGKILL) at its restore: phase $(grep -o '"phase": *"[a-z-]*"' "$FW/$id/journal.json")" >> "$LOG" ;;
  cancel|cancel-early)
    echo "$(date +%H:%M:%S) TEST: ak820 firmware cancel $id: $($A firmware cancel "$id" 2>&1)" >> "$LOG" ;;
esac
wait
