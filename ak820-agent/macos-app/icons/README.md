# AK820 Agent.app's icon

The Jackrabbit bunny, white on a dark tile, like the keyboard's boot splash
(12-07).

| File | What |
|---|---|
| `AppIcon.icon/` | **The Icon Composer file: edit this one.** macOS 26 and later draw it, with the glass, the dark, clear and tinted variants |
| `bunny-white.svg` | The bunny as an Icon Composer layer: a full 1024 artboard, white, in position (centred at 0.25 of the original, 3 pt right), so it drops in at scale 1 with no overrides. Made with `svgo` (one decimal, the transform baked into the paths) from `assets-src/bunny-source.svg`, which stays the README's logo and the menu art's source |

## Editing

1. Open `AppIcon.icon` in Icon Composer (Xcode, Open Developer Tool, Icon
   Composer; or `/Applications/Xcode.app/Contents/Applications/Icon Composer.app`).
2. Edit it and save it in place: it's a folder, its layers in `Assets/` and
   their arrangement in `icon.json`. Layers drawn as separate SVGs (a
   background, a keycap, the bunny) give the glass the most to work with.
   Export each as a full 1024 × 1024 artboard with the art in place (Apple's
   advice): it then drops in at scale 1. Avoid nested `<svg>` elements.
3. `scripts/build-macos-icons.sh` compiles it into `../packaging/`:
   `Assets.car` for macOS 26 and later, and `AK820Agent.icns` for macOS 15
   to 25, which is Icon Composer's own render of the same file on the old
   grid (nothing to export by hand). Commit `AppIcon.icon` and the outputs
   together: a release build uses the outputs, so it needs neither Xcode
   nor ImageMagick.
