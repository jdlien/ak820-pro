#!/usr/bin/env bash
# S1 part two on the installed app (history/firmware-s1-launchd-20261208/
# README.md, "Owed: part two"): the fork's --test-writer 60, started by the
# agent as a flash's writer is, through one teardown.
#   s1.sh ID kickstart | s1.sh ID reregister
set -uo pipefail
ID=$1 HOW=$2
FW="$HOME/Library/Application Support/ak820pro/firmware"
AGENTLOG="$HOME/Library/Logs/ak820pro/ak820-agent.log"
JOB=gui/$UID/com.jdlien.ak820pro.app.agent
say() { echo "$(date +%H:%M:%S) $*"; }
mkdir -p "$FW/writer-tests" "$FW/requests" && touch "$FW/writer-tests/allow"
say "agent PID before: $(launchctl print $JOB | awk '/^\tpid = /{print $3}')"
: > "$FW/requests/.$ID.tmp" && mv "$FW/requests/.$ID.tmp" "$FW/requests/$ID.writer-test"
say "wrote requests/$ID.writer-test"
until line=$(grep "writer test $ID: started PID" "$AGENTLOG"); do sleep 0.2; done
say "agent log: ${line#* * }"
N=$(sed -n "s/.*writer test $ID: started PID \([0-9]*\).*/\1/p" <<< "$line")
sleep 10
say "writer PID $N alive before the teardown: $(ps -p $N -o pid=,lstart= || echo NO)"
case $HOW in
  kickstart) say "launchctl kickstart -k $JOB"; launchctl kickstart -k $JOB ;;
  reregister) say "the app's own unregister and register:"
     "/Applications/AK820 Agent.app/Contents/MacOS/AK820 Agent" --test-reregister 2>&1 | sed 's/^/    /' ;;
esac
sleep 1
say "writer PID $N alive after the teardown: $(ps -p $N -o pid=,lstart= || echo NO)"
say "agent PID after: $(launchctl print $JOB | awk '/^\tpid = /{print $3}')"
until grep -q "writer test $ID: its launcher" "$AGENTLOG" || [[ -e "$FW/writer-tests/$ID/reconciled" ]]; do sleep 0.2; done
say "agent log: $(grep "writer test $ID: its launcher" "$AGENTLOG" | tail -1)"
until [[ -e "$FW/writer-tests/$ID/reconciled" ]]; do sleep 1; done
say "agent log: $(grep "writer test $ID: launched by" "$AGENTLOG" | tail -1)"
say "evidence: $(ls "$FW/writer-tests/$ID" | tr '\n' ' ')"
