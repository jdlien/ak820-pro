#!/usr/bin/env bash
# Restart white's MCU with no hands: the dev build's raw-HID jump into the
# ROM bootloader, then the fork's --reboot-only (nothing erased). The
# settings come back from the emulated EEPROM in flash, as after a power cut.
# The agent must be paused. Reads the IORegistry only (no HID enumeration).
set -euo pipefail
ROOT=/Users/jdlien/code/ak820-pro
cd "$ROOT"
dev() { ioreg -p IOUSB -l -w0 | awk -v pid="$1" '
  function emit() { if (v==3141 && p==pid) print loc, id; v=p=loc="" }
  /\+-o /{ emit(); if (match($0, /id 0x[0-9a-f]+/)) id=substr($0, RSTART+3, RLENGTH-3) }
  /"idProduct" = /{ p=$NF } /"idVendor" = /{ v=$NF } /"locationID" = /{ loc=$NF }
  END { emit() }'; }
venv/bin/python hostagent/ak820bootloader.py || { echo "jump failed ($?)"; exit 1; }
for i in $(seq 1 100); do b=$(dev 28992 | head -1); [[ -n $b ]] && break; sleep 0.2; done
[[ -n ${b:-} ]] || { echo "no 0C45:7140 after 20 s"; exit 1; }
read -r loc id <<< "$b"
echo "$(date +%T) bootloader at location $loc, registry id $id"
SonixFlasherC/sonixflasher --vidpid 0c45/7140 --location "$loc" --reboot-only --registry-id "$((id))"
for i in $(seq 1 100); do q=$(dev 32777 | head -1); [[ -n $q ]] && break; sleep 0.2; done
[[ -n ${q:-} ]] || { echo "QMK not back after 20 s"; exit 1; }
echo "$(date +%T) QMK back: $q"
