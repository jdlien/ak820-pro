#!/usr/bin/env bash
# After a run: black's MCU restarted with no hands (reset-black.ps1, in
# PowerShell 7: Windows PowerShell 5 refuses scripts here), then its settings
# backed up and compared, ignoring the `saved` stamps, with the newest
# update's own backup set (what that update restored), as the Mac's runs
# compared. NAME names the read-back's folder.
set -uo pipefail
ROOT=/c/Users/jdlien/code/ak820-pro; cd "$ROOT"
NAME=$1
D=/c/Users/jdlien/Documents/ak820pro-f4-black-20261209
FW=/c/Users/jdlien/AppData/Local/ak820pro/firmware
pwsh -NoProfile -File history/firmware-f4-black-20261209/reset-black.ps1 2>&1 | grep -E "bootloader at|QMK back|ERROR|exited|Exception|throw" | sed 's/PCIROOT.*USB(/..USB(/'
ak820-agent/target/debug/ak820.exe firmware backup "$D/$NAME" | head -1 | sed 's/ at USB location.*->/ ->/'
id=$(ls -t "$FW" | grep '^cli-' | head -1 | tr -d '/')
same=1
for f in keymap.json lighting.json profiles.json; do
  if ! diff <(grep -v '"saved"' "$FW/$id/backup/$f") <(grep -v '"saved"' "$D/$NAME/$f") >/dev/null; then echo "  $f DIFFERS from $id's backup"; same=0; fi
done
[[ $same == 1 ]] && echo "  keymap, lighting and profiles identical to $id's own backup after a cold restart"
