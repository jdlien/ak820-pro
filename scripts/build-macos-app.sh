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
echo "==> the flasher (our sonixflasher fork at deps.lock's pin, libusb linked in)"
# Firmware updates from the app (plans/FIRMWARE-UPDATE-PLAN.md, F-B). Built
# from a clean export of the pinned commit, for the app's oldest macOS, with
# Homebrew's static libusb (every symbol it imports is an old IOKit,
# CoreFoundation, Security or pthread call; the agent runs the flasher once,
# --version, before it claims an update).
SFSRC="$ROOT/SonixFlasherC"
SFPIN="$(awk '$1 == "SonixFlasherC" {print $4}' "$ROOT/deps.lock")"
[ "$(git -C "$SFSRC" rev-parse HEAD 2>/dev/null)" = "$SFPIN" ] || { echo "SonixFlasherC isn't at deps.lock's $SFPIN: run setup.sh" >&2; exit 1; }
LIBUSB="$(brew --prefix libusb)"
[ -f "$LIBUSB/lib/libusb-1.0.a" ] || { echo "no static libusb: brew install libusb" >&2; exit 1; }
SFBUILD="$OUT/sonixflasher-build"
rm -rf "$SFBUILD"; mkdir -p "$SFBUILD"
git -C "$SFSRC" archive "$SFPIN" | tar -x -C "$SFBUILD"
(cd "$SFBUILD" && MACOSX_DEPLOYMENT_TARGET=15.0 make USE_LIBUSB=1 \
   LIBS="$LIBUSB/lib/libusb-1.0.a -framework IOKit -framework CoreFoundation -framework Security" sonixflasher >/dev/null 2>"$SFBUILD/build.log") \
  || { cat "$SFBUILD/build.log" >&2; exit 1; }
# (--version exits 1, as upstream's does.)
SFVER="$("$SFBUILD/sonixflasher" --version 2>&1 || true)"
# Exactly the version the agent requires (fw_hw.rs's FLASHER_VERSION), or it
# would refuse every update.
WANT="$(sed -n 's/^pub const FLASHER_VERSION: &str = "\(.*\)";$/\1/p' "$AGENT/src/platform/macos/fw_hw.rs")"
[[ -n $WANT && $SFVER == *" $WANT (libusb)"* ]] || { echo "the built flasher is \"$SFVER\", the agent requires $WANT (libusb)" >&2; exit 1; }
LIBUSB_VERSION="$(pkg-config --modversion libusb-1.0)"

echo "==> the app (swift)"
(cd "$APPSRC" && swift build -c release --arch arm64)
BIN="$(cd "$APPSRC" && swift build -c release --arch arm64 --show-bin-path)/AK820Agent"

echo "==> the shared Lighting and GIF editors (Node 22.12+)"
SHA="$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')"
[ -n "$SHA" ] || { echo "no Developer ID Application identity in the keychain" >&2; exit 1; }
npm --prefix "$ROOT/desktop" ci --no-audit --no-fund
npm --prefix "$ROOT/desktop" run build
AK820_PACKAGE_CLI="$REL/ak820" AK820_SIGN_IDENTITY="$SHA" node "$ROOT/desktop/tools/package-editor.cjs" darwin

echo "==> assembling $APP"
rm -rf "$APP"; mkdir -p "$C/MacOS" "$C/Frameworks" "$C/Resources" "$C/Library/LaunchAgents"
cp "$BIN" "$C/MacOS/AK820 Agent"
cp "$PKG/Info.plist" "$C/Info.plist"
cp "$PKG/com.jdlien.ak820pro.app.agent.plist" "$C/Library/LaunchAgents/"
cp "$REL/ak820-agent" "$REL/ak820" "$C/MacOS/"
cp "$SFBUILD/sonixflasher" "$C/MacOS/"
cp "$REL/nowplaying-mediaremote.dylib" "$C/Frameworks/"
cp "$PKG/Assets.car" "$PKG/AK820Agent.icns" "$PKG/bunny-white.pdf" "$C/Resources/"
cp "$AGENT/firmware-releases.json" "$C/Resources/"
mkdir -p "$C/Resources/Editor"
ditto "$ROOT/desktop/dist/AK820 Agent Editor-darwin-$(node -p 'process.arch')/AK820 Agent Editor.app" "$C/Resources/Editor/AK820 Agent Editor.app"
# Sparkle: linked by swift build, embedded here; its MIT notice ships with it.
SPARKLE="$(find "$APPSRC/.build/artifacts" -type d -name Sparkle.framework -path '*macos*' | head -1)"
[ -n "$SPARKLE" ] || { echo "Sparkle.framework not found: (cd ak820-agent/macos-app && swift package resolve)" >&2; exit 1; }
ditto "$SPARKLE" "$C/Frameworks/Sparkle.framework"
rm -rf "$C/Frameworks/Sparkle.framework/Versions/B/Headers" "$C/Frameworks/Sparkle.framework/Headers" \
       "$C/Frameworks/Sparkle.framework/Versions/B/Modules" "$C/Frameworks/Sparkle.framework/Modules"
mkdir -p "$C/Resources/licenses"
SPARKLE_LICENSE="$(find "$APPSRC/.build/artifacts/sparkle" -maxdepth 3 -name LICENSE | head -1)"
[ -f "$SPARKLE_LICENSE" ] || { echo "Sparkle's LICENSE not found beside its framework" >&2; exit 1; }
cp "$SPARKLE_LICENSE" "$C/Resources/licenses/sparkle-LICENSE.txt"
# The flasher is GPLv3 and links libusb (LGPL 2.1): their licences, and where
# the exact sources are (GPLv3 section 6(d); the release publishes them too).
cp "$SFSRC/LICENSE" "$C/Resources/licenses/sonixflasher-LICENSE.txt"
cp "$LIBUSB/COPYING" "$C/Resources/licenses/libusb-COPYING.txt"
cat > "$C/Resources/licenses/SOURCES.txt" <<SOURCES
Contents/MacOS/sonixflasher is built from:
  sonixflasher (GPL-3.0): https://github.com/jdlien/SonixFlasherC/tree/$SFPIN
  libusb $LIBUSB_VERSION (LGPL-2.1), linked statically: https://github.com/libusb/libusb/releases/tag/v$LIBUSB_VERSION
The build: scripts/build-macos-app.sh in https://github.com/jdlien/ak820-pro.
Each release also publishes both sources beside its disk image.
SOURCES
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$AGENT/Cargo.toml" | head -1)"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$C/Info.plist"
# The build number Sparkle compares: rises with every version (0.6.0 -> 600).
IFS=. read -r MA MI PA <<< "$VERSION"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $((MA * 10000 + MI * 100 + PA))" "$C/Info.plist"
xattr -cr "$APP"

echo "==> signing (inside-out)"
sign() { codesign --force --options runtime --timestamp --identifier "$2" --sign "$SHA" "$1" 2>&1 | grep -v 'replacing existing signature' || true; }
# Sparkle's nested code first, then the framework (Sparkle's distribution docs;
# its own signatures carry no Team ID, which notarization refuses).
SF="$C/Frameworks/Sparkle.framework"
for nested in Versions/B/XPCServices/Installer.xpc Versions/B/XPCServices/Downloader.xpc Versions/B/Autoupdate Versions/B/Updater.app; do
  [ -e "$SF/$nested" ] && codesign --force --options runtime --timestamp --sign "$SHA" "$SF/$nested" 2>&1 | grep -v 'replacing existing signature' || true
done
codesign --force --options runtime --timestamp --sign "$SHA" "$SF" 2>&1 | grep -v 'replacing existing signature' || true
sign "$C/Frameworks/nowplaying-mediaremote.dylib" com.jdlien.ak820pro.mediaremote
sign "$C/MacOS/ak820-agent" com.jdlien.ak820pro.agent
sign "$C/MacOS/ak820" com.jdlien.ak820pro.cli
sign "$C/MacOS/sonixflasher" com.jdlien.ak820pro.sonixflasher
sign "$APP" com.jdlien.ak820pro.app
codesign --verify --deep --strict "$APP"
echo "built $APP ($VERSION)"

if [ "${1:-}" = "--install" ]; then
  rm -rf "/Applications/AK820 Agent.app"
  ditto "$APP" "/Applications/AK820 Agent.app"
  echo "installed /Applications/AK820 Agent.app"
fi
