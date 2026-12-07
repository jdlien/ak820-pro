#!/usr/bin/env bash
# build-macos-icons.sh -- compile AK820 Agent.app's icon from its sources
# (plans/MAC-APP-PLAN.md). After Blaze Viewer's scripts/build-macos-icons.sh.
#
#   scripts/build-macos-icons.sh
#
# Sources (edit these):
#   ak820-agent/macos-app/icons/AppIcon.icon        the Icon Composer file: macOS 26 and later
#   ak820-agent/macos-app/icons/app-icon-legacy.png the flat icon for macOS 15 to 25 (1024 px,
#                                                   drawn on the macOS grid: an 824 px tile)
# Outputs (commit these, so a release build needs neither Xcode's actool nor ImageMagick):
#   ak820-agent/macos-app/packaging/Assets.car      CFBundleIconName AppIcon
#   ak820-agent/macos-app/packaging/AK820Agent.icns CFBundleIconFile AK820Agent
#
# Needs Xcode 26 or later (xcrun actool), sips and iconutil (both in macOS).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/ak820-agent/macos-app"
ICON="$APP/icons/AppIcon.icon"
LEGACY="$APP/icons/app-icon-legacy.png"
OUT="$APP/packaging"
mkdir -p "$OUT"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

xcrun --find actool >/dev/null || { echo "Xcode's actool is required (Xcode 26 or later)" >&2; exit 1; }
[ -f "$ICON/icon.json" ] || { echo "no Icon Composer file at $ICON" >&2; exit 1; }
[ -f "$LEGACY" ] || { echo "no flat icon at $LEGACY" >&2; exit 1; }

echo "==> $ICON -> $OUT/Assets.car"
xcrun actool "$ICON" \
  --compile "$TMP" \
  --app-icon AppIcon \
  --output-partial-info-plist "$TMP/partial.plist" \
  --platform macosx \
  --minimum-deployment-target 26.0 \
  --errors --warnings \
  --output-format human-readable-text
[ -f "$TMP/Assets.car" ] || { echo "actool produced no Assets.car" >&2; exit 1; }
cp "$TMP/Assets.car" "$OUT/Assets.car"

echo "==> $LEGACY -> $OUT/AK820Agent.icns"
SET="$TMP/AK820Agent.iconset"
mkdir -p "$SET"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" "$LEGACY" --out "$SET/icon_${s}x${s}.png" >/dev/null
  sips -z "$((s * 2))" "$((s * 2))" "$LEGACY" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$OUT/AK820Agent.icns"

ls -la "$OUT/Assets.car" "$OUT/AK820Agent.icns"
echo "==> Done. Commit both, with the sources."
