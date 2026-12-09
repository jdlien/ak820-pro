#!/usr/bin/env bash
# After an agent case: the writer's evidence, then a restart (agent paused)
# and the read-back against that update's own backup.
#   agent-readback.sh ID
set -uo pipefail
ID=$1; HERE=$(cd "$(dirname "$0")" && pwd)
T="$HOME/Library/Application Support/ak820pro/firmware/$ID"
A=/Users/jdlien/code/ak820-pro/ak820-agent/target/debug/ak820
for a in "$T"/attempt-*; do
  echo "$(basename "$a") writer:  $(tr -d '\n ' < "$a/writer.json" | grep -o '"pid":[0-9]*,"start_sec":[0-9]*,"start_usec":[0-9]*')"
  echo "$(basename "$a") result:  $(tr -d '\n ' < "$a/writer-result.json" | grep -o '"pid":[0-9]*,"start_sec":[0-9]*,"start_usec":[0-9]*,"mode":"[a-z]*","exit":[0-9]*,"stage":"[a-z]*"')"
done
launchctl kill SIGSTOP gui/$UID/com.jdlien.ak820pro.app.agent
"$HERE/reset-white.sh" > "$HERE/$ID-reset.log" 2>&1; tail -1 "$HERE/$ID-reset.log"; sleep 2
RB=~/Documents/ak820pro-f2-white-20261209/readbacks/$ID; rm -rf "$RB"
$A firmware backup "$RB" --anyway >/dev/null 2>&1
python3 - "$T/backup" "$RB" <<'PY'
import json,sys,os
def strip(o):
    if isinstance(o,dict): return {k:strip(v) for k,v in o.items() if k not in ("saved","_comment","decoded")}
    if isinstance(o,list): return [strip(x) for x in o]
    return o
for f in ("keymap.json","lighting.json","profiles.json"):
    a=strip(json.load(open(os.path.join(sys.argv[1],f)))); b=strip(json.load(open(os.path.join(sys.argv[2],f))))
    print("after a restart:", f, "identical" if a==b else "DIFFERS")
PY
$A health 2>&1 | grep build_token
launchctl kill SIGCONT gui/$UID/com.jdlien.ak820pro.app.agent && echo "agent resumed"
