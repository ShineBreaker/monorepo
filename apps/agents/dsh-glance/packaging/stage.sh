#!/usr/bin/env bash
# 把 release 二进制、桌面入口、图标、插件与文档装进统一的 FHS 目录树。
# deb、rpm 与 AppImage 共用同一份安装内容，避免三处清单漂移。
# 用法：packaging/stage.sh <destdir>（二进制路径可用 DSH_GLANCE_BIN 覆盖）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${DSH_GLANCE_BIN:-$ROOT/target/release/dsh-glance}"
DEST="${1:?用法: packaging/stage.sh <destdir>}"

if [[ ! -x "$BIN" ]]; then
  echo "找不到 release 二进制：$BIN（先运行 just app-build 或 cargo build --release --locked）" >&2
  exit 1
fi

mkdir -p \
  "$DEST/usr/bin" \
  "$DEST/usr/share/applications" \
  "$DEST/usr/share/icons/hicolor/scalable/apps" \
  "$DEST/usr/share/icons/hicolor/512x512/apps" \
  "$DEST/usr/share/dsh-glance/plugin" \
  "$DEST/usr/share/dsh-glance/dsbot-plugin" \
  "$DEST/usr/share/doc/dsh-glance"

install -m 0755 "$BIN" "$DEST/usr/bin/dsh-glance"
install -m 0644 "$ROOT/assets/dsh-glance.desktop" "$DEST/usr/share/applications/dsh-glance.desktop"
sed -i 's|@out@|/usr|g' "$DEST/usr/share/applications/dsh-glance.desktop"
install -m 0644 "$ROOT/assets/dsh-glance.svg" "$DEST/usr/share/icons/hicolor/scalable/apps/dsh-glance.svg"
install -m 0644 "$ROOT/assets/dsh-glance.png" "$DEST/usr/share/icons/hicolor/512x512/apps/dsh-glance.png"

cp -R "$ROOT/dsh-glance-plugin/lib" "$DEST/usr/share/dsh-glance/plugin/"
install -m 0644 "$ROOT/dsh-glance-plugin/package.json" "$DEST/usr/share/dsh-glance/plugin/package.json"
install -m 0644 "$ROOT/dsh-glance-plugin/LICENSE" "$DEST/usr/share/dsh-glance/plugin/LICENSE"
install -m 0644 "$ROOT/dsh-glance-plugin/cordis.patch.yml" "$DEST/usr/share/dsh-glance/plugin/cordis.patch.yml"

cp -R "$ROOT/dsh-glance-dsbot-plugin/lib" "$DEST/usr/share/dsh-glance/dsbot-plugin/"
install -m 0644 "$ROOT/dsh-glance-dsbot-plugin/package.json" "$DEST/usr/share/dsh-glance/dsbot-plugin/package.json"
install -m 0644 "$ROOT/dsh-glance-dsbot-plugin/LICENSE" "$DEST/usr/share/dsh-glance/dsbot-plugin/LICENSE"
install -m 0644 "$ROOT/dsh-glance-dsbot-plugin/cordis.patch.yml" "$DEST/usr/share/dsh-glance/dsbot-plugin/cordis.patch.yml"

install -m 0644 "$ROOT/README.md" "$DEST/usr/share/doc/dsh-glance/README.md"
install -m 0644 "$ROOT/LICENSE" "$DEST/usr/share/doc/dsh-glance/LICENSE"
