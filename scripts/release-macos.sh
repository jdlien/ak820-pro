#!/usr/bin/env bash
# release-macos.sh -- AK820 Agent.app's Mac release (plans/MAC-APP-PLAN.md),
# after Blaze Viewer's scripts/release-macos.sh. From a clean checkout at the tag:
#
#   scripts/release-macos.sh vX.Y.Z [--min-firmware vA.B.C] [--no-upload] [--allow-dirty]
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
# Then commit site/appcast.xml on main: the Pages workflow publishes it at
# https://jdlien.github.io/ak820-pro/appcast.xml, after the disk image exists.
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
MINFW="$TAG"; UPLOAD=1; ALLOW_DIRTY=0
while [ $# -gt 0 ]; do
  case "$1" in
    --min-firmware) MINFW="${2:?}"; shift 2 ;;
    --no-upload) UPLOAD=0; shift ;;
    --allow-dirty) ALLOW_DIRTY=1; shift ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
VERSION="${TAG#v}"
PROFILE="${NOTARY_PROFILE:-photoblaze-notary}"
APPSRC="$ROOT/ak820-agent/macos-app"
APP="$APPSRC/build/AK820 Agent.app"
DIST="$APPSRC/dist"
DMG="$DIST/AK820Agent-$VERSION.dmg"
SHA="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')"
die() { echo "release-macos: $*" >&2; exit 1; }

echo "==> preflight"
CARGO_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' ak820-agent/Cargo.toml | head -1)"
[ "$CARGO_VERSION" = "$VERSION" ] || die "Cargo.toml says $CARGO_VERSION, the tag $TAG"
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
hdiutil create -volname "AK820 Agent" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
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
python3 - "$ROOT/site/appcast.xml" "$TAG" "$VERSION" "$BUILD" "$MINFW" "$ATTRS" <<'PY'
import os, re, sys, email.utils
path, tag, version, build, minfw, attrs = sys.argv[1:7]
url = f"https://github.com/jdlien/ak820-pro/releases/download/{tag}/AK820Agent-{version}.dmg"
item = f"""    <item>
      <title>AK820 Agent {version}</title>
      <pubDate>{email.utils.formatdate(usegmt=True)}</pubDate>
      <sparkle:version>{build}</sparkle:version>
      <sparkle:shortVersionString>{version}</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>15.0</sparkle:minimumSystemVersion>
      <sparkle:releaseNotesLink>https://github.com/jdlien/ak820-pro/releases/tag/{tag}</sparkle:releaseNotesLink>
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
fi
echo "==> done. Now commit site/appcast.xml on main and push: Pages publishes the feed."
