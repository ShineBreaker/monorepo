#!/usr/bin/env bash
# 在 Ubuntu 26.04 上把 release 二进制组装成自包含的 AppImage。
# 依赖：构建用运行库、libgdk-pixbuf-2.0-dev（取 gdk-pixbuf-query-loaders）、
# squashfs-tools、curl，以及可执行的 release 二进制。
# AppDir 布局：把闭包库放在原有的 /usr/lib 路径上，AppRun 用 bundled bubblewrap
# 只读叠加 $APPDIR/usr 到 /usr，使 WebKit 辅助进程与沙箱仍按标准路径找到全部文件。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
DIST="$ROOT/dist"
MULTIARCH_LIB="/usr/lib/x86_64-linux-gnu"
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
TOOL_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/dsh-glance/appimagetool-1.9.1-x86_64.AppImage"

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

# AppImage 内嵌桌面入口使用命令名；安装后由桌面集成指向 AppImage 自身。
sed -i 's|/usr/bin/dsh-glance|dsh-glance|g' "$APPDIR/usr/share/applications/dsh-glance.desktop"
cp "$APPDIR/usr/share/applications/dsh-glance.desktop" "$APPDIR/dsh-glance.desktop"
cp "$APPDIR/usr/share/icons/hicolor/512x512/apps/dsh-glance.png" "$APPDIR/dsh-glance.png"
ln -sf dsh-glance.png "$APPDIR/.DirIcon"

# WebKitGTK 的资源与辅助进程路径编译为 /usr/lib/x86_64-linux-gnu/webkitgtk-6.0，
# 通过 /usr 只读叠加原样提供，不修改 WebKit 二进制。
[[ -d "$MULTIARCH_LIB/webkitgtk-6.0" ]] || fail "未找到 WebKit 辅助进程目录（缺少 libwebkitgtk-6.0-4）"
install -d "$APPDIR$MULTIARCH_LIB"
cp -a "$MULTIARCH_LIB/webkitgtk-6.0" "$APPDIR$MULTIARCH_LIB/"

for bin in /usr/bin/bwrap /usr/bin/xdg-dbus-proxy; do
  [[ -x "$bin" ]] || fail "缺少 $bin（安装 bubblewrap 与 xdg-dbus-proxy）"
  install -D -m 0755 "$bin" "$APPDIR$bin"
done

# 只打包桌宠播放器实际用到的一组 GStreamer 插件，隔离到独立目录，避免与宿主插件版本混用。
GST_PLUGIN_DIR="$(pkg-config --variable=pluginsdir gstreamer-1.0)"
GST_BUNDLE_DIR="$MULTIARCH_LIB/dsh-glance-gstreamer-1.0"
install -d "$APPDIR$GST_BUNDLE_DIR"
for plugin in \
  libgstcoreelements.so \
  libgstapp.so \
  libgstvideoconvertscale.so \
  libgstplayback.so \
  libgsttypefindfunctions.so \
  libgstmatroska.so \
  libgstvpx.so \
  libgstcodecalpha.so \
  libgstvideoparsersbad.so; do
  [[ -f "$GST_PLUGIN_DIR/$plugin" ]] || fail "缺少 GStreamer 插件 $GST_PLUGIN_DIR/$plugin（安装 gst-plugins-base/good/bad）"
  install -m 0644 "$GST_PLUGIN_DIR/$plugin" "$APPDIR$GST_BUNDLE_DIR/$plugin"
done

SCANNER="$(find /usr/lib /usr/libexec -type f -name gst-plugin-scanner 2>/dev/null | head -n 1 || true)"
[[ -n "$SCANNER" ]] || fail "未找到 gst-plugin-scanner"
SCANNER_REL="${SCANNER#/}"
install -D -m 0755 "$SCANNER" "$APPDIR/$SCANNER_REL"
# WebKit 沙箱默认绑定 /usr/libexec/gstreamer-1.0 下的辅助工具；Ubuntu 把它们放在多架构库目录，
# 这里补到默认位置，避免沙箱内媒体管线找不到 scanner。
install -D -m 0755 "$SCANNER" "$APPDIR/usr/libexec/gstreamer-1.0/gst-plugin-scanner"
for helper in gst-install-plugins-helper gst-ptp-helper gst-completion-helper; do
  sibling="$(dirname "$SCANNER")/$helper"
  if [[ -f "$sibling" ]]; then
    install -D -m 0755 "$sibling" "$APPDIR/usr/libexec/gstreamer-1.0/$helper"
  fi
done

# GTK 模块（含输入法 immodule）与 GIO 模块按原目录叠加，保持 GTK 默认搜索路径。
if [[ -d "$MULTIARCH_LIB/gtk-4.0" ]]; then
  cp -a "$MULTIARCH_LIB/gtk-4.0" "$APPDIR$MULTIARCH_LIB/"
fi
GIO_MODULES="$MULTIARCH_LIB/gio/modules"
if [[ -d "$GIO_MODULES" ]]; then
  install -d "$APPDIR$GIO_MODULES"
  cp -a "$GIO_MODULES/." "$APPDIR$GIO_MODULES/"
  if command -v gio-querymodules >/dev/null 2>&1; then
    gio-querymodules "$APPDIR$GIO_MODULES"
  else
    fail "缺少 gio-querymodules（安装 libglib2.0-bin）"
  fi
fi

# gdk-pixbuf loader 缓存里的路径改成 overlay 后的标准路径，运行时与挂载目录无关。
PIXBUF_DIR="$MULTIARCH_LIB/gdk-pixbuf-2.0/2.10.0"
if [[ -d "$PIXBUF_DIR/loaders" ]]; then
  install -d "$APPDIR$PIXBUF_DIR"
  cp -a "$PIXBUF_DIR/loaders" "$APPDIR$PIXBUF_DIR/"
  QUERY="$(command -v gdk-pixbuf-query-loaders || true)"
  if [[ -z "$QUERY" ]]; then
    QUERY="$(find /usr/lib -type f -name gdk-pixbuf-query-loaders 2>/dev/null | head -n 1 || true)"
  fi
  if [[ -n "$QUERY" ]]; then
    mapfile -t LOADERS < <(find "$APPDIR$PIXBUF_DIR/loaders" -name '*.so' -type f | sort)
    "$QUERY" "${LOADERS[@]}" | sed "s|$APPDIR||g" > "$APPDIR$PIXBUF_DIR/loaders.cache"
  else
    fail "缺少 gdk-pixbuf-query-loaders（安装 libgdk-pixbuf-2.0-dev）"
  fi
fi

# GSettings schema 整树复制并重新编译；叠加后标准路径即生效。
SCHEMA_DIR="/usr/share/glib-2.0/schemas"
install -d "$APPDIR$SCHEMA_DIR"
cp -a "$SCHEMA_DIR/." "$APPDIR$SCHEMA_DIR/"
command -v glib-compile-schemas >/dev/null 2>&1 || fail "缺少 glib-compile-schemas（安装 libglib2.0-bin）"
glib-compile-schemas "$APPDIR$SCHEMA_DIR"

# 收集 AppDir 中所有 ELF 的非核心动态库闭包。glibc 与 GPU/DRM 栈由宿主提供，
# 其余库放到与宿主相同的 /usr/lib 路径，叠加后对主进程与 WebKit 沙箱一致可见。
SKIP_LIB_RE='^(ld-linux.*\.so.*|libc\.so.*|libm\.so.*|libdl\.so.*|libpthread\.so.*|librt\.so.*|libresolv\.so.*|libutil\.so.*|libanl\.so.*|libnss_.*\.so.*|libnsl\.so.*|libBrokenLocale\.so.*|libthread_db\.so.*|libmvec\.so.*|libstdc\+\+\.so.*|libgcc_s\.so.*|libGL\.so.*|libEGL\.so.*|libGLX\.so.*|libGLdispatch\.so.*|libOpenGL\.so.*|libdrm\.so.*|libgbm\.so.*|libwayland-client\.so.*|libX11\.so.*|libX11-xcb\.so.*|libxcb\.so.*|libz\.so.*|libexpat\.so.*)$'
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

# 标准路径经 /usr 只读叠加后生效；WebKit 沙箱会把 /usr/lib 与 /usr/share 一并带入。
export GST_PLUGIN_SYSTEM_PATH_1_0="/usr/lib/x86_64-linux-gnu/dsh-glance-gstreamer-1.0"
export GST_PLUGIN_SCANNER="/usr/lib/x86_64-linux-gnu/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner"
export GSETTINGS_SCHEMA_DIR="/usr/share/glib-2.0/schemas"
export GDK_PIXBUF_MODULE_FILE="/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders.cache"

# bwrap 自身在进入命名空间前运行，先用 AppDir 里的库确保它可启动。
BWRAP_LD_LIBRARY_PATH="$APPDIR/usr/lib/x86_64-linux-gnu"
if [ -n "${LD_LIBRARY_PATH:-}" ]; then
  BWRAP_LD_LIBRARY_PATH="$BWRAP_LD_LIBRARY_PATH:$LD_LIBRARY_PATH"
fi
export LD_LIBRARY_PATH="$BWRAP_LD_LIBRARY_PATH"

exec "$APPDIR/usr/bin/bwrap" \
  --bind / / \
  --overlay-src /usr --overlay-src "$APPDIR/usr" --ro-overlay /usr \
  --setenv LD_LIBRARY_PATH "/usr/lib/x86_64-linux-gnu:/usr/lib:/lib/x86_64-linux-gnu" \
  --setenv GST_PLUGIN_SYSTEM_PATH_1_0 "/usr/lib/x86_64-linux-gnu/dsh-glance-gstreamer-1.0" \
  --setenv GST_PLUGIN_SCANNER "/usr/lib/x86_64-linux-gnu/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner" \
  --setenv GSETTINGS_SCHEMA_DIR "/usr/share/glib-2.0/schemas" \
  --setenv GDK_PIXBUF_MODULE_FILE "/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders.cache" \
  --setenv APPDIR "$APPDIR" \
  -- "$APPDIR/usr/bin/dsh-glance" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

fetch_tool
mkdir -p "$DIST"
OUT="$DIST/dsh-glance-${VERSION}-x86_64.AppImage"
ARCH=x86_64 "$TOOL_CACHE" --no-appstream "$APPDIR" "$OUT" >/dev/null
echo "已生成 $OUT"
