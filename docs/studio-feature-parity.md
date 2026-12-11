# Studio features in AK820 Agent

The local fork extends jdlien’s native Agent with Linux support and the missing Studio editors. The main window keeps the original grouped rows. **Lighting → Customize** opens the lighting editor; the new **GIF → Edit…** row opens the image editor. The editors have no tabs or diagnostics page. Clock controls stay in the Clock row, firmware controls in the Firmware row, and Linux receiver tools in **Linux fixes → Receiver sleep fix**.

## Implementation and hardware status

The shared editor and Rust commands are implemented for Linux, Windows, and macOS. The GTK, Win32, and SwiftUI windows launch the same editor with the requested view. Linux packaging includes the editor; Windows and macOS packaging scripts embed it in their native distributions. Windows and macOS packages have not been built or run on their respective operating systems in this Linux session.

The first editor build, `0x907f8d9c`, saved the requested palette but occasionally missed keystrokes. The keyboard recorded a 71 ms maximum gap and 2,009 non-flash stalls of at least 25 ms. Switching to the original Vivid Ripple effect stopped those stalls. The revised `0x7312c95a` build renders two LEDs per main-loop pass instead of up to seventeen. Its flash checksum passed and the Agent restored and read back the keyboard settings. The Linux GTK window opened Lighting → Customize, and Save to keyboard stored Vivid Rainbow Ripples. All seven colors matched readback. The owner typed the second test line exactly with USB connected and the Agent on. The new build recorded zero stalls of at least 25 ms and zero transmit drops in the test. Receiver-only typing, scene behavior after a power cycle, and GIF transfer still need hardware checks.

The subsequent FPB build `0x4edb5899` fixes ripple playback at the high end of the speed slider. The preceding build had speed 255/255 saved on the physical keyboard. It needed 41 rendering passes for 81 LEDs and used software floating point to blend overlapping rings. The new build computes ring radii once per frame and blends with integer arithmetic. Each render pass checks its two-millisecond budget between LEDs. The preview and firmware use the same five speeds, from 0.43 to 2.90 board widths per second. The physical board reported 50.8–58.8 completed frames per second in five consecutive six-second samples at maximum speed. This measures completed firmware frames. Visible motion and receiver-only wake still require a physical check. The flash checksum passed, and the Agent read back the original keymap, profiles and exact four-color scene.

The Ubuntu 24.04.5 receiver-control check used package `0.6.5+studio.3`. Its Rust GTK receiver dialog delegates authorization to systemd. With the GUI running under `NoNewPrivs: 1`, Disable and Enable reported 0/5 and 5/5 active interfaces respectively, and the dialog closed normally. The companion diagnostic independently reported all five active after installation. The device-specific keyd Caps Lock profile matched the wired and receiver keyboard collections and passed hold and overlapping-letter replay tests. The package ships an example for other Linux installations.

| Studio feature | Implementation in this fork | Verification still required |
|---|---|---|
| Automatic connection | Editors use Agent status for USB discovery. Opening Lighting reads the saved scene once through shared Agent HID access. GIF opens without a lighting read. | Reconnect cases with the new editor firmware on all operating systems. |
| Clock and now-playing | Original Agent protocols retained. Linux adds MPRIS and a systemd user service. Manual sync stays in the native Clock row. | Physical Bluetooth and sleep/resume qualification. |
| Linux receiver sleep fix | Separate upstream package; native Receiver dialog shows status and offers authenticated enable/disable. | Physical receiver sleep and wake on the revised firmware. |
| Palette presets | Vivid Rainbow, Jewel Rainbow, Pastel Rainbow, Laser Arcade, Ember, Tidal Pool, and Violet Gold. | Apply each palette to the physical keyboard. |
| Custom palettes | Named palettes with 2–8 RGB colors; editor imports the saved keyboard palette. | Save/readback/power-cycle checks with new firmware. |
| Brightness curves | Firmware default, Linear, Soft ramp, Bright early and a four-point Custom curve with an effect preview. | The firmware harness checked all five levels for each curve. Saving and reading back a custom curve on a physical board remains unverified. |
| Per-key lighting | Clickable key painting, groups, Shortcut Atlas, Topographic, and last sent map. | Check physical key placement and persistence. |
| Mixed effects | Stored per-key effect assignments and palette; firmware renders them without the Agent. | Physical mixed-scene and power-cycle tests. |
| Nine Studio effects and preview | Firmware renderers use the same models as the animated preview. Ripples use physical key presses. | Physical playback and timing checks. The older fixed Vivid Rainbow Ripple build already works over USB and 2.4 GHz. |
| Factory-effect choices | Twenty Studio preview models, plus brightness, speed, direction, and color controls. QMK’s existing onboard catalog remains available. | These models must not be described as exact copies of the closed-source factory algorithms. |
| Music Rhythm, Bars, and Pulse | Host audio capture and temporary frames; timeout restores the saved keyboard effect. | Audio capture and physical rendering on each OS. No music hardware test has been performed. Music needs a running host app. |
| Image/GIF input | GIF, PNG, JPEG, WebP; Fit/Fill, excerpt start, frame limit, playback speed, and animated preview. | Physical upload, timing, and playback. |
| Transfer controls | Progress, cancellation, payload/header checksums, verified readback, and last-upload history. | Physical cancellation and upload recovery checks. |
| Current screen preview | Read from keyboard retrieves stored animation bytes; cached history is identified separately. | Read a real animation and compare display output. This reads the stored animation, not a live LCD screenshot. |
| Screen playback | Show animation or restore dashboard. Images remain stored when the app closes. | Playback restarts at the original dashboard after power-on; automatic GIF playback at boot has not been added. |
| Native main window | Lighting → Customize; GIF → Edit…; existing service and diagnostic rows retained. No editor tabs. | Linux window inspected; Windows and macOS runtime inspection remains. |
| Searchable Ubuntu launcher | AK820 Agent, searchable by AJAZZ, AK820, and Jackrabbit. | System package installation on another Linux machine. |

Saving a scene requires the USB data cable. Once saved with compatible firmware, the keyboard renders it locally across USB, 2.4 GHz, and Bluetooth with the Agent closed. Palette and key assignments use two CRC-protected flash banks. Global brightness and speed retain QMK’s separate EEPROM settings; this is not an atomic transaction across all keyboard settings.

## Checks performed on 2026-12-11

- All **670 Rust library tests** passed, including upload cancellation, invalid input rejection, header publication ordering, and flash readback failure handling.
- Windows GNU-target native app compilation passed. The macOS Rust cross-check passed; SwiftUI compilation and native packaging require macOS and were not run here.
- Three editor codec tests passed. The real Electron renderer passed a fake-keyboard workflow covering palette edits, grouped scenes, upload cancellation, retry, animation readback, separate editor views, and absence of tabs/diagnostics. These tests did not write to hardware.
- **16,200 firmware/preview fixtures**, containing 3,936,600 color channels, passed. The largest difference was 1/255 against a tolerance of 2/255. Interrupted scene saves, bounded reload, partial-frame rejection, and stream timeout restoration passed in the C harness.
- The updated native Linux window was opened and inspected. Its Lighting row has Customize, and GIF has a separate Edit… row.
- Earlier physical checks passed USB clock sync, receiver handshake and clock delivery, settings backup and restore, and the harmless firmware writer surviving an Agent restart. The Rust MPRIS adapter was exercised on an isolated D-Bus session with Unicode metadata, track timing, and player disappearance.
- The owner confirmed typing and vivid ripples with only the 2.4 GHz receiver connected. This applies to the previously flashed fixed-palette ripple build, not the new editor firmware.

The Windows and macOS application updater feeds still target jdlien’s upstream releases, which can replace this fork. A published fork needs its own release feed and signing setup.

A complete destructive flash through the Linux update coordinator, physical Bluetooth, and sleep/resume remain unverified. The earlier keyboard flash used a separate command-line flasher.

## Source and attribution

- Native windows: `ak820-agent/linux-app/src/mod.rs`, `ak820-agent/windows-app/src/ui.rs`, and `ak820-agent/macos-app/Sources/AK820Agent/Views.swift`.
- Shared editor: `desktop/renderer/`, `desktop/src/qmk-service.cjs`, and `desktop/src/qmk-codec.cjs`; interactive hardware commands: `ak820-agent/src/studio.rs`.
- Firmware: pinned commit and bundle checksum in `firmware/studio-source.json`; `firmware/studio-qmk.bundle` contains the Studio commits on the original pinned QMK base. `python3 scripts/setup-studio-firmware.py` restores them into an isolated `.studio-qmk/` checkout. After toolchain setup, build with `AK820_QMK_HOME="$PWD/.studio-qmk" ./build.sh fpb` for this panel, or `daily` for the standard panel. The script leaves existing checkouts unchanged. Build tokens and timestamps vary between builds.
- Studio workflows are adapted to the QMK scene protocol. The shared editor source is included in [desktop](../desktop/).
- The Linux dongle fix is by **Luke (`druby-luke`)**, under the MIT licence. Its unmodified source and licence are retained in `desktop/third-party/ak820-dongle-fix/`. [Original repository](https://github.com/druby-luke/ak820-dongle-linux-fix).
