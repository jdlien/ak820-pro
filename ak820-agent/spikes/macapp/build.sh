#!/usr/bin/env bash
# S1's app (plans/MAC-APP-PLAN.md): build, assemble, sign; --install copies it
# to /Applications. Uses the agent built in ../../target/release and the
# helper beside it (cargo build --release; scripts/build-helper-macos.sh).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
AGENT="$HERE/../.."
ROOT="$AGENT/.."
REL="$AGENT/target/release"
OUT="$HERE/build"
APP="$OUT/AK820 Agent.app"
C="$APP/Contents"

rm -rf "$OUT"; mkdir -p "$C/MacOS" "$C/Frameworks" "$C/Resources" "$C/Library/LaunchAgents"
swiftc -O -parse-as-library -target arm64-apple-macos15.0 "$HERE/Spike.swift" -o "$C/MacOS/AK820 Agent"
cp "$HERE/Info.plist" "$C/Info.plist"
cp "$HERE/agent.plist" "$C/Library/LaunchAgents/com.jdlien.ak820pro.app.agent.plist"
if [ -n "${NOHELPER:-}" ]; then
  # S1's Automation test: the helper unloadable, so the agent asks Music over AppleScript.
  /usr/libexec/PlistBuddy -c "Add :EnvironmentVariables dict" -c "Add :EnvironmentVariables:AK820_MEDIAREMOTE_DYLIB string /nonexistent.dylib" \
    "$C/Library/LaunchAgents/com.jdlien.ak820pro.app.agent.plist"
fi
cp "$REL/ak820-agent" "$REL/ak820" "$C/MacOS/"
cp "$REL/nowplaying-mediaremote.dylib" "$C/Frameworks/"
cp "$AGENT/macos-app/packaging/Assets.car" "$AGENT/macos-app/packaging/AK820Agent.icns" "$C/Resources/"
xattr -cr "$APP"

SHA="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')"
sign() { codesign --force --options runtime --timestamp --identifier "$2" --sign "$SHA" "$1"; }
sign "$C/Frameworks/nowplaying-mediaremote.dylib" com.jdlien.ak820pro.mediaremote
sign "$C/MacOS/ak820-agent" com.jdlien.ak820pro.agent
sign "$C/MacOS/ak820" com.jdlien.ak820pro.cli
sign "$APP" com.jdlien.ak820pro.app
codesign --verify --deep --strict "$APP"
echo "built $APP"

if [ "${1:-}" = "--install" ]; then
  rm -rf "/Applications/AK820 Agent.app"
  ditto "$APP" "/Applications/AK820 Agent.app"
  echo "installed /Applications/AK820 Agent.app"
fi
