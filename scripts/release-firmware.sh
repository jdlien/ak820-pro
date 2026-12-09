#!/usr/bin/env bash
# Upload this checkout's firmware artifacts to the GitHub Release for a tag.
#
#   scripts/release-firmware.sh v0.1.0
#
# CI (.github/workflows/release.yml) creates the Release from the tag with the
# agent zip. The firmware is built HERE, with the pinned MSYS2 toolchain that
# is not worth reproducing on a runner, and this script puts it on the same
# Release:
#
#   ak820pro-via.bin          the daily build, for the common panel revision
#   ak820pro-via-fpb.bin      the fpb build, for the other one (when built)
#   flash_assets.bin          the LCD asset image (assets-src/current/)
#   via.json                  the VIA definition matching the firmware
#   FIRMWARE.txt              provenance: commit, branch, which artifacts
#   firmware-sha256sums.txt
#   firmware-release.json     the signed feed AK820 Agent updates from
#   firmware-release.json.sig (plans/FIRMWARE-UPDATE-PLAN.md): this release's
#                             builds and every released build's token and
#                             assets CRC, signed with Sparkle's key (JD's
#                             keychain, account ak820-agent), so the upload runs
#                             in JD's own Terminal on the Mac, as
#                             release-macos.sh does
#
# Provenance rules, every one a refusal rather than a warning:
#   - the firmware clone's HEAD must equal deps.lock's pin, so someone building
#     from the tag gets the same source;
#   - the clone must be clean -- build.sh stamps a dirty tree "-dirty", and a
#     -dirty artifact is never shipped;
#   - the artifact must be a clean build of that HEAD in ak820pro-builds/out/
#     (the newest such: clean builds of one commit hash identically here, which
#     is what makes "newest" safe);
#   - this checkout must be at the tag, or FIRMWARE.txt would lie.
# A missing fpb build is a warning: that panel revision gets nothing this time.
#
# Runs from Git Bash or the MSYS2 shell; needs gh (GitHub CLI) logged in.
set -euo pipefail

die() { echo "release-firmware: $*" >&2; exit 1; }
warn() { echo "release-firmware: WARNING $*" >&2; }

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# --prepare <tag>, before tagging: choose and check the builds, write their
# rows into ak820-agent/firmware-releases.json and stop for a commit, which
# the tag then goes on, so every build from the tag embeds the table (Warren's
# plan, codex N6). Without it, from the tag: check those committed rows against
# the staged builds and upload, writing nothing tracked.
PREPARE=0
if [[ ${1:-} == --prepare ]]; then PREPARE=1; shift; fi
TAG=${1:-}
[[ -n $TAG ]] || die "usage: $0 [--prepare] <tag>   (e.g. v0.1.0)"
FW=$ROOT/qmk_firmware-ak820pro
OUT=$ROOT/ak820pro-builds/out
command -v gh >/dev/null || die "gh (GitHub CLI) is not on PATH"
[[ -d $FW/.git ]] || die "no firmware clone at $FW -- ./setup.sh first"

# --- provenance -------------------------------------------------------------
head=$(git -C "$FW" rev-parse HEAD)
short=$(git -C "$FW" rev-parse --short HEAD)   # build.sh names artifacts with the same call
pin=$(awk '$1 == "qmk_firmware-ak820pro" { print $4 }' "$ROOT/deps.lock")
[[ $head == "$pin" ]] || die "firmware HEAD $short is not deps.lock's pin ${pin:0:8}; move the pin (and re-verify on hardware) before releasing"
if [[ -n $(git -C "$FW" status --porcelain --untracked-files=no) ]]; then
    git -C "$FW" status --short --untracked-files=no >&2
    die "the firmware clone is dirty; commit or stash before releasing (a -dirty artifact is never shipped)"
fi
if [[ $PREPARE == 0 ]]; then
    at=$(git -C "$ROOT" describe --tags --exact-match 2>/dev/null || true)
    [[ $at == "$TAG" ]] || die "this checkout is not at $TAG (git describe says '${at:-no tag}'); check the tag out first"
fi
# The parent checkout clean too, not only the firmware's (Warren's plan, codex): the
# assets, via.json and this script come from it.
if [[ -n $(git -C "$ROOT" status --porcelain --untracked-files=no) ]]; then
    git -C "$ROOT" status --short --untracked-files=no >&2
    die "this checkout is dirty; the release is made from the tag as committed"
fi
# Untracked files count too, but only under what a release is built from (the
# bench's untracked captures in history/ don't): Warren's plan, codex R6.
inputs=(ak820-agent scripts .github site deps.lock assets-src)
if [[ -n $(git -C "$ROOT" status --porcelain --untracked-files=all -- "${inputs[@]}") ]]; then
    git -C "$ROOT" status --short --untracked-files=all -- "${inputs[@]}" >&2
    die "untracked files under the release's inputs; commit, ignore or remove them first"
fi

# newest clean build of HEAD for a flavour, or nothing
pick() { ls -t "$OUT"/via-"$1"-"$short"-2*.bin 2>/dev/null | grep -v -- '-dirty-' | head -1 || true; }
daily=$(pick daily)
fpb=$(pick fpb)
[[ -n $daily ]] || die "no clean daily build of $short in $OUT -- ./build.sh daily first"
[[ -n $fpb ]] || warn "no fpb build of $short in $OUT (./build.sh fpb); the other panel revision gets no binary this release"
assets=$ROOT/assets-src/current/flash_assets.bin
via=$FW/keyboards/a_jazz/ak820pro/via.json
[[ -f $assets ]] || die "missing $assets"
[[ -f $via ]] || die "missing $via"

crc32() {
    local py
    for py in python3 python; do
        command -v "$py" >/dev/null || continue
        "$py" -c 'import sys,zlib;print("%08x" % zlib.crc32(open(sys.argv[1],"rb").read()))' "$1" 2>/dev/null && return 0
    done
    echo '?'
}

# --- stage ------------------------------------------------------------------
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp "$daily" "$stage/ak820pro-via.bin"
[[ -n $fpb ]] && cp "$fpb" "$stage/ak820pro-via-fpb.bin"
cp "$assets" "$stage/flash_assets.bin"
cp "$via" "$stage/via.json"
{
    echo "AK820 Pro firmware artifacts for $TAG"
    echo
    echo "firmware   $head"
    echo "           $(git -C "$FW" log -1 --format='%ci  %s' HEAD)"
    echo "branch     $(git -C "$FW" branch --show-current)  (github.com/jdlien/qmk_firmware)"
    echo "chibios    $(git -C "$FW" rev-parse HEAD:lib/chibios-contrib 2>/dev/null || echo '?')  (lib/chibios-contrib gitlink)"
    echo
    echo "ak820pro-via.bin       <- $(basename "$daily")"
    if [[ -n $fpb ]]; then
        echo "ak820pro-via-fpb.bin   <- $(basename "$fpb")"
    else
        echo "ak820pro-via-fpb.bin   not built for this release"
    fi
    echo "flash_assets.bin       <- assets-src/current/flash_assets.bin  (crc32 $(crc32 "$assets"))"
    echo "via.json               <- keyboards/a_jazz/ak820pro/via.json"
    echo
    echo "Flash: Fn+Esc for the bootloader (0C45:7140), then"
    echo "  sonixflasher --vidpid 0c45/7140 --file ak820pro-via.bin"
    echo "Assets (erases first -- check 'ak820ctl info' answers), then power-cycle:"
    echo "  ak820ctl flash write 0x0CE0000 flash_assets.bin"
    echo "Read README.md, 'Before you flash', before either."
} > "$stage/FIRMWARE.txt"
# The firmware manifest: each uploaded build's token (health page 6) from its
# own build record, so an agent can tell which release a board runs. Agreed with
# Warren (MAC-APP-PLAN.md, WINDOWS-INSTALLER-PLAN.md, O3). Its rows go into the
# committed ak820-agent/firmware-releases.json too (below), which the apps embed.
python3 - "$TAG" "$stage" "$daily" "${fpb:-}" "$pin" > "$stage/firmware-manifest.json" <<'PY'
import hashlib, json, sys
tag, stage, daily, fpb, pin = sys.argv[1:6]
builds = []
for flavor, src, name in (("daily", daily, "ak820pro-via.bin"), ("fpb", fpb, "ak820pro-via-fpb.bin")):
    if not src:
        continue
    rec = json.load(open(src[:-4] + ".json"))
    sha = hashlib.sha256(open(f"{stage}/{name}", "rb").read()).hexdigest()
    # The record must describe the very file uploaded (Warren's plan, codex): its
    # hash, a clean build, deps.lock's pinned commit, the flavour, a token.
    problems = [why for ok, why in (
        (rec.get("flavor") == flavor, f"flavour {rec.get('flavor')!r}, not {flavor!r}"),
        (bool(rec.get("token")), "no token"),
        (rec.get("bin_sha256") == sha, f"bin_sha256 {rec.get('bin_sha256')} isn't the uploaded file's {sha}"),
        (rec.get("dirty") is False, f"dirty {rec.get('dirty')!r}"),
        (rec.get("git_head") == pin, f"git_head {rec.get('git_head')} isn't deps.lock's pin {pin}"),
    ) if not ok]
    if problems:
        sys.exit(f"{src}: its build record doesn't match: " + "; ".join(problems))
    builds.append({"flavor": flavor, "token": rec["token"], "bin": name, "sha256": sha, "git_head": rec["git_head"]})
print(json.dumps({"tag": tag, "builds": builds}, indent=2))
PY
( cd "$stage" && sha256sum ak820pro-via.bin ${fpb:+ak820pro-via-fpb.bin} flash_assets.bin via.json firmware-manifest.json > firmware-sha256sums.txt )
cat "$stage/FIRMWARE.txt"
echo
cat "$stage/firmware-sha256sums.txt"
echo
# The committed table the apps embed (ak820-agent/firmware-releases.json):
# --prepare writes this release's rows and stops for a commit; the upload only
# checks that the committed rows are exactly the staged builds'.
python3 - "$stage/firmware-manifest.json" "$ROOT/ak820-agent/firmware-releases.json" "$PREPARE" "$(crc32 "$assets")" <<'PY'
import json, sys
m = json.load(open(sys.argv[1])); path = sys.argv[2]; prepare = sys.argv[3] == "1"; crc = sys.argv[4]
table = json.load(open(path))
want = sorted((m["tag"], b["flavor"], b["token"], crc) for b in m["builds"])
have = sorted((b["tag"], b["flavor"], b["token"], b.get("assets_crc")) for b in table["builds"] if b["tag"] == m["tag"])
if have == want:
    print(f"ak820-agent/firmware-releases.json: {m['tag']}'s rows are committed and match")
elif not prepare:
    sys.exit(f"ak820-agent/firmware-releases.json has {have} for {m['tag']}, the builds are {want}: run --prepare before tagging")
elif have:
    sys.exit(f"ak820-agent/firmware-releases.json already has other rows for {m['tag']}: {have}; fix it by hand")
else:
    table["builds"] += [{"tag": t, "flavor": f, "token": k, "assets_crc": c} for t, f, k, c in want]
    open(path, "w").write(json.dumps(table, indent=2) + "\n")
    print(f"ak820-agent/firmware-releases.json: {len(want)} row(s) added for {m['tag']}")
PY
if [[ $PREPARE == 1 ]]; then
    echo
    echo "prepared $TAG: commit ak820-agent/firmware-releases.json, tag that commit $TAG, push both, then run $0 $TAG from the tag"
    exit 0
fi

# --- the signed feed (plans/FIRMWARE-UPDATE-PLAN.md, F-A) --------------------
# This release's builds (each one's length, SHA-256, VIA layers and macro
# buffer) and the committed table as the history, every row with its assets
# CRC. Signed over its final bytes with Sparkle's key, and checked with the
# agent's own pinned key before anything is uploaded.
cfg=$FW/keyboards/a_jazz/ak820pro/config.h
python3 - "$stage" "$ROOT/ak820-agent/firmware-releases.json" "$(crc32 "$assets")" "$cfg" > "$stage/firmware-release.json" <<'PY'
import json, os, re, sys
stage, table_path, crc, cfg = sys.argv[1:5]
m = json.load(open(f"{stage}/firmware-manifest.json"))
text = open(cfg).read()
macro = re.search(r"^#define\s+DYNAMIC_KEYMAP_MACRO_EEPROM_SIZE\s+(\d+)", text, re.M)
layers = re.search(r"^#define\s+DYNAMIC_KEYMAP_LAYER_COUNT\s+(\d+)", text, re.M)
if not macro:
    sys.exit(f"{cfg}: no DYNAMIC_KEYMAP_MACRO_EEPROM_SIZE")
table = json.load(open(table_path))["builds"]
missing = [r for r in table if not re.fullmatch(r"[0-9a-f]{8}", r.get("assets_crc", ""))]
if missing:
    sys.exit(f"firmware-releases.json rows without an assets_crc: {missing}")
feed = {
    "schema": 1,
    "tag": m["tag"],
    "assets_crc": crc,
    "builds": [{"flavor": b["flavor"], "file": b["bin"], "token": b["token"],
                "length": os.path.getsize(f"{stage}/{b['bin']}"), "sha256": b["sha256"],
                "layers": int(layers.group(1)) if layers else 4, "macro_buffer": int(macro.group(1))}
               for b in m["builds"]],
    "history": [{"tag": r["tag"], "flavor": r["flavor"], "token": r["token"], "assets_crc": r["assets_crc"]} for r in table],
}
print(json.dumps(feed, indent=1))
PY
SIGN_UPDATE="$(find "$ROOT/ak820-agent/macos-app/.build/artifacts" -name sign_update -type f 2>/dev/null | head -1)"
[[ -x $SIGN_UPDATE ]] || die "Sparkle's sign_update not found (cd ak820-agent/macos-app && swift package resolve)"
"$SIGN_UPDATE" -p --account ak820-agent "$stage/firmware-release.json" > "$stage/firmware-release.json.sig" \
    || die "sign_update failed (is JD's ak820-agent key in this Terminal's keychain?)"
(cd "$ROOT/ak820-agent" && cargo build --release --locked --bin ak820 >/dev/null) || die "couldn't build ak820 to check the feed"
"$ROOT/ak820-agent/target/release/ak820" firmware check-feed "$stage/firmware-release.json" "$stage/firmware-release.json.sig" \
    || die "the signed feed doesn't pass the agent's own check; not uploading"
( cd "$stage" && sha256sum firmware-release.json firmware-release.json.sig >> firmware-sha256sums.txt )

# --- upload -----------------------------------------------------------------
# CI creates the Release at the end of its job; wait for it rather than race it.
for _ in $(seq 1 90); do
    gh release view "$TAG" >/dev/null 2>&1 && break
    sleep 10
done
gh release view "$TAG" >/dev/null 2>&1 || die "no Release for $TAG after 15 min -- did the tag push, and did .github/workflows/release.yml run?"
# --clobber may replace an asset with the same bytes (a rerun), never with
# different ones (Warren's plan, codex): published firmware doesn't change.
# Only a confirmed absence lets an asset upload unchecked; a failed download
# of one the release lists stops (Warren's plan, codex R6).
published=$(mktemp -d)
listed=$(gh release view "$TAG" --json assets -q '.assets[].name') || die "couldn't list $TAG's assets"
for f in "$stage"/*; do
    name=$(basename "$f")
    grep -qxF "$name" <<< "$listed" || continue
    gh release download "$TAG" -p "$name" -D "$published" >/dev/null 2>&1 || die "$TAG lists $name but it didn't download; not uploading over what couldn't be checked"
    cmp -s "$f" "$published/$name" || die "$TAG already carries a different $name; a published asset isn't replaced (a new tag, or delete it by hand)"
done
rm -rf "$published"
gh release upload "$TAG" "$stage"/* --clobber
echo
echo "release $TAG now carries:"
gh release view "$TAG" --json assets --jq '.assets[] | "  \(.name)\t\(.size) bytes"'
gh release view "$TAG" --json url --jq .url
