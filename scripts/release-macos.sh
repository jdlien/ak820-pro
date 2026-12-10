#!/usr/bin/env bash
# release-macos.sh -- AK820 Agent.app's Mac release (plans/MAC-APP-PLAN.md),
# after Blaze Viewer's scripts/release-macos.sh. From a clean checkout at the tag:
#
#   scripts/release-macos.sh vX.Y.Z [--min-firmware vA.B.C] [--no-upload] [--allow-dirty]
#   scripts/release-macos.sh vX.Y.Z --check-feed     after site/appcast.xml is pushed
#
#  1. preflight: a clean tree at the tag; Cargo.toml's version is the tag's;
#  2. cargo test, then scripts/build-macos-app.sh (built and signed inside-out);
#  3. the app notarized and stapled (a ticket on the disk image alone doesn't
#     travel with the app once it's dragged out: the review's P1);
#  4. the disk image (the app and an /Applications link) signed, notarized,
#     stapled; stapler validate and spctl on both;
#  5. SHA-256, and Sparkle's feed item (EdDSA, JD's key, account ak820-agent)
#     written into site/appcast.xml (the three newest items kept);
#  6. uploaded to the tag's GitHub release beside the Windows zip and the
#     firmware (CI makes the release; this waits for it).
# Then commit site/appcast.xml on main and push: the app reads it straight from
# the repository (FEED below), with no workflow in between: the Pages workflow,
# which gates on the power page's checks, would hold an update back whenever
# those fail. --check-feed then waits until the published feed offers the new
# version and its disk image downloads at the signed length.
#
# --min-firmware names the oldest firmware release this agent needs
# (default: the tag itself, since the agent and the firmware move together).
# The app warns before installing over an older or unknown firmware.
#
# Notarization uses the notarytool keychain profile $NOTARY_PROFILE
# (default photoblaze-notary: any profile on JD's Apple ID serves).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
TAG="${1:?usage: release-macos.sh vX.Y.Z [--min-firmware vA.B.C] [--no-upload] [--allow-dirty]}"; shift
MINFW="$TAG"; UPLOAD=1; ALLOW_DIRTY=0; CHECK_FEED=0
while [ $# -gt 0 ]; do
  case "$1" in
    --min-firmware) MINFW="${2:?}"; shift 2 ;;
    --no-upload) UPLOAD=0; shift ;;
    --allow-dirty) ALLOW_DIRTY=1; shift ;;
    --check-feed) CHECK_FEED=1; shift ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
VERSION="${TAG#v}"
# The URL compiled into every copy (Info.plist's SUFeedURL): JD's own domain,
# a Caddy reverse proxy to site/appcast.xml on main, byte for byte, so the
# repository can move without stranding an installed copy.
FEED="https://downloads.jdlien.com/ak820-agent/mac/appcast.xml"
PROFILE="${NOTARY_PROFILE:-photoblaze-notary}"
APPSRC="$ROOT/ak820-agent/macos-app"
APP="$APPSRC/build/AK820 Agent.app"
DIST="$APPSRC/dist"
DMG="$DIST/AK820Agent-$VERSION.dmg"
SHA="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')"
die() { echo "release-macos: $*" >&2; exit 1; }

if [ "$CHECK_FEED" = 1 ]; then
  echo "==> waiting for $FEED to offer $VERSION (GitHub caches it ~5 min)"
  for _ in $(seq 1 60); do
    XML="$(curl -fsSL -H 'Cache-Control: no-cache' "$FEED?t=$(date +%s)" 2>/dev/null || true)"
    case "$XML" in *"<sparkle:shortVersionString>$VERSION<"*) break ;; esac
    sleep 10
  done
  case "$XML" in *"<sparkle:shortVersionString>$VERSION<"*) ;; *) die "the feed doesn't offer $VERSION after 10 min";; esac
  ITEM="$(python3 -c 'import re,sys; v=sys.argv[1]; x=sys.stdin.read(); m=re.search(r"<item>(?:(?!</item>).)*<sparkle:shortVersionString>"+re.escape(v)+r"<(?:(?!</item>).)*</item>", x, re.S); print(m.group(0) if m else "")' "$VERSION" <<< "$XML")"
  URL="$(sed -n 's/.*enclosure url="\([^"]*\)".*/\1/p' <<< "$ITEM")"
  LEN="$(sed -n 's/.*length="\([0-9]*\)".*/\1/p' <<< "$ITEM")"
  GOT="$(curl -fsSIL "$URL" | awk 'tolower($1)=="content-length:" {n=$2} END {gsub("\r","",n); print n}')"
  [ -n "$URL" ] && [ "$GOT" = "$LEN" ] || die "the feed's disk image $URL answers length '$GOT', the item says '$LEN'"
  echo "    the feed offers $VERSION; $URL downloads at the signed length ($LEN bytes)"
  exit 0
fi

echo "==> preflight"
CARGO_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' ak820-agent/Cargo.toml | head -1)"
[ "$CARGO_VERSION" = "$VERSION" ] || die "Cargo.toml says $CARGO_VERSION, the tag $TAG"
# The update window's notes: a short HTML page of the release's own, inline in
# the feed item (Sparkle's window is small; the GitHub page in it was all
# chrome). The GitHub release stays one click away, as the full notes.
NOTES="$APPSRC/release-notes/$VERSION.html"
[ -s "$NOTES" ] || die "no update notes at $NOTES (a short HTML page for Sparkle's window; see the last release's)"
if [ "$ALLOW_DIRTY" = 0 ]; then
  [ -z "$(git status --porcelain --untracked-files=no)" ] || die "the tree isn't clean (--allow-dirty for a throwaway build)"
  [ "$(git describe --tags --exact-match HEAD 2>/dev/null)" = "$TAG" ] || die "HEAD isn't at $TAG"
fi
[ -n "$SHA" ] || die "no Developer ID Application identity in the keychain"
xcrun notarytool history --keychain-profile "$PROFILE" >/dev/null 2>&1 || die "no notarytool profile $PROFILE (xcrun notarytool store-credentials; it asks for the password itself)"
SIGN_UPDATE="$(find "$APPSRC/.build/artifacts" -name sign_update -type f 2>/dev/null | head -1)"

echo "==> test and build"
(cd ak820-agent && cargo test --release --locked >/dev/null) || die "cargo test failed"
scripts/build-macos-app.sh
[ -x "$SIGN_UPDATE" ] || SIGN_UPDATE="$(find "$APPSRC/.build/artifacts" -name sign_update -type f | head -1)"
[ -x "$SIGN_UPDATE" ] || die "Sparkle's sign_update not found under $APPSRC/.build/artifacts"
rm -rf "$DIST"; mkdir -p "$DIST"

notarize() {  # notarize FILE: submit, wait, and require Accepted
  local out; out="$(xcrun notarytool submit "$1" --keychain-profile "$PROFILE" --wait 2>&1)"
  echo "$out" | grep -E '^\s*(id|status):' | sed 's/^/    /'
  echo "$out" | grep -q 'status: Accepted' || die "notarization of $(basename "$1") wasn't accepted (xcrun notarytool log <id> --keychain-profile $PROFILE)"
}

echo "==> notarize and staple the app"
ditto -c -k --keepParent "$APP" "$DIST/app.zip"
notarize "$DIST/app.zip"
xcrun stapler staple "$APP" >/dev/null
xcrun stapler validate "$APP" >/dev/null
rm "$DIST/app.zip"

echo "==> the disk image"
STAGE="$DIST/stage"; mkdir -p "$STAGE"
ditto "$APP" "$STAGE/AK820 Agent.app"
ln -s /Applications "$STAGE/Applications"
# diskutil's image create, not hdiutil's (deprecated): an APFS volume, which
# the app's macOS 15 floor reads, zlib-compressed and read-only (UDZO). It
# doesn't overwrite, so a leftover image goes first.
rm -f "$DMG"
diskutil image create from --format UDZO --volumeName "AK820 Agent" "$STAGE" "$DMG" >/dev/null
rm -rf "$STAGE"
codesign --force --timestamp --sign "$SHA" "$DMG"
notarize "$DMG"
xcrun stapler staple "$DMG" >/dev/null
xcrun stapler validate "$DMG" >/dev/null
# Captured, then matched: `spctl | grep -q` under pipefail fails when grep
# stops reading early and spctl dies writing its later lines (12-07).
GK="$(spctl -a -vv -t exec "$APP" 2>&1)" || die "Gatekeeper rejects the app: $GK"
case "$GK" in *"source=Notarized Developer ID"*) ;; *) die "the app isn't assessed as notarized: $GK";; esac
GK="$(spctl -a -vv -t open --context context:primary-signature "$DMG" 2>&1)" || die "Gatekeeper rejects the disk image: $GK"
case "$GK" in *"source=Notarized Developer ID"*) ;; *) die "the disk image isn't assessed as notarized: $GK";; esac
(cd "$DIST" && shasum -a 256 "$(basename "$DMG")" > "$(basename "$DMG").sha256")
echo "    $(cat "$DMG.sha256")"

echo "==> Sparkle's feed item"
ATTRS="$("$SIGN_UPDATE" --account ak820-agent "$DMG")"   # sparkle:edSignature="..." length="..."
case "$ATTRS" in *edSignature*) ;; *) die "sign_update gave no signature (is JD's ak820-agent key in the keychain?)";; esac
BUILD="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$APP/Contents/Info.plist")"
python3 - "$ROOT/site/appcast.xml" "$TAG" "$VERSION" "$BUILD" "$MINFW" "$ATTRS" "$NOTES" <<'PY'
import os, re, sys, email.utils
path, tag, version, build, minfw, attrs, notes_path = sys.argv[1:8]
notes = open(notes_path).read()
if "]]>" in notes:
    sys.exit(f"{notes_path} contains ']]>', which would end the feed's CDATA")
url = f"https://github.com/jdlien/ak820-pro/releases/download/{tag}/AK820Agent-{version}.dmg"
item = f"""    <item>
      <title>AK820 Agent {version}</title>
      <pubDate>{email.utils.formatdate(usegmt=True)}</pubDate>
      <sparkle:version>{build}</sparkle:version>
      <sparkle:shortVersionString>{version}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>15.0</sparkle:minimumSystemVersion>
      <description><![CDATA[
{notes}      ]]></description>
      <sparkle:fullReleaseNotesLink>https://github.com/jdlien/ak820-pro/releases/tag/{tag}</sparkle:fullReleaseNotesLink>
      <ak820:minimumFirmware>{minfw}</ak820:minimumFirmware>
      <enclosure url="{url}" type="application/octet-stream" {attrs.strip()}/>
    </item>
"""
old = open(path).read() if os.path.exists(path) else ""
items = re.findall(r"    <item>.*?</item>\n", old, re.S)
items = [i for i in items if f"<sparkle:shortVersionString>{version}<" not in i]
items = ([item] + items)[:3]
feed = ('<?xml version="1.0" encoding="utf-8"?>\n'
        '<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle" '
        'xmlns:ak820="https://github.com/jdlien/ak820-pro">\n  <channel>\n'
        '    <title>AK820 Agent</title>\n    <link>https://github.com/jdlien/ak820-pro</link>\n'
        + "".join(items) + "  </channel>\n</rss>\n")
open(path, "w").write(feed)
print(f"    site/appcast.xml: {len(items)} item(s), newest {version}")
PY

if [ "$UPLOAD" = 1 ]; then
  echo "==> upload to $TAG"
  for _ in $(seq 1 90); do gh release view "$TAG" >/dev/null 2>&1 && break; sleep 10; done
  gh release view "$TAG" >/dev/null 2>&1 || die "no release $TAG after 15 min (did the tag push run the release workflow?)"
  gh release upload "$TAG" "$DMG" "$DMG.sha256" --clobber
  # The bundled flasher's sources, as its licences ask and SOURCES.txt in the
  # app promises: our fork (GPLv3) at deps.lock's pin, and the libusb (LGPL
  # 2.1) linked into it, Homebrew's own source tarball, checked against its
  # formula's SHA-256 by `brew fetch`.
  echo "==> the flasher's sources to $TAG"
  SRC="$(mktemp -d)"
  SFPIN="$(awk '$1 == "SonixFlasherC" {print $4}' "$ROOT/deps.lock")"
  SFVER="$(git -C "$ROOT/SonixFlasherC" show "$SFPIN:sonixflasher.c" | sed -n 's/^#define PROJECT_VER "2.0.8-\(.*\)"$/\1/p')"
  [ -n "$SFVER" ] || die "the fork at $SFPIN names no version"
  git -C "$ROOT/SonixFlasherC" archive --format=tar.gz --prefix="SonixFlasherC-$SFVER/" "$SFPIN" > "$SRC/SonixFlasherC-$SFVER-${SFPIN:0:7}.tar.gz"
  LIBUSB_VERSION="$(pkg-config --modversion libusb-1.0)"
  brew fetch --build-from-source libusb >/dev/null || die "couldn't fetch libusb's source (brew fetch -s libusb)"
  [ "$(brew info --json=v2 libusb | python3 -c 'import json,sys; print(json.load(sys.stdin)["formulae"][0]["versions"]["stable"])')" = "$LIBUSB_VERSION" ] \
    || die "Homebrew's libusb formula isn't the $LIBUSB_VERSION linked into the flasher"
  cp "$(brew --cache --build-from-source libusb)" "$SRC/libusb-$LIBUSB_VERSION.tar.bz2"
  gh release upload "$TAG" "$SRC/SonixFlasherC-$SFVER-${SFPIN:0:7}.tar.gz" "$SRC/libusb-$LIBUSB_VERSION.tar.bz2" --clobber
  rm -rf "$SRC"
fi
echo "==> done. Now commit site/appcast.xml on main, push, and run: $0 $TAG --check-feed"
