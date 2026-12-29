#!/usr/bin/env bash
# 在对应构建发行版上检查最终产物，而不是尚未压包的 staging 目录。
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
package="$(realpath "${1:?usage: verify-package.sh PACKAGE}")"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
root="$tmp/root"
mkdir "$root"

case "$package" in
  *.deb) dpkg-deb -x "$package" "$root" ;;
  *.rpm) (cd "$root" && rpm2cpio "$package" | cpio -id --quiet) ;;
  *.AppImage)
    (cd "$tmp" && "$package" --appimage-extract >/dev/null)
    root="$tmp/squashfs-root"
    lib="$root/usr/lib/x86_64-linux-gnu"
    export LD_LIBRARY_PATH="$lib:$lib/pulseaudio:$root/usr/lib"
    ;;
  *) echo "Unknown package: $package" >&2; exit 1 ;;
esac

for bin in bot-glance bot-glance-ui; do
  exe="$root/usr/bin/$bin"
  test -x "$exe"
  deps="$(ldd "$exe")"
  if [[ "$deps" == *'not found'* ]]; then echo "$deps" >&2; exit 1; fi
  needed="$(readelf -d "$exe")"
  if [[ "$bin" == bot-glance ]]; then
    [[ "$needed" =~ \[(libvpx\.so\.([0-9]+))\] ]]
    soname="${BASH_REMATCH[1]}"
    vpx="libvpx${BASH_REMATCH[2]}"
    if grep -Eq '\[lib(gtk|gst|webkit)' <<<"$needed"; then exit 1; fi
  else
    grep -Fq '[libgtk-4.so.' <<<"$needed"
    grep -Fq '[libgtk4-layer-shell.so.' <<<"$needed"
  fi
done

plugins="$root/usr/share/bot-glance"
for file in manifest.json main.ts LICENSE; do
  cmp "plugins/bot-glance-alma-plugin/$file" "$plugins/alma-plugin/$file"
done
for file in package.json cordis.patch.yml lib/index.js lib/client.js LICENSE; do
  cmp "plugins/bot-glance-dsh-plugin/$file" "$plugins/dsh-plugin/$file"
done
for dir in alma-plugin dsh-plugin/lib; do
  cmp plugins/shared/bot-glance-driver-client.mjs "$plugins/$dir/driver-client.mjs"
done

case "$package" in
  *.deb)
    depends="$(dpkg-deb -f "$package" Depends)"
    echo "$depends"
    # Exactly one matching ABI, never an alternative permitting another SONAME.
    test "$(grep -oE 'libvpx[0-9]+' <<<"$depends")" = "$vpx"
    grep -Eq "(^|, )$vpx( \\([^)]+\\))?(,|$)" <<<"$depends"
    for dep in wl-clipboard pulseaudio-utils glib-networking librsvg2-common; do
      grep -Fxq "$dep" < <(tr ',' '\n' <<<"$depends" | sed 's/^ *//')
    done
    ;;
  *.rpm)
    requires="$(rpm -qpR "$package")"
    grep -Fq "$soname(" <<<"$requires"
    for dep in wl-clipboard pulseaudio-utils glib-networking glycin-loaders; do
      grep -Fxq "$dep" <<<"$requires"
    done
    ;;
  *.AppImage)
    for so in "$soname" libgtk-4.so.1 libgtk4-layer-shell.so.0 libpulse.so.0; do
      test -s "$lib/$so"
    done
    test -s "$lib/gio/modules/libgiognutls.so"
    grep -Fq 'gio-tls-backend' "$lib/gio/modules/giomodule.cache"
    test -s "$lib/gdk-pixbuf-2.0/2.10.0/loaders/libpixbufloader_svg.so"
    test -s "$lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"
    test -s "$root/usr/share/glib-2.0/schemas/gschemas.compiled"
    for name in glycin-image-rs glycin-svg; do
      test -x "$root/usr/libexec/glycin-loaders/2+/$name"
      test -s "$root/usr/share/glycin-loaders/2+/conf.d/$name.conf"
    done
    "$root/usr/bin/wl-paste" --version
    "$root/usr/bin/paplay" --version
    mkdir -m 700 "$tmp/run"
    # 无实例时 --status 会启动并驻留；同一批命令要求退出，隔离宿主 socket。
    env -i PATH=/usr/bin:/bin HOME="$tmp" XDG_RUNTIME_DIR="$tmp/run" \
      timeout 10 "$root/AppRun" --status --quit
    test -z "$(find "$tmp/run" -name 'bot-glance-*' -print -quit)"
    ;;
esac
echo "Verified $package ($soname)"
