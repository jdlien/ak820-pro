#!/usr/bin/env bash
# build-macos-icons.sh -- compile AK820 Agent.app's icon from its sources
# (plans/MAC-APP-PLAN.md). After Blaze Viewer's scripts/build-macos-icons.sh.
#
#   scripts/build-macos-icons.sh
#
# Source (edit this one):
#   ak820-agent/macos-app/icons/AppIcon.icon        the Icon Composer file
# Outputs (commit these, so a release build needs neither Xcode nor ImageMagick):
#   ak820-agent/macos-app/packaging/Assets.car      CFBundleIconName AppIcon: macOS 26 and later
#   ak820-agent/macos-app/packaging/AK820Agent.icns CFBundleIconFile AK820Agent: macOS 15 to 25,
#                                                   Icon Composer's own render of AppIcon.icon on
#                                                   the old grid (the tile 824 px in 1024, a shadow)
#
# Needs Xcode 26 or later (xcrun actool; Icon Composer's ictool), ImageMagick (magick),
# sips and iconutil (both in macOS).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/ak820-agent/macos-app"
ICON="$APP/icons/AppIcon.icon"
ICTOOL="$(xcode-select -p)/../Applications/Icon Composer.app/Contents/Executables/ictool"
OUT="$APP/packaging"
mkdir -p "$OUT"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

xcrun --find actool >/dev/null || { echo "Xcode's actool is required (Xcode 26 or later)" >&2; exit 1; }
[ -f "$ICON/icon.json" ] || { echo "no Icon Composer file at $ICON" >&2; exit 1; }
[ -x "$ICTOOL" ] || { echo "Icon Composer's ictool is required (Xcode 26 or later): $ICTOOL" >&2; exit 1; }
command -v magick >/dev/null || { echo "ImageMagick (magick) is required" >&2; exit 1; }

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

echo "==> the window's flat header icon: $OUT/bunny-white.pdf"
# The window draws its own flat tile behind this: at 44 pt the system's glass
# edge highlight on AppIcon reads as stray white pixels (12-07).
command -v rsvg-convert >/dev/null || { echo "rsvg-convert (librsvg) is required" >&2; exit 1; }
rsvg-convert -f pdf -o "$OUT/bunny-white.pdf" "$APP/icons/bunny-white.svg"

echo "==> $ICON -> $OUT/AK820Agent.icns (Icon Composer's render, on the old grid)"
# The tile at 824 px, as macOS draws the default appearance, then on a 1024
# canvas with the soft shadow icons before macOS 26 carry themselves.
"$ICTOOL" "$ICON" --export-image --output-file "$TMP/tile.png" --platform macOS \
  --rendition Default --width 824 --height 824 --scale 1 >/dev/null
[ -f "$TMP/tile.png" ] || { echo "ictool produced no render" >&2; exit 1; }
LEGACY="$TMP/legacy.png"
magick -size 1024x1024 xc:none \
  \( "$TMP/tile.png" -bordercolor none -border 40 -alpha extract -blur 0x14 \
     -background black -alpha shape -channel A -evaluate multiply 0.35 +channel \) \
  -geometry +60+72 -composite \
  "$TMP/tile.png" -geometry +100+100 -composite "$LEGACY"
SET="$TMP/AK820Agent.iconset"
mkdir -p "$SET"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" "$LEGACY" --out "$SET/icon_${s}x${s}.png" >/dev/null
  sips -z "$((s * 2))" "$((s * 2))" "$LEGACY" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$OUT/AK820Agent.icns"

ls -la "$OUT/Assets.car" "$OUT/AK820Agent.icns"
echo "==> Done. Commit both, with AppIcon.icon."
