#!/usr/bin/env bash
# 在 Ubuntu 26.04（或同代 Debian 衍生版）上把双进程 release 二进制打成 .deb。
# 依赖：dpkg-dev 与已构建的 release 二进制。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
DEB_VERSION="${VERSION//-/\~}"
ARCH="$(dpkg --print-architecture)"
DIST="$ROOT/dist"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
STAGE="$TMP/debian/bot-glance"

packaging/stage.sh "$STAGE"
INSTALLED_SIZE="$(du -sk "$STAGE" | cut -f 1)"

# dpkg-shlibdeps 需要 debian/control；在临时目录内解析两个 ELF 的
# SONAME 和符号版本，不能用其它发行版的 libvpx ABI 作备选。
printf 'Source: bot-glance\n\nPackage: bot-glance\nArchitecture: any\n' > "$TMP/debian/control"
mkdir -p "$STAGE/DEBIAN"
SHLIBS="$(cd "$TMP" && dpkg-shlibdeps -O debian/bot-glance/usr/bin/{bot-glance,bot-glance-ui} |
  sed -n 's/^shlibs:Depends=//p')"
test -n "$SHLIBS"
cat > "$STAGE/DEBIAN/control" <<EOF
Package: bot-glance
Version: $DEB_VERSION
Section: utils
Priority: optional
Architecture: $ARCH
Maintainer: ShineBreaker <102544159+ShineBreaker@users.noreply.github.com>
Installed-Size: $INSTALLED_SIZE
Depends: $SHLIBS, glib-networking, librsvg2-common, wl-clipboard, pulseaudio-utils
Homepage: https://github.com/ShineBreaker/monorepo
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
bash packaging/verify-package.sh "$OUT"
echo "已生成 $OUT"
