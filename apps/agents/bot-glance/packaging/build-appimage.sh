#!/usr/bin/env bash
# 把双进程 release 二进制（bot-glance + bot-glance-ui）组装成轻量化自包含 AppImage。
# 彻底剔除 WebKitGTK 6.0、GStreamer、bubblewrap、xdg-dbus-proxy 与全量系统 GSettings schema。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
DIST="$ROOT/dist"
MULTIARCH_LIB="/usr/lib/x86_64-linux-gnu"
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
TOOL_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/bot-glance/appimagetool-1.9.1-x86_64.AppImage"

fail() {
  echo "build-appimage: $*" >&2
  exit 1
}

fetch_tool() {
  mkdir -p "$(dirname "$TOOL_CACHE")"
  if [[ ! -x "$TOOL_CACHE" ]]; then
    local tmp="${TOOL_CACHE}.tmp-$$"
    curl -fsSL --retry 3 -o "$tmp" "$APPIMAGETOOL_URL"
    echo "${APPIMAGETOOL_SHA256}  ${tmp}" | sha256sum -c - >/dev/null
    chmod 0755 "$tmp"
    mv "$tmp" "$TOOL_CACHE"
  else
    echo "${APPIMAGETOOL_SHA256}  ${TOOL_CACHE}" | sha256sum -c - >/dev/null
  fi
}

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
APPDIR="$TMP/AppDir"

packaging/stage.sh "$APPDIR"

sed -i 's|/usr/bin/bot-glance|bot-glance|g' "$APPDIR/usr/share/applications/bot-glance.desktop"
cp "$APPDIR/usr/share/applications/bot-glance.desktop" "$APPDIR/bot-glance.desktop"
cp "$APPDIR/usr/share/icons/hicolor/512x512/apps/bot-glance.png" "$APPDIR/bot-glance.png"
ln -sf bot-glance.png "$APPDIR/.DirIcon"

# 按需 GTK4 前端需要最小化 pixbuf loader（PNG/SVG）与 GTK4 核心 GSettings schema。
PIXBUF_DIR="$MULTIARCH_LIB/gdk-pixbuf-2.0/2.10.0"
if [[ -d "$PIXBUF_DIR/loaders" ]]; then
  install -d "$APPDIR$PIXBUF_DIR/loaders"
  for loader in libpixbufloader-png.so libpixbufloader-svg.so libpixbufloader_svg.so; do
    if [[ -f "$PIXBUF_DIR/loaders/$loader" ]]; then
      install -m 0644 "$PIXBUF_DIR/loaders/$loader" "$APPDIR$PIXBUF_DIR/loaders/$loader"
    fi
  done
  QUERY="$(command -v gdk-pixbuf-query-loaders || find /usr/lib -type f -name gdk-pixbuf-query-loaders 2>/dev/null | head -n 1 || true)"
  if [[ -n "$QUERY" ]]; then
    mapfile -t LOADERS < <(find "$APPDIR$PIXBUF_DIR/loaders" -name '*.so' -type f | sort)
    if (( ${#LOADERS[@]} > 0 )); then
      "$QUERY" "${LOADERS[@]}" | sed "s|$APPDIR/||g" > "$APPDIR$PIXBUF_DIR/loaders.cache"
    fi
  fi
fi

# 仅复制 GTK4 与桌面主题必需的少量 schema（几百 KB，而非整棵系统 schemas）。
SCHEMA_SRC="/usr/share/glib-2.0/schemas"
SCHEMA_DST="$APPDIR/usr/share/glib-2.0/schemas"
install -d "$SCHEMA_DST"
for pat in "org.gtk.gtk4.*" "org.gnome.desktop.interface.gschema.xml" "org.gnome.desktop.enums.xml"; do
  for f in $SCHEMA_SRC/$pat; do
    [[ -f "$f" ]] && cp "$f" "$SCHEMA_DST/"
  done
done
command -v glib-compile-schemas >/dev/null 2>&1 || fail "缺少 glib-compile-schemas（安装 libglib2.0-bin）"
glib-compile-schemas "$SCHEMA_DST"

# 收集双进程 ELF 与已选 loader 所需的最小非核心动态库（glibc / GPU / Wayland / X11 由宿主提供）。
SKIP_LIB_RE='^(ld-linux.*\.so.*|libc\.so.*|libm\.so.*|libdl\.so.*|libpthread\.so.*|librt\.so.*|libresolv\.so.*|libutil\.so.*|libanl\.so.*|libnss_.*\.so.*|libnsl\.so.*|libBrokenLocale\.so.*|libthread_db\.so.*|libmvec\.so.*|libstdc\+\+\.so.*|libgcc_s\.so.*|libGL\.so.*|libEGL\.so.*|libGLX\.so.*|libGLdispatch\.so.*|libOpenGL\.so.*|libdrm\.so.*|libgbm\.so.*|libwayland-client\.so.*|libwayland-egl\.so.*|libwayland-cursor\.so.*|libX11\.so.*|libX11-xcb\.so.*|libxcb\.so.*|libz\.so.*|libexpat\.so.*|libfontconfig\.so.*|libfreetype\.so.*)$'
declare -A SEEN_LIBS=()
MISSING=()

bundle_elf_deps() {
  local elf="$1" line lib dest base real
  while IFS= read -r line; do
    if [[ "$line" == *"=> not found"* ]]; then
      MISSING+=("$elf: $line")
      continue
    fi
    if [[ "$line" =~ =\>\ (/[^[:space:]]+) ]]; then
      lib="${BASH_REMATCH[1]}"
    elif [[ "$line" =~ ^[[:space:]]*(/[^[:space:]]+)[[:space:]]+\(0x ]]; then
      lib="${BASH_REMATCH[1]}"
    else
      continue
    fi
    dest="$lib"
    case "$dest" in
      /lib/*) dest="/usr/lib/${dest#/lib/}" ;;
    esac
    base="$(basename "$dest")"
    if [[ "$base" =~ $SKIP_LIB_RE ]]; then
      continue
    fi
    if [[ -n "${SEEN_LIBS[$dest]+x}" ]]; then
      continue
    fi
    SEEN_LIBS["$dest"]=1
    real="$(readlink -f "$lib")"
    install -D -m 0644 "$real" "$APPDIR$dest"
  done < <(ldd "$elf" 2>/dev/null || true)
}

while IFS= read -r -d '' file; do
  magic="$(head -c 4 "$file" | od -An -tx1 | tr -d ' \n')"
  [[ "$magic" == "7f454c46" ]] || continue
  bundle_elf_deps "$file"
done < <(find "$APPDIR" -type f -print0)

if (( ${#MISSING[@]} > 0 )); then
  printf '构建机缺少以下运行库依赖：\n%s\n' "${MISSING[@]}" >&2
  exit 1
fi

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
set -eu
APPDIR="${APPDIR:-$(cd "$(dirname "$0")" && pwd)}"
export APPDIR
export LD_LIBRARY_PATH="$APPDIR/usr/lib/x86_64-linux-gnu:$APPDIR/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export GSETTINGS_SCHEMA_DIR="$APPDIR/usr/share/glib-2.0/schemas"
export BOT_GLANCE_UI_BIN="$APPDIR/usr/bin/bot-glance-ui"
export GDK_DISABLE="${GDK_DISABLE:-gl,vulkan}"
export GSK_RENDERER="${GSK_RENDERER:-cairo}"
export MALLOC_ARENA_MAX="${MALLOC_ARENA_MAX:-2}"

# loaders.cache 使用相对 APPDIR 的路径，直接定位到打包目录
if [ -f "$APPDIR/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders.cache" ]; then
  TMP_CACHE="${XDG_RUNTIME_DIR:-/tmp}/bot-glance-pixbuf-$$.cache"
  sed "s|usr/lib/|$APPDIR/usr/lib/|g" \
    "$APPDIR/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders.cache" > "$TMP_CACHE"
  export GDK_PIXBUF_MODULE_FILE="$TMP_CACHE"
fi

exec "$APPDIR/usr/bin/bot-glance" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

fetch_tool
mkdir -p "$DIST"
OUT="$DIST/bot-glance-${VERSION}-x86_64.AppImage"
ARCH=x86_64 "$TOOL_CACHE" --no-appstream "$APPDIR" "$OUT" >/dev/null
echo "已生成 $OUT"
