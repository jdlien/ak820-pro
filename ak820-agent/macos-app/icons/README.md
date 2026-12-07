# AK820 Agent.app's icon

**The placeholder (12-07)** is the Jackrabbit bunny, white on a dark tile, like
the keyboard's boot splash. The real icon replaces it here.

| File | What |
|---|---|
| `AppIcon.icon/` | **The Icon Composer file: edit this one.** macOS 26 and later draw it, with the glass, the dark, clear and tinted variants |
| `app-icon-legacy.png` | The flat icon for macOS 15 to 25: 1024 × 1024, the tile 824 px on the macOS grid, its shadow included |
| `app-icon-legacy.svg` | The placeholder's source for that PNG |

## Editing

1. Open `AppIcon.icon` in Icon Composer (Xcode, Open Developer Tool, Icon
   Composer; or `/Applications/Xcode.app/Contents/Applications/Icon Composer.app`).
2. Edit it and save it in place: it's a folder, its layers in `Assets/` and
   their arrangement in `icon.json`. Layers drawn as separate SVGs (a
   background, a keycap, the bunny) give the glass the most to work with.
3. Export a flat 1024 px PNG for older macOS over `app-icon-legacy.png`
   (Icon Composer's export, or by hand: the tile 824 px, centred).
4. `scripts/build-macos-icons.sh` compiles both into `../packaging/`
   (`Assets.car`, `AK820Agent.icns`). Commit the sources and the outputs
   together: a release build uses the outputs, so it needs neither Xcode's
   `actool` nor ImageMagick.
