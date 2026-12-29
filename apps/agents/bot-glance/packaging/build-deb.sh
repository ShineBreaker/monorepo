#!/usr/bin/env bash
# 在 Ubuntu 26.04（或同代 Debian 衍生版）上把双进程 release 二进制打成 .deb。
# 依赖：dpkg-deb（dpkg-dev）与已构建的 release 二进制（零 GStreamer / 零 WebKit）。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
DEB_VERSION="${VERSION//-/\~}"
ARCH="$(dpkg --print-architecture)"
DIST="$ROOT/dist"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

packaging/stage.sh "$STAGE"
INSTALLED_SIZE="$(du -sk "$STAGE" | cut -f 1)"

mkdir -p "$STAGE/DEBIAN"
cat > "$STAGE/DEBIAN/control" <<EOF
Package: bot-glance
Version: $DEB_VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Maintainer: ShineBreaker <102544159+ShineBreaker@users.noreply.github.com>
Installed-Size: $INSTALLED_SIZE
Depends: libc6, libvpx9 | libvpx8 | libvpx7, libcairo2, libpango-1.0-0, libpangocairo-1.0-0, libglib2.0-0t64 | libglib2.0-0, libgtk-4-1, libgtk4-layer-shell0
Homepage: https://github.com/ShineBreaker/bot-glance
Description: Ultra-lightweight dual-process Wayland desktop companion for Alma and DSH
 A dual-process native Wayland desktop companion: a zero-GTK, zero-GStreamer resident
 daemon (native wl_shm + Cairo + single-threaded libvpx VP9-alpha pet/badge + tray)
 paired with an on-demand GTK4 UI process (settings, quick prompt, big bang, toasts)
 that exits 5 seconds after closing to return UI memory to the OS.
EOF
chmod 0644 "$STAGE/DEBIAN/control"

mkdir -p "$DIST"
OUT="$DIST/bot-glance_${DEB_VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >/dev/null
echo "已生成 $OUT"
