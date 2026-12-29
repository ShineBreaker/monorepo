#!/usr/bin/env bash
# 把双进程 release 二进制（bot-glance 守护进程 + bot-glance-ui 按需前端）、桌面入口、图标、
# 随包插件与文档装进统一的 FHS 目录树。deb、rpm 与 AppImage 共用同一份安装内容。
# 用法：packaging/stage.sh <destdir>（可用 BOT_GLANCE_BIN / BOT_GLANCE_UI_BIN 覆盖）
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${BOT_GLANCE_BIN:-$ROOT/target/release/bot-glance}"
UI_BIN="${BOT_GLANCE_UI_BIN:-$ROOT/target/release/bot-glance-ui}"
DEST="${1:?用法: packaging/stage.sh <destdir>}"

if [[ ! -x "$BIN" ]]; then
  echo "找不到 release 守护进程：$BIN（先运行 cargo build --release --locked）" >&2
  exit 1
fi
if [[ ! -x "$UI_BIN" ]]; then
  echo "找不到 release 按需前端：$UI_BIN（先运行 cargo build --release --locked）" >&2
  exit 1
fi

mkdir -p \
  "$DEST/usr/bin" \
  "$DEST/usr/share/applications" \
  "$DEST/usr/share/icons/hicolor/scalable/apps" \
  "$DEST/usr/share/icons/hicolor/512x512/apps" \
  "$DEST/usr/share/bot-glance/alma-plugin" \
  "$DEST/usr/share/bot-glance/dsh-plugin/lib" \
  "$DEST/usr/share/doc/bot-glance"

install -m 0755 "$BIN" "$DEST/usr/bin/bot-glance"
install -m 0755 "$UI_BIN" "$DEST/usr/bin/bot-glance-ui"
install -m 0644 "$ROOT/assets/bot-glance.desktop" "$DEST/usr/share/applications/bot-glance.desktop"
sed -i 's|@out@|/usr|g' "$DEST/usr/share/applications/bot-glance.desktop"
install -m 0644 "$ROOT/assets/bot-glance.svg" "$DEST/usr/share/icons/hicolor/scalable/apps/bot-glance.svg"
install -m 0644 "$ROOT/assets/bot-glance.png" "$DEST/usr/share/icons/hicolor/512x512/apps/bot-glance.png"

install -m 0644 "$ROOT/plugins/bot-glance-alma-plugin/manifest.json" "$DEST/usr/share/bot-glance/alma-plugin/manifest.json"
install -m 0644 "$ROOT/plugins/bot-glance-alma-plugin/main.ts" "$DEST/usr/share/bot-glance/alma-plugin/main.ts"
install -m 0644 "$ROOT/plugins/shared/bot-glance-driver-client.mjs" "$DEST/usr/share/bot-glance/alma-plugin/driver-client.mjs"
install -m 0644 "$ROOT/plugins/bot-glance-alma-plugin/LICENSE" "$DEST/usr/share/bot-glance/alma-plugin/LICENSE"

install -m 0644 "$ROOT/plugins/bot-glance-dsh-plugin/package.json" "$DEST/usr/share/bot-glance/dsh-plugin/package.json"
install -m 0644 "$ROOT/plugins/bot-glance-dsh-plugin/cordis.patch.yml" "$DEST/usr/share/bot-glance/dsh-plugin/cordis.patch.yml"
install -m 0644 "$ROOT/plugins/bot-glance-dsh-plugin/LICENSE" "$DEST/usr/share/bot-glance/dsh-plugin/LICENSE"
install -m 0644 "$ROOT/plugins/bot-glance-dsh-plugin/lib/index.js" "$DEST/usr/share/bot-glance/dsh-plugin/lib/index.js"
install -m 0644 "$ROOT/plugins/bot-glance-dsh-plugin/lib/client.js" "$DEST/usr/share/bot-glance/dsh-plugin/lib/client.js"
install -m 0644 "$ROOT/plugins/shared/bot-glance-driver-client.mjs" "$DEST/usr/share/bot-glance/dsh-plugin/lib/driver-client.mjs"

install -m 0644 "$ROOT/README.md" "$DEST/usr/share/doc/bot-glance/README.md"
install -m 0644 "$ROOT/LICENSE" "$DEST/usr/share/doc/bot-glance/LICENSE"
