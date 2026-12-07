#!/usr/bin/env bash
# build-macos-app.sh -- build and assemble AK820 Agent.app (plans/MAC-APP-PLAN.md),
# signed with the Developer ID Application identity. Not notarized: that's the
# release script's.
#
#   scripts/build-macos-app.sh [--install]   --install copies it to /Applications
#
# Output: ak820-agent/macos-app/build/AK820 Agent.app
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
AGENT="$ROOT/ak820-agent"
APPSRC="$AGENT/macos-app"
PKG="$APPSRC/packaging"
OUT="$APPSRC/build"
APP="$OUT/AK820 Agent.app"
C="$APP/Contents"
REL="$AGENT/target/release"

echo "==> the agent (cargo) and the MediaRemote helper"
(cd "$AGENT" && cargo build --release --locked)
"$ROOT/scripts/build-helper-macos.sh" >/dev/null
echo "==> the app (swift)"
(cd "$APPSRC" && swift build -c release --arch arm64)
BIN="$(cd "$APPSRC" && swift build -c release --arch arm64 --show-bin-path)/AK820Agent"

echo "==> assembling $APP"
rm -rf "$APP"; mkdir -p "$C/MacOS" "$C/Frameworks" "$C/Resources" "$C/Library/LaunchAgents"
cp "$BIN" "$C/MacOS/AK820 Agent"
cp "$PKG/Info.plist" "$C/Info.plist"
cp "$PKG/com.jdlien.ak820pro.app.agent.plist" "$C/Library/LaunchAgents/"
cp "$REL/ak820-agent" "$REL/ak820" "$C/MacOS/"
cp "$REL/nowplaying-mediaremote.dylib" "$C/Frameworks/"
cp "$PKG/Assets.car" "$PKG/AK820Agent.icns" "$C/Resources/"
cp "$AGENT/firmware-releases.json" "$C/Resources/"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$AGENT/Cargo.toml" | head -1)"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$C/Info.plist"
xattr -cr "$APP"

echo "==> signing (inside-out)"
SHA="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')"
[ -n "$SHA" ] || { echo "no Developer ID Application identity in the keychain" >&2; exit 1; }
sign() { codesign --force --options runtime --timestamp --identifier "$2" --sign "$SHA" "$1" 2>&1 | grep -v 'replacing existing signature' || true; }
sign "$C/Frameworks/nowplaying-mediaremote.dylib" com.jdlien.ak820pro.mediaremote
sign "$C/MacOS/ak820-agent" com.jdlien.ak820pro.agent
sign "$C/MacOS/ak820" com.jdlien.ak820pro.cli
sign "$APP" com.jdlien.ak820pro.app
codesign --verify --deep --strict "$APP"
echo "built $APP ($VERSION)"

if [ "${1:-}" = "--install" ]; then
  rm -rf "/Applications/AK820 Agent.app"
  ditto "$APP" "/Applications/AK820 Agent.app"
  echo "installed /Applications/AK820 Agent.app"
fi
