# AK820 Agent for Linux

The Linux desktop app is a Rust/GTK 3 window in the shared Agent crate. It runs on a desktop with a user D-Bus session and systemd. The Debian package targets Ubuntu 24.04. Run the commands below from the repository root.

## Build and install

Install a stable Rust toolchain and Node.js 22.12 or later with npm. The package build also needs Git, the C toolchain, GTK development headers, libusb and Debian packaging tools.

```sh
sudo apt install build-essential git pkg-config libgtk-3-dev libusb-1.0-0-dev dpkg-dev curl
./scripts/package-linux.sh
sudo apt install ./dist/ak820-agent_0.7.0+studio.1_$(dpkg --print-architecture).deb
ak820 install
ak820 gui
```

Open **AK820 Agent** from the desktop launcher on subsequent runs. The main switch enables the background service at login. The package includes the shared lighting and GIF editors, the firmware helper and device access rules. Reconnect the USB cable once if the desktop session has not yet picked up the rules.

## Keyboard and receiver

- **Keyboard → Settings** reads the keyboard over USB. Compatible firmware supports live edits, profile management and reset. During a firmware or animation transfer, wait for it to finish and select **Try again**.
- **Clock → Sync now** requests synchronization through the running Agent. For receiver clock calibration, connect both USB and the receiver, set the keyboard to 2.4 GHz, turn the Agent switch off, run `ak820 radio calibrate`, and turn it back on. Linux media players publish track information through MPRIS.
- **Linux fixes → Caps Lock fix** shows the active keyd configuration. With keyd installed, merge the bindings in `/usr/share/doc/ak820-agent/examples/ak820-caps-lock.conf` into the AK820 profile under `/etc/keyd/`, or copy the example there for a new profile, then run `sudo keyd reload`.
- **Linux fixes → Receiver sleep fix** controls the optional receiver workaround. Install the companion package with `sudo apt install ./dist/ak820-dongle-fix_1.0.0-1_all.deb`. The dialog reports the interface status and uses system authentication. [Companion source and license](../../desktop/third-party/ak820-dongle-fix/)
- **Firmware** opens the shared backup, update and restore workflow. **Updates → Check** checks signed upstream keyboard firmware. Install newer desktop builds with apt. Upstream firmware can replace features specific to Studio.

## Lighting and LCD animation

**Lighting → Customize** reads the saved scene over USB. Edit the palette, key assignments, effect speed or brightness curve, preview the result, and use **Save to keyboard**. Custom scenes require Studio firmware. The curve applies to the editor’s five brightness positions. Music playback requires the editor to remain open.

**GIF → Edit** imports an animation, fits it to the 128 × 128 screen, and uploads it over USB with checksum verification. The keyboard holds one animation. See the [Studio feature and compatibility notes](../../docs/studio-feature-parity.md) and the [pinned Studio firmware source](../../firmware/studio-source.json).

To apply a scene from a script, create a JSON file such as `{"effect":"Ripples","palette":"Vivid Rainbow","brightness":5,"speed":3}` and run these commands.

```sh
node desktop/tools/encode-lighting.cjs lighting.json lighting.scene
ak820 studio lighting lighting.scene
ak820 studio settings
```

## Source and tests

- [src](src/) contains the GTK window and Settings and Firmware dialogs.
- [packaging](packaging/) contains the desktop entry, device access rules, receiver service and Caps Lock example.
- [Linux platform code](../src/platform/linux/) handles USB, receiver transport, MPRIS and the user service. [Shared keyboard settings](../src/settings.rs) describes the fields and profile protocol for the native windows.
- [Desktop editor](../../desktop/) contains the shared Electron interface. [Linux packaging script](../../scripts/package-linux.sh) builds the Rust binaries, editor and Debian packages.

```sh
cargo test --locked --manifest-path ak820-agent/Cargo.toml
npm --prefix desktop ci
npm --prefix desktop test
npm --prefix desktop run build
```

The service is `ak820-agent.service` under the logged-in user. **Open Log** opens the Agent log. Runtime status and settings are under `~/.local/state/ak820-agent/`.
