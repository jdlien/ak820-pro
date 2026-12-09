#!/usr/bin/env bash
# One of the agent's own F2 cases on white (plans/FIRMWARE-UPDATE-PLAN.md,
# F2): an update the installed agent coordinates, torn down at a set moment.
#   agent-teardown.sh ID FEED.json IMAGE.bin SOURCE_TOKEN kickstart|reregister|before-restore
# kickstart, reregister: mid-programming, once flasher.log shows a
#   "programming N of M" line with N >= 16384 (the plan's acceptance:
#   a line with N > 0 before the teardown, a later one with N < M after
#   the replacement's own observation).
# before-restore: the job restarted (kickstart -k) once QMK is back at the
#   port and the journal still says flashed.
# Every line is stamped with the wall clock (to the millisecond).
set -uo pipefail
ID=$1 FEED=$2 IMAGE=$3 TOKEN=$4 HOW=$5
HERE=$(cd "$(dirname "$0")" && pwd)
FW="$HOME/Library/Application Support/ak820pro/firmware"
ST="$HOME/Library/Application Support/ak820pro/ak820-agent.status"
AGENTLOG="$HOME/Library/Logs/ak820pro/ak820-agent.log"
JOB=gui/$UID/com.jdlien.ak820pro.app.agent
T="$FW/$ID"
now() { perl -MTime::HiRes=time -MPOSIX=strftime -e '$t=time; printf "%s.%03d", strftime("%H:%M:%S", localtime $t), ($t-int $t)*1000'; }
say() { echo "$(now) $*"; }
phase() { python3 -c 'import json,sys
p=json.load(open(sys.argv[1]))["phase"]
print(p if isinstance(p,str) else list(p)[0])' "$T/journal.json" 2>/dev/null; }
qmk() { ioreg -p IOUSB -l -w0 | awk '
  function emit() { if (v==3141 && p==32777) print loc; v=p=loc="" }
  /\+-o /{ emit() } /"idProduct" = /{ p=$NF } /"idVendor" = /{ v=$NF } /"locationID" = /{ loc=$NF }
  END { emit() }' | head -1; }
apid() { launchctl print $JOB | awk '/^\tpid = /{print $3}'; }
say "agent PID before: $(apid)"
"$HERE/agent-request.sh" "$ID" "$FEED" "$IMAGE" "$TOKEN" || exit 1
case $HOW in
kickstart|reregister)
  until [[ -f "$T/attempt-1/flasher.log" ]]; do sleep 0.05; done
  say "attempt-1 started: $(tr -d '\n ' < "$T/attempt-1/writer.json" 2>/dev/null | grep -o '"pid":[0-9]*,"start_sec":[0-9]*,"start_usec":[0-9]*')"
  until line=$(awk '/^programming [0-9]+ of [0-9]+ bytes at/ && $2 >= 16384 {print; exit}' "$T/attempt-1/flasher.log"); [[ -n $line ]]; do sleep 0.02; done
  say "flasher.log before the teardown: $(grep -c 'Flashing device' "$T/attempt-1/flasher.log") 'Flashing device' line(s); last: $line"
  wpid=$(tr -d '\n ' < "$T/attempt-1/writer.json" | sed -n 's/.*"pid":\([0-9]*\).*/\1/p')
  if [[ $HOW == kickstart ]]; then
    say "launchctl kickstart -k $JOB (phase $(phase))"; launchctl kickstart -k $JOB
  else
    say "the app's own unregister and register (phase $(phase)):"
    "/Applications/AK820 Agent.app/Contents/MacOS/AK820 Agent" --test-reregister 2>&1 | sed 's/^/    /'
  fi
  say "writer PID $wpid after the teardown: $(ps -p $wpid -o pid=,lstart= || echo GONE)"
  say "agent PID after: $(apid)" ;;
before-restore)
  until [[ $(phase) == flashed ]]; do sleep 0.02; done
  say "journal at flashed; waiting for QMK at the port"
  until q=$(qmk); [[ -n $q ]]; do sleep 0.02; done
  p=$(phase)
  say "QMK back at location $q; journal at $p"
  if [[ $p != flashed ]]; then say "TOO LATE: the restore began first; this run doesn't count"; fi
  say "launchctl kickstart -k $JOB"; launchctl kickstart -k $JOB
  say "after the kill: journal at $(phase); agent PID $(apid)" ;;
esac
until p=$(phase); [[ $p == done || $p == failed || $p == held || $p == cancelled ]]; do sleep 0.5; done
say "ended: $p"
python3 - "$T/journal.json" <<'PY'
import json, sys
j = json.load(open(sys.argv[1]))
print("  attempts", j["attempts"], "exits", j.get("exits"), "phase", j["phase"])
for n in j.get("notes", []): print("  note:", n)
PY
echo "  flasher.log:"; grep -E "^programming|Flashing device|Checksum|checksum" "$T/attempt-1/flasher.log" | sed 's/^/    /'
echo "  agent log:"; grep -F "$ID" "$AGENTLOG" | sed 's/^/    /'
echo "  status: pid=$(sed -n 's/^pid=//p' "$ST")"
ls "$T" | tr '\n' ' '; echo
