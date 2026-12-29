#!/usr/bin/env bash
# 打包双进程与运行时辅助程序。保留 GTK 传递链接的库（包括发行版的 GStreamer）。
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

# 这些进程和动态模块不会出现在两个主程序的 DT_NEEDED 中。
install -m 0755 /usr/bin/{wl-paste,paplay} "$APPDIR/usr/bin/"
GIO_DIR="$MULTIARCH_LIB/gio/modules"
install -Dm0644 "$GIO_DIR/libgiognutls.so" "$APPDIR$GIO_DIR/libgiognutls.so"
gio-querymodules "$APPDIR$GIO_DIR"

# Ubuntu 26.04 的 gdk-pixbuf 2.44 还会通过 Glycin 子进程解码 PNG/SVG。
for name in glycin-image-rs glycin-svg; do
  bin="/usr/libexec/glycin-loaders/2+/$name"
  conf="/usr/share/glycin-loaders/2+/conf.d/$name.conf"
  install -Dm0755 "$bin" "$APPDIR$bin"
  install -Dm0644 "$conf" "$APPDIR$conf"
done
PIXBUF_DIR="$MULTIARCH_LIB/gdk-pixbuf-2.0/2.10.0"
loader="$PIXBUF_DIR/loaders/libpixbufloader_svg.so"
install -Dm0644 "$loader" "$APPDIR$loader"
"$MULTIARCH_LIB/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders" "$loader" > "$APPDIR$PIXBUF_DIR/loaders.cache"
grep -Fq "$loader" "$APPDIR$PIXBUF_DIR/loaders.cache" || fail "无法加载 SVG 模块"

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
glib-compile-schemas --strict "$SCHEMA_DST"

# 收集双进程 ELF 与已选 loader 所需的最小非核心动态库（glibc / GPU / Wayland / X11 由宿主提供）。
SKIP_LIB_RE='^(ld-linux.*\.so.*|libc\.so.*|libm\.so.*|libdl\.so.*|libpthread\.so.*|librt\.so.*|libresolv\.so.*|libutil\.so.*|libanl\.so.*|libnss_.*\.so.*|libnsl\.so.*|libBrokenLocale\.so.*|libthread_db\.so.*|libmvec\.so.*|libstdc\+\+\.so.*|libgcc_s\.so.*|libGL\.so.*|libEGL\.so.*|libGLX\.so.*|libGLdispatch\.so.*|libOpenGL\.so.*|libdrm\.so.*|libgbm\.so.*|libwayland-client\.so.*|libwayland-egl\.so.*|libwayland-cursor\.so.*|libX11\.so.*|libX11-xcb\.so.*|libxcb\.so.*|libz\.so.*|libexpat\.so.*|libfontconfig\.so.*|libfreetype\.so.*)$'
declare -A SEEN_LIBS=()
MISSING=()

bundle_elf_deps() {
  local elf="$1" line lib dest base real deps
  deps="$(LC_ALL=C ldd "$elf")" || fail "ldd: $elf"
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
  done <<< "$deps"
}

# 先固定待查 ELF，避免遍历期间又递归扫描刚复制的库。
for file in "$APPDIR"/usr/bin/* "$APPDIR"/usr/libexec/glycin-loaders/2+/* \
            "$APPDIR$GIO_DIR"/*.so "$APPDIR$loader"; do
  bundle_elf_deps "$file"
done

if (( ${#MISSING[@]} > 0 )); then
  printf '构建机缺少以下运行库依赖：\n%s\n' "${MISSING[@]}" >&2
  exit 1
fi

install -m 0755 packaging/AppRun "$APPDIR/AppRun"

fetch_tool
mkdir -p "$DIST"
OUT="$DIST/bot-glance-${VERSION}-x86_64.AppImage"
ARCH=x86_64 "$TOOL_CACHE" --appimage-extract-and-run --no-appstream "$APPDIR" "$OUT" >/dev/null
bash packaging/verify-package.sh "$OUT"
echo "已生成 $OUT"
