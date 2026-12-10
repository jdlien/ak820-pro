#!/usr/bin/env bash
# Hand the installed agent one update request, as the app writes it
# (fw_agent.rs's AppRequest): the feed's exact text, its signature, and the
# image. For the agent's own F2 cases, with a feed JD signed with the
# release key (feed-dev-*.json and .sig in ~/Documents/ak820pro-f2-white-20261209/).
#   agent-request.sh ID FEED.json IMAGE.bin [SOURCE_TOKEN [SOURCE_ID]]
# (the status file's token by default: it can lag a flash by minutes)
set -euo pipefail
ID=$1 FEED=$2 IMAGE=$3 TOKEN=${4:-} SOURCE_ID=${5:-}
FW="$HOME/Library/Application Support/ak820pro/firmware"
ST="$HOME/Library/Application Support/ak820pro/ak820-agent.status"
token=${TOKEN:-$(sed -n 's/^health_build_token=//p' "$ST")}
loc=$(ioreg -p IOUSB -l -w0 | awk '
  function emit() { if (v==3141 && p==32777) print loc; v=p=loc="" }
  /\+-o /{ emit() } /"idProduct" = /{ p=$NF } /"idVendor" = /{ v=$NF } /"locationID" = /{ loc=$NF }
  END { emit() }' | head -1)
[[ -n $token && -n $loc ]] || { echo "no board token ($token) or location ($loc)"; exit 1; }
python3 - "$ID" "$FEED" "$IMAGE" "$token" "$loc" "$FW/requests" "$SOURCE_ID" <<'PY'
import json, os, sys, time
rid, feed, image, token, loc, inbox, sid = sys.argv[1:]
f = json.load(open(feed))
req = {"id": rid, "source_token": token, "location": loc, "tag": f["tag"], "flavor": "daily",
       "unknown_confirmed": True, "macros_dropped_ok": False, "expires": int(time.time()) + 600,
       "image": os.path.abspath(image),
       "feed": open(feed).read(), "feed_sig": open(feed + ".sig").read().strip()}
if sid:
    req["source_id"] = int(sid)
os.makedirs(inbox, exist_ok=True)
tmp = os.path.join(inbox, f".{rid}.tmp")
open(tmp, "w").write(json.dumps(req))
os.rename(tmp, os.path.join(inbox, rid + ".json"))
print(f"{time.strftime('%H:%M:%S')} request {rid}: {token} at {loc} to {f['tag']} ({os.path.basename(image)})")
PY
