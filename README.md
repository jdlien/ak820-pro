<p align="center">
  <img src="assets-src/bunny-source.svg" alt="The Jackrabbit logo" width="160">
</p>

# AK820 Pro — the "Jackrabbit" firmware

## Fork Notes

This fork extends [jdlien’s AK820 Pro firmware and Agent](https://github.com/jdlien/ak820-pro).

- **Linux support.** The native Rust/GTK Agent brings keyboard settings, profiles, clock sync, media info and firmware updates to Linux. [Linux installation](ak820-agent/linux-app/README.md)
- **Linux receiver sleep fix.** The Agent adds enable and disable controls for [Luke’s original 2.4 GHz receiver keepalive](https://github.com/druby-luke/ak820-dongle-linux-fix/tree/2db908d9e34d07e31053526d5d1693107c1d23a0).
- **Linux Caps Lock fix.** An optional keyd profile turns Caps Lock off on keypress so an overlapping letter can be typed in lowercase.
- **GIF upload UI.** Fit and preview a GIF, then upload it to the keyboard LCD over USB.
- **Lighting effects UI.** Edit RGB palettes, set per-key colors, assign effects to key groups, and adjust ripple speed and brightness curves. Preview effects or stream audio-reactive lighting to the keyboard.

![AK820 lighting editor showing the Flowing effect, a brightness curve and the per-key color preview](docs/images/lighting-editor.png)

Replacement firmware for the **AJAZZ AK820 Pro**, built on QMK, and
**AK820 Agent**, its companion app for Linux, macOS and Windows. Change every
setting from your computer or from a menu on the keyboard, keep sets of
settings as profiles, and update the firmware from the app. Remap any key,
layer or the knob in VIA, from a browser. The keyboard's 0.85″ screen
becomes something you will actually look at: a clock set from your computer
to within milliseconds, the song that is playing, and the battery left in
hours. On battery, expect a week or more between charges with the lights
on, and two to four weeks in the power-saving modes, from figures measured
on the bench rather than guessed.

**[Upstream Mac and Windows downloads](https://downloads.jdlien.com/)** ·
**[Linux build and install](ak820-agent/linux-app/README.md)** ·
**[Releases](https://github.com/jdlien/ak820-pro/releases)** ·
**[Battery calculator](https://jdlien.github.io/ak820-pro/power/)** ·
**[Get started](#get-started)** ·
**[Before you flash](#before-you-flash)**

## Features

### Every setting from your computer

<p align="center">
  <img src="docs/images/settings-mac.png" alt="Keyboard Settings on a Mac" width="380">
  <img src="docs/images/settings-windows.png" alt="Keyboard Settings on Windows" width="300">
</p>

AK820 Agent's **Keyboard Settings** window (Settings… in the app's Keyboard
row) changes everything the keyboard's own menu does, live as you move the
controls: the lighting, the screen, the clock, how a song is shown, the
battery readout, the font, the lock and charging lights, and the power mode.
Each setting says in a line what it does, and the keyboard's screen names
each change, as its Fn keys do. Your profiles are there too: load, save,
rename and delete them. It works over the USB cable. Above: macOS on the
left, Windows on the right.

### Remap anything with VIA

Every key, every layer and the knob, remapped live in
[VIA](https://usevia.app) from Chrome or Edge, on macOS, Windows or Linux.
No rebuild and nothing to install, and firmware updates keep your
layout. Setup takes a minute: [Remap in VIA](#3-remap-in-via).

### The screen

<p align="center">
  <img src="docs/images/dashboard.webp" alt="The dashboard on JD's board, mid-song" width="320">
</p>

The dashboard shows the time, the track playing (artist, title, play or
pause and, where the player reports it, the time into the song), the battery
as a percentage, hours left or both, the connection (Bluetooth slot, 2.4G or
cable) and the Win/Mac side, and a band for the layer and the lock keys. The
menu and the song's text come in three faces: 8px, 10px, and 10px bold, the
default.

Above, on JD's board: the Mac side and Bluetooth slot 1, the artist and the
title, the time into the track in the clock's place while it plays, and the
battery at 57% with 63 hours of use left in Balanced (the bulb).

The clock and the song come from AK820 Agent on your computer
([below](#ak820-agent-now-playing-the-clock-and-firmware-updates)). Without
it the keyboard works normally, and the clock runs on its own.

### A menu on the keyboard

`Fn` + a click of the knob opens it. Turn to move, click to choose, hold to
go back. Every setting is here, so you never need the app or a shortcut
list:

<p align="center">
  <img src="docs/images/menu-top.png" alt="The menu's top level" width="200">
  <img src="docs/images/menu-lighting.png" alt="The Lighting page" width="200">
  <img src="docs/images/menu-power.png" alt="The Power page" width="200">
  <img src="docs/images/menu-profile.png" alt="A profile's page" width="200">
</p>

- **Lighting:** the effect, brightness, hue, saturation and speed (or a
  second colour), each previewed live as you turn.
- **Screen:** the backlight, 1-100%.
- **Connection:** switch Bluetooth slots and pair a new device, with the
  pairing's progress on screen.
- **Power:** the four power modes ([below](#battery-life-measured)).
- **Indicators:** how bright the lock lights and the charging light are.
- **Clock:** 24 h or 12 h, with or without seconds, the date, or off.
- **Battery:** show the percentage, the hours left, or both.
- **Music:** how the dashboard shows a song: the time into it, the time
  left, the song with the clock kept in its place, or no song at all. A
  preview under the choices shows each one.
- **Profiles**, **Font**, **Reset settings**, **Diagnostics** (system info,
  the health counters, the screen's orientation and the bootloader) and
  **Help** (the shortcuts, and a QR code back to this page).

Typing still works with the menu open, and it closes itself after a minute
idle. Screenshots are the firmware's own frames, rendered by its host test.

### Profiles

Save up to seven sets of settings: the lighting, the screen's level, the
indicators, the clock, the battery readout, the font and the Music setting.
Manage them from the keyboard's menu or from the app. On the keyboard,
resting on a profile for 0.3 s previews it, and a profile can be renamed by
typing. `Fn`+`A` and `Fn`+`S` step to the previous and next one.

**Each side of the Win/Mac switch remembers its own settings.** Flip the
switch and the other side comes back as you left it, saved as a profile or
not.

### Battery life, measured

Most of the work in this firmware went here. The board itself cannot see its
battery: on battery its supply is a regulator's steady 3.9 V. The Bluetooth
module can, through a byte everyone had taken for a fake percentage, which
turned out to be a voltmeter on the pack, good to ~10 mV. A lithium cell's
voltage barely moves across much of its charge, though, so the firmware also
counts energy: it models its own draw second by second (each LED's colour
and brightness, the screen, the radio) and lets the voltage bound the count.
The model was calibrated against a current logger wired into the pack's
lead, over five full drains and charges.

What that gives you:

- **The battery in hours of use,** at the lighting you have now, not only a
  percentage. Or as the icon alone, for a calmer screen.
- **Four power modes**, used on battery. On USB nothing sleeps.

  | Mode | What it does |
  |---|---|
  | Always on | Never dims or sleeps |
  | Balanced | Dims after 10 min idle, sleeps at 20 |
  | Power saver | Types at 75% brightness at most, dims after 1 min, sleeps at 3 |
  | Lights out | Keeps the lights and the screen dark, sleeps after 1 min |

- **A deep sleep at 3.2 mA**, about seven weeks untouched. A key wakes it,
  and the key you pressed still types.
- **A warning when the battery runs low,** and a last stage meant to
  stretch the end of a charge. When the battery row reads "Low", the key
  lighting switches off and typing carries on. After another hour awake on
  battery, or sooner if the battery is nearly flat, the keyboard saves what
  is left: the lights and the screen stay dark, and it sleeps about 30
  seconds after your last key. When a key or the knob wakes it, the screen
  shows "Charge now" for a few seconds (if the screen is on and its
  brightness above zero), so a dark keyboard doesn't look broken. Flipping
  the slider doesn't help: it only restarts the keyboard, and the lights go
  off again within a minute. Plug it in: the warning clears at once and the
  lighting returns about five seconds later. On JD's keyboard the lights
  went off with 8 hours of on-and-off typing left, before this last stage
  existed.

How long a charge lasts (Bluetooth, the screen dim):

| | 8 h of typing a day | 2¾ h a day |
|---|---|---|
| Balanced, every LED full white | 6½ days | 12½ days |
| Balanced, one colour at 75% | 11½ days | 19 days |
| Power saver | 11 days | 3 weeks |
| Lights out | 2 weeks | nearly 4 weeks |

Eight hours means eight hours of nonstop typing, every day, which is more
than almost anyone does. 2¾ hours is JD's own logged use. The table is
modelled from measured parts. The measured figures behind it: 50-52 hours of
nonstop typing at full white, 15.6 Wh from full to 0%, and 9-10 hours to
charge.

**Try your own lighting, screen and mode in the
[battery calculator](https://jdlien.github.io/ak820-pro/power/).** What each
feature costs, and how all of it was measured: [docs/power.md](docs/power.md).

### AK820 Agent: now playing, the clock and firmware updates

AK820 Agent is a small native app for Linux, macOS and Windows. Switch it on once,
and its agent runs in the background from then on, at every login; the
window is for the settings and for checking on it. It shows the track
playing on your computer and keeps the keyboard's clock right, in every
connection mode:

- **over the USB cable**, the clock lands within a few milliseconds;
- **over the 2.4G dongle**, with the cable out;
- **over Bluetooth**, which has no data channel at all, by signalling through
  the keyboard's lock-light report (it never touches Caps Lock).

It reads the system's own now-playing service (MediaRemote on macOS, SMTC on
Windows and MPRIS on Linux), so Spotify, Apple Music, foobar2000 and any browser show up
without per-app support. Linux desktop upgrades use Debian packages. The macOS and Windows apps have built-in
app updaters. The Agent offers keyboard firmware updates in its Firmware row
([below](#updating-the-firmware-from-the-app)).

### Brightness, finely tuned, with no flicker

The key lighting, the screen and the lock and charging lights each have
their own brightness: the screen and the indicators from 1% to 100% in 1%
steps. The lock lights can sit at a faint glow instead of glaring, and
nothing flickers at any level.

## What to expect

This is one person's firmware, tested on two boards. It is careful work, not
a product.

| | macOS | Windows | Linux |
|---|---|---|---|
| The firmware, VIA | ✓ | ✓ | ✓ |
| AK820 Agent (settings, now playing, clock, firmware updates) | ✓ macOS 15 or later, Apple silicon | ✓ | ✓ Ubuntu 24.04 |
| The first flash from stock (a clone of this repository) | ✓ | ✓ (MSYS2) | not tested |

- **VIA macros are effectively gone.** The profiles take the EEPROM's space,
  leaving VIA's macro buffer 18 bytes.
- **There are two screen panels.** If the screen comes up upside down with
  its colours inverted, choose **Flipped** under Screen orientation: in the
  app's Keyboard Settings (Troubleshooting) or the keyboard's menu
  (Diagnostics). It's kept through firmware updates. Nothing is wrong with
  your board. (The `-fpb` build starts flipped.)
- **The battery figures come from one keyboard, one pack, at room
  temperature.** Another unit, an older pack or a cold room will differ.
- Known issues: [plans/BACKLOG.md](plans/BACKLOG.md).

## Get started

**Read [Before you flash](#before-you-flash) first**: save the stock image,
because once it is overwritten there is no reading it back.

### 1. Flash the firmware, once

The first flash from the stock firmware is done from a clone of this
repository. After that, AK820 Agent installs updates (step 2).

macOS (Tahoe 26.x, Apple Silicon or Intel) with Homebrew, or Windows 11 from
the **MSYS2 MinGW 64-bit** shell (`winget install MSYS2.MSYS2`; not Git Bash,
not PowerShell):

```sh
git clone https://github.com/jdlien/ak820-pro && cd ak820-pro
./setup.sh                    # toolchain, pinned dependencies, flasher, tools
./build.sh daily              # or: ./build.sh fpb, for the other panel
./flash.sh ak820pro-builds/out/<the artifact it prints>
```

**Prebuilt instead:** take `ak820pro-via.bin` (or `-fpb.bin`) from
[Releases](https://github.com/jdlien/ak820-pro/releases) and run
`./flash.sh path/to/ak820pro-via.bin`. You still need the clone and
`./setup.sh`, which builds the flasher and the tools; you skip the compile.

`flash.sh` backs up your keymap, profiles and settings, asks you to press
`Fn`+`Esc` for the bootloader, flashes, and restores them.
**From stock, the first time,** put the board in the bootloader by hand (see
below) and add `--no-backup`, since stock has nothing to back up.

**Later updates:** with the keyboard on USB, AK820 Agent (step 2) offers
newer releases in its Firmware row, on macOS and Windows. It does the
backup, the flash and the restore itself, from a signed list of releases,
with no clone needed.

Then write the screen's fonts and icons, once, and power-cycle the board
afterwards (slider to `cable`, unplug ~10 s):

```sh
./time-util-ak820pro/ak820ctl flash write 0x0CE0000 assets-src/current/flash_assets.bin
```

Windows has four traps that all look like something else (CRLF, the venv's
name, `PATH` order, a macOS-only flag). They are written up in
[docs/hardware.md](docs/hardware.md#building-and-flashing-on-windows-msys2).

### 2. Install AK820 Agent

**Linux:** [Build and install the fork’s Ubuntu package](ak820-agent/linux-app/README.md).

Download it from **[downloads.jdlien.com](https://downloads.jdlien.com/)**
(the Mac's disk image is also on
[Releases](https://github.com/jdlien/ak820-pro/releases)).

- **macOS** (15 or later, Apple silicon): open the disk image, drag AK820
  Agent to Applications, open it from there, and turn on the switch at the
  top. For the song over Bluetooth, click **Allow…** on its Bluetooth row
  and turn AK820 Agent on in the Input Monitoring list that opens.
  [`ak820-agent/INSTALL-macos.txt`](ak820-agent/INSTALL-macos.txt) has the
  details.
- **Windows:** run `AK820Agent-win-Setup.exe` (signed; no administrator
  needed), then turn on the switch at the top of the window.

With the keyboard on USB, **Settings…** in the Keyboard row opens Keyboard
Settings. Give the clock ~15 minutes after the first install: it slews
rather than jumping, and learns the USB timing as it goes. Closing the
window leaves the agent running.

<details>
<summary>Without the app: the agent from the command line</summary>

Use the app or this, not both.

**Windows:** take the zip from
[Releases](https://github.com/jdlien/ak820-pro/releases), unzip it anywhere,
and from a terminal in that folder (not elevated):

```powershell
.\ak820 install --clock --radio --lockchan
```

**macOS:** build it from the clone (Rust needed):

```sh
(cd ak820-agent && cargo build --release)
scripts/build-helper-macos.sh
ak820-agent/target/release/ak820 install --clock --radio --lockchan
```

`--clock` keeps the clock, `--radio` sends the song over the 2.4G dongle and
`--lockchan` over Bluetooth; leave off what you don't want. `install` copies
the program into place and starts it at every login (a per-user Scheduled
Task on Windows, a LaunchAgent on macOS). On macOS, `--lockchan` needs
**Input Monitoring** for `ak820-agent`.

```sh
ak820 status      # running? the last sync and push, the board's health
ak820 probe       # what the system says is playing; touches no keyboard
ak820 uninstall   # stop and remove it
```

The installed copy is not on `PATH`: it lives in
`~/Library/Application Support/ak820pro/bin` on macOS and
`%LOCALAPPDATA%\ak820pro\bin` on Windows.

</details>

### 3. Remap in VIA

The board is not in VIA's public list, so hand VIA the definition once per
browser:

1. Plug in the USB cable (the slider position does not matter), and **turn
   AK820 Agent off** while you use VIA (the switch at the top of its window;
   on again after). Two programs talking to the board at once can each get
   the other's replies.
2. In **Chrome or Edge**, open [usevia.app](https://usevia.app), click
   **Authorize device** and pick the AK820 PRO. VIA says it could not find a
   definition. That is expected.
3. Settings (the gear) → turn on **Show Design tab**. Design (the
   paintbrush) → **Load Draft Definition** → `via.json`, from
   [Releases](https://github.com/jdlien/ak820-pro/releases) or
   `qmk_firmware-ak820pro/keyboards/a_jazz/ak820pro/via.json` after
   `./setup.sh`.
4. Re-select the keyboard. Configure now works: keymap, layers, knob,
   lighting.

The layers are `WINBASE=0, WINFN=1, MACBASE=2, MACFN=3`, and the Win/Mac
switch picks the base, so a remap usually belongs on **both 0 and 2**.
Firmware updates, from the app or `flash.sh`, keep your keymap. To save it yourself:
`hostagent/ak820keymap.py dump`.

## Shortcuts

The menu covers all of these. They are here for speed.

| Keys | Does |
|---|---|
| `Fn` + knob click | Open or close the menu |
| `Fn`+`Q` / `W` / `E` | Bluetooth slot 1-3 (hold 2 s to pair) |
| Slider | Bluetooth / 2.4G / cable |
| `Fn`+`←` / `→` | Hue |
| `Fn`+`↑` / `↓` | Brightness |
| `Fn`+`,` / `.` | Saturation |
| `Fn`+`-` / `=` | Effect speed (second colour on Alphas/Mods) |
| `Fn`+`\` | Next effect |
| `Fn`+`X` | Lights on/off |
| `Fn`+`PgUp` / `PgDn` | Screen brightness |
| `Fn`+`Home` | Screen on/off |
| `Fn`+`C` | Clock format |
| `Fn`+`M` | Music: the time into the song, the time left, Music+clock, or off |
| `Fn`+`A` / `S` | Previous / next settings profile |
| `Fn`+`B` | Power mode |
| `Fn`+`D` | Health page (hold to reset its counters) |
| `Fn`+`Esc` | Bootloader |

A board updated with `flash.sh` keeps its own VIA keymap, where `Fn`+`M`,
`Fn`+`A` and `Fn`+`S` may do nothing yet: bind VIA's **Music**, **Prof-** and
**Prof+** keys (among its custom keycodes) on both Fn layers.

## Before you flash

1. **Download the stock image first.** It cannot be read off the board, so
   this download is your only way back. Get
   `AJAZZ_AK820PRO_PID_8009_V1.13_SN32F290.bin` from
   [fpb/ajazz-ak820-pro](https://github.com/fpb/ajazz-ak820-pro)
   (`StockFWBinaries/`):

       shasum -a 256 AJAZZ_AK820PRO_PID_8009_V1.13_SN32F290.bin
       cd0b01e30cb727d658a540922d1fb153bcfaa3da2ac97902ba547af9e97012ab

   Not v1.14: it changes the USB id, and AJAZZ's own software stops seeing
   the board.
2. **From stock, the first time,** the bootloader needs the 2-pin header
   under the spacebar shorted while the board powers up, with the slider on
   `cable`. fpb's repo has the photo. After that, `Fn`+`Esc` or `flash.sh`
   does it.
3. **The bootloader looks exactly like a dead keyboard:** a
   `BOOTLOADER / 0C45:7140` splash, then dark, no typing. That is normal.
   Look for USB id `0C45:7140` (macOS:
   `ioreg -p IOUSB -w0 -l | grep -c '"idProduct" = 28992'`), and recover by
   re-running the flash, not by power-cycling.
4. **A flash erases the board's settings.** `flash.sh` backs up the keymap,
   the profiles, the lighting and the live settings, and refuses to flash if
   a backup fails. It also refuses on battery once the battery is at 0%. The
   Bluetooth slot and the clock's trim come back on their own.

## Updating the firmware from the app

AK820 Agent, on macOS and Windows, updates a keyboard that already runs
this firmware. When a new release is out, the app's Firmware row offers it.
The update takes about 20 seconds; keep the keyboard plugged in by USB until
it finishes.

- **Kept:** the keymap and the knob, the lighting, the settings profiles,
  the current settings and the screen's orientation. They're backed up first and restored after. Macros
  are kept if they fit the new firmware. If they don't, the update stops
  before changing anything and offers to go on without them.
- **Reset:**
  - which Bluetooth device the keyboard is set to (switch back with `Fn`+`Q`,
    `W` or `E`);
  - the battery level, which shows "Charge" on USB until a full charge or
    30 minutes on battery;
  - the clock's fine-tuning, relearned within minutes on USB;
  - the battery history.
- **The backup** is kept in
  `~/Library/Application Support/ak820pro/firmware/<the update>/backup` on
  macOS and `%LOCALAPPDATA%\ak820pro\firmware\<the update>\backup` on
  Windows.
  Changes made on the keyboard after you click Update aren't in it.
- **A release build** can't be put in update mode by the app, so the window
  asks you to press `Fn`+`Esc`. A dev build goes by itself.
- **A dev build** has no release to say which screen it has, so the window
  asks: Standard, or Alternate if Standard shows the screen upside down or
  inverted.

## Troubleshooting

- **Keys feel slow or go missing:** open `Fn`+`D`. If `rowgap` is in single
  digits and `stall>25` is 0, the firmware is fine; look for a program on
  the computer polling the keyboard.
- **VIA misbehaves, or the agent logs failed pushes:** both are talking to
  the board. Turn AK820 Agent off while you use VIA.
- **The screen is upside down with its colours inverted:** Screen
  orientation, Flipped (the app's Troubleshooting, or the menu's
  Diagnostics).
- **The clock is off:** check the computer's clock first. Windows syncs
  only every ~9 hours out of the box (`w32tm /resync`).
- **Nothing playing on the screen:** check that AK820 Agent is switched on.
  On macOS over Bluetooth, check Input Monitoring (the app's Bluetooth
  row).
- **The board went dark mid-flash:** it is in the bootloader. Run the
  update or `flash.sh` again.
- **The board reset when you moved the slider:** the slider switches the
  power source, and most flips reboot the board. That is the hardware.
- **The board froze, then came back by itself after ~12 s:** a watchdog
  restarted it, and the screen says so. If it keeps happening, please open
  an issue.
- The agent's log: `~/Library/Logs/ak820pro/ak820-agent.log` on macOS,
  `%LOCALAPPDATA%\ak820pro\ak820-agent.log` on Windows.

## For developers

[`CLAUDE.md`](CLAUDE.md) has the working notes for changing things, and
[`docs/`](docs/) the topic docs: wireless, display, fonts and assets, clock,
LEDs, hardware, the MCU, battery, power, the test bench.

| Path | What |
|---|---|
| [`docs/`](docs/) | The topic docs; [`docs/power.md`](docs/power.md) is the battery-life reference |
| [`site/`](site/) | The [battery calculator](https://jdlien.github.io/ak820-pro/power/), published from `main`; its numbers come from the firmware's power model (`scripts/power_model.py`) |
| [`ak820-agent/`](ak820-agent/) | The agent, one Rust daemon for Linux, macOS and Windows, and AK820 Agent: the Linux app ([`linux-app/`](ak820-agent/linux-app/), GTK), the Mac app (`macos-app/`, SwiftUI) and the Windows app (`windows-app/`) |
| [`hostagent/`](hostagent/) | The tools `flash.sh` uses: keymap, lighting and profile backups, the battery log, the health counters |
| [`scripts/`](scripts/) | Bench and test tooling, generators, the VIA sync check |
| [`assets-src/`](assets-src/) | The fonts, the splash and the screen's asset image |
| [`plans/`](plans/) | Live work, known issues, designs |
| [`history/`](history/) | Measured results and audits worth keeping |
| `qmk_firmware-ak820pro/` | The firmware, cloned by `setup.sh` at the commit [`deps.lock`](deps.lock) pins |

The firmware is the
[`ak820pro-jdlien`](https://github.com/jdlien/qmk_firmware/tree/ak820pro-jdlien)
branch of a QMK fork; the board lives in `keyboards/a_jazz/ak820pro/`. Its
ChibiOS patches are commits on
[`jdlien/ChibiOS-Contrib`](https://github.com/jdlien/ChibiOS-Contrib/tree/ak820pro-patches).

## Credit

fpb did the original port, the CH582F protocol reverse-engineering, the
hardware documentation, and the macOS Tahoe flasher fix. This fork is board
hardening, the screen, the menu, the battery work, clock sync and the agent
on top of that.
[`ak820pro-builds/UPSTREAM-CONTRIBUTIONS.md`](ak820pro-builds/UPSTREAM-CONTRIBUTIONS.md)
sorts what belongs upstream from what is personal preference.

[quill4gen7](https://github.com/quill4gen7) proved the idea behind the
wireless data channel in the
[`notify` branch](https://github.com/quill4gen7/ak820-pro/tree/notify) of a
fork of this repo: toggling the lock lights as data bits to get data from
the computer to the board, from Linux over the 2.4G dongle. Our channel is a
separate implementation, but we would not have tried it without that proof.
The raw-HID jump to the bootloader came from the same fork.

The screen's faces are [Cozette](https://github.com/slavfox/Cozette) (MIT),
[Terminus](https://terminus-font.sourceforge.net/) (SIL OFL 1.1) and
[Iosevka](https://github.com/be5invis/Iosevka) (SIL OFL 1.1).

<p align="center">
  <img src="docs/images/menu-more-info.png" alt="Help, More info: the credits" width="200">
</p>

## Licence

This repository is free software under the
[GNU General Public License, version 3 or later](LICENSE): the agent, the
apps, the scripts and the documentation. A few pieces keep their own: the
MediaRemote helper ([MIT](ak820-agent/helper/LICENSE)), the screen's fonts
(Cozette, [MIT](assets-src/COZETTE-LICENSE); Terminus and Iosevka, SIL OFL
1.1), and the power page's D3 and Plot (`site/vendor/`). The firmware lives
in the [QMK fork](https://github.com/jdlien/qmk_firmware/tree/ak820pro-jdlien),
GPLv2 or later like QMK itself.

No warranty: this is one person's keyboard firmware, published in case it is
useful to someone with the same keyboard.
