#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
source_dir="$root/.linux-tools/SonixFlasherC"
pin=9533cdd326bf2c947d0ea22db4c2c4c75bf3cb97
destination=${1:?Pass the output binary path}
if [ ! -d "$source_dir/.git" ]; then
    mkdir -p "$(dirname "$source_dir")"
    git clone --branch ak820pro --single-branch https://github.com/jdlien/SonixFlasherC.git "$source_dir"
fi
git -C "$source_dir" checkout --detach "$pin"
if git -C "$source_dir" apply --check "$root/scripts/linux/sonixflasher-linux.patch" 2>/dev/null; then
    git -C "$source_dir" apply "$root/scripts/linux/sonixflasher-linux.patch"
else
    git -C "$source_dir" apply --reverse --check "$root/scripts/linux/sonixflasher-linux.patch"
fi
# Overrides also permit a toolchain unpacked outside /usr.
if [ -z "${LIBUSB_CFLAGS:-}" ]; then LIBUSB_CFLAGS=$(pkg-config --cflags libusb-1.0); fi
if [ -z "${LIBUSB_LIBS:-}" ]; then LIBUSB_LIBS=$(pkg-config --libs libusb-1.0); fi
mkdir -p "$(dirname "$destination")"
read -r -a compile_flags <<< "$LIBUSB_CFLAGS"
read -r -a link_flags <<< "$LIBUSB_LIBS"
"${CC:-cc}" -O2 -Wall -DUSE_LIBUSB "${compile_flags[@]}" \
    "$source_dir/sonixflasher.c" "$source_dir/hid_wrappers.c" "$source_dir/sha256.c" \
    "${link_flags[@]}" -o "$destination"
