#!/usr/bin/env python3
"""Write firmware-release.json, the signed feed AK820 Agent updates keyboards
from (plans/FIRMWARE-UPDATE-PLAN.md, "The firmware feed").

    firmware_feed.py STAGE TABLE ASSETS_CRC CONFIG_H > firmware-release.json

STAGE holds a firmware release's firmware-manifest.json and the .bin files it
names; TABLE is ak820-agent/firmware-releases.json (the history, every row
with its assets_crc); CONFIG_H is the board's config.h at the release's
commit (the macro buffer; the VIA layers are QMK's default 4 unless it sets
them). Every build's SHA-256 is checked against its file here. The release
scripts sign the output and check it with `ak820 firmware check-feed`.
"""
import hashlib
import json
import os
import re
import sys

stage, table_path, crc, cfg = sys.argv[1:5]
m = json.load(open(os.path.join(stage, "firmware-manifest.json")))
text = open(cfg).read()
macro = re.search(r"^#define\s+DYNAMIC_KEYMAP_MACRO_EEPROM_SIZE\s+(\d+)", text, re.M)
layers = re.search(r"^#define\s+DYNAMIC_KEYMAP_LAYER_COUNT\s+(\d+)", text, re.M)
if not macro:
    sys.exit(f"{cfg}: no DYNAMIC_KEYMAP_MACRO_EEPROM_SIZE")
if not re.fullmatch(r"[0-9a-f]{8}", crc):
    sys.exit(f"the assets CRC {crc!r} isn't 8 hex digits")
table = json.load(open(table_path))["builds"]
missing = [r for r in table if not re.fullmatch(r"[0-9a-f]{8}", r.get("assets_crc", ""))]
if missing:
    sys.exit(f"firmware-releases.json rows without an assets_crc: {missing}")
builds = []
for b in m["builds"]:
    path = os.path.join(stage, b["bin"])
    data = open(path, "rb").read()
    if hashlib.sha256(data).hexdigest() != b["sha256"]:
        sys.exit(f"{path}: its SHA-256 isn't the manifest's")
    row = [r for r in table if r["tag"] == m["tag"] and r["flavor"] == b["flavor"]]
    if [r["token"] for r in row] != [b["token"]] or row[0]["assets_crc"] != crc:
        sys.exit(f"firmware-releases.json's {m['tag']} {b['flavor']} row isn't this build's ({b['token']}, {crc}): {row}")
    builds.append({"flavor": b["flavor"], "file": b["bin"], "token": b["token"], "length": len(data),
                   "sha256": b["sha256"], "layers": int(layers.group(1)) if layers else 4,
                   "macro_buffer": int(macro.group(1))})
feed = {
    "schema": 1,
    "tag": m["tag"],
    "assets_crc": crc,
    "builds": builds,
    "history": [{"tag": r["tag"], "flavor": r["flavor"], "token": r["token"], "assets_crc": r["assets_crc"]} for r in table],
}
print(json.dumps(feed, indent=1))
