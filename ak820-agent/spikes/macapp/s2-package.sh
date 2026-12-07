#!/usr/bin/env bash
# S2 (plans/MAC-APP-PLAN.md): the S1 app notarized and stapled, then a disk
# image of it notarized and stapled, as a release would ship them.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="$HERE/build"; APP="$OUT/AK820 Agent.app"; PROFILE="${NOTARY_PROFILE:-photoblaze-notary}"
SHA="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')"
echo "== notarize the app"
ditto -c -k --keepParent "$APP" "$OUT/app.zip"
xcrun notarytool submit "$OUT/app.zip" --keychain-profile "$PROFILE" --wait
xcrun stapler staple "$APP"
echo "== the disk image"
STAGE="$OUT/dmg"; rm -rf "$STAGE"; mkdir -p "$STAGE"
ditto "$APP" "$STAGE/AK820 Agent.app"; ln -s /Applications "$STAGE/Applications"
rm -f "$OUT/AK820Agent-s2.dmg"
hdiutil create -volname "AK820 Agent" -srcfolder "$STAGE" -ov -format UDZO "$OUT/AK820Agent-s2.dmg" >/dev/null
codesign --force --timestamp --sign "$SHA" "$OUT/AK820Agent-s2.dmg"
echo "== notarize the disk image"
xcrun notarytool submit "$OUT/AK820Agent-s2.dmg" --keychain-profile "$PROFILE" --wait
xcrun stapler staple "$OUT/AK820Agent-s2.dmg"
echo "== verify"
xcrun stapler validate "$APP"; xcrun stapler validate "$OUT/AK820Agent-s2.dmg"
spctl -a -vv -t exec "$APP" 2>&1
spctl -a -vv -t open --context context:primary-signature "$OUT/AK820Agent-s2.dmg" 2>&1
echo "S2 PACKAGE DONE"
