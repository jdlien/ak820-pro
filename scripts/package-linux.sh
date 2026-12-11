#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
crate="$root/ak820-agent"
version="0.7.0+studio.1"
arch=$(dpkg --print-architecture)
output="$root/dist"
stage=$(mktemp -d)
chmod 755 "$stage"
trap 'rm -rf "$stage"' EXIT
cargo build --locked --release --manifest-path "$crate/Cargo.toml"
npm --prefix "$root/desktop" ci --no-audit --no-fund
npm --prefix "$root/desktop" run build
node "$root/desktop/tools/package-editor.cjs" linux
"$root/scripts/linux/build-flasher.sh" "$crate/target/release/ak820-sonixflasher"
# Derive the minimum from the actual build host rather than advertising an
# older glibc than the packaged executables can run against.
minimum_glibc=$(objdump -T "$crate/target/release/ak820" "$crate/target/release/ak820-agent" "$crate/target/release/ak820-sonixflasher" |
    sed -nE 's/.*GLIBC_([0-9.]+).*/\1/p' | sort -Vu | tail -n 1)
test -n "$minimum_glibc"
install -Dm755 "$crate/target/release/ak820" "$stage/usr/bin/ak820"
install -Dm755 "$crate/target/release/ak820-agent" "$stage/usr/bin/ak820-agent"
install -Dm755 "$crate/target/release/ak820-sonixflasher" "$stage/usr/bin/ak820-sonixflasher"
install -Dm644 "$root/.linux-tools/SonixFlasherC/LICENSE" "$stage/usr/share/doc/ak820-agent/sonixflasher-copyright"
install -Dm644 "$crate/packaging/windows/AK820Agent-256.png" "$stage/usr/lib/ak820-agent/ak820-agent.png"
install -Dm644 "$crate/packaging/windows/AK820Agent-256.png" "$stage/usr/share/icons/hicolor/256x256/apps/ak820-agent.png"
mkdir -p "$stage/usr/lib/ak820-agent/editor"
cp -a "$root/desktop/dist/AK820 Agent Editor-linux-$(node -p 'process.arch')/." "$stage/usr/lib/ak820-agent/editor/"
chmod -R a+rX "$stage/usr/lib/ak820-agent/editor"
chmod 4755 "$stage/usr/lib/ak820-agent/editor/chrome-sandbox"
install -Dm755 "$crate/linux-app/packaging/interface-access" "$stage/usr/lib/ak820-agent/interface-access"
install -Dm644 "$crate/linux-app/packaging/ak820-receiver@.service" "$stage/usr/lib/systemd/system/ak820-receiver@.service"
install -Dm644 "$crate/linux-app/packaging/70-ak820-agent.rules" "$stage/usr/lib/udev/rules.d/70-ak820-agent.rules"
install -Dm644 "$crate/linux-app/packaging/ak820-agent.desktop" "$stage/usr/share/applications/ak820-agent.desktop"
install -Dm644 "$crate/linux-app/packaging/ak820-caps-lock.conf" "$stage/usr/share/doc/ak820-agent/examples/ak820-caps-lock.conf"
install -Dm644 "$root/LICENSE" "$stage/usr/share/doc/ak820-agent/copyright"
mkdir -p "$stage/DEBIAN" "$output"
cat > "$stage/DEBIAN/control" <<EOF
Package: ak820-agent
Version: $version
Architecture: $arch
Maintainer: AK820 Agent contributors
Depends: libc6 (>= $minimum_glibc), libgcc-s1, libusb-1.0-0, python3, libgtk-3-0t64, curl, systemd, udev, polkitd, util-linux, libnss3, libasound2t64, libgbm1, libxss1, libxtst6, pulseaudio-utils
Recommends: ak820-dongle-fix
Section: utils
Priority: optional
Installed-Size: $(du -sk "$stage/usr" | cut -f1)
Description: Linux desktop Agent for the AJAZZ AK820 Pro QMK firmware
 Native desktop controls, clock synchronization, now-playing display,
 receiver transport, keyboard settings backup, and Linux login service.
EOF
cat > "$stage/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
systemctl daemon-reload || true
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules || true
    for device in /sys/bus/usb/devices/*; do
        [ "$(cat "$device/idVendor" 2>/dev/null)" = 0c45 ] || continue
        case "$(cat "$device/idProduct" 2>/dev/null)" in
            8009|fdfd) udevadm trigger --parent-match="$device" --subsystem-match=hidraw --action=change || true ;;
        esac
    done
fi
if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database -q || true; fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then gtk-update-icon-cache -q -t /usr/share/icons/hicolor || true; fi
EOF
chmod 755 "$stage/DEBIAN/postinst"
dpkg-deb --root-owner-group --build "$stage" "$output/ak820-agent_${version}_${arch}.deb"
upstream="$root/desktop/third-party/ak820-dongle-fix"
fix="$stage/companion"
mkdir -p "$fix/DEBIAN"
make -C "$upstream" install DESTDIR="$fix"
fix_version=$(cat "$upstream/VERSION")
sed "s/@VERSION@/$fix_version/g" "$upstream/packaging/deb/control" > "$fix/DEBIAN/control"
for script in postinst prerm postrm; do install -m755 "$upstream/packaging/deb/$script" "$fix/DEBIAN/$script"; done
install -Dm644 "$upstream/LICENSE" "$fix/usr/share/doc/ak820-dongle-fix/copyright"
dpkg-deb --root-owner-group --build "$fix" "$output/ak820-dongle-fix_${fix_version}-1_all.deb"
