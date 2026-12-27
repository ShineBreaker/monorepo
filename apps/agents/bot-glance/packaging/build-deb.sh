#!/usr/bin/env bash
# 在 Ubuntu 26.04（或同代 Debian 衍生版）上把 target/release/bot-glance 打成 .deb。
# 依赖：dpkg-deb（dpkg-dev）与已构建的 release 二进制。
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
Depends: libc6, libgtk-4-1, libwebkitgtk-6.0-4, libgtk4-layer-shell0, libgstreamer1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, bubblewrap, xdg-dbus-proxy
Recommends: gstreamer1.0-gl
Homepage: https://github.com/ShineBreaker/bot-glance
Description: Native GTK4 multi-backend desktop companion for Alma and DeepSeek Harness
 A lightweight native GTK4 Wayland companion (desktop pet, floating badge or tray)
 connecting to local Alma and DeepSeek Harness backends, with a native four-page
 settings center and bundled DSH appearance, DS Bot adapter, and Alma bridge plugins.
EOF
chmod 0644 "$STAGE/DEBIAN/control"

mkdir -p "$DIST"
OUT="$DIST/bot-glance_${DEB_VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >/dev/null
echo "已生成 $OUT"
