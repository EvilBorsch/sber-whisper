#!/usr/bin/env bash
# Собирает на обычном ПК приложение для Linux на ARM. Распознаватель внутрь не кладётся:
# его ставит пакет sber-whisper-asr (scripts/build-asr-deb.sh).
#   scripts/build-arm64-deb.sh SYSROOT
# SYSROOT — распакованный корень arm64 той системы, где приложение будет работать:
#   mmdebstrap --variant=extract --arch=arm64 --include=libc6-dev,libgcc-s1,libwebkit2gtk-4.1-dev,\
#   libayatana-appindicator3-dev,libgtk-layer-shell-dev,libxdo-dev,librsvg2-dev resolute SYSROOT http://ports.ubuntu.com/ubuntu-ports
# Ещё нужны gcc-aarch64-linux-gnu, npm и rustup target add aarch64-unknown-linux-gnu.
set -euo pipefail

SYSROOT="$(realpath "${1:?usage: $0 SYSROOT}")"
cd "$(dirname "$0")/.."

export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_SYSROOT_DIR="${SYSROOT}"
export PKG_CONFIG_LIBDIR="${SYSROOT}/usr/lib/aarch64-linux-gnu/pkgconfig:${SYSROOT}/usr/share/pkgconfig"
export CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc
export CFLAGS_aarch64_unknown_linux_gnu="--sysroot=${SYSROOT}"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-Clink-arg=--sysroot=${SYSROOT} -Clink-arg=-L${SYSROOT}/usr/lib/aarch64-linux-gnu"

npm run tauri build -- --target aarch64-unknown-linux-gnu --bundles deb \
  --config src-tauri/tauri.system-asr.conf.json
ls -l "${CARGO_TARGET_DIR:-src-tauri/target}"/aarch64-unknown-linux-gnu/release/bundle/deb/*.deb
