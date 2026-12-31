# Package backend for the test harness. Source this file, then run commands
# with `nosd_pkg_run "<guix package list>" cmd args...`.
#
# NOSD_PKG_BACKEND selects where the tools come from:
#   guix  `guix shell <list> -- cmd`: the default on the Guix dev machine.
#   nix   the superset environment in Scripts/test/lib/testenv.nix, built
#         from the nixpkgs pinned in nosd-pkgs/flake.lock. The default
#         quickshell is nosd-pkgs#quickshell-nosd-git; QS_PKG=quickshell
#         explicitly selects upstream for compatibility checks.
#   auto  (default) guix when `guix` is on PATH, else nix, else fail.
#
# With no GPU render node (/dev/dri/renderD*), both backends switch the
# compositor to wlroots' pixman renderer and the client to Mesa llvmpipe;
# the shell then renders shaders (MultiEffect shadows, blur) in software.
#
# The isolated session has no platform theme, so Qt would look icons up in
# hicolor alone and every app icon, fallback included, would fail to load.
# QS_ICON_THEME (read by quickshell at start) selects Papirus, which both
# package lists ship; set it yourself to try another theme.

NOSD_PKGENV_REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# nosd-pkgs 是独立仓库，不在本仓库内；nix 后端要用 NOSD_NIX_FLAKE 指向它的检出。
NOSD_NIX_FLAKE="${NOSD_NIX_FLAKE:-}"

nosd_pkg_backend() {
  case "${NOSD_PKG_BACKEND:-auto}" in
    guix | nix) echo "$NOSD_PKG_BACKEND" ;;
    auto)
      if command -v guix > /dev/null; then echo guix
      elif command -v nix > /dev/null; then echo nix
      else echo none
      fi ;;
    *) echo "invalid NOSD_PKG_BACKEND=${NOSD_PKG_BACKEND}" >&2; echo none ;;
  esac
}

# Prints the store path of the nix test environment, building it on first use.
nosd_nix_env() {
  local nixpkgs quickshell quickshell_pkg
  [ -f "$NOSD_NIX_FLAKE/flake.nix" ] || {
    echo "Nix test flake not found: $NOSD_NIX_FLAKE" >&2
    return 1
  }

  # The nixpkgs input is not a flake output named `path`; resolve its locked
  # store path through the root flake instead of accidentally using a registry
  # input or an unlocked nixpkgs.
  nixpkgs=$(nix eval --raw --impure --expr \
    "(builtins.getFlake \"path:$NOSD_NIX_FLAKE\").inputs.nixpkgs.outPath") || return 1
  quickshell_pkg="${QS_PKG:-quickshell-nosd-git}"
  case "$quickshell_pkg" in
    quickshell-nosd-git)
      quickshell=$(nix build --no-link --print-out-paths \
        "$NOSD_NIX_FLAKE#quickshell-nosd-git" | tail -1) || return 1
      ;;
    quickshell)
      # The compatibility path uses the same locked nixpkgs, but does not
      # silently substitute the fork.
      quickshell=$(nix build --no-link --print-out-paths --impure \
        --expr "(import $nixpkgs {}).quickshell" | tail -1) || return 1
      ;;
    *)
      echo "unsupported QS_PKG for Nix backend: $quickshell_pkg" >&2
      return 2
      ;;
  esac

  nix build --no-link --print-out-paths --impure \
    --expr "import $NOSD_PKGENV_REPO/Scripts/test/lib/testenv.nix { nixpkgs = $nixpkgs; quickshell = $quickshell; }" | tail -1
}

nosd_software_render_env() {
  if ! ls /dev/dri/renderD* > /dev/null 2>&1; then
    export WLR_RENDERER=pixman LIBGL_ALWAYS_SOFTWARE=1
  fi
}

# nosd_pkg_run "<guix packages>" cmd args...
nosd_pkg_run() {
  local pkgs="$1"
  shift
  nosd_software_render_env
  export QS_ICON_THEME="${QS_ICON_THEME:-Papirus}"
  case "$(nosd_pkg_backend)" in
    guix)
      # quickshell-nosd-git 不是 jeans channel 的公开包，而是本仓库
      # modules/monorepo/packages/nosd.scm 里的 define-public 开发包；
      # 在 monorepo 布局下把本地 modules 加进 load-path。
      local guix_load=()
      local modules="$NOSD_PKGENV_REPO/../../../../../modules"
      if [ -d "$modules/monorepo" ]; then
        guix_load=(-L "$(cd "$modules" && pwd)")
      fi
      # guix shell 会合入插件文件，但不一定设置 QML_IMPORT_PATH。只补当前
      # profile 的桥；verify/bench 内层仍会把本地 bridge/build 放在它前面。
      # shellcheck disable=SC2086,SC2016
      guix shell "${guix_load[@]}" $pkgs -- bash -c '
        qml="${GUIX_ENVIRONMENT:?}/lib/qt6/qml"
        if [ -f "$qml/Nosd/Core/libnosd_core_plugin.so" ]; then
          export QML_IMPORT_PATH="$qml${QML_IMPORT_PATH:+:$QML_IMPORT_PATH}"
        fi
        exec "$@"
      ' nosd-pkgenv "$@"
      ;;
    nix)
      local env
      env=$(nosd_nix_env) || { echo "nix test environment failed to build" >&2; return 1; }
      # Outside NixOS there is no /run/opengl-driver: point glvnd at the
      # environment's Mesa (hardware drivers included, llvmpipe fallback).
      local egl=()
      [ -d /run/opengl-driver ] || egl=(
        "__EGL_VENDOR_LIBRARY_FILENAMES=$env/share/glvnd/egl_vendor.d/50_mesa.json"
        "LIBGL_DRIVERS_PATH=$env/lib/dri"
        "GBM_BACKENDS_PATH=$env/lib/gbm"
      )
      env "NOSD_PKG_BACKEND=nix" \
        "PATH=$env/bin:$PATH" \
        "QML_IMPORT_PATH=$env/lib/qt-6/qml" \
        "QT_PLUGIN_PATH=$env/lib/qt-6/plugins" \
        "XDG_DATA_DIRS=$env/share" \
        "FONTCONFIG_FILE=$env/fonts.conf" \
        "GI_TYPELIB_PATH=$env/lib/girepository-1.0" \
        "NOSD_QSQML=$(cat "$env/quickshell-path")/lib/qt-6/qml" \
        "NOSD_QTQML=$env/lib/qt-6/qml" \
        "${egl[@]}" \
        "$@"
      ;;
    *)
      echo "no package backend: install guix or nix (see DEBUGGING.md「运行环境」)" >&2
      return 2
      ;;
  esac
}
