# Shared environment for the nested-niri harness. Source this file, do not
# execute it: `. "$(dirname "$0")/env.sh"`.
#
# What it does:
#   - resolves the isolated root ($NOSD_NIRI_DIR, default /tmp/nosd-niri-verify)
#     and refuses to run if it resolves somewhere unsafe
#   - exports the isolated HOME/XDG_* tree so the nested compositor and the
#     shell under test never touch the real session's config, state, caches,
#     IPC sockets, or notification bus
#   - scrubs compositor fingerprints (NIRI_SOCKET, HYPRLAND_*, LABWC_PID) so
#     services cannot accidentally reach the real compositor
#   - defines helpers used by the sibling scripts: niri_socket/wayland_socket
#     discovery, qs() IPC wrapper, niri_msg()

ISO="${NOSD_NIRI_DIR:-/tmp/nosd-niri-verify}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$SCRIPT_DIR/../../.." && pwd)"
# Reuse the test backend resolver so explicit NOSD_PKG_BACKEND=nix never
# falls through to Guix merely because both tools are installed.
# shellcheck source=../lib/pkgenv.sh
. "$SCRIPT_DIR/../lib/pkgenv.sh"

# Same safety rule as repro-hover-crash.sh: the tree below ISO is wiped and
# repopulated, so it must never resolve to $HOME or a system path.
ISO_REAL="$(readlink -f "$ISO" 2>/dev/null || echo "$ISO")"
case "$ISO_REAL" in
  /|"$HOME"|"$HOME"/*|/etc|/usr|/gnu|/run/user/*|"")
    echo "refusing to run: NOSD_NIRI_DIR resolves to unsafe path '$ISO_REAL'" >&2
    return 1 2>/dev/null || exit 2 ;;
esac

# The real session's wayland socket — the compositor the nested niri runs as a
# window on. Prefer the caller's own WAYLAND_DISPLAY (that is the socket the
# invoking session is talking to), fall back to the first socket in the real
# runtime dir. Everything else under XDG_RUNTIME_DIR must stay real-session,
# only the wayland socket path crosses the boundary.
if [ -n "${WAYLAND_DISPLAY:-}" ]; then
  case "$WAYLAND_DISPLAY" in
    /*) REAL_WL="$WAYLAND_DISPLAY" ;;
    *)  REAL_WL="/run/user/${UID:-1000}/$WAYLAND_DISPLAY" ;;
  esac
else
  REAL_WL="$(ls /run/user/"${UID:-1000}"/wayland-* 2>/dev/null | head -1)"
fi
[ -S "$REAL_WL" ] || { echo "no real wayland socket at '$REAL_WL'" >&2; return 1 2>/dev/null || exit 1; }
REAL_WL="$(readlink -f "$REAL_WL")"

export ISO REPO REAL_WL
# Capture the real home before we shadow it — used for well-known binary paths.
export HOME_REAL="$HOME"
export HOME="$ISO/home"
export XDG_CONFIG_HOME="$ISO/config"
export XDG_CACHE_HOME="$ISO/cache"
export XDG_STATE_HOME="$ISO/state"
export XDG_DATA_HOME="$ISO/data"
export XDG_RUNTIME_DIR="$ISO/runtime"
export NOSD_CONFIG_DIR="$ISO/config/nosdshell/"
export NOSD_CACHE_DIR="$ISO/cache/nosdshell/"
export XDG_CURRENT_DESKTOP=niri

# Compositor fingerprints: never let the nested side inherit a socket or pid
# that points at the real session (CompositorService, tray daemons and niri's
# own client code all probe these).
unset NIRI_SOCKET HYPRLAND_INSTANCE_SIGNATURE LABWC_PID SWAYSOCK I3SOCK WAYLAND_DISPLAY

# quickshell binary: caller override, then resolve the selected package. The
# shipped runtime is the nosDshell fork; QS_PKG=quickshell is an explicit
# upstream compatibility check. The package shells are one-off and do not
# alter any profile. Never hardcode a store path: upgrades invalidate it.
QS_PKG="${QS_PKG:-quickshell-nosd-git}"
# guix 后端用本仓库的开发期包定义（jeans channel 里该 fork 是私有包）。
QS_GUIX_LOAD=()
if [ -d "$REPO/../../../../../modules/monorepo" ]; then
  QS_GUIX_LOAD=(-L "$(cd "$REPO/../../../../../modules" && pwd)")
fi
QS_EXEC_BACKEND=direct
if [ -n "${QS_BIN:-}" ]; then
  QS_EXEC_BACKEND=explicit
fi
if [ -z "${QS_BIN:-}" ]; then
  QS_BACKEND="$(nosd_pkg_backend)"
  case "$QS_BACKEND" in
    guix)
      QS_EXEC_BACKEND=guix
      # Keep the command name, not an ephemeral profile path. qs_exec/qs_start
      # enter the same package shell for every invocation, so the command is
      # resolved inside the environment that actually launches it.
      QS_BIN=quickshell
      ;;
    nix)
      QS_EXEC_BACKEND=nix
      QS_ENV="$(nosd_nix_env 2>/dev/null || true)"
      if [ -n "$QS_ENV" ] && [ -d "$QS_ENV/bin" ]; then
        # The Nix test environment carries the fork, Qt plugins, QML modules,
        # GI typelibs and runtime helpers together. Export the same search
        # paths as pkgenv.sh so direct nested-niri launches cannot differ from
        # verify.sh or lint.sh.
        export PATH="$QS_ENV/bin:$PATH"
        export QML_IMPORT_PATH="$QS_ENV/lib/qt-6/qml${QML_IMPORT_PATH:+:$QML_IMPORT_PATH}"
        export QT_PLUGIN_PATH="$QS_ENV/lib/qt-6/plugins${QT_PLUGIN_PATH:+:$QT_PLUGIN_PATH}"
        export XDG_DATA_DIRS="$QS_ENV/share${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
        export FONTCONFIG_FILE="$QS_ENV/fonts.conf"
        export GI_TYPELIB_PATH="$QS_ENV/lib/girepository-1.0"
        export NOSD_QSQML="$(cat "$QS_ENV/quickshell-path")/lib/qt-6/qml"
        export NOSD_QTQML="$QS_ENV/lib/qt-6/qml"
        if [ ! -d /run/opengl-driver ] && [ -f "$QS_ENV/share/glvnd/egl_vendor.d/50_mesa.json" ]; then
          export __EGL_VENDOR_LIBRARY_FILENAMES="$QS_ENV/share/glvnd/egl_vendor.d/50_mesa.json"
          export LIBGL_DRIVERS_PATH="$QS_ENV/lib/dri"
          export GBM_BACKENDS_PATH="$QS_ENV/lib/gbm"
        fi
        QS_BIN="$QS_ENV/bin/qs"
        [ -x "$QS_BIN" ] || QS_BIN="$QS_ENV/bin/quickshell"
        [ -x "$QS_BIN" ] || QS_BIN=""
      fi
      ;;
    none)
      ;;
  esac
fi
[ -n "$QS_BIN" ] || echo "warning: no selected quickshell runtime found; set QS_BIN or install $QS_PKG" >&2
export QS_BIN QS_EXEC_BACKEND

# Run the selected shell with the package backend's runtime search paths. A
# Guix store binary is not self-contained, so it must be launched through the
# same `guix shell` that resolved it; explicit paths and the Nix environment
# are already self-contained and execute directly.
qs_exec() {
  if [ "$QS_EXEC_BACKEND" = guix ]; then
    # Callers commonly use `VAR=value qs_exec ...`; export those assignments
    # before entering Guix so the inner process receives the nested socket and
    # isolated XDG paths too.
    export HOME XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME XDG_DATA_HOME
    export XDG_RUNTIME_DIR XDG_CURRENT_DESKTOP NOSD_CONFIG_DIR NOSD_CACHE_DIR
    export WAYLAND_DISPLAY NIRI_SOCKET
    guix shell "${QS_GUIX_LOAD[@]}" "$QS_PKG" -- "$@"
  else
    "$@"
  fi
}

# Start the long-running shell with exec so the pidfile identifies the actual
# Guix/Nix launcher rather than an extra Bash wrapper. This keeps stop.sh's
# pidfile-only cleanup reliable on both backends.
qs_start() {
  if [ "$QS_EXEC_BACKEND" = guix ]; then
    export HOME XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME XDG_DATA_HOME
    export XDG_RUNTIME_DIR XDG_CURRENT_DESKTOP NOSD_CONFIG_DIR NOSD_CACHE_DIR
    export WAYLAND_DISPLAY NIRI_SOCKET
    exec guix shell "${QS_GUIX_LOAD[@]}" "$QS_PKG" -- "$@"
  else
    exec "$@"
  fi
}

# --- helpers ---------------------------------------------------------------

# The nested niri's own IPC socket (inside the isolated runtime dir).
niri_socket() { ls "$ISO/runtime"/niri.*.sock 2>/dev/null | head -1; }

# The wayland socket the nested niri exposes to clients running inside it.
wayland_socket() { ls "$ISO/runtime" 2>/dev/null | grep -E '^wayland-[0-9]+$' | head -1; }

# Talk to the shell's IPC inside the nested env.
qs() {
  HOME="$ISO/home" XDG_CONFIG_HOME="$ISO/config" XDG_CACHE_HOME="$ISO/cache" \
  XDG_STATE_HOME="$ISO/state" XDG_DATA_HOME="$ISO/data" XDG_RUNTIME_DIR="$ISO/runtime" \
  NOSD_CONFIG_DIR="$ISO/config/nosdshell/" NOSD_CACHE_DIR="$ISO/cache/nosdshell/" \
  WAYLAND_DISPLAY="$(wayland_socket)" \
  qs_exec "$QS_BIN" -p "$REPO" ipc call "$@"
}

# Talk to the nested niri's IPC (screenshot, layers, windows, ...).
niri_msg() {
  NIRI_SOCKET="$(niri_socket)" XDG_RUNTIME_DIR="$ISO/runtime" niri msg "$@"
}

# Wait until the shell IPC answers `state all` (max ~60 s). Fails fast if the
# recorded shell pid died.
wait_shell_ready() {
  local i
  for i in $(seq 1 120); do
    qs state all >/dev/null 2>&1 && return 0
    [ -f "$ISO/runtime/shell.pid" ] && ! kill -0 "$(cat "$ISO/runtime/shell.pid")" 2>/dev/null && {
      echo "shell died" >&2; tail -25 "$ISO/log/shell.log" >&2; return 1; }
    sleep 0.5
  done
  echo "shell IPC timeout" >&2; tail -25 "$ISO/log/shell.log" >&2; return 1
}
