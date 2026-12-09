#!/usr/bin/env bash
# The signed firmware feed for a firmware release already published, put on
# the latest release, where AK820 Agent looks for it
# (releases/latest/download/firmware-release.json).
#
#   scripts/release-firmware-feed.sh v0.6.0 --to v0.6.1
#   scripts/release-firmware-feed.sh v0.6.0 --check     (write and check; no
#                                                        signing, no upload)
#
# For an app release that ships no new firmware: its feed names the newest
# firmware release, whose files stay where they were published (the app
# downloads them from that release). A release with new firmware gets its
# feed from release-firmware.sh instead.
#
# The builds come from the firmware release's own firmware-manifest.json and
# files, each one's SHA-256 checked; its assets CRC from its FIRMWARE.txt; the
# history from the committed ak820-agent/firmware-releases.json; the macro
# buffer from config.h at deps.lock's pin, which must be that release's
# commit. Signed with Sparkle's key (JD's keychain, account ak820-agent), so
# it runs in JD's own Terminal on the Mac, and checked with the agent's
# pinned key before the upload. A feed already on the target release is
# replaced only by the same bytes.
set -euo pipefail
die() { echo "release-firmware-feed: $*" >&2; exit 1; }
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
FWTAG=${1:-}; shift || true
TO=""; CHECK=0
while [[ $# -gt 0 ]]; do
    case $1 in
        --to) TO=${2:-}; shift 2 ;;
        --check) CHECK=1; shift ;;
        *) die "unknown argument $1" ;;
    esac
done
[[ -n $FWTAG ]] && { [[ -n $TO ]] || [[ $CHECK == 1 ]]; } || die "usage: $0 <firmware tag> (--to <release tag> | --check)"
command -v gh >/dev/null || die "gh (GitHub CLI) is not on PATH"
FW=$ROOT/qmk_firmware-ak820pro

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
gh release download "$FWTAG" -p firmware-manifest.json -p FIRMWARE.txt -p 'ak820pro-via*.bin' -D "$stage" \
    || die "couldn't download $FWTAG's firmware files"
crc=$(sed -n 's/.*flash_assets\.bin.*(crc32 \([0-9a-f]\{8\}\)).*/\1/p' "$stage/FIRMWARE.txt" | head -1)
[[ -n $crc ]] || die "$FWTAG's FIRMWARE.txt names no assets CRC"
head=$(python3 -c 'import json,sys;print({b["git_head"] for b in json.load(open(sys.argv[1]))["builds"]}.pop())' "$stage/firmware-manifest.json")
# The macro buffer from the released commit's own config.h, never the
# working tree's (an uncommitted edit there would sign a wrong size).
git -C "$FW" show "$head:keyboards/a_jazz/ak820pro/config.h" > "$stage/config.h" \
    || die "the firmware clone doesn't have $FWTAG's commit ${head:0:10} (git -C $FW fetch)"
python3 "$ROOT/scripts/firmware_feed.py" "$stage" "$ROOT/ak820-agent/firmware-releases.json" "$crc" \
    "$stage/config.h" > "$stage/firmware-release.json" || die "the feed couldn't be written"
cat "$stage/firmware-release.json"
if [[ $CHECK == 1 ]]; then
    echo "written and checked against $FWTAG's files (not signed, not uploaded)"
    exit 0
fi

SIGN_UPDATE="$(find "$ROOT/ak820-agent/macos-app/.build/artifacts" -name sign_update -type f 2>/dev/null | head -1)"
[[ -x $SIGN_UPDATE ]] || die "Sparkle's sign_update not found (cd ak820-agent/macos-app && swift package resolve)"
"$SIGN_UPDATE" -p --account ak820-agent "$stage/firmware-release.json" > "$stage/firmware-release.json.sig" \
    || die "sign_update failed (is JD's ak820-agent key in this Terminal's keychain?)"
(cd "$ROOT/ak820-agent" && cargo build --release --locked --bin ak820 >/dev/null) || die "couldn't build ak820 to check the feed"
"$ROOT/ak820-agent/target/release/ak820" firmware check-feed "$stage/firmware-release.json" "$stage/firmware-release.json.sig" \
    || die "the signed feed doesn't pass the agent's own check; not uploading"

gh release view "$TO" >/dev/null 2>&1 || die "no release $TO"
published=$(mktemp -d)
listed=$(gh release view "$TO" --json assets -q '.assets[].name')
for f in firmware-release.json firmware-release.json.sig; do
    grep -qxF "$f" <<< "$listed" || continue
    gh release download "$TO" -p "$f" -D "$published" >/dev/null 2>&1 || die "$TO lists $f but it didn't download"
    cmp -s "$stage/$f" "$published/$f" || die "$TO already carries a different $f; not replacing it"
done
rm -rf "$published"
gh release upload "$TO" "$stage/firmware-release.json" "$stage/firmware-release.json.sig" --clobber
echo "$TO now carries $FWTAG's signed firmware feed"
