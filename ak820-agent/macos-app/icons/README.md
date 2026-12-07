# AK820 Agent.app's icon

**The placeholder (12-07)** is the Jackrabbit bunny, white on a dark tile, like
the keyboard's boot splash. The real icon replaces it here.

| File | What |
|---|---|
| `AppIcon.icon/` | **The Icon Composer file: edit this one.** macOS 26 and later draw it, with the glass, the dark, clear and tinted variants |
| `app-icon-legacy.png` | The flat icon for macOS 15 to 25: 1024 × 1024, the tile 824 px on the macOS grid, its shadow included |
| `app-icon-legacy.svg` | The placeholder's source for that PNG |
| `bunny-white.svg` | The bunny as an Icon Composer layer: a full 1024 artboard, white, in position (centred at 0.25 of the original, 3 pt right), so it drops in at scale 1 with no overrides. Made with `svgo` (one decimal, the transform baked into the paths) from `assets-src/bunny-source.svg`, which stays the README's logo and the menu art's source |

## Editing

1. Open `AppIcon.icon` in Icon Composer (Xcode, Open Developer Tool, Icon
   Composer; or `/Applications/Xcode.app/Contents/Applications/Icon Composer.app`).
2. Edit it and save it in place: it's a folder, its layers in `Assets/` and
   their arrangement in `icon.json`. Layers drawn as separate SVGs (a
   background, a keycap, the bunny) give the glass the most to work with.
   Export each as a full 1024 × 1024 artboard with the art in place (Apple's
   advice): it then drops in at scale 1. Avoid nested `<svg>` elements.
3. Export a flat 1024 px PNG for older macOS over `app-icon-legacy.png`
   (Icon Composer's export, or by hand: the tile 824 px, centred).
4. `scripts/build-macos-icons.sh` compiles both into `../packaging/`
   (`Assets.car`, `AK820Agent.icns`). Commit the sources and the outputs
   together: a release build uses the outputs, so it needs neither Xcode's
   `actool` nor ImageMagick.
