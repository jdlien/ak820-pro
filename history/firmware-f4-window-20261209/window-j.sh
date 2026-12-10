#!/usr/bin/env bash
# The firmware window's first real run on black (codex's verdict (a), JD's
# go, 12-09): the debug app's window (d07e239, --fw-open) on v0.6.0's own
# signed feed, through the installed agent; the agent's task stopped and
# started again mid-programming (J). Run with the window open on its first
# page. Prints the evidence codex asked for: nonzero progress before the
# Stop, the writer's PID and start time alive after it, a later progress line
# short of the total, then the end.
#   window-j.sh LOG
set -uo pipefail
HERE=/c/Users/jdlien/code/ak820-pro/history/firmware-f4-window-20261209
LOG=$1
FW=/c/Users/jdlien/AppData/Local/ak820pro/firmware
STATUS=/c/Users/jdlien/AppData/Local/ak820pro/ak820-agent.status
AGENT_LOG=/c/Users/jdlien/AppData/Local/ak820pro/ak820-agent.log
SID=$(powershell.exe -NoProfile -Command "[Security.Principal.WindowsIdentity]::GetCurrent().User.Value" | tr -d '\r')
TASK="AK820Agent-app-$SID"
say() { echo "$(date +%H:%M:%S.%3N) $*" | tee -a "$LOG"; }
alive() { powershell.exe -NoProfile -Command "[bool](Get-Process -Id $1 -ErrorAction SilentlyContinue)" | tr -d '\r'; }
: > "$LOG"
lines_before=$(wc -l < "$AGENT_LOG")
known=$(ls "$FW" | grep '^app-' | sort)
say "task $TASK; agent $(grep '^pid=' "$STATUS"); board $(grep '^health_build_token=' "$STATUS")"
pwsh -NoProfile -File "$HERE/click.ps1" -Button 100 | tee -a "$LOG"
# The new transaction: an app- directory that wasn't there.
id=""
for _ in $(seq 1 600); do
  id=$(comm -13 <(echo "$known") <(ls "$FW" | grep '^app-' | sort) | head -1 | tr -d '/')
  [[ -n $id ]] && break
  sleep 0.1
done
[[ -z $id ]] && { say "no transaction in 60 s"; ls "$FW/requests" | tee -a "$LOG"; exit 1; }
say "claimed: $id"
A=$FW/$id/attempt-1
until grep -q 'programming 32768 of' "$A/flasher.log" 2>/dev/null; do
  if grep -q '"phase": *"\(failed\|held\|cancelled\|done\)"' "$FW/$id/journal.json" 2>/dev/null; then say "ended before programming: $(grep -o '"phase": *[^,]*' "$FW/$id/journal.json")"; exit 1; fi
  sleep 0.05
done
agent=$(sed -n 's/^pid=//p' "$STATUS" | tr -d '\r')
say "progress before the Stop: $(grep 'programming ' "$A/flasher.log" | tail -1)"
say "writer.json: $(cat "$A/writer.json")"
say "coordinator: $(cat "$A/coordinator" 2>/dev/null)"
wpid=$(sed -n 's/.*"pid": *\([0-9]*\).*/\1/p' "$A/writer.json")
say "Stop-ScheduledTask $TASK (agent PID $agent)"
powershell.exe -NoProfile -Command "Stop-ScheduledTask -TaskName '$TASK'"
for _ in $(seq 1 100); do [[ $(alive "$agent") == False ]] && break; sleep 0.2; done
say "agent $agent alive: $(alive "$agent"); writer $wpid alive: $(alive "$wpid"); progress: $(grep 'programming ' "$A/flasher.log" | tail -1)"
sleep 2
say "Start-ScheduledTask $TASK"
powershell.exe -NoProfile -Command "Start-ScheduledTask -TaskName '$TASK'"
for _ in $(seq 1 50); do
  new=$(sed -n 's/^pid=//p' "$STATUS" | tr -d '\r')
  [[ -n $new && $new != "$agent" ]] && break
  sleep 0.2
done
say "new agent $new; writer $wpid alive: $(alive "$wpid"); progress: $(grep 'programming ' "$A/flasher.log" | tail -1)"
for _ in $(seq 1 900); do
  grep -q '"phase": *"\(done\|failed\|cancelled\)"\|"held"' "$FW/$id/journal.json" 2>/dev/null && break
  sleep 0.2
done
say "journal: $(grep -o '"phase": *\({[^}]*}\|"[a-z-]*"\)' "$FW/$id/journal.json")"
say "attempts: $(grep -o '"attempts": *[0-9]*' "$FW/$id/journal.json"); target $(grep -o '"target_token": *"[^"]*"' "$FW/$id/journal.json")"
say "programming lines after the Stop:"
grep 'programming \|succesfully\|Rebooting' "$A/flasher.log" | tail -6 | tee -a "$LOG"
say "writer-result.json: $(cat "$A/writer-result.json" 2>/dev/null)"
say "exit-status: $(cat "$A/exit-status" 2>/dev/null || echo none: its launcher was stopped)"
say "the agent's log since:"
tail -n +"$((lines_before + 1))" "$AGENT_LOG" | grep -i 'firmware\|update\|writer\|recover\|started\|stopp' | tee -a "$LOG"
echo "$id" > "$HERE/last-id"
