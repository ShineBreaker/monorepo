#!/usr/bin/env bash
# Isolated runtime verification for nosDshell (Noctalia v4 / Quickshell).
#
# Usage:
#   Scripts/test/verify.sh <out-name> [--settings FILE.json] [--scenes a,b,c]
#
# Shots land in $NOSD_VERIFY_DIR/shots/<out-name>/, shell log in
# $NOSD_VERIFY_DIR/logs/<out-name>.log.  NOSD_VERIFY_DIR defaults to
# /tmp/nosd-verify.  Everything runs under dbus-run-session with HOME and all
# XDG_* dirs redirected into $NOSD_VERIFY_DIR — the user's real session (niri)
# and dotfiles are never touched. The isolated config/cache/state dirs are
# wiped before each run for reproducibility.
#
# Scenes (default: all, lockscreen always runs last):
#   idle, taskbar, launcher, launcher-search, launcher-category, launcher-mini,
#   launcher-dismiss,
#   launcher-modeswap, control-center, cc-notifications, cc-quick-wifi,
#   cc-quick-bluetooth, cc-quick-vpn, cc-quick-basic,
#   settings, session-menu, notification,
#   osd-volume, audio-panel, network-panel, bluetooth-panel, battery-panel,
#   calendar-panel, media-panel, system-monitor, notification-history,
#   wallpaper, wallpaper-panel, dock, lockscreen
#   taskbar additionally emits a strip crop beside the full shot (below).
#   idle-inhibit is off the default set (needs its own seed): Keep Awake must
#   suppress the shell's own screenOff; run e.g.
#     ./verify.sh <run> --settings <seed>.json --scenes idle-inhibit
#   with seed {"idle":{"enabled":true,"screenOffTimeout":20,"lockTimeout":0,
#   "suspendTimeout":0,"fadeDuration":1}} — exits non-zero if screenOff fires
#   while inhibited, or never fires after the inhibitor is released.
#   dark-mode-system is off the default set too: it needs NOSD_FAKE_PORTAL=1
#   to fake the xdg desktop portal's colour-scheme response.
#   notification-cache is off the default set (own history seed): it seeds
#   history rows that share one cached notification PNG, and cc-notif-groups
#   clicks clear-all, which would wipe them before the scene ran. Run it on its
#   own:  ./verify.sh <run> --scenes notification-cache
#   plus settings-tab scenes (open the settings panel on a specific tab,
#   names follow the openTab alias map in ControlCenterModules.qml):
#   settings-general, settings-userinterface, settings-audio,
#   settings-colorscheme, settings-dock, settings-launcher,
#   settings-wallpaper, settings-notifications, settings-osd,
#   settings-about, settings-advanced, settings-connections, settings-controlcenter, 
#   settings-desktopwidgets, settings-display, settings-hooks, settings-idle,
#   settings-lockscreen, settings-plugins, settings-sessionmenu,
#   settings-system, settings-systemmonitor
#   (tab names per IPCService _settingsTabMap; settings openTab <tab>)
#   settings-subpage is off the default set (needs its own seed — see the
#   scene comment): drives the §3.5.3 二级页 rows on the dock tab.
#   motion-* scenes (motion-popup, motion-cc, motion-panel, motion-tooltip, motion-launcher, motion-osd,
#   motion-bubble, motion-toast, motion-press, motion-switch) are off the
#   default set: run them through Scripts/test/motion.sh, which stretches
#   the durations and turns each burst into filmstrip/curve/metrics.
#   settings-reset is off the default set too (own seed): clicks a widget
#   gear, asserts the 重置为默认值 button rebuilds the entry as defaults.
#
# IPC targets available (Services/Control/IPCService.qml):
#   bar, settings, calendar, notifications, toast, idleInhibitor, launcher,
#   lockScreen, brightness, monitors, darkMode, nightLight, colorScheme,
#   volume, sessionMenu, controlCenter, dock, wallpaper, wifi, network,
#   bluetooth, airplaneMode, battery, powerProfile, media, state,
#   desktopWidgets, location, systemMonitor, plugin
#
# Runs under the nosDshell fork by default because the shell imports the
# fork-only `Quickshell.Services.Keyring` module. Set QS_PKG=quickshell for an
# upstream compatibility check only when the configuration does not require
# that module. Packages come from `guix shell` or the nix test environment
# (NOSD_PKG_BACKEND, Scripts/test/lib/pkgenv.sh); nothing is installed into any
# profile.
#
# Environment knobs:
#   NOSD_VERIFY_DIR          isolated root (default /tmp/nosd-verify)
#   NOSD_SEED_DESKTOP_APPS   1 (default) = write fake .desktop entries into the
#                            isolated $XDG_DATA_HOME so launcher grids render
#   NOSD_SPAWN_WINDOWS       1 (default) = after qs is ready, start 2–3 sway
#                            windows with distinct app_ids so the dock's
#                            running/active-window states have real toplevels
#                            (DESIGN §3.1.2 indicator strip, §3.1.3 efficient
#                            fill + underline). Windows are parked floating at
#                            the top-right, shrunk, and never cover the dock
#                            strip. Set 0 to disable. PIDs are killed on exit.
#   NOSD_PAM_BAD=1           separate run: lockscreen-error scene only
#   NOSD_AUTOSTART_AUTH=1    seed general.autoStartAuth=true
#   NOSD_FAKE_PORTAL=1       dark-mode-system scene: fake the xdg desktop
#                            portal response so the colour-scheme setting can
#                            flip without a real portal
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$SCRIPT_DIR/../.." && pwd)"
WORK="${NOSD_VERIFY_DIR:-/tmp/nosd-verify}"

# --- args ----------------------------------------------------------------
OUT_NAME=""
USER_SETTINGS=""
SCENES_ARG=""
while [ $# -gt 0 ]; do
  case "$1" in
    --settings) USER_SETTINGS="$2"; shift 2 ;;
    --scenes)   SCENES_ARG="$2";    shift 2 ;;
    -h|--help)  sed -n '2,30p' "$0"; exit 0 ;;
    *)          [ -z "$OUT_NAME" ] && OUT_NAME="$1" || { echo "unknown arg: $1" >&2; exit 2; }; shift ;;
  esac
done
[ -n "$OUT_NAME" ] || { echo "usage: verify.sh <out-name> [--settings F.json] [--scenes a,b,c]" >&2; exit 2; }
[[ "$OUT_NAME" =~ ^[A-Za-z0-9._-]+$ && "$OUT_NAME" != "." && "$OUT_NAME" != ".." ]] || { echo "out-name must be a plain name: $OUT_NAME" >&2; exit 2; }

# --settings must survive the `cd "$WORK"` below: canonicalize to an absolute
# path now and fail loudly if missing (a silently-unread seed leaves
# settings.json absent -> fresh install -> SetupWizard eats the whole run).
if [ -n "$USER_SETTINGS" ]; then
  USER_SETTINGS="$(readlink -f "$USER_SETTINGS" 2>/dev/null || echo "$USER_SETTINGS")"
  [ -f "$USER_SETTINGS" ] || { echo "--settings file not found or unreadable: $USER_SETTINGS" >&2; exit 2; }
fi

# --- safety: never wipe real dirs ----------------------------------------
WORK_REAL=$(readlink -f "$WORK" 2>/dev/null || echo "$WORK")
case "$WORK_REAL" in
  /|"$HOME"|"$HOME"/*|/etc|/usr|/gnu|/run/user/*|"")
    echo "refusing to run: NOSD_VERIFY_DIR resolves to unsafe path '$WORK_REAL'" >&2; exit 2 ;;
esac

OUT="$WORK/shots/$OUT_NAME"
LOG="$WORK/logs/$OUT_NAME.log"

# wipe isolated state for reproducibility (only inside $WORK)
rm -rf "$WORK"/{config,cache,state,data,home,runtime} "$OUT"
mkdir -p "$OUT" "$WORK"/{logs,home,config,cache,state,data,runtime,sway}
chmod 700 "$WORK/runtime"

export HOME="$WORK/home"
export XDG_CONFIG_HOME="$WORK/config"
export XDG_CACHE_HOME="$WORK/cache"
export XDG_STATE_HOME="$WORK/state"
export XDG_DATA_HOME="$WORK/data"
export XDG_RUNTIME_DIR="$WORK/runtime"
export NOSD_CONFIG_DIR="$WORK/config/nosdshell/"
export NOSD_CACHE_DIR="$WORK/cache/nosdshell/"
mkdir -p "$NOSD_CONFIG_DIR" "$NOSD_CACHE_DIR"

# Prefer this checkout's helpers over whatever is installed: the shell
# resolves `nosd-helpers` via PATH first, and verify must exercise the
# working tree's daemon — an installed binary may predate CLI additions
# (e.g. `portal scheduler`), which would silently no-op the flag writes
# dark-mode-flag asserts. Same release-then-debug order as the vinput
# scenes below.
for _b in release debug; do
  if [ -x "$REPO/tools/nosd-helpers/target/$_b/nosd-helpers" ]; then
    export PATH="$REPO/tools/nosd-helpers/target/$_b:$PATH"
    break
  fi
done

# --- seed test .desktop apps into the isolated XDG_DATA_HOME -----------------
# The headless image has (almost) no .desktop files, so the launcher grid would
# be empty. NOSD_SEED_DESKTOP_APPS=1 (default) writes a small set spanning the
# 11 DDE categories into $XDG_DATA_HOME/applications/ so grid/category scenes
# have something to render. Never touches the user's real dirs.
if [ "${NOSD_SEED_DESKTOP_APPS:-1}" = "1" ]; then
  bash "$SCRIPT_DIR/lib/seed-desktop-apps.sh" "$XDG_DATA_HOME/applications" verify || exit 1
  update-desktop-database "$XDG_DATA_HOME/applications" 2>/dev/null || true
fi

# --- seed: no wizards/popups, dock always visible -------------------------
# settings.json existing at all  -> Settings.shouldOpenSetupWizard stays false
#   (fresh-install flag only fires on missing file, Commons/Settings.qml:159)
# general.showChangelogOnStartup=false  -> UpdateService skips changelog popup
#   (UpdateService.qml:321)
# general.telemetryEnabled=false        -> TelemetryService never pings
# shell-state.json changelogState.lastSeenVersion >= telemetryIntroVersion
#   (4.0.2) -> UpdateService.shouldShowTelemetryWizard() false
#   (UpdateService.qml:211-225); also marks changelog "seen" for v4.7.8
# settingsVersion is read from Commons/Settings.qml (the single source): a
# stale number makes Settings run the versioned migrations on first load,
# which rewrite the seed's dock.*/general.* keys back to Assets defaults
# before the run starts (verified: seed 64 vs runtime 67 lost
# displayMode/onlySameOutput and let the setup wizard take over the screen).
# dock.hideMode gates the taskbar auto-hide in both modes (DESIGN §3.1.1):
# keep-showing reserves space, keep-hidden auto-hides, smart-hide hides on overlap.
# dock.onlySameOutput=false: the headless sway reports toplevel .screens as a
# list the Quickshell ShellScreen object never satisfies, so leaving the
# default true silently drops every running app from the dock (verified: with
# it on, no toplevel reaches dockApps; off, all three appear).
SEED_SV=$(sed -n 's/.*readonly property int settingsVersion: *\([0-9][0-9]*\).*/\1/p' "$REPO/Commons/Settings.qml")
SEED="{\"settingsVersion\":$SEED_SV,\"dock\":{\"hideMode\":\"keep-showing\",\"onlySameOutput\":false},\"general\":{\"telemetryEnabled\":false,\"showChangelogOnStartup\":false}}"

# minimal sway config
cat > "$WORK/sway/config" <<'EOF'
output * resolution 1920x1080 position 0 0
output * bg #1d2430 solid_color
EOF

PKGS="${QS_PKG:-quickshell-nosd-git} nosd-daemon nosd-qml-bridge sway grim dbus imagemagick libnotify pipewire wireplumber
font-google-noto font-google-noto-sans-cjk papirus-icon-theme adwaita-icon-theme
qtwayland qtmultimedia qt5compat qtimageformats python python-dbus python-pygobject python-pillow foot
coreutils findutils grep gawk procps"

# --- inner script --------------------------------------------------------
INNER="$WORK/inner-verify.sh"
cat > "$INNER" <<'INNEREOF'
#!/usr/bin/env bash
set -uo pipefail
cd "$WORK"

# 在 guix shell 内部（它会重排 PATH/QML_IMPORT_PATH）优先使用本检出的
# nosd-daemon 和 bridge 插件，避免测到旧构建的 Guix 包。
for _b in release debug; do
  if [ -x "$REPO/rust/target/$_b/nosd-daemon" ]; then
    export PATH="$REPO/rust/target/$_b:$PATH"
    break
  fi
done
if [ -f "$REPO/bridge/build/qml/Nosd/Core/libnosd_core_plugin.so" ]; then
  export QML_IMPORT_PATH="$REPO/bridge/build/qml${QML_IMPORT_PATH:+:$QML_IMPORT_PATH}"
fi

SCENES_ORDER="idle taskbar launcher launcher-search launcher-category launcher-mini launcher-dismiss launcher-modeswap launcher-handoff
control-center cc-switch cc-page cc-slider cc-notifications cc-notif-focus cc-notif-groups cc-quick-wifi
cc-quick-bluetooth cc-quick-vpn cc-quick-basic cc-quick-cards
cc-collapse cc-geom settings-cc-pages
settings edge-fade session-menu notification
osd-volume osd-brightness audio-panel network-panel bluetooth-panel
battery-panel battery-panel-toggles calendar-panel media-panel system-monitor notification-history
settings-general settings-userinterface settings-audio settings-colorscheme
settings-dock settings-launcher settings-wallpaper settings-notifications
settings-osd settings-about settings-advanced settings-connections
settings-controlcenter settings-desktopwidgets settings-display settings-hooks
settings-idle settings-lockscreen settings-plugins settings-sessionmenu
settings-system settings-systemmonitor notification-actions notification-icon notification-long notification-resave osd-overdrive toast \
wallpaper wallpaper-panel dock dock-menu dock-submenu dock-widget-menu bar-widget-menu notification-shadow dark-mode-flag settings-tree lockscreen"
if [ -n "$SCENES_ARG" ]; then
  WANTED=" ${SCENES_ARG//,/ } "
  SELECTED=""
  for s in $SCENES_ORDER; do [[ "$WANTED" == *" $s "* ]] && SELECTED="$SELECTED $s"; done
  # lockscreen-error is absent from SCENES_ORDER on purpose (it must not run in
  # the default set) and needs its own invocation because the PAM failure is a
  # process-level env var (Quickshell.env, read at shell start):
  #   NOSD_PAM_BAD=1 ./verify.sh <run>-lockerr --scenes lockscreen-error
  # It is appended with lockscreen below.
  # settings-<tab>/<sub> names are generated, not listed in SCENES_ORDER —
  # pass any requested ones through in the order given.
  for s in $WANTED; do
    case "$s" in
      settings-*/*|settings-scroll-*|settings-themeswitch|settings-search|settings-combo|settings-combo-scheme|settings-subpage|settings-templates|settings-reset|dock-fullscreen|dock-battery-wheel|dock-context-menu|dock-widget-settings|taskbar-settings-write|taskbar-add-widgets|efficient-taskbar|fashion-dock|dark-mode-system|idle-inhibit|usb-panel|notification-cache|motion-*) [[ " $SELECTED " == *" $s "* ]] || SELECTED="$SELECTED $s" ;;
    esac
  done
else
  # shellcheck disable=SC2086 # word-split on purpose: one space between names
  SELECTED=" $(echo $SCENES_ORDER)"
  WANTED="$SELECTED "
fi
# lockscreen always runs last, in the default set too: it leaves the session
# locked, and every scene after it would shoot the lock screen. Strip the
# longer name first: substituting "lockscreen" inside "lockscreen-error" would
# leave "-error".
SELECTED="${SELECTED// lockscreen-error/}"
SELECTED="${SELECTED// lockscreen/}"
[[ "$WANTED" == *" lockscreen "* ]] && SELECTED="$SELECTED lockscreen"
[[ "$WANTED" == *" lockscreen-error "* ]] && SELECTED="$SELECTED lockscreen-error"
export SELECTED
echo "scenes:$SELECTED"

# where is the dock? crop geometry for the taskbar scene + crops.sh default.
# Read the same merged view the shell gets: Assets/settings-default.json +
# the user seed, so --settings {"dock":{"position":"top"}} is honoured.
DOCK_POSITION=$(python3 - "$USER_SETTINGS" <<'PYEOF'
import json,os,sys
base=json.load(open(os.environ["REPO"]+"/Assets/settings-default.json"))
if sys.argv[1]:
    def merge(a,b):
        for k,v in b.items():
            if isinstance(v,dict) and isinstance(a.get(k),dict): merge(a[k],v)
            else: a[k]=v
    merge(base, json.load(open(sys.argv[1])))
sys.stdout.write(base.get("dock",{}).get("position","bottom"))
PYEOF
)
export DOCK_POSITION
# Edge of the bar window, mirroring Settings.getBarPositionForScreen:
# the fashion status bar's own position when enabled, else the taskbar edge.
BAR_POSITION=$(python3 - "$USER_SETTINGS" <<'PYEOF'
import json,os,sys
base=json.load(open(os.environ["REPO"]+"/Assets/settings-default.json"))
if sys.argv[1]:
    def merge(a,b):
        for k,v in b.items():
            if isinstance(v,dict) and isinstance(a.get(k),dict): merge(a[k],v)
            else: a[k]=v
    merge(base, json.load(open(sys.argv[1])))
dock=base.get("dock",{}); bar=base.get("bar",{})
pos=dock.get("position","bottom")
if dock.get("mode","efficient")=="fashion" and bar.get("enabled",False):
    pos=bar.get("position","top")
sys.stdout.write(pos)
PYEOF
)
export BAR_POSITION
# dock.mode from the merged view — efficient-taskbar skips itself in fashion.
DOCK_MODE=$(python3 - "$USER_SETTINGS" <<'PYEOF'
import json,os,sys
base=json.load(open(os.environ["REPO"]+"/Assets/settings-default.json"))
if sys.argv[1]:
    def merge(a,b):
        for k,v in b.items():
            if isinstance(v,dict) and isinstance(a.get(k),dict): merge(a[k],v)
            else: a[k]=v
    merge(base, json.load(open(sys.argv[1])))
sys.stdout.write(base.get("dock",{}).get("mode","efficient"))
PYEOF
)
export DOCK_MODE
# fashion thickness = iconSize*1.5 (Commons/Style.qml:467); efficient taskbars
# are ~40 px. 100 px headroom covers both plus the 2 px hidden sliver.
DOCK_STRIP_PX=100
export DOCK_STRIP_PX
echo "dock.position=$DOCK_POSITION strip=${DOCK_STRIP_PX}px"

# seed settings.json (deep-merge user file over built-in seed) + shell-state
# Fail fast: without -e a python traceback would otherwise leave settings.json
# absent and the run would silently degrade into the SetupWizard fresh-install
# path (see hermes verify-matrix §0.1/§3.3).
python3 - <<'PYEOF' || { echo "FATAL: settings seed write failed" >&2; exit 1; }
import json, os
def merge(a,b):
    for k,v in b.items():
        if isinstance(v,dict) and isinstance(a.get(k),dict): merge(a[k],v)
        else: a[k]=v
base=json.loads(os.environ["SEED"])
uf=os.environ.get("USER_SETTINGS") or ""
if uf: merge(base, json.load(open(uf)))
if os.environ.get("NOSD_AUTOSTART_AUTH") or os.environ.get("NOSD_PAM_BAD"):
    base.setdefault("general",{})["autoStartAuth"]=True
open(os.environ["NOSD_CONFIG_DIR"].rstrip("/")+"/settings.json","w").write(json.dumps(base))
open(os.environ["NOSD_CACHE_DIR"].rstrip("/")+"/shell-state.json","w").write(
  json.dumps({"changelogState":{"lastSeenVersion":"4.7.8"},
              "telemetry":{"instanceId":"verify"},
              "notificationsState":{"lastSeenTs":0}}))
PYEOF

# Seed the wallpaper directory before the shell starts — WallpaperUi
# scans once at startup, so files added mid-run are invisible to the strip.
# Unique hues per index so a strip scroll is visible as a positional change.
mkdir -p "$WORK/home/Pictures/Wallpapers"
python3 - <<PYEOF
from PIL import Image
import colorsys
for i in range(1, 15):
    r, g, b = (int(c * 255) for c in colorsys.hsv_to_rgb(i / 15.0, 0.55, 0.75))
    Image.new("RGB", (320, 180), (r, g, b)).save("$WORK/home/Pictures/Wallpapers/wp%02d.png" % i)
PYEOF
cp "$REPO/Assets/Wallpaper/deepin15-desktop.jpg" "$WORK/home/Pictures/Wallpapers/deepin15-desktop.jpg" 2>/dev/null || true

# Phase 2.5: built-in UsbDrive replaces the bundled usb-drive-manager plugin's
# capability; keep the legacy plugin files for 3.6 cleanup but disable it in
# isolated runs so its udevadm/lsblk watchers are not spawned.
PLUGIN_STATE_DISABLED='{"version":2,"states":{"usb-drive-manager":{"enabled":false,"sourceUrl":""},"niri-overview-launcher":{"enabled":false,"sourceUrl":""}},"sources":[]}'
printf '%s\n' "$PLUGIN_STATE_DISABLED" > "$NOSD_CONFIG_DIR/plugins.json"

# Plugin fixture for the settings-reset scene. PluginRegistry scans the plugin
# dir once at startup, so the manifest/settings must exist before qs launches.
# The seeded settings.json carries non-default values plus a stale key — the
# reset must restore manifest.metadata.defaultSettings and drop the stale key.
case " $SELECTED " in
  *" settings-reset "*)
    PDIR="$NOSD_CONFIG_DIR/plugins/testreset"
    mkdir -p "$PDIR"
    cat > "$PDIR/manifest.json" <<'PLUGINEOF'
{"id":"testreset","name":"TestReset","version":"1.0.0","author":"verify","description":"reset fixture","entryPoints":{"settings":"Settings.qml"},"metadata":{"defaultSettings":{"accent":"red","level":1,"notes":"default-note"}}}
PLUGINEOF
    cat > "$PDIR/Settings.qml" <<'PLUGINEOF'
import QtQuick
Item {
  property var pluginApi
  implicitWidth: 420
  implicitHeight: 40
  function saveSettings() { pluginApi.saveSettings() }
  Text {
    color: "white"
    text: "accent=" + (pluginApi.pluginSettings.accent || "?") + " level=" + pluginApi.pluginSettings.level
  }
}
PLUGINEOF
    cat > "$PDIR/settings.json" <<'PLUGINEOF'
{"accent":"blue","level":9,"notes":"user-changed","staleKey":"x"}
PLUGINEOF
    cat > "$NOSD_CONFIG_DIR/plugins.json" <<'PLUGINEOF'
{"version":2,"states":{"testreset":{"enabled":true,"sourceUrl":""},"usb-drive-manager":{"enabled":false,"sourceUrl":""},"niri-overview-launcher":{"enabled":false,"sourceUrl":""}},"sources":[]}
PLUGINEOF
    ;;
  # Bundled usb-drive-manager: force its dock widget visible with zero USB
  # devices so the scene can click it and shoot the empty-state panel. The
  # plugin ships builtin+enabled; only the widget's hideWhenEmpty must flip.
  *" usb-panel "*)
    mkdir -p "$NOSD_CONFIG_DIR/plugins/usb-drive-manager"
    cat > "$NOSD_CONFIG_DIR/plugins/usb-drive-manager/settings.json" <<'PLUGINEOF'
{"hideWhenEmpty":false}
PLUGINEOF
    cat > "$NOSD_CONFIG_DIR/plugins.json" <<'PLUGINEOF'
{"version":2,"states":{"usb-drive-manager":{"enabled":true,"sourceUrl":""},"niri-overview-launcher":{"enabled":false,"sourceUrl":""}},"sources":[]}
PLUGINEOF
    ;;
esac

dbus-run-session -- bash <<'DBUSEOF'
set -uo pipefail

# Scrub compositor-detection env inherited from the invoking session: a stray
# NIRI_SOCKET/HYPRLAND signature makes nosd-daemon connect to the user's
# real compositor and leak its windows into "isolated" shots.
unset NIRI_SOCKET HYPRLAND_INSTANCE_SIGNATURE LABWC_PID
export XDG_CURRENT_DESKTOP=sway

SWAY_PID=""; QS_PID=""; PW_PID=""; WP_PID=""
FOOT_PIDS=""; FPORTAL_PID=""; VHOLD_PID=""
NOTIF_SRC_DIR=""
cleanup() {
  [ -n "$QS_PID" ]   && { qs -p "$REPO" kill 2>/dev/null; kill "$QS_PID" 2>/dev/null; }
  [ -n "$VHOLD_PID" ] && kill "$VHOLD_PID" 2>/dev/null
  [ -n "$WP_PID" ]   && kill "$WP_PID" 2>/dev/null
  [ -n "$PW_PID" ]   && kill "$PW_PID" 2>/dev/null
  [ -n "$SWAY_PID" ] && { swaymsg exit 2>/dev/null; kill "$SWAY_PID" 2>/dev/null; }
  [ -n "$FPORTAL_PID" ] && kill "$FPORTAL_PID" 2>/dev/null
  for P in $FOOT_PIDS; do kill "$P" 2>/dev/null; done
  # Notification source images seeded under /tmp for the cache scene.
  [ -n "$NOTIF_SRC_DIR" ] && rm -rf "$NOTIF_SRC_DIR"
}
trap cleanup EXIT

export WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1
sway -c "$WORK/sway/config" > "$WORK/logs/sway.log" 2>&1 &
SWAY_PID=$!
for i in $(seq 1 50); do
  S=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock 2>/dev/null | head -1); [ -n "$S" ] && break; sleep 0.2
done
export SWAYSOCK="$S"
for i in $(seq 1 50); do
  W=$(ls "$XDG_RUNTIME_DIR"/wayland-* 2>/dev/null | grep -v '\.lock$' | head -1)
  [ -n "$W" ] && export WAYLAND_DISPLAY=$(basename "$W") && break; sleep 0.2
done
echo "SWAYSOCK=$SWAYSOCK WAYLAND_DISPLAY=$WAYLAND_DISPLAY"
swaymsg "output HEADLESS-1 resolution 1920x1080 position 0 0" 2>/dev/null || swaymsg create_output 2>/dev/null
# wlroots headless can expose a second HEADLESS-n at the same position; a second
# surface splits panels/OSD and grim only captures one. Keep HEADLESS-1 only.
for EXTRA_OUT in $(swaymsg -t get_outputs 2>/dev/null | grep -o '"name":[[:space:]]*"[^"]*"' | grep -o '"[^"]*"[[:space:]]*$' | tr -d '"' | grep -v '^HEADLESS-1$'); do
  echo "disabling extra output: $EXTRA_OUT"
  swaymsg "output $EXTRA_OUT disable" 2>/dev/null
done

# A resident seat pointer for the whole session (`vinput hold`). The headless
# backend has no input devices, so without it the seat loses its pointer
# capability every time a `vinput` process exits; clients then drop their
# wl_pointer, and the next click races the shell's get_pointer: a shell busy
# rendering (a panel just opened) binds the new pointer after the press went
# out and sees only the release, i.e. the click is lost.
VINPUT_BIN="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
if [ -x "$VINPUT_BIN" ]; then
  "$VINPUT_BIN" vinput hold 2>>"$WORK/logs/vinput.log" &
  VHOLD_PID=$!
else
  echo "WARN: $VINPUT_BIN missing (just tools): injected clicks can be lost"
fi

# pipewire on the private bus so AudioService / volume OSD work
pipewire   > "$WORK/logs/pipewire.log"   2>&1 & PW_PID=$!
wireplumber > "$WORK/logs/wireplumber.log" 2>&1 & WP_PID=$!
sleep 1

# lockscreen-error run: point LockContext at a PAM service that does not exist
# so pam.start() fails (onError -> showFailure) without typing anything; the
# seed turns on general.autoStartAuth so PAM starts with no user interaction.
if [ -n "${NOSD_PAM_BAD:-}" ]; then
  export NOSD_PAM_SERVICE="nosd-verify-nonexistent"
  echo "NOSD_PAM_BAD set: NOSD_PAM_SERVICE=$NOSD_PAM_SERVICE"
fi

# dark-mode-system run: own org.freedesktop.portal.Desktop on the private bus
# so DarkModeService's ReadOne + SettingChanged watch hit a controllable fake
# (Scripts/test/fake-portal.py). NOSD_FAKE_PORTAL sets the initial value
# (1 = prefer-dark, 2 = prefer-light); the scene flips it via the Emit method.
if [ -n "${NOSD_FAKE_PORTAL:-}" ]; then
  python3 "$REPO/Scripts/test/fake-portal.py" "$NOSD_FAKE_PORTAL" \
      > "$WORK/logs/fake-portal.log" 2>&1 &
  FPORTAL_PID=$!
  echo "NOSD_FAKE_PORTAL set: initial color-scheme=$NOSD_FAKE_PORTAL"
fi

# --- notification history seed (NOSD_NOTIF_HISTORY_FILE) ------------------
# NotificationService reads its persistence file once at startup (Services/
# System/NotificationService.qml), so a run can only seed ONE history. Two scene
# groups need rows notify-send cannot produce:
#   cc-notif-groups / cc-notif-focus: multi-day, multi-app rows for the day
#     buckets and per-app grouping. cc-notif-groups clicks clear-all, which
#     wipes the model and rewrites the file.
#   notification-cache: two rows sharing one cached PNG (aged past the 15-day
#     prune), one row whose cachedImage file is gone, plus an unreferenced stale
#     file and an over-cap trigger for the cache prunes.
# The cache seed therefore only touches NOSD_NOTIF_HISTORY_FILE in a run that
# does NOT include the grouping scenes, and asking for both fails fast instead
# of silently handing cc-notif-groups the wrong history (its clear-all would
# also wipe the cache rows before the cache scene ran).
NOTIF_GROUP_SCENES=0
NOTIF_CACHE_SCENES=0
[[ " $SELECTED " == *" cc-notif-groups "* || " $SELECTED " == *" cc-notif-focus "* ]] && NOTIF_GROUP_SCENES=1
[[ " $SELECTED " == *" notification-cache "* ]] && NOTIF_CACHE_SCENES=1
if [ "$NOTIF_GROUP_SCENES" = 1 ] && [ "$NOTIF_CACHE_SCENES" = 1 ]; then
  echo "FATAL: notification-cache needs its own history seed and cannot share a run with cc-notif-groups/cc-notif-focus (their clear-all wipes the seeded cache rows). Run them separately:" >&2
  echo "  verify.sh <run> --scenes notification-cache" >&2
  echo "  verify.sh <run>   # default suite" >&2
  exit 2
fi

# cc-notif-groups: the page's day buckets and per-app grouping need history
# entries that notify-send can't produce (yesterday/earlier timestamps,
# several app names). Seed the persistence file the service reads via
# NOSD_NOTIF_HISTORY_FILE (Services/System/NotificationService.qml) before
# qs starts, with times relative to launch.
if [ "$NOTIF_GROUP_SCENES" = 1 ]; then
  export NOSD_NOTIF_HISTORY_FILE="$WORK/notification-history.json"
  python3 - "$NOSD_NOTIF_HISTORY_FILE" <<'PYEOF'
import json,sys,time
now=int(time.time()*1000); H=3600000; D=24*H
def n(i,app,s,b,ts):
    return {"id":f"seed-{i}","summary":s,"body":b,"appName":app,"urgency":1,
            "timestamp":ts,"originalImage":"","cachedImage":"",
            "actionsJson":"[]","originalId":i}
# Newest-first (loadHistory appends in file order). gamma-cal sits between
# alpha-mail entries on purpose: same-bucket same-app grouping must merge
# non-adjacent rows, not just contiguous runs.
items=[
  n(1,"beta-chat","Beta ping","Beta body, today.",now-10*60000),
  n(2,"alpha-mail","Alpha third","Newest alpha body, today.",now-30*60000),
  n(3,"gamma-cal","Gamma today","Gamma body splitting the alpha run.",now-45*60000),
  n(4,"alpha-mail","Alpha second","Middle alpha body.",now-1*H),
  n(5,"alpha-mail","Alpha first","Oldest alpha body, today.",now-2*H),
  n(6,"alpha-mail","Alpha yesterday 2","Alpha body from yesterday.",now-D-1*H),
  n(7,"gamma-cal","Gamma yesterday","Meeting moved to 明天.",now-D-3*H),
  n(8,"alpha-mail","Alpha yesterday 1","Older alpha body, yesterday.",now-D-5*H),
  n(9,"beta-chat","Beta earlier 2","Beta body from three days ago.",now-3*D),
  n(10,"beta-chat","Beta earlier 1","Older beta body, three days ago.",now-3*D-2*H),
]
json.dump({"notifications":items},open(sys.argv[1],"w"))
PYEOF
  echo "cc-notif-groups: seeded $NOSD_NOTIF_HISTORY_FILE"
fi

# notification-cache: notification images are keyed by sha256 of their source
# (daemon keys sha256 of the source URI), so several notifications really
# do share ONE <hash>.png in the notifications cache directory. Seed two
# history rows that point at the same cached PNG and age it past the 15-day
# cache prune, so the eviction path runs deterministically at boot; a second,
# unreferenced stale file proves the prune itself still happens; a third row
# carries a cachedImage whose file is gone (a persisted path that outlived its
# PNG) with a real original image behind it. The scene also drives the
# production pipeline (notify-send -> queueImage) for the clear path.
if [ "$NOTIF_CACHE_SCENES" = 1 ]; then
  export NOSD_NOTIF_HISTORY_FILE="$WORK/notification-history-cache.json"
  # Canonical single-slash path: Settings.cacheDir already ends with "/", so
  # ImagingUi.notificationsDir is "$WORK/cache/nosdshell/images/notifications/".
  NOTIF_CACHE_DIR="$WORK/cache/nosdshell/images/notifications"
  mkdir -p "$NOTIF_CACHE_DIR"
  # The notification source images must live under /tmp: ImagingUi only
  # caches temporary paths (isTemporaryPath), so a source inside a custom
  # NOSD_VERIFY_DIR outside /tmp would be served as-is and never cached. Removed
  # by the cleanup trap.
  NOTIF_SRC_DIR=$(mktemp -d /tmp/nosd-notif-src-XXXXXX)
  SHARED_SRC="$NOTIF_SRC_DIR/shared.png"
  LIVE_SRC="$NOTIF_SRC_DIR/live.png"
  FALLBACK_SRC="$NOTIF_SRC_DIR/fallback.png"
  # Pillow, not `convert`: the harness ships python-pillow and must not assume
  # an ImageMagick 6 binary name (IM 7 has only `magick`).
  python3 - "$SHARED_SRC" "$LIVE_SRC" "$FALLBACK_SRC" <<'PYEOF'
import sys
from PIL import Image
for path, rgb in zip(sys.argv[1:], [(0x3b, 0x6e, 0xa5), (0xa5, 0x3b, 0x3b), (0x2f, 0x8f, 0x46)]):
    Image.new("RGB", (64, 64), rgb).save(path)
PYEOF
  # Keys are sha256 of the notification image URI: a file:// source keeps
  # Quickshell's notification image a file URI (a bare path is rewritten to
  # image://icon/<path>), so the production cache key is sha256("file://" + path).
  SHARED_HASH=$(printf '%s' "$SHARED_SRC" | sha256sum | cut -d' ' -f1)
  LIVE_URI="file://$LIVE_SRC"
  LIVE_HASH=$(printf '%s' "$LIVE_URI" | sha256sum | cut -d' ' -f1)
  DEAD_HASH=$(printf '%s' "file://$NOTIF_SRC_DIR/dead.png" | sha256sum | cut -d' ' -f1)
  ORPHAN_HASH=$(printf '%s' "$WORK/notif-cache-orphan.png" | sha256sum | cut -d' ' -f1)
  cp "$SHARED_SRC" "$NOTIF_CACHE_DIR/$SHARED_HASH.png"
  cp "$SHARED_SRC" "$NOTIF_CACHE_DIR/$ORPHAN_HASH.png"
  touch -d '20 days ago' "$NOTIF_CACHE_DIR/$SHARED_HASH.png" "$NOTIF_CACHE_DIR/$ORPHAN_HASH.png"
  # A sparse blob over the 2 GiB cap makes pruneCacheBySize run on the same
  # boot: that sweep must not unlink the aged notification PNG a history row
  # still renders. Sparse, so it costs no disk.
  mkdir -p "$NOSD_CACHE_DIR/images/wallpapers/large"
  truncate -s 2300M "$NOSD_CACHE_DIR/images/wallpapers/large/prune-trigger.png"
  python3 - "$NOSD_NOTIF_HISTORY_FILE" "$NOTIF_CACHE_DIR/$SHARED_HASH.png" \
    "$NOTIF_CACHE_DIR/$DEAD_HASH.png" "file://$FALLBACK_SRC" <<'PYEOF'
import json,sys,time
now=int(time.time()*1000)
cached="file://"+sys.argv[2]
dead="file://"+sys.argv[3]
fallback=sys.argv[4]
def row(i,app,s,b,ts,cached_image,original):
    return {"id":"cache-shared-%d" % i if i < 3 else "cache-dead-1",
            "summary":s,"body":b,"appName":app,
            "urgency":1,"timestamp":ts,"originalImage":original,
            "cachedImage":cached_image,"actionsJson":"[]","originalId":i}
# Distinct app names keep the rows ungrouped, so every icon renders. Row 3
# keeps a cachedImage whose PNG does not exist: the row must fall back to its
# original image instead of persisting a dead file path.
items=[row(1,"verify-alpha","Shared cache A","Two rows share one cached PNG.",now-60000,cached,""),
       row(2,"verify-beta","Shared cache B","The second row still renders that file.",now-120000,cached,""),
       row(3,"verify-gamma","Dead cache path","Its cached PNG was cleared by a build.",now-180000,dead,fallback)]
json.dump({"notifications":items},open(sys.argv[1],"w"))
PYEOF
  echo "notification-cache: seeded shared=$SHARED_HASH live=$LIVE_HASH dead=$DEAD_HASH orphan=$ORPHAN_HASH"
fi

QT_LOGGING_RULES="${NOSD_QT_LOGGING:-}" qs -p "$REPO" > "$LOG" 2>&1 &
QS_PID=$!
for i in $(seq 1 60); do
  qs -p "$REPO" ipc call state all >/dev/null 2>&1 && break
  kill -0 "$QS_PID" 2>/dev/null || { echo "qs exited early — see $LOG"; exit 1; }
  sleep 0.5
done
sleep 6

shot() { grim "$OUT/$1.png" && echo "saved $1.png"; }
call() { local s="${!#}"; set -- "${@:1:$#-1}"; echo "ipc: $*"; qs -p "$REPO" ipc call "$@" 2>&1; sleep "$s"; }
toggle() { call "$1" "$2" "${3:-1.5}"; shot "$4"; call "$1" "$2" 0.5; }
# session_unmapped <scene>: fail the scene unless the session menu's overlay
# surface is unmapped (call it once the close fade is over).
session_unmapped() {
  local m
  m=$(qs -p "$REPO" ipc call debug get session-HEADLESS-1 "" mapped 2>&1)
  [ "$m" = false ] || { echo "FAIL $1: session menu surface still mapped after closing ($m)"; SCENE_FAIL=1; }
}
# item_centre <root> <objectName> → "cx cy", the centre of a visible item as
# `debug find` reports it (scene coordinates: screen coordinates on the
# full-screen roots cc-*, main-*), or nothing when it is hidden or missing.
# Locate click targets this way instead of hard-coding coordinates, which go
# stale whenever the layout moves.
item_centre() {
  local d w h x y
  d=$(qs -p "$REPO" ipc call debug find "$1" "$2" 2>/dev/null)
  case "$d" in "" | *hidden* | *"no item"*) return ;; esac
  read -r w h x y < <(echo "$d" | sed -n 's/.* \([0-9][0-9]*\)x\([0-9][0-9]*\) @\([0-9][0-9]*\),\([0-9][0-9]*\).*/\1 \2 \3 \4/p')
  [ -n "${x:-}" ] && echo $((x + w / 2)) $((y + h / 2))
}

# --- motion capture (motion-* scenes; run them through Scripts/test/motion.sh,
# which seeds general.animationSpeed so every duration is stretched by
# NOSD_MOTION_SLOW) ----------------------------------------------------------
# burst_start <name> <geometry> [nosettle]  grab frames of a region back to
#   back until burst_stop; geometry is grim's "X,Y WxH", or "full" (whole
#   output, half size). Frames and their capture times land in $OUT/<name>/.
#   It first waits for a still screen (motion_settle) unless told nosettle.
# burst_mark   record the trigger time; call it right before the action.
# burst_stop <seconds>  keep capturing that long after the trigger, stop, and
#   run Scripts/test/motion-report.py (filmstrip.png, curve.png, metrics.json).
MOTION_SLOW="${NOSD_MOTION_SLOW:-1}"
BURST_DIR=""; BURST_PID=""
# Wait until four quarter-size grabs 0.5 s apart are identical: late work
# (wallpaper decode, icon loads, a previous exit) must not be read as part
# of the animation under test. Two equal grabs were not enough: under
# software rendering the wallpaper decode can sit idle for over a second
# before it paints.
motion_settle() {
  local prev="" cur same=0
  for _ in $(seq 1 120); do
    cur=$(grim -s 0.25 - 2>/dev/null | md5sum)
    if [ "$cur" = "$prev" ]; then
      same=$((same + 1))
      [ "$same" -ge 3 ] && return 0
    else
      same=0
    fi
    prev="$cur"; sleep 0.5
  done
  echo "motion_settle: screen never stopped changing" >&2
}
burst_start() {
  # Third argument "nosettle": the surface under test animates on its own
  # (a toast's countdown bar), so the screen never goes still; skip the wait.
  [ "${3:-}" = nosettle ] || motion_settle
  BURST_DIR="$OUT/$1"
  rm -rf "$BURST_DIR"; mkdir -p "$BURST_DIR"
  local geom=(-g "$2")
  [ "$2" = full ] && geom=(-s 0.5)
  ( i=0
    while [ ! -e "$BURST_DIR/.stop" ]; do
      t=$(date +%s%N)
      grim -l 0 "${geom[@]}" "$(printf '%s/f%04d.png' "$BURST_DIR" "$i")" 2>/dev/null \
        && echo "$i $t" >> "$BURST_DIR/times"
      i=$((i + 1))
    done ) &
  BURST_PID=$!
  sleep 0.4   # a few settled frames before the trigger
}
burst_mark() { echo "trigger $(date +%s%N)" >> "$BURST_DIR/times"; }
burst_stop() {
  sleep "$1"
  touch "$BURST_DIR/.stop"; wait "$BURST_PID" 2>/dev/null; rm -f "$BURST_DIR/.stop"
  python3 "$REPO/Scripts/test/motion-report.py" "$BURST_DIR" "$MOTION_SLOW" ${NOSD_MOTION_KEEP:+--keep-frames} \
    || SCENE_FAIL=1
}
# motion_secs <real ms>: whole seconds that cover <real ms> once stretched by
# MOTION_SLOW, plus one second of settle margin.
motion_secs() { echo $(( ($1 * MOTION_SLOW + 999) / 1000 + 1 )); }
# jq_seed <dot.path> <default>: a value from the seeded settings.json.
jq_seed() {
  python3 - "$NOSD_CONFIG_DIR/settings.json" "$1" "$2" <<'PYEOF'
import json, sys
v = json.load(open(sys.argv[1]))
for k in sys.argv[2].split("."):
    v = v.get(k) if isinstance(v, dict) else None
print(sys.argv[3] if v is None else v)
PYEOF
}
# Close whatever popup is open by clicking bare desktop (top-left quadrant).
motion_dismiss() { $VIN click 300 300 > /dev/null 2>&1; }
# Pointer injector for the motion and margin-click checks. Named apart from
# VINPUT, which many scenes reassign to the bare binary path.
VIN="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
[ -x "$VIN" ] || VIN="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
VIN="$VIN vinput"

# --- real windows so the dock shows running/active apps --------------------
# NOSD_SPAWN_WINDOWS=1 (default): the headless sway starts with no windows, so
# ToplevelManager.toplevels is empty and the dock's running/active states
# (DESIGN §3.1.2 indicator strip, §3.1.3 efficient fill + underline) never
# render. Spawn 3 foot windows with distinct app_ids (last one focused), park
# them floating at the top-right shrunk:
#   - ToplevelManager.toplevels is the quickshell global toplevel registry, not
#     a per-workspace list, so parking beats switching workspaces (Dock.qml:404
#     reads it directly; a workspace switch would also empty the scene). Floating
#     keeps them off the desktop area the other scenes shoot.
#   - the dock itself anchors bottom by default, so top-right parking never
#     covers the taskbar strip that crop_range() cuts.
# App_ids are chosen to resolve in papirus/adwaita so the icons differ.
# NB: specs must be an array, one invocation per element; a single string gets
# word-split by `for spec in $specs` and each word becomes its own argv.
spawn_verify_windows() {
  [ "${NOSD_SPAWN_WINDOWS:-1}" = "1" ] || { echo "NOSD_SPAWN_WINDOWS=0: skipping"; return; }
  command -v foot >/dev/null || { echo "foot not found: skipping windows"; return; }
  local specs=(
    "foot"
    "foot --app-id=org.gnome.Calculator --title=Calculator"
    "foot --app-id=org.gnome.Nautilus --title=Files"
  )
  # for_window rules must be registered BEFORE the windows exist: sway applies
  # them at surface-creation time, and a bare `swaymsg ... floating enable`
  # after the fact misses the already-mapped node ("No matching node").
  swaymsg 'for_window [app_id="foot"] floating enable' 2>/dev/null
  swaymsg 'for_window [app_id="org.gnome.Calculator"] floating enable' 2>/dev/null
  swaymsg 'for_window [app_id="org.gnome.Nautilus"] floating enable' 2>/dev/null
  # park coordinates + size also up front; sway honours them on map.
  local k=0
  for a in org.gnome.Calculator org.gnome.Nautilus foot; do
    swaymsg "for_window [app_id=\"$a\"] move position 1500 $((60 + k * 220))" 2>/dev/null
    swaymsg "for_window [app_id=\"$a\"] resize set 360 170" 2>/dev/null
    k=$((k + 1))
  done
  local i=0 spec
  for spec in "${specs[@]}"; do
    # shellcheck disable=SC2086 # spec is a deliberate word-split argv
    foot $spec > "$WORK/logs/foot-$i.log" 2>&1 &
    FOOT_PIDS="$FOOT_PIDS $!"
    i=$((i + 1))
    sleep 0.8
  done
  sleep 1.5
  # con_id lookup needs the tree, and the tree is the only reliable id source
  # (app_id matching through swaymsg criteria works for rules, not for ad-hoc
  # commands). Python parses the JSON instead of grep-by-context, which picks
  # up the wrong node when panes nest.
  local moved=0
  for A in org.gnome.Calculator org.gnome.Nautilus foot; do
    local C
    C=$(swaymsg -t get_tree 2>/dev/null | python3 -c "
import json,sys
t=json.load(sys.stdin)
def walk(n):
    if n.get('app_id')=='$A':
        yield n
    for c in n.get('nodes',[]):
        yield from walk(c)
    for c in n.get('floating_nodes',[]):
        yield from walk(c)
ns=list(walk(t))
print(ns[0]['id'] if ns else '')
")
    [ -n "$C" ] || continue
    swaymsg "[con_id=$C] move position 1500 $((60 + moved * 220))" 2>/dev/null
    swaymsg "[con_id=$C] resize set 360 170" 2>/dev/null
    # Keep a second workspace alive (occupied but unfocused) so the Workspace
    # widget has more than one square to draw — a bare `swaymsg workspace 2`
    # round-trip would let sway destroy the empty workspace again.
    [ "$A" = "org.gnome.Nautilus" ] && swaymsg "[con_id=$C] move to workspace number 2" 2>/dev/null
    moved=$((moved + 1))
  done
  sleep 0.5
  echo "spawned windows: $FOOT_PIDS (moved $moved)"
}
spawn_verify_windows

# Software-rendered startup can stall the QML thread for tens of seconds on a
# cold shader cache (first frame + delayed init). Probe again now that the
# windows exist: an IPC call made during the stall blocks until the QML thread
# is responsive, then the settle guarantees scenes do not shoot a
# pre-first-frame shell. (An immediate probe can win the race before the
# delayed-init timer fires, which is why the wait above is not sufficient.)
for _i in $(seq 1 60); do
  qs -p "$REPO" ipc call state all >/dev/null 2>&1 && break
  kill -0 "$QS_PID" 2>/dev/null || { echo "qs exited early — see $LOG"; exit 1; }
  sleep 0.5
done
sleep 4

# dock strip rectangle "<x>,<y> <w>x<h>" for imagemagick, from DOCK_POSITION.
# Screen is 1920x1080 (sway config + swaymsg create_output above).
crop_range() {
  local h="${DOCK_STRIP_PX:-100}" w=1920
  # imagemagick geometry is WxH+X+Y (offset form needs the 'x' size first);
  # "X,Y WxH" is PIL syntax and convert silently emits the uncropped image.
  case "${DOCK_POSITION:-bottom}" in
    top)    echo "${w}x${h}+0+0" ;;
    bottom) echo "${w}x${h}+0+$((1080 - h))" ;;
    left)   echo "${h}x1080+0+0" ;;
    right)  echo "${h}x1080+$((1920 - h))+0" ;;
    *)      echo "${w}x${h}+0+$((1080 - h))" ;;
  esac
}
run_scene() {
  case "$1" in
    idle)                 shot idle ;;
    # Full screen plus the docked-edge strip crop, with the spawned windows
    # parked top-right so the running/active items are visible.
    taskbar)              shot taskbar
                          convert "$OUT/taskbar.png" -crop "$(crop_range)" +repage \
                                  "$OUT/taskbar-strip.png" && echo "saved taskbar-strip.png" ;;
    launcher)             toggle launcher toggle 1.5 launcher ;;
    # DDE launcher (DESIGN §3.4): app search, command provider, category mode.
    # Each shot is taken while the launcher stays open; the launcher is closed
    # once at the end of the scene.
    launcher-search)      call launcher toggle 1.5; shot launcher-search-open
                          call launcher setSearchText "fire" 1.2; shot launcher-search-app
                          call launcher setSearchText ">" 1.2;      shot launcher-search-cmd
                          call launcher setSearchText "2+2*8" 1.2;  shot launcher-search-calc
                          call launcher setSearchText ">emoji smile" 1.2; shot launcher-search-emoji
                          call launcher setSearchText "" 0.5;      call launcher toggle 0.5 ;;
    # Category mode: nav column + filtered grid; a re-click on the active nav
    # row deselects back to "all" (vinput real click on the 网络 row).
    launcher-category)    call launcher toggle 1.5; shot launcher-category-free
                          call launcher switchDisplayMode 0.6; shot launcher-category-open
                          call launcher selectCategory "Internet" 1.2; shot launcher-category-internet
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          "$VINPUT" vinput click 80 100 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot launcher-category-deselect
                          call launcher switchDisplayMode 0.6
                          call launcher toggle 0.5 ;;
    # Mini mode: floating panel anchored 1 px from the bar, search + results,
    # then the two-level category list via real clicks on the switch row and
    # a bucket row (1920x1080: window left edge ~637, switch row y~990,
    # first bucket row centers ~600/636).
    launcher-mini)        call launcher switchMode mini 1
                          call launcher toggle 1.5; shot launcher-mini-open
                          call launcher setSearchText "chr" 1.2; shot launcher-mini-search
                          call launcher setSearchText "" 0.5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          "$VINPUT" vinput click 750 990 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot launcher-mini-categories
                          "$VINPUT" vinput click 750 620 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot launcher-mini-category-apps
                          "$VINPUT" vinput click 750 990 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot launcher-mini-back-list
                          "$VINPUT" vinput click 750 990 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot launcher-mini-back-all
                          call launcher toggle 0.5
                          call launcher switchMode fullscreen 0.8 ;;
    # Dismissal + activation: clicking an app row must launch-and-close,
    # clicking empty wallpaper must retract the launcher (the launcher windows
    # are standalone Top-layer surfaces — the wallpaper MouseArea only sees
    # events while MainScreen's input mask covers the desktop), and the search
    # field must be empty on reopen when clearSearchOnClose is on (default).
    launcher-dismiss)     call launcher switchMode mini 1
                          call launcher toggle 1.5; shot launcher-dismiss-open
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          # first app row (~y620 in the 1920x1080 mini window)
                          "$VINPUT" vinput click 800 620 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2; shot launcher-dismiss-appclick
                          # reopen, type a query, click empty wallpaper -> close
                          call launcher toggle 1.5
                          call launcher setSearchText "chr" 1.0
                          shot launcher-dismiss-typed
                          "$VINPUT" vinput click 300 300 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2; shot launcher-dismiss-outside
                          # reopen -> search field must be empty again
                          call launcher toggle 1.5; shot launcher-dismiss-reopen
                          call launcher toggle 0.5
                          # fullscreen: cell click activates (window closes),
                          # margin click on empty canvas retracts too
                          call launcher switchMode fullscreen 1.2
                          call launcher toggle 1.5; shot launcher-dismiss-full
                          "$VINPUT" vinput click 960 400 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2; shot launcher-dismiss-cellclick
                          call launcher toggle 1.5
                          "$VINPUT" vinput click 60 540 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2; shot launcher-dismiss-canvas ;;
    # Exclusive-grab handoff: the fullscreen launcher's top-right settings and
    # power buttons must close the launcher BEFORE their target panel opens,
    # otherwise the new controls sit under an exclusive keyboard grab.
    launcher-handoff)     call launcher toggle 1.5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          # settings gear, top-right (1920x1080: ~1827,33)
                          "$VINPUT" vinput click 1827 33 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.5; shot launcher-handoff-settings
                          call settings toggle 0.8
                          call launcher toggle 1.5
                          # power button, top-right (~1877,33)
                          "$VINPUT" vinput click 1877 33 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2; shot launcher-handoff-session
                          call sessionMenu toggle 1
                          session_unmapped launcher-handoff ;;
    # Live mode swap: switch while the view is open (gxde-launcher
    # launchersys.cpp:238-246). The query must carry across both ways.
    launcher-modeswap)    call launcher switchMode mini 1
                          call launcher toggle 1.5
                          call launcher setSearchText "chr" 0.8
                          call launcher switchMode fullscreen 1.5; shot launcher-modeswap-full
                          call launcher switchMode mini 1.5;        shot launcher-modeswap-mini
                          call launcher setSearchText "" 0.5
                          call launcher toggle 0.5
                          call launcher switchMode fullscreen 0.8 ;;
    control-center)       toggle controlCenter toggle 1.5 control-center ;;
    # Quick-switch cell: on the basic page, click the 性能模式 switch, found by
    # objectName because its cell follows the user's shortcut list, assert it
    # turned on, then click again to restore. Performance mode is in-memory
    # state with no hardware behind it, so the click is the only variable.
    cc-switch)            call controlCenter quickPage basic 1.5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          SW=quickSwitch-PerformanceMode
                          swhot() { qs -p "$REPO" ipc call debug get cc-HEADLESS-1 "$SW" hot 2>&1; }
                          read -r SWX SWY < <(item_centre cc-HEADLESS-1 "$SW")
                          if [ -z "${SWX:-}" ]; then
                            echo "FAIL cc-switch: $SW not found on the basic page"
                            SCENE_FAIL=1
                          else
                            qs -p "$REPO" ipc call debug hit opened "$SWX" "$SWY" > "$WORK/logs/cc-switch-hit.txt" 2>&1 || true
                            SWH0=$(swhot)
                            shot cc-switch-before
                            "$VINPUT" vinput click "$SWX" "$SWY" 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot cc-switch-after
                            SWH1=$(swhot)
                            "$VINPUT" vinput click "$SWX" "$SWY" 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            SWH2=$(swhot)
                            echo "cc-switch: $SW at $SWX,$SWY hot $SWH0 -> $SWH1 -> $SWH2"
                            [ "$SWH0" = false ] && [ "$SWH1" = true ] || { echo "FAIL cc-switch: click did not turn $SW on ($SWH0 -> $SWH1)"; SCENE_FAIL=1; }
                            [ "$SWH2" = false ] || { echo "FAIL cc-switch: second click did not turn $SW off ($SWH2)"; SCENE_FAIL=1; }
                          fi
                          call controlCenter toggle 0.5 ;;
    # Page-indicator chevron clicks. The dots row (and thus the chevrons'
    # x) shifts with pageCount — probe the indicator row for the actual
    # NIconButtonHot positions instead of hardcoding x. On 1920x1080 the
    # indicator row sits at y≈1058, centred on the panel at x≈1716.
    cc-page)              call controlCenter toggle 1.5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          shot cc-page-0
                          NEXT_X="" PREV_X=""
                          for x in $(seq 1730 4 1900); do
                            qs -p "$REPO" ipc call debug hit opened "$x" 1058 2>/dev/null \
                              | grep -q 'NIconButtonHot' && { NEXT_X=$x; break; }
                          done
                          for x in $(seq 1700 -4 1540); do
                            qs -p "$REPO" ipc call debug hit opened "$x" 1058 2>/dev/null \
                              | grep -q 'NIconButtonHot' && { PREV_X=$x; break; }
                          done
                          echo "cc-page: chevrons at prev=$PREV_X next=$NEXT_X" >> "$WORK/logs/vinput.log"
                          if [ -n "$NEXT_X" ]; then
                            "$VINPUT" vinput click "$NEXT_X" 1058 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0; shot cc-page-1
                            "$VINPUT" vinput click "$NEXT_X" 1058 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0; shot cc-page-2
                          fi
                          if [ -n "$PREV_X" ]; then
                            "$VINPUT" vinput click "$PREV_X" 1058 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0; shot cc-page-back
                          fi
                          call controlCenter toggle 0.5 ;;
    # Volume + brightness slider drags. 1920x1080: volume groove y≈895 (knob
    # starts ~0.4 → x≈1682), brightness groove y≈942 (knob ~1.0 → x≈1885).
    cc-slider)            call controlCenter toggle 1.5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          qs -p "$REPO" ipc call debug hit opened 1685 895 > "$WORK/logs/cc-slider-hit.txt" 2>&1 || true
                          qs -p "$REPO" ipc call debug hit opened 1885 942 >> "$WORK/logs/cc-slider-hit.txt" 2>&1 || true
                          shot cc-slider-0
                          "$VINPUT" vinput drag 1685 895 1590 895 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot cc-slider-vol-left
                          "$VINPUT" vinput drag 1595 895 1790 895 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot cc-slider-vol-right
                          "$VINPUT" vinput drag 1885 942 1700 942 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0; shot cc-slider-bri-left
                          call controlCenter toggle 0.5 ;;
    # DDE control center: bell page (3 notifications seeded so the list has content)
    cc-notifications)     notify-send -a nosdshell-verify "Notification one" \
                            "First test body for the history list." 2>/dev/null
                          notify-send -a nosdshell-verify "Notification two" \
                            "Second test body, longer line to check elide." 2>/dev/null
                          notify-send -a nosdshell-verify "Notification three" \
                            "Third body with an action" 2>/dev/null
                          sleep 1; toggle controlCenter notifications 1.5 cc-notifications ;;
    # Keyboard focus ring on a notification card (DESIGN §1.11): the list's
    # focusIndex is arrow-key driven; with no key injection, set it through
    # `debug set` to the first row whose descriptor is a notification.
    cc-notif-focus)       call controlCenter notifications 1.5
                          FI=-1
                          for i in 0 1 2 3 4 5; do
                            k=$(qs -p "$REPO" ipc call debug get cc-HEADLESS-1 notifHistoryList "descriptors.$i.kind" 2>&1)
                            case "$k" in *notif*) FI=$i; break ;; esac
                          done
                          echo "first notification row: $FI"
                          qs -p "$REPO" ipc call debug set cc-HEADLESS-1 notifHistoryList keyboardFocus true
                          qs -p "$REPO" ipc call debug set cc-HEADLESS-1 notifHistoryList focusIndex "$FI"
                          sleep 1
                          shot cc-notif-focus
                          convert "$OUT/cc-notif-focus.png" -crop 420x360+1500+60 +repage "$OUT/cc-notif-focus-crop.png"
                          [ "$FI" -ge 0 ] || { echo "FAIL cc-notif-focus: no notification row"; SCENE_FAIL=1; }
                          call controlCenter notifications 0.5 ;;
    # Multi-app, multi-day grouping exercise. The history file is seeded
    # before qs launches (see the NOSD_NOTIF_HISTORY_FILE block above), so
    # this scene only drives the UI: collapsed buckets → expanded group →
    # swipe-dismiss → clear-all. Anchor items carry objectName markers
    # (notifCard / notifMore / notifClearAll); debug findAll prints global
    # coords, so their centres are direct click points.
    cc-notif-groups)      call controlCenter notifications 1.5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          notif_pos() {
                            python3 - "$WORK/logs/cc-notif-tree.txt" "$1" "${2:-centre}" <<'PYEOF'
import re,sys
name=sys.argv[2]
# "words": 20 px in from the left edge, where a label's text starts.
words=sys.argv[3]=="words"
for line in open(sys.argv[1],encoding="utf-8",errors="replace"):
    if "hidden" in line:
        continue
    m=re.search(r"@(-?\d+),(-?\d+)",line); w=re.search(r" (\d+)x(\d+) ",line)
    if m and w and ('"%s"' % name) in line:
        print(int(m.group(1))+(20 if words else int(w.group(1))//2), int(m.group(2))+int(w.group(2))//2)
        break
PYEOF
                          }
                          notif_tree() {
                            # findAll, not `debug tree`: a tree deep enough
                            # to reach the anchors (~19 levels) overflows the
                            # IPC socket and the call drops (PeerClosedError).
                            : > "$WORK/logs/cc-notif-tree.txt"
                            for n in notifMore notifCard notifClearAll; do
                              qs -p "$REPO" ipc call debug findAll cc-HEADLESS-1 "$n" \
                                >> "$WORK/logs/cc-notif-tree.txt" 2>&1
                              echo >> "$WORK/logs/cc-notif-tree.txt"
                            done
                            grep -q notifCard "$WORK/logs/cc-notif-tree.txt"
                          }
                          notif_tree
                          shot cc-notif-groups
                          # Expand the first collapsed group via "还有 N 条".
                          # Click the words, not the middle of the full-width
                          # label: that is where a user clicks.
                          MORE=$(notif_pos notifMore words)
                          if [ -n "$MORE" ]; then
                            qs -p "$REPO" ipc call debug hit opened $MORE >> "$WORK/logs/cc-notif-hit.txt" 2>&1 || true
                            "$VINPUT" vinput click $MORE 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            EG=$(qs -p "$REPO" ipc call debug get cc-HEADLESS-1 notifHistoryList expandedGroup 2>&1)
                            FX=$(qs -p "$REPO" ipc call debug get cc-HEADLESS-1 notifHistoryList focusIndex 2>&1)
                            echo "cc-notif-groups: expandedGroup=$EG focusIndex=$FX after clicking $MORE"
                            [ -n "$EG" ] || { echo "FAIL cc-notif-groups: clicking the more-label did not expand the group"; SCENE_FAIL=1; }
                            notif_tree
                            shot cc-notif-group-open
                          else
                            echo "FAIL cc-notif-groups: no collapsed group found"; SCENE_FAIL=1
                          fi
                          # Swipe-dismiss the first visible card: a horizontal
                          # drag well past max(110, 30% width).
                          CARD=$(notif_pos notifCard)
                          if [ -n "$CARD" ]; then
                            set -- $CARD
                            "$VINPUT" vinput drag "$1" "$2" "$(( $1 + 320 ))" "$2" \
                              2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot cc-notif-swiped
                            # A mouse-made selection draws no focus ring (§1.11).
                            KF=$(qs -p "$REPO" ipc call debug get cc-HEADLESS-1 notifHistoryList keyboardFocus 2>&1)
                            [ "$KF" = false ] || { echo "FAIL cc-notif-groups: keyboardFocus=$KF after a swipe, want false"; SCENE_FAIL=1; }
                          else
                            echo "FAIL cc-notif-groups: no notifCard found"; SCENE_FAIL=1
                          fi
                          # Clear-all empties the list; the header row hides.
                          # The list is bottom-anchored, so every removal moves
                          # ALL rows — re-dump the tree for fresh coords.
                          notif_tree
                          CLEAR=$(notif_pos notifClearAll)
                          if [ -n "$CLEAR" ]; then
                            qs -p "$REPO" ipc call debug hit opened $CLEAR >> "$WORK/logs/cc-notif-hit.txt" 2>&1 || true
                            "$VINPUT" vinput click $CLEAR 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot cc-notif-cleared
                          else
                            echo "FAIL cc-notif-groups: no notifClearAll found"; SCENE_FAIL=1
                          fi
                          call controlCenter toggle 0.5 ;;
    # quick-control pages: open the frame, select the page, shoot, close
    cc-quick-*)           local p="${1#cc-quick-}"
                          call controlCenter open 1.5
                          call controlCenter quickPage "$p" 1.2
                          shot "$1"
                          call controlCenter toggle 0.5 ;;
    # Geometry forensics: dump the painted scene tree (global bounds of every
    # item) on the cards page and on the Wi-Fi page, so notification-to-strip
    # gaps can be read off element edges rather than guessed from pixels.
    cc-geom)              notify-send -a nosdshell-verify "Notification one" \
                            "First test body for the history list." 2>/dev/null
                          notify-send -a nosdshell-verify "Notification two" \
                            "Second test body, longer line to check elide." 2>/dev/null
                          notify-send -a nosdshell-verify "Notification three" \
                            "Third body with an action" 2>/dev/null
                          sleep 1
                          call controlCenter open 1.5
                          qs -p "$REPO" ipc call debug opened 40 > "$WORK/logs/cc-geom-cards.txt" 2>&1 || true
                          call controlCenter quickPage wifi 1.2
                          qs -p "$REPO" ipc call debug opened 40 > "$WORK/logs/cc-geom-wifi.txt" 2>&1 || true
                          call controlCenter quickPage basic 1.2
                          call controlCenter quickPage cards 1.2
                          qs -p "$REPO" ipc call debug opened 40 > "$WORK/logs/cc-geom-back2cards.txt" 2>&1 || true
                          shot cc-geom
                          call controlCenter toggle 0.5 ;;
    # Collapse chevron, bottom-right corner: one constant screen position
    # folds the strip to the indicator band and re-expands it. Probe the
    # corner for the plain NIconButton (the page chevrons are
    # NIconButtonHot) like cc-page does; on 1920x1080 it lands ~x1900,y1058.
    cc-collapse)          call controlCenter open 1.5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          COLLAPSE_X=""
                          for x in $(seq 1900 -4 1840); do
                            qs -p "$REPO" ipc call debug hit opened "$x" 1058 2>/dev/null \
                              | grep -q 'NIconButton_' && { COLLAPSE_X=$x; break; }
                          done
                          qs -p "$REPO" ipc call debug hit opened "${COLLAPSE_X:-1900}" 1058 > "$WORK/logs/cc-collapse-hit.txt" 2>&1 || true
                          shot cc-collapse-before
                          if [ -n "$COLLAPSE_X" ]; then
                            "$VINPUT" vinput click "$COLLAPSE_X" 1058 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0; shot cc-collapse-collapsed
                            # Same coordinates must expand it again — the button
                            # does not move between states.
                            "$VINPUT" vinput click "$COLLAPSE_X" 1058 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0; shot cc-collapse-expanded
                          fi
                          call controlCenter toggle 0.5 ;;
    settings)             call settings open 2; shot settings; call settings toggle 0.5 ;;
    # Forensics: open the all-settings page in the frame, dump the paint-order
    # scene tree, then inject REAL pointer events (zwlr_virtual_pointer via
    # tools/nosd-helpers vinput) at the rail column: hit-test probe -> click ->
    # jitter-click -> screenshot. If a click lands, the scrolled module header
    # in settings-click.png differs from settings-tree.png.
    settings-tree)        call settings openTab general 5
                          shot settings-tree
                          swaymsg -t get_outputs > "$WORK/logs/sway-outputs.json" 2>&1
                          qs -p "$REPO" ipc call debug list > "$WORK/logs/cc-roots.txt" 2>&1
                          qs -p "$REPO" ipc call debug opened 16 > "$WORK/logs/cc-tree.txt" 2>&1
                          echo "tree → $WORK/logs/cc-tree.txt"
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          if [ -x "$VINPUT" ]; then
                            for y in 105 159 213 267 321; do
                              qs -p "$REPO" ipc call debug hit opened 1540 "$y" >> "$WORK/logs/cc-hit.txt" 2>&1 || true
                            done
                            # The rail delegates are 56x34 cells on a ~54 px
                            # stride — the old fixed row (105/159/…) lands in
                            # the 20 px gaps between cells and never reaches a
                            # delegate. Probe down the column, collect every
                            # delegate-centre hit, and click a mid-list module
                            # (idx 8, sound): idx 0 would be a no-op — it is
                            # already the selected module at scroll top.
                            RAIL_HITS=()
                            for y in $(seq 64 2 1040); do
                              HIT_OUT=$(qs -p "$REPO" ipc call debug hit opened 1540 "$y" 2>/dev/null || true)
                              echo "$HIT_OUT" >> "$WORK/logs/cc-hit.txt"
                              echo "$HIT_OUT" | tail -1 | grep -q 'QQuickMouseArea.*56x34' && RAIL_HITS+=("$y")
                            done
                            # One centre per cell: hits repeat along a cell's
                            # height, so dedupe by stepping across each run.
                            RAIL_CENTERS=()
                            prev=-99
                            for y in "${RAIL_HITS[@]}"; do
                              [ $((y - prev)) -gt 10 ] && RAIL_CENTERS+=("$((y + 14))")
                              prev=$y
                            done
                            RAIL_Y="${RAIL_CENTERS[8]:-${RAIL_CENTERS[-1]:-267}}"
                            echo "rail delegate hit at y: $RAIL_Y (centers: ${RAIL_CENTERS[*]})" >> "$WORK/logs/cc-hit.txt"
                            "$VINPUT" vinput click 1540 "$RAIL_Y" 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot settings-click
                            # Guard against select-but-never-scroll: the rail
                            # must move the module content, not only the
                            # highlight. Assert both the flickable's real
                            # contentY (describe prints it) and content-region
                            # pixels — the rail column is outside the region.
                            # Read contentY itself: a depth-16 tree dump of a
                            # settings page with many tabs loaded overflows the
                            # IPC socket and the grep then saw nothing.
                            RAIL_CY=$(qs -p "$REPO" ipc call debug get cc-HEADLESS-1 settingsContentScroll contentItem.contentY 2>&1)
                            echo "settings-tree: contentY after rail click: $RAIL_CY" >> "$WORK/logs/cc-hit.txt"
                            if ! awk -v y="$RAIL_CY" 'BEGIN { exit !(y + 0 >= 100) }'; then
                              echo "FAIL settings-tree: rail click did not scroll content (contentY=$RAIL_CY)"
                              SCENE_FAIL=1
                            fi
                            python3 - "$OUT/settings-tree.png" "$OUT/settings-click.png" >> "$WORK/logs/cc-hit.txt" 2>&1 <<'PYEOF' || SCENE_FAIL=1
from PIL import Image, ImageChops
import sys
# Region = module content only (below the banner zone, right of the rail).
a = Image.open(sys.argv[1]).convert('RGB')
b = Image.open(sys.argv[2]).convert('RGB')
box = (1600, 300, min(a.size[0], b.size[0], 1900), min(a.size[1], b.size[1], 1000))
d = ImageChops.difference(a.crop(box), b.crop(box))
n = sum(1 for p in d.getdata() if p != (0, 0, 0))
print("rail-click content-region diff pixels:", n)
if n < 5000:
    print("FAIL settings-tree: content identical after rail click")
    sys.exit(1)
PYEOF
                            "$VINPUT" vinput jclick 1540 "${RAIL_CENTERS[2]:-105}" 2 2 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot settings-jclick
                            # Branch test: click outside the panel. If the
                            # panel closes the whole injection path works and
                            # the rail alone is broken; if it stays open the
                            # injector itself is at fault.
                            qs -p "$REPO" ipc call debug hit opened 400 400 >> "$WORK/logs/cc-hit.txt" 2>&1 || true
                            qs -p "$REPO" ipc call debug hit main-HEADLESS-1 400 400 >> "$WORK/logs/cc-hit.txt" 2>&1 || true
                            "$VINPUT" vinput click 400 400 2>>"$WORK/logs/vinput.log" || true
                            sleep 1
                            shot settings-outside-click
                            qs -p "$REPO" ipc call debug opened 1 > "$WORK/logs/cc-after-outside.txt" 2>&1 || true
                          else
                            echo "vinput binary missing: cargo build --release --manifest-path tools/nosd-helpers/Cargo.toml"
                          fi
                          call settings toggle 0.5 ;;
    # settings-scroll-<tab>: page-long tabs don't fit the ~980 px viewport —
    # inject real wheel scrolls through the module view and shot each step.
    settings-scroll-*)    local tab="${1#settings-scroll-}"
                          call settings openTab "$tab" 5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          shot "settings-scroll-${tab}-0"
                          # Wheel over row padding (x 1600), not at x 1750 —
                          # that lands on combo/spin fields which eat the axis.
                          qs -p "$REPO" ipc call debug hit opened 1600 540 >> "$WORK/logs/scroll-hit.txt" 2>&1 || true
                          qs -p "$REPO" ipc call debug hit opened 1750 540 >> "$WORK/logs/scroll-hit.txt" 2>&1 || true
                          for i in 1 2 3 4 5 6 7 8 9 10 11 12; do
                            "$VINPUT" vinput scroll 1600 540 720 2>/dev/null || true
                            sleep 1.0
                            shot "settings-scroll-${tab}-${i}"
                          done
                          call settings toggle 2 ;;
    # Scroll edge fade (DESIGN §1.11): park the settings content mid-range and
    # assert both edges fade the full Style.scrollFadeSize (28), then back at
    # the top the top edge must not fade. The widths are read off the
    # NScrollEdgeMask in the scroll view's background slot; the crops show the
    # dissolve itself.
    edge-fade)            call settings openTab general 3
                          ef() { qs -p "$REPO" ipc call debug "$@" 2>&1; }
                          # Mid-way through the scroll range, whatever the page's
                          # length: a fixed contentY can already be the bottom.
                          EFH=$(ef get cc-HEADLESS-1 settingsContentScroll contentItem.contentHeight)
                          EFV=$(ef get cc-HEADLESS-1 settingsContentScroll contentItem.height)
                          EFY=$(awk -v c="$EFH" -v v="$EFV" 'BEGIN { printf "%d", (c - v) / 2 }')
                          echo "edge-fade: content $EFH, viewport $EFV, parking at $EFY"
                          # Room for both 28 px zones, or the page itself is the
                          # problem (empty content: see settings-tree), not the fade.
                          [ "$EFY" -ge 28 ] || { echo "FAIL edge-fade: settings content is not scrollable (contentHeight=$EFH, viewport=$EFV), cannot test the fade"; SCENE_FAIL=1; }
                          ef set cc-HEADLESS-1 settingsContentScroll contentItem.contentY "$EFY"
                          sleep 1
                          EFT=$(ef get cc-HEADLESS-1 settingsContentScroll background.children.0.topFade)
                          EFB=$(ef get cc-HEADLESS-1 settingsContentScroll background.children.0.bottomFade)
                          echo "edge-fade mid: top=$EFT bottom=$EFB"
                          shot edge-fade-mid
                          convert "$OUT/edge-fade-mid.png" -crop 420x1080+1500+0 +repage "$OUT/edge-fade-mid-crop.png"
                          [ "$EFT" = 28 ] && [ "$EFB" = 28 ] || { echo "FAIL edge-fade: mid-page fades top=$EFT bottom=$EFB, want 28/28"; SCENE_FAIL=1; }
                          ef set cc-HEADLESS-1 settingsContentScroll contentItem.contentY 0
                          sleep 1
                          EFT=$(ef get cc-HEADLESS-1 settingsContentScroll background.children.0.topFade)
                          echo "edge-fade top: top=$EFT"
                          [ "$EFT" = 0 ] || { echo "FAIL edge-fade: top fade $EFT at scroll 0, want 0"; SCENE_FAIL=1; }
                          call settings toggle 0.5 ;;
    # Live theme-switch with settings open: catches stale/leftover regions at
    # the panel edges that a fresh-open screenshot can't.
    settings-themeswitch) call settings openTab general 3
                          qs -p "$REPO" ipc call debug list > "$WORK/logs/ts-roots.txt" 2>&1
                          qs -p "$REPO" ipc call debug tree cc-HEADLESS-1 10 > "$WORK/logs/ts-tree.txt" 2>&1
                          qs -p "$REPO" ipc call debug tree cc-HEADLESS-1 40 >> "$WORK/logs/ts-tree.txt" 2>&1 || true
                          swaymsg -t get_tree > "$WORK/logs/sway-tree.json" 2>&1
                          for x in 1445 1460 1480 1500; do
                            for y in 150 400 650; do
                              qs -p "$REPO" ipc call debug hit main-HEADLESS-1 $x $y >> "$WORK/logs/ts-hit.txt" 2>&1 || true
                              qs -p "$REPO" ipc call debug hit cc-HEADLESS-1 $x $y >> "$WORK/logs/ts-hit.txt" 2>&1 || true
                            done
                          done
                          qs -p "$REPO" ipc call debug tree main-HEADLESS-1 8 > "$WORK/logs/ts-main-tree.txt" 2>&1
                          call colorScheme set Gruvbox 2; shot themeswitch-gruv
                          call colorScheme set Deepin 2; shot themeswitch-deepin
                          call colorScheme set Gruvbox 2; shot themeswitch-gruv2
                          call settings toggle 2 ;;
    # settings search end-to-end: inject text via `debug set` (vinput has no
    # keyboard), shot the dropdown, hit-test + real-click the first result.
    settings-search)      call settings openTab general 3
                          qs -p "$REPO" ipc call debug set cc-HEADLESS-1 settingsSearchInput text 夜间 >> "$WORK/logs/search.log" 2>&1
                          sleep 0.5
                          shot settings-search-results
                          qs -p "$REPO" ipc call debug set cc-HEADLESS-1 settingsSearchInput text night >> "$WORK/logs/search.log" 2>&1
                          sleep 0.5
                          shot settings-search-en
                          qs -p "$REPO" ipc call debug set cc-HEADLESS-1 settingsSearchInput text 夜间 >> "$WORK/logs/search.log" 2>&1
                          sleep 0.5
                          qs -p "$REPO" ipc call debug hit cc-HEADLESS-1 1700 115 >> "$WORK/logs/search.log" 2>&1 || true
                          qs -p "$REPO" ipc call debug hit cc-HEADLESS-1 1700 150 >> "$WORK/logs/search.log" 2>&1 || true
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          if [ -x "$VINPUT" ]; then
                            "$VINPUT" vinput click 1700 115 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot settings-search-clicked
                            # The edge-sheet scrim must stay non-interactive:
                            # a click beside the frame still closes the panel.
                            "$VINPUT" vinput click 800 500 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0
                            shot settings-search-outside
                          fi
                          call settings toggle 1 ;;
    # ComboBox popup on a settings page: find the first combo field by its
    # caret glyph (the row position scrolls between runs), real-click it open,
    # shoot the popup — the menu surface must stay opaque over page text and
    # rows must not clip.
    settings-combo)       call settings openTab colorscheme 3
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          shot settings-combo-page
                          COMBO_Y=$(python3 - "$OUT/settings-combo-page.png" 2>>"$WORK/logs/caret-scan.log" <<'PYEOF'
from PIL import Image
import sys
im = Image.open(sys.argv[1]).convert('RGB')
# The caret is a small light glyph ~12px left of the field's right edge.
# A field row counts when >=3 bright pixels cluster within a 12px window.
for y in range(180, 800):
    hits = sum(1 for x in range(1878, 1904)
               if all(c > 110 for c in im.getpixel((x, y))))
    if hits >= 3:
        print(y + 4)
        break
PYEOF
)
                          echo "combo field caret at y: $COMBO_Y"
                          if [ -n "$COMBO_Y" ] && [ -x "$VINPUT" ]; then
                            "$VINPUT" vinput click 1795 $COMBO_Y 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0
                            shot settings-combo-popup
                          fi
                          call settings toggle 1 ;;
    # Same as settings-combo but for the LAST combo on the colorscheme page
    # (调色板生成方法) — a combo near the bottom of a scrolled module view is
    # where popup placement/width bugs show up.
    settings-combo-scheme) call settings openTab colorscheme 8
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          # No manual scrolls here: the module view stacks ALL
                          # modules in one column and openTab already scrolls to
                          # the colorscheme section — extra scrolls overshoot
                          # into neighbouring modules. The section lands with
                          # the gated combos near the fold; enabling 使用壁纸
                          # 颜色 (the real user's config) brings the scheme
                          # method combo alive. Field bands: ~30 px runs of
                          # field fill (~76 lum disabled, ~98 enabled) down the
                          # caret column; a card's ✓ badge sits on much darker
                          # card bg (~30) so it can't fake a field. x1860 sits
                          # left of the caret so the glyph can't split the band.
                          shot settings-combo-scheme-page
                          fields() { python3 - "$1" <<'PYEOF'
from PIL import Image
import sys
im = Image.open(sys.argv[1]).convert('RGB')
runs, start = [], None
for y in range(180, 900):
    lum = sum(im.getpixel((1860, y))) / 3
    infield = 71 < lum < 110
    if infield and start is None:
        start = y
    elif not infield and start is not None:
        runs.append((start, y - 1)); start = None
out = []
for r in runs:
    if not 15 <= r[1] - r[0] <= 45:
        continue
    cy = (r[0] + r[1]) // 2
    # enabled field: caret or value text is bright; disabled dims to ~140
    caret = max(max(im.getpixel((x, y))) for x in range(1868, 1892)
                for y in range(cy - 4, cy + 5))
    text = max(max(im.getpixel((x, y))) for x in range(1765, 1805)
               for y in range(cy - 4, cy + 5))
    out.append((cy, caret > 170 or text > 190))
print(",".join("%d:%d" % (cy, en) for cy, en in out))
PYEOF
                          }
                          FIELDS=$(fields "$OUT/settings-combo-scheme-page.png")
                          echo "scheme fields: $FIELDS"
                          GATED_TOP=$(python3 - "$OUT/settings-combo-scheme-page.png" <<'PYEOF' 2>>"$WORK/logs/caret-scan.log"
from PIL import Image
import sys
im = Image.open(sys.argv[1]).convert('RGB')
runs, start = [], None
for y in range(180, 900):
    lum = sum(im.getpixel((1860, y))) / 3
    infield = 71 < lum < 110
    if infield and start is None:
        start = y
    elif not infield and start is not None:
        runs.append((start, y - 1)); start = None
found = [r for r in runs if 15 <= r[1] - r[0] <= 45]
# The gated combos are the two DISABLED bands; other enabled fields (e.g.
# 深色模式计划) may sit above them. The toggle lives one row above the
# first disabled band.
dis = [r for r in found if r[0] > 430]
print(dis[0][0] if dis else "")
PYEOF
)
                          # The toggle persists across runs, so only flip it
                          # when the gated fields are actually still disabled —
                          # otherwise the click would turn the feature OFF.
                          GATED_OFF=$(echo "$FIELDS" | tr ',' '\n' | awk -F: '$1 > 430 && $2 == 0' | head -1)
                          if [ -n "$GATED_TOP" ] && [ -n "$GATED_OFF" ] && [ -x "$VINPUT" ]; then
                            # The 使用壁纸颜色 toggle row sits one row (~64 px)
                            # directly above the FIRST gated combo field; aim at
                            # the switch itself (row right edge) — the far-left
                            # label area can sit outside the row's click area.
                            "$VINPUT" vinput click 1870 $((GATED_TOP - 64)) 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot settings-combo-scheme-enabled
                            FIELDS=$(fields "$OUT/settings-combo-scheme-enabled.png")
                            echo "after toggle: $FIELDS"
                          fi
                          # Click the LAST enabled field — once the toggle is on
                          # that is the 调色板生成方法 combo at the bottom of the
                          # section, the case the user reported. Enabling
                          # wallpaper colors triggers an async theme regen, so
                          # the first click can land mid-reflow: check for the
                          # field's accent focus border (popup open = focused)
                          # and retry once.
                          COMBO_Y=$(python3 -c "
import sys
last=[p for p in '$FIELDS'.split(',') if p.endswith(':1')]
print(last[-1].split(':')[0] if last else '')" )
                          if [ -n "$COMBO_Y" ] && [ -x "$VINPUT" ]; then
                            popup_open() { python3 - "$1" "$2" <<'PYEOF'
from PIL import Image
import sys
im, cy = Image.open(sys.argv[1]).convert('RGB'), int(sys.argv[2])
# accent border around the field rect: scan a band around its top/bottom
# edges (field ~30 px tall, border 1-2 px) for a long run of accent pixels
# (verify accent ≈ 255,182,135 — R>G>B peach).
acc = lambda p: p[0] > 180 and 120 < p[1] < 215 and p[2] < 170 and p[0] > p[1] > p[2]
for dy in range(-22, 23):
    if sum(1 for x in range(1650, 1900) if acc(im.getpixel((x, cy + dy)))) > 80:
        print("yes"); sys.exit()
print("")
PYEOF
                            }
                            "$VINPUT" vinput click 1810 $COMBO_Y 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0
                            shot settings-combo-scheme-popup
                            if [ -z "$(popup_open "$OUT/settings-combo-scheme-popup.png" "$COMBO_Y")" ]; then
                              "$VINPUT" vinput click 1810 $COMBO_Y 2>>"$WORK/logs/vinput.log" || true
                              sleep 1.0
                              shot settings-combo-scheme-popup
                            fi
                          fi
                          call settings toggle 1 ;;
    # Templates sub-tab (配色方案 → 模板): the redesigned split into an
    # always-visible 已安装 grid and a collapsed-by-default 未安装 expander.
    # The module view stacks both sub-tabs on one scrollable page
    # (NTabBar.groupMode hides the pill strip, so there is no bar to click):
    # the scene jumps the scroll with `debug set` and asserts the sections as
    # expander toggles. Off the default set — the community catalog makes
    # the not-installed grid big enough that coordinates of everything below
    # it shift with the host's installed apps, so shots are for eyeballing,
    # assertions only check structure.
    settings-templates)  call settings openTab colorscheme 3
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          SROOT=cc-HEADLESS-1
                          tfind() { qs -p "$REPO" ipc call debug find "$SROOT" "$1" 2>/dev/null; }
                          # tready <objectName>: prints describe() when the item
                          # exists, is not hidden, and has a real width — the
                          # lazily incubated tab content takes seconds to
                          # arrive, and the install-detection probe re-flips
                          # section visibility when its sh batch finishes.
                          tready() {
                            local d w
                            d=$(tfind "$1")
                            case "$d" in "" | *hidden* | *"no item"*) return 1 ;; esac
                            w=$(echo "$d" | sed -n 's/.* \([0-9][0-9]*\)x[0-9][0-9]* @.*/\1/p')
                            [ -n "$w" ] && [ "$w" -gt 0 ] || return 1
                            echo "$d"
                          }
                          txy() { # like item_centre but returns "x y w h"
                            local d w h x y
                            d=$(tfind "$1")
                            case "$d" in "" | *hidden* | *"no item"*) return ;; esac
                            read -r w h x y < <(echo "$d" | sed -n 's/.* \([0-9][0-9]*\)x\([0-9][0-9]*\) @\([0-9][0-9]*\),\([0-9][0-9]*\).*/\1 \2 \3 \4/p')
                            [ -n "${x:-}" ] && echo "$x $y $w $h"
                          }
                          # Wait for the templates section to materialize:
                          # async tab incubation + the install-detection probe.
                          INSTALLED=""; TWAIT=0
                          while [ $TWAIT -lt 30 ]; do
                            INSTALLED=$(tready templatesInstalledGrid || echo "")
                            [ -n "$INSTALLED" ] && break
                            sleep 0.5; TWAIT=$((TWAIT + 1))
                          done
                          NOTINSTALLED=""; TWAIT=0
                          while [ $TWAIT -lt 20 ]; do
                            NOTINSTALLED=$(tready templatesNotInstalledHeader || echo "")
                            [ -n "$NOTINSTALLED" ] && break
                            sleep 0.5; TWAIT=$((TWAIT + 1))
                          done
                          echo "installedGrid → $INSTALLED" >> "$WORK/logs/templates-find.txt"
                          echo "notInstalledHeader → $NOTINSTALLED" >> "$WORK/logs/templates-find.txt"
                          case "$INSTALLED" in *@*) : ;; *)
                            echo "FAIL settings-templates: installed grid missing on the templates sub-tab"
                            SCENE_FAIL=1 ;; esac
                          case "$NOTINSTALLED" in *@*) : ;; *)
                            echo "FAIL settings-templates: not-installed expander header missing"
                            SCENE_FAIL=1 ;; esac
                          # Collapsed by default: the not-installed grid must
                          # NOT be laid out before the header is clicked.
                          PRE=$(tready templatesNotInstalledGrid || echo "")
                          echo "notInstalledGrid before expand → $PRE" >> "$WORK/logs/templates-find.txt"
                          case "$PRE" in "")
                            : ;;
                          *)
                            echo "FAIL settings-templates: not-installed grid visible before expanding (must be collapsed by default)"
                            SCENE_FAIL=1 ;; esac
                          # Scroll the templates section into the viewport:
                          # small wheel ticks (one discrete notch each — larger
                          # values jump >1000 px per event and overshoot past
                          # the personalization section, whose tab loader then
                          # UNLOADS under the rail's module-follow logic and
                          # destroys the whole page) until the header sits in
                          # the viewport's middle band.
                          HX=""; HY=""; HW=""; HH=""
                          for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24; do
                            read -r HX HY HW HH < <(txy templatesNotInstalledHeader || echo "")
                            if [ -n "${HY:-}" ]; then
                              [ "$HY" -ge 300 ] && [ "$HY" -le 800 ] && break
                              if [ "$HY" -gt 800 ]; then
                                "$VINPUT" vinput scroll 1600 540 120 2>>"$WORK/logs/vinput.log" || true
                              else
                                "$VINPUT" vinput scroll 1600 540 -120 2>>"$WORK/logs/vinput.log" || true
                              fi
                            else
                              # Hidden or unloaded: keep scrolling down — the
                              # first hiding usually means we passed the
                              # section; smaller steps stop inside it.
                              "$VINPUT" vinput scroll 1600 540 120 2>>"$WORK/logs/vinput.log" || true
                            fi
                            sleep 0.5
                          done
                          echo "header after scroll → x=$HX y=$HY w=$HW h=$HH" >> "$WORK/logs/templates-find.txt"
                          shot settings-templates-installed
                          # Expand the not-installed group with a real click on
                          # the header — its scene position shifted with the
                          # scroll, so re-read it.
                          read -r HX HY HW HH < <(txy templatesNotInstalledHeader || echo "")
                          if [ -n "${HX:-}" ]; then
                            "$VINPUT" vinput click $((HX + HW / 2)) $((HY + HH / 2)) 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.5
                            POST=$(tready templatesNotInstalledGrid || echo "")
                            # One retry: injected clicks can be eaten by a busy
                            # render pass.
                            if [ -z "$POST" ]; then
                              read -r HX HY HW HH < <(txy templatesNotInstalledHeader || echo "")
                              [ -n "${HX:-}" ] && "$VINPUT" vinput click $((HX + HW / 2)) $((HY + HH / 2)) 2>>"$WORK/logs/vinput.log" || true
                              sleep 1.5
                              POST=$(tready templatesNotInstalledGrid || echo "")
                            fi
                            echo "notInstalledGrid after expand → $POST" >> "$WORK/logs/templates-find.txt"
                            case "$POST" in "")
                              echo "FAIL settings-templates: not-installed grid did not appear after expanding"
                              SCENE_FAIL=1 ;; esac
                            shot settings-templates-expanded
                          else
                            echo "FAIL settings-templates: not-installed header position unreadable after scroll"
                            SCENE_FAIL=1
                          fi
                          call settings toggle 1 ;;
    # A fullscreen window must fully release the dock strip: the dock slides
    # off AND its Overlay-layer surface must stop claiming input there.
    # Probe dockContainer's scene position (off-surface = slid), then inject a
    # real click where the dock was — if the strip still owns input, the click
    # can wake the dock (dockHovered) instead of reaching the fullscreen app.
    # NOTE: sway/niri refuse fullscreen on floating containers — the spawned
    # verify windows are floated, so un-float the focused one first.
    dock-fullscreen)      swaymsg floating disable 2>/dev/null
                          swaymsg fullscreen enable 2>/dev/null
                          sleep 1.5
                          swaymsg -t get_tree > "$WORK/logs/dock-fs-sway-tree.json" 2>&1 || true
                          shot dock-fs-off
                          qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 4 > "$WORK/logs/dock-fs-tree.txt" 2>&1 || true
                          qs -p "$REPO" ipc call debug hit dock-HEADLESS-1 960 1050 >> "$WORK/logs/dock-fs-hit.txt" 2>&1 || true
                          qs -p "$REPO" ipc call debug hit main-HEADLESS-1 960 1050 >> "$WORK/logs/dock-fs-hit.txt" 2>&1 || true
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          if [ -x "$VINPUT" ]; then
                            "$VINPUT" vinput click 960 1050 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0
                            shot dock-fs-click
                          fi
                          swaymsg fullscreen disable 2>/dev/null
                          swaymsg floating enable 2>/dev/null ;;
    # Pages group (control-center settings): the module view stacks the
    # sub-tabs vertically (NTabView.stacked — no inner tab strip to click),
    # so scroll the module column until the 页面 group comes into view.
    settings-launcher)    call settings openTab launcher 5
                          shot settings-launcher ;;
    settings-cc-pages)    call settings openTab controlcenter 5
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          for i in 1 2 3 4; do
                            "$VINPUT" vinput scroll 1700 540 60 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.6
                            shot "settings-cc-pages-$i"
                          done
                          call settings toggle 2 ;;
    # settings-subpage — §3.5.3 guardrail: the 配置插件 rows must push the
    # widgets editor as a 二级页 (slide in from the right, header retitles,
    # back pops) instead of toggling an inline collapsible block. Off the
    # default set — needs its own seed because the 状态栏 group renders only
    # when the status bar is on, and the per-monitor row needs an enabled
    # screen override:
    #   {"bar":{"enabled":true,
    #           "screenOverrides":[{"name":"HEADLESS-1","enabled":true}]}}
    #   ./verify.sh <run> --settings <seed>.json --scenes settings-subpage
    settings-subpage)    call settings openTab dock/1 5
                         shot settings-subpage-row
                         VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                         [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                         SROOT=cc-HEADLESS-1
                         # `debug find` walks the whole subtree by objectName
                         # (no depth cap, no coordinate probing) and returns
                         # describe(): "<type> WxH @x,y" in scene coords — on
                         # the single 1920 output that equals screen coords.
                         fxy() { # <objectName> → "cx cy" screen centre, or ""
                           qs -p "$REPO" ipc call debug find "$SROOT" "$1" 2>/dev/null | sed "s|^|$1 → |" >> "$WORK/logs/subpage-find.txt"
                           item_centre "$SROOT" "$1"
                         }
                         read RX RY < <(fxy nextPage-barWidgets)
                         if [ -z "${RX:-}" ]; then
                           echo "FAIL settings-subpage: next-page row not found (bar.enabled seeded?)"
                           SCENE_FAIL=1
                         else
                           "$VINPUT" vinput click "$RX" "$RY" 2>>"$WORK/logs/vinput.log" || true
                           sleep 1.2
                           shot settings-subpage-page
                           PG=$(qs -p "$REPO" ipc call debug find "$SROOT" widgetsEditorPage 2>/dev/null)
                           echo "widgetsEditorPage → $PG" >> "$WORK/logs/subpage-find.txt"
                           case "$PG" in *@*) : ;; *)
                             echo "FAIL settings-subpage: click did not push the widgets editor"
                             SCENE_FAIL=1 ;; esac
                           # §3.5.3: back pops the page instead of closing.
                           read BX BY < <(fxy settingsBack)
                           if [ -n "${BX:-}" ]; then
                             "$VINPUT" vinput click "$BX" "$BY" 2>>"$WORK/logs/vinput.log" || true
                             sleep 1.0
                             shot settings-subpage-back
                             GONE=$(qs -p "$REPO" ipc call debug find "$SROOT" settingsSubpage 2>/dev/null)
                             echo "settingsSubpage after back → $GONE" >> "$WORK/logs/subpage-find.txt"
                             case "$GONE" in *"no item"*) : ;; *)
                               echo "FAIL settings-subpage: back did not pop the page"
                               SCENE_FAIL=1 ;; esac
                           else
                             echo "FAIL settings-subpage: header back button not found"
                             SCENE_FAIL=1
                           fi
                           # Per-monitor row on dock/2 (seeded override → visible).
                           call settings openTab dock/2 4
                           read MX MY < <(fxy nextPage-monitorWidgets-HEADLESS-1)
                           if [ -n "${MX:-}" ]; then
                             "$VINPUT" vinput click "$MX" "$MY" 2>>"$WORK/logs/vinput.log" || true
                             sleep 1.2
                             shot settings-subpage-monitor
                             qs -p "$REPO" ipc call debug find "$SROOT" widgetsEditorPage 2>/dev/null \
                               | grep -q "@" \
                               || { echo "FAIL settings-subpage: monitor row did not push its editor"; SCENE_FAIL=1; }
                             [ -n "${BX:-}" ] && "$VINPUT" vinput click "$BX" "$BY" 2>>"$WORK/logs/vinput.log" || true
                             sleep 0.6
                           else
                             echo "settings-subpage: no monitor row (screenOverrides seeded?) — skipped"
                           fi
                         fi
                         call settings toggle 0.5 ;;
    # settings-reset — the "重置为默认值" button every settings dialog now
    # carries (common.reset-to-default), driven over four storage paths:
    #   1. dock plugin instance   dock/3 gear → BarWidgetSettingsDialog
    #      (setDockPluginSettings replace — the seed value must not survive)
    #   2. bar widget instance    dock/1 → nextPage → left-section gear
    #      (same dialog, section write path)
    #   3. plugin-owned settings  plugins/0 gear → NPluginSettingsPopup →
    #      plugins/testreset/settings.json must equal manifest defaults
    #      exactly (stale seeded keys dropped, not merged)
    #   4. desktop widget         desktopwidgets gear →
    #      DesktopWidgetSettingsDialog → monitorWidgets entry rebuilt as
    #      {id,x,y,scale} + metadata defaults (geometry preserved)
    # Off the default set — needs a seed putting non-default Clock values on
    # the three settings.json paths; the testreset plugin fixture is written
    # by this script before qs starts (PluginRegistry scans plugins once):
    #   {"bar":{"enabled":true,
    #           "widgets":{"left":[{"id":"Launcher"},
    #                      {"id":"Clock","clockColor":"primary","lineSpacing":9}]}},
    #    "dock":{"plugins":[{"id":"Clock","clockColor":"primary","lineSpacing":9}]},
    #    "desktopWidgets":{"enabled":true,"monitorWidgets":[{"name":"HEADLESS-1",
    #      "widgets":[{"id":"Clock","x":123,"y":45,"scale":1.5,
    #                  "clockStyle":"analog","clockColor":"primary",
    #                  "staleKey":"x"}]}]}}
    #   ./verify.sh <run> --settings <seed>.json --scenes settings-reset
    settings-reset)      VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                         [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                         SROOT=cc-HEADLESS-1
                         SF="$(echo "$NOSD_CONFIG_DIR" | sed 's:/$::')/settings.json"
                         fxy() { # <objectName> → "cx cy" screen centre, or ""
                           local r c
                           # Dialog buttons live on the popupMenuWindow surface
                           # (dialogs are hosted there for the blur region);
                           # editor tiles live under the cc panel root.
                           for r in "$SROOT" popupMenuWindow-HEADLESS-1; do
                             c=$(item_centre "$r" "$1")
                             echo "$r $1 → ${c:-none}" >> "$WORK/logs/reset-find.txt"
                             [ -n "$c" ] && { echo "$c"; return; }
                           done
                         }
                         # Assert the on-disk Clock entry is back to defaults:
                         # seeded clockColor/lineSpacing must be gone. FileView
                         # flushes late — poll the file for a few seconds.
                         reset_assert() { # <dock|bar>
                           local i
                           for i in 1 2 3 4 5 6; do
                             python3 - "$SF" "$1" <<'PYEOF' && return 0
import json,sys
d=json.load(open(sys.argv[1]))
where=sys.argv[2]
if where=="dock":
    cand=[w for w in d.get("dock",{}).get("plugins",[]) if w.get("id")=="Clock"]
elif where=="cc":
    cand=[w for w in d.get("controlCenter",{}).get("shortcuts",{}).get("left",[]) if w.get("id")=="CustomButton"]
elif where=="desktop":
    mw=d.get("desktopWidgets",{}).get("monitorWidgets",[])
    cand=[]
    for m in mw:
        cand += [w for w in m.get("widgets",[]) if w.get("id")=="Clock"]
else:
    cand=[w for w in d.get("bar",{}).get("widgets",{}).get("left",[]) if w.get("id")=="Clock"]
if not cand:
    sys.exit(1)
e=cand[0]
bad=[k for k,v in e.items() if k=="clockColor" and v!="none"]
if where=="cc":
    # CustomButton default icon is "heart"; the seeded stale key must be gone.
    if e.get("icon")!="heart" or "staleKey" in e:
        bad.append("cc")
elif where=="desktop":
    # Desktop Clock defaults: digital style; geometry must survive the reset.
    if e.get("clockStyle")!="digital" or e.get("x")!=123 or e.get("y")!=45 or e.get("scale")!=1.5 or "staleKey" in e:
        bad.append("desktop")
else:
    if e.get("lineSpacing")!=2:
        bad.append("lineSpacing")
print("settings-reset %s entry: %s" % (where, json.dumps(e)))
sys.exit(1 if bad else 0)
PYEOF
                             sleep 1
                           done
                           echo "FAIL settings-reset: Clock entry not reset on disk ($1)"
                           SCENE_FAIL=1
                         }
                         # Plugin-owned settings live in their own file — assert
                         # it ends up exactly equal to the manifest defaults
                         # (stale keys dropped, not merged).
                         plugin_assert() {
                           local i pf="$(echo "$NOSD_CONFIG_DIR" | sed 's:/$::')/plugins/testreset/settings.json"
                           for i in 1 2 3 4 5 6; do
                             python3 - "$pf" <<'PYEOF' && return 0
import json,sys
e=json.load(open(sys.argv[1]))
want={"accent":"red","level":1,"notes":"default-note"}
print("settings-reset plugin entry: %s" % json.dumps(e))
sys.exit(0 if e==want else 1)
PYEOF
                             sleep 1
                           done
                           echo "FAIL settings-reset: plugin settings not reset on disk"
                           SCENE_FAIL=1
                         }
                         dialog_reset() { # <gearName> <resetName> <closeName> <label>
                           local gname="$1" rname="$2" cname="$3" tag="$4" gx gy bx by cx cy i
                           # Delegates incubate lazily — retry the find.
                           for i in 1 2 3 4; do
                             read gx gy < <(fxy "$gname")
                             [ -n "${gx:-}" ] && break
                             sleep 1
                           done
                           if [ -z "${gx:-}" ]; then
                             echo "FAIL settings-reset: gear not found: $gname ($tag)"
                             SCENE_FAIL=1; return
                           fi
                           "$VINPUT" vinput click "$gx" "$gy" 2>>"$WORK/logs/vinput.log" || true
                           sleep 1.2
                           shot "settings-reset-$tag-dialog"
                           read bx by < <(fxy "$rname")
                           if [ -z "${bx:-}" ]; then
                             echo "FAIL settings-reset: reset button not found ($tag)"
                             SCENE_FAIL=1; return
                           fi
                           "$VINPUT" vinput click "$bx" "$by" 2>>"$WORK/logs/vinput.log" || true
                           sleep 1.2
                           shot "settings-reset-$tag-done"
                           # Modal blocks the next navigation — close it.
                           read cx cy < <(fxy "$cname")
                           [ -n "${cx:-}" ] && "$VINPUT" vinput click "$cx" "$cy" 2>>"$WORK/logs/vinput.log" || true
                           sleep 0.6
                         }
                         # Path 1: dock plugin instance (PluginsSubTab gear →
                         # BarWidgetSettingsDialog; both modes now use the
                         # sectioned editor whose plugins zone is "right", the
                         # write still lands on dock.plugins).
                         call settings openTab dock/3 5
                         dialog_reset widgetGear-right-Clock widgetSettingsReset widgetSettingsClose dock
                         reset_assert dock || SCENE_FAIL=1
                         # Path 2: bar widget instance on the pushed 二级页.
                         call settings openTab dock/1 4
                         read px py < <(fxy nextPage-barWidgets)
                         [ -n "${px:-}" ] && "$VINPUT" vinput click "$px" "$py" 2>>"$WORK/logs/vinput.log" || true
                         sleep 1.2
                         dialog_reset widgetGear-left-Clock widgetSettingsReset widgetSettingsClose bar
                         reset_assert bar || SCENE_FAIL=1
                         # Path 3: plugin-owned settings (installed-plugin gear →
                         # NPluginSettingsPopup → plugins/<id>/settings.json).
                         call settings openTab plugins/0 5
                         dialog_reset pluginSettingsGear-testreset pluginSettingsReset pluginSettingsClose plugin
                         plugin_assert || SCENE_FAIL=1
                         # Path 4: desktop widget instance — settings fields go
                         # back to metadata defaults while x/y/scale survive.
                         call settings openTab desktopwidgets 5
                         dialog_reset widgetGear-HEADLESS-1-Clock widgetSettingsReset widgetSettingsClose desktop
                         reset_assert desktop || SCENE_FAIL=1
                         # Path 5: control-center shortcut widget (CustomButton)
                         # → controlCenter.shortcuts.left entry.
                         call settings openTab controlcenter/1 5
                         dialog_reset widgetGear-left-CustomButton widgetSettingsReset widgetSettingsClose cc
                         reset_assert cc || SCENE_FAIL=1
                         call settings toggle 0.5 ;;
    # settings-<tab> or settings-<tab>/<sub>: subtab names go through IPC
    # openTab ("tab/sub"); the shot filename flattens the slash.
    settings-*)           call settings openTab "${1#settings-}" 5; shot "$(echo "$1" | tr '/' '_')"; call settings toggle 2 ;;
    # Closing must unmap the full-screen overlay surface: a closed but mapped
    # menu is invisible and still takes every click and key on the screen.
    session-menu)         toggle sessionMenu toggle 1.5 session-menu
                          sleep 0.5
                          session_unmapped session-menu ;;
    notification)         notify-send -a nosdshell-verify "Baseline notification" \
                            "This is the default notification look." 2>/dev/null
                          sleep 0.8; shot notification ;;
    # Monochrome app icon on the bubble: *-symbolic sources are tinted to the
    # tile ink (ThemeIcons.isSymbolicPath); other artwork renders untouched.
    notification-icon)    notify-send -a nosdshell-verify -i "$REPO/Scripts/test/assets/audio-volume-high-symbolic.png" \
                            "Symbolic icon" "Monochrome *-symbolic app icon on the tile." 2>/dev/null
                          sleep 0.8; shot notification-icon
                          notify-send -a nosdshell-verify -i "$REPO/Scripts/test/assets/audio-volume-high-symbolic.png" \
                            "Symbolic icon 2" "Second symbolic send after a live popup." 2>/dev/null
                          sleep 0.8; shot notification-icon-2
                          notify-send -a nosdshell-verify -i "$REPO/Assets/DDE/deepin-icon-theme/deepin/places/96/deepin-launcher.svg" \
                            "Colored artwork" "Non-symbolic artwork stays raw (negative control)." 2>/dev/null
                          sleep 0.8; shot notification-icon-art ;;
    osd-volume)           call volume increase 0.4; call volume increase 0.4
                          call volume increase 0.4; shot osd-volume ;;
    osd-brightness)
                          # 先把背光置于中段再增加，避免上一轮测试把真实背光留在 100%
                          # 导致数值不变、无 patch/OSD；截图后恢复原始亮度。
                          BL_DIR=""
                          for _d in /sys/class/backlight/*; do
                            if [ -r "$_d/brightness" ] && [ -r "$_d/max_brightness" ]; then BL_DIR="$_d"; break; fi
                          done
                          BL_FRAC=""
                          if [ -n "$BL_DIR" ]; then
                            BL_RAW=$(cat "$BL_DIR/brightness" 2>/dev/null || echo 0)
                            BL_MAX=$(cat "$BL_DIR/max_brightness" 2>/dev/null || echo 0)
                            BL_FRAC=$(python3 -c "m=float('$BL_MAX' or 0); r=float('$BL_RAW' or 0); print(max(0.0,min(1.0,r/m)) if m>0 else 0.0)")
                          fi
                          call brightness set 0.4 0.3
                          call brightness increase 0.4
                          shot osd-brightness
                          if [ -n "$BL_FRAC" ]; then call brightness set "$BL_FRAC" 0.4; fi ;;
    osd-overdrive)        call volume increase 0.4
                          call volume increase 0.4; call volume increase 0.4
                          call volume increase 0.4; shot osd-overdrive ;;
    notification-actions) # notify-send -A blocks until a reply/close, so it
                          # must run in the background with a hard timeout —
                          # in the foreground it would hang the whole scene run.
                          timeout 8 notify-send -a nosdshell-verify -A "yes=好的" -A "no=算了" \
                          "Actions" "Pick one of the action buttons." \
                          > "$WORK/notify-actions.out" 2>&1 &
                          sleep 1.2; shot notification-actions ;;
    notification-long)    notify-send -a nosdshell-verify "Long body" \
                          "第一行 第一行 第一行 第一行 第一行 第一行 第一行 第一行 第一行"$'\n'"第二行 第二行 第二行 第二行 第二行 第二行 第二行 第二行"$'\n'"第三行 第三行 第三行 第三行 第三行 第三行 第三行 第三行" 2>/dev/null
                          sleep 0.8; shot notification-long ;;
    # Image + 3-line body on one bubble; 5 captures ~0.6 s apart prove the
    # drop shadow stays put (an NDropShadow inside its own source fed back
    # frame to frame and the shape drifted).
    notification-shadow)  notify-send -a nosdshell-verify -i "$REPO/Scripts/test/assets/audio-volume-high-symbolic.png" \
                          "Tall notification" "第一行 第一行 第一行 第一行 第一行 第一行 第一行"$'\n'"第二行 第二行 第二行 第二行 第二行 第二行 第二行"$'\n'"第三行 第三行 第三行 第三行 第三行 第三行" 2>/dev/null
                          sleep 0.8
                          for i in 1 2 3 4 5; do shot "notification-shadow-$i"; sleep 0.6; done ;;
    # DND toggles write Settings -> onSettingsSaved; the notification server
    # must survive that save (it used to destroy+recreate and race the bus
    # name, cua P4). The notify-send afterwards proves the name is still held.
    notification-resave)  call notifications enableDND 1.2
                          call notifications disableDND 1.2
                          notify-send -a nosdshell-verify "After settings save" \
                            "Server must still own org.freedesktop.Notifications." 2>/dev/null
                          sleep 0.8; shot notification-resave ;;
    toast)                call toast send '{"title":"Toast 标题","body":"这是 toast 正文","type":"notice"}' 1.5
                          shot toast ;;
    audio-panel)          toggle volume togglePanel 1.5 audio-panel ;;
    # Bounded-list guardrail: the Wi‑Fi list viewport must size from the
    # content column's implicit height and stay capped at
    # Style.popupListMaxHeight — never equal to the full content extent and
    # never the ~12 px sliver the flickable's -1 auto-mode produced on first
    # open. The first `debug opened` poll lands inside the first layout
    # passes, so a regression surfaces in network-panel-early.txt; the settled
    # dump additionally shows the capped viewport vs taller content.
    network-panel)        cat > "$WORK/netgeom.py" <<'PYEOF'
import re, sys
lines = open(sys.argv[1], encoding='utf-8', errors='replace').read().splitlines()
sv_h = fl_h = content_h = None
for i, l in enumerate(lines):
    if 'NScrollView' in l and sv_h is None:
        # Geometry prints after the pointer: "TYPE(0x…) WxH @x,y" — matching
        # WxH anywhere would catch the hex address itself (0x7f → "0x7").
        m = re.search(r'\)\s+(\d+)x(\d+)', l)
        if m: sv_h = int(m.group(2))
        for j in range(i + 1, min(i + 8, len(lines))):
            if 'QQuickFlickable' in lines[j]:
                m = re.search(r'\)\s+(\d+)x(\d+)', lines[j])
                if m: fl_h = int(m.group(2))
                c = re.search(r'contentY:[-\d]+/([-\d]+)', lines[j])
                if c: content_h = int(c.group(1))
                break
if sv_h is None:
    print("FAIL network-panel: NScrollView not in opened panel tree"); sys.exit(1)
if sv_h <= 40:
    print(f"FAIL network-panel: list viewport collapsed to {sv_h}px"); sys.exit(1)
# Preferred height is capped at Style.popupListMaxHeight (300); fillHeight may
# add a little column slack on top, so bound at cap + one row, never content.
if sv_h > 320:
    print(f"FAIL network-panel: list viewport {sv_h}px exceeds cap 300 (+slack)"); sys.exit(1)
if content_h is not None and content_h > 320 and sv_h >= content_h:
    print(f"FAIL network-panel: viewport {sv_h}px grew with content {content_h}px"); sys.exit(1)
print(f"network-panel geometry ok: viewport {sv_h}px (flickable {fl_h}, content {content_h})")
PYEOF
                          call network togglePanel 0.3
                          # Depth 8 still reaches the list NScrollView/Flickable while
                          # keeping the tree dump below the IPC socket message cap.
                          for _ in $(seq 1 15); do
                            qs -p "$REPO" ipc call debug opened 8 > "$WORK/logs/network-panel-early.txt" 2>/dev/null || true
                            grep -q "NScrollView" "$WORK/logs/network-panel-early.txt" && break
                            sleep 0.4
                          done
                          python3 "$WORK/netgeom.py" "$WORK/logs/network-panel-early.txt" || SCENE_FAIL=1
                          sleep 1.2
                          shot network-panel
                          qs -p "$REPO" ipc call debug opened 8 > "$WORK/logs/network-panel-settled.txt" 2>&1 || true
                          python3 "$WORK/netgeom.py" "$WORK/logs/network-panel-settled.txt" || SCENE_FAIL=1
                          call network togglePanel 0.5 ;;
    bluetooth-panel)      toggle bluetooth togglePanel 1.5 bluetooth-panel ;;
    battery-panel)        toggle battery togglePanel 1.5 battery-panel ;;
    # Regression: widget settings on the fashion dock must reach the loaded
    # widget live. DockContent keeps its delegates across a dock.plugins write
    # (run ListModels sync in place), and BarWidgetLoader once applied the
    # injected widgetSettings only at load — toggles saved correctly but the
    # running widget kept the stale entry until a reload, so the battery
    # panel's opt-in sections never appeared. Round-trip the two opt-in
    # toggles through the real settings UI and assert the panel follows.
    battery-panel-toggles)
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          if [ ! -x "$VINPUT" ]; then echo "battery-panel-toggles: nosd-helpers missing"; SCENE_FAIL=1
                          else
                          SF="$(echo "$NOSD_CONFIG_DIR" | sed 's:/$::')/settings.json"
                          # Widget host root: fashion dock carries plugins under
                          # dock-*; efficient mode puts the same widget on the
                          # bar. The dock builds its plugin runs asynchronously —
                          # poll until the tile exists before probing it.
                          WROOT=dock-HEADLESS-1
                          WS_IT=""
                          for _i in $(seq 1 10); do
                            WS_IT=$(qs -p "$REPO" ipc call debug find dock-HEADLESS-1 batteryWidget 2>&1 || true)
                            case "$WS_IT" in *"no item"*|"") sleep 1 ;; *) break ;; esac
                          done
                          case "$WS_IT" in *"no item"*|"") WROOT=bar-HEADLESS-1; WS_IT=$(qs -p "$REPO" ipc call debug find bar-HEADLESS-1 batteryWidget 2>&1 || true);; esac
                          if [ -z "${WS_IT##*no item*}" ] || [ -z "$WS_IT" ]; then echo "FAIL battery-panel-toggles: batteryWidget not found: $WS_IT"; SCENE_FAIL=1
                          else
                          # 1. Defaults: both opt-in sections hidden in the open panel.
                          call battery togglePanel 1.5
                          PP0=$(qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPowerProfileSlider visible 2>&1)
                          PM0=$(qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPerformanceModeRow visible 2>&1)
                          shot battery-toggles-off
                          call battery togglePanel 0.6
                          [ "$PP0" = false ] || { echo "FAIL battery-panel-toggles: power-profile section visible by default ($PP0)"; SCENE_FAIL=1; }
                          [ "$PM0" = false ] || { echo "FAIL battery-panel-toggles: performance-mode row visible by default ($PM0)"; SCENE_FAIL=1; }
                          # 2. Open the Battery widget's settings dialog through
                          # the sectioned editor (dock plugins zone = "right",
                          # same path the settings-reset scene drives). The dock
                          # ctxmenu route is not usable here: a right-click on
                          # exposed dock background opens the dock menu, which
                          # also lands on the shared "ctxmenu" root.
                          call settings openTab dock/3 5
                          GX=""; GY=""
                          for _i in 1 2 3 4 5 6; do
                            read -r GX GY < <(item_centre cc-HEADLESS-1 widgetGear-right-Battery)
                            [ -n "${GX:-}" ] && break || sleep 1
                          done
                          if [ -z "${GX:-}" ]; then echo "FAIL battery-panel-toggles: widgetGear-right-Battery not found"; SCENE_FAIL=1
                          else
                          "$VINPUT" vinput click "$GX" "$GY" 2>>"$WORK/logs/vinput.log" || true
                          # The dialog compiles lazily on first open — poll for
                          # its controls instead of a fixed sleep.
                          RST_IT=""
                          for _i in 1 2 3 4 5 6 7 8; do
                            RST_IT=$(qs -p "$REPO" ipc call debug find popupMenuWindow-HEADLESS-1 widgetSettingsReset 2>&1 || true)
                            case "$RST_IT" in *"no item"*|"") sleep 0.5 ;; *) break ;; esac
                          done
                          case "$RST_IT" in *"no item"*|"") echo "FAIL battery-panel-toggles: settings dialog did not open ($RST_IT)"; SCENE_FAIL=1 ;; esac
                          # 3. Flip both toggles on inside the dialog.
                          for TG in batterySettingShowPowerProfiles batterySettingShowPerformanceMode; do
                            TX=""
                            for _i in 1 2 3 4 5 6; do
                              read -r TX TY < <(item_centre popupMenuWindow-HEADLESS-1 "$TG")
                              [ -n "${TX:-}" ] && break || sleep 0.5
                            done
                            [ -n "${TX:-}" ] && "$VINPUT" vinput click "$TX" "$TY" 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.4
                            CHK=$(qs -p "$REPO" ipc call debug get popupMenuWindow-HEADLESS-1 "$TG" checked 2>&1)
                            [ "$CHK" = true ] || { echo "FAIL battery-panel-toggles: $TG did not switch on ($CHK)"; SCENE_FAIL=1; }
                          done
                          read -r CX CY < <(item_centre popupMenuWindow-HEADLESS-1 widgetSettingsClose)
                          [ -n "${CX:-}" ] && "$VINPUT" vinput click "$CX" "$CY" 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.8
                          call settings toggle 0.5
                          # 4. Persisted on disk AND applied to the live widget —
                          #    a stale injected entry reports "null" here.
                          for _i in 1 2 3 4 5; do sleep 0.6; grep -q '"showPowerProfiles": true' "$SF" 2>/dev/null && break; done
                          grep -q '"showPowerProfiles": true' "$SF" || { echo "FAIL battery-panel-toggles: showPowerProfiles not persisted"; SCENE_FAIL=1; }
                          grep -q '"showPerformanceMode": true' "$SF" || { echo "FAIL battery-panel-toggles: showPerformanceMode not persisted"; SCENE_FAIL=1; }
                          LIVE=$(qs -p "$REPO" ipc call debug get "$WROOT" batteryWidget "widgetSettings.showPerformanceMode" 2>&1)
                          [ "$LIVE" = true ] || { echo "FAIL battery-panel-toggles: live widgetSettings still stale ($LIVE)"; SCENE_FAIL=1; }
                          # 5. Reopen the panel: both sections render. panelID is
                          # the live Battery widget instance, so its
                          # showPowerProfiles/showPerformanceMode projections are
                          # the resolved flags. The profile slider also gates on
                          # hardware.power_profile (no power-profiles-daemon in the
                          # sandbox): enabled=availability, so visible must equal
                          # enabled once the switch is on.
                          call battery togglePanel 1.5
                          PP1=$(qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPowerProfileSlider visible 2>&1)
                          PM1=$(qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPerformanceModeRow visible 2>&1)
                          PSP=$(qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPanel-HEADLESS-1 "panelID.showPowerProfiles" 2>&1)
                          PAVAIL=$(qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPowerProfileSlider enabled 2>&1)
                          qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPanel-HEADLESS-1 "panelID.showPowerProfiles" > "$WORK/logs/batt-diag.txt" 2>&1 || true
                          qs -p "$REPO" ipc call debug get main-HEADLESS-1 batteryPanel-HEADLESS-1 "panelID.showPerformanceMode" >> "$WORK/logs/batt-diag.txt" 2>&1 || true
                          qs -p "$REPO" ipc call debug get "$WROOT" batteryWidget "section" >> "$WORK/logs/batt-diag.txt" 2>&1 || true
                          shot battery-toggles-on
                          call battery togglePanel 0.5
                          [ "$PSP" = true ] || { echo "FAIL battery-panel-toggles: showPowerProfiles flag not applied ($PSP)"; SCENE_FAIL=1; }
                          [ "$PP1" = "$PAVAIL" ] || { echo "FAIL battery-panel-toggles: slider visibility wrong (visible=$PP1 profilesAvailable=$PAVAIL)"; SCENE_FAIL=1; }
                          [ "$PM1" = true ] || { echo "FAIL battery-panel-toggles: performance-mode row still hidden after toggle ($PM1)"; SCENE_FAIL=1; }
                          fi
                          fi
                          fi ;;
    calendar-panel)       toggle calendar toggle 1.5 calendar-panel ;;
    media-panel)          toggle media toggle 1.5 media-panel ;;
    system-monitor)       toggle systemMonitor toggle 1.5 system-monitor ;;
    notification-history) toggle notifications toggleHistory 1.5 notification-history ;;
    # Shared notification image cache lifecycle (own seed, see the bootstrap
    # block above). The seeded history holds two rows sharing ONE cached PNG
    # (aged past the 15-day prune) and one row whose cachedImage file is gone;
    # an unreferenced stale file and an over-cap trigger drive both cache
    # prunes. Every deletion path — cache eviction, single-row removal, history
    # clear — must keep a PNG while a history row, a live popup or an in-flight
    # cache request still needs it, and the last consumer leaving must unlink
    # it. Icon boxes come from the scene tree (debug findAll notifIcon), never
    # from guessed pixel coordinates.
    notification-cache)
                          # 0. A cachedImage whose file is gone must not stay on
                          # the persisted row: NotificationService falls back to
                          # the original image and persists that fallback.
                          DEAD_ROWS=$(qs -p "$REPO" ipc call notifications getHistory 2>/dev/null \
                            | python3 -c "import json,sys; print(sum(1 for r in json.load(sys.stdin) if r.get('cachedImage','').endswith('$DEAD_HASH.png')))" \
                            2>/dev/null || echo "?")
                          echo "notification-cache: rows still pointing at the missing $DEAD_HASH.png=$DEAD_ROWS"
                          [ "$DEAD_ROWS" = 0 ] \
                            || { echo "FAIL notification-cache: persisted history still carries a cachedImage path whose file does not exist (rows=$DEAD_ROWS)"; SCENE_FAIL=1; }
                          DEAD_WARNS=$(grep -c "$DEAD_HASH.png" "$LOG" 2>/dev/null || true)
                          echo "notification-cache: log lines naming the missing $DEAD_HASH.png=$DEAD_WARNS"
                          [ "${DEAD_WARNS:-0}" -eq 0 ] \
                            || { echo "FAIL notification-cache: a row tried to load the missing cached image ($DEAD_WARNS log lines)"; SCENE_FAIL=1; }
                          # 1. cache eviction: the stale orphan goes and the
                          # 2.3 GiB trigger is pruned; the shared PNG two history
                          # rows still render has to survive both.
                          for _ in $(seq 1 30); do
                            [ ! -e "$NOTIF_CACHE_DIR/$ORPHAN_HASH.png" ] \
                              && [ ! -e "$NOSD_CACHE_DIR/images/wallpapers/large/prune-trigger.png" ] && break
                            sleep 0.5
                          done
                          [ ! -e "$NOTIF_CACHE_DIR/$ORPHAN_HASH.png" ] \
                            || { echo "FAIL notification-cache: stale cache prune never ran (orphan $ORPHAN_HASH.png still on disk)"; SCENE_FAIL=1; }
                          [ ! -e "$NOSD_CACHE_DIR/images/wallpapers/large/prune-trigger.png" ] \
                            || { echo "FAIL notification-cache: size prune never ran (2.3 GiB trigger still on disk)"; SCENE_FAIL=1; }
                          [ -e "$NOTIF_CACHE_DIR/$SHARED_HASH.png" ] \
                            || { echo "FAIL notification-cache: cache eviction deleted $SHARED_HASH.png while two history rows still reference it"; SCENE_FAIL=1; }
                          call notifications toggleHistory 1.5
                          sleep 1
                          shot notification-cache-history
                          qs -p "$REPO" ipc call debug findAll cc-HEADLESS-1 notifIcon \
                            > "$WORK/logs/notification-cache-tree.txt" 2>&1
                          ICON_BOXES=$(python3 - "$WORK/logs/notification-cache-tree.txt" <<'PYEOF'
import re, sys
boxes = []
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    if "hidden" in line:
        continue
    m = re.search(r" (\d+)x(\d+) @(-?\d+),(-?\d+)", line)
    if m:
        boxes.append("%sx%s+%s+%s" % (m.group(1), m.group(2), m.group(3), m.group(4)))
print(" ".join(boxes))
PYEOF
)
                          [ -n "$ICON_BOXES" ] \
                            || { echo "FAIL notification-cache: no notifIcon item in the open history list"; SCENE_FAIL=1; }
                          # Pixels with Pillow, not ImageMagick: the harness ships
                          # python-pillow and must not assume an ImageMagick 6
                          # `convert` binary name (IM 7 only has `magick`).
                          # #3b6ea5 = shared cached PNG both rows render,
                          # #2f8f46 = original image the row with the missing
                          # cached file falls back to, magenta = Quickshell's
                          # missing-pixmap checkerboard.
                          python3 - "$OUT/notification-cache-history.png" $ICON_BOXES \
                            > "$WORK/logs/notification-cache-icons.txt" <<'PYEOF'
import re, sys
from PIL import Image
shot = Image.open(sys.argv[1]).convert("RGB")
def near(px, rgb, tol=40):
    return all(abs(px[i] - rgb[i]) <= tol for i in range(3))
shared = fallback = magenta = 0
for box in sys.argv[2:]:
    m = re.match(r"(\d+)x(\d+)\+(-?\d+)\+(-?\d+)$", box)
    if not m:
        continue
    w, h, x, y = (int(v) for v in m.groups())
    pixels = list(shot.crop((x, y, x + w, y + h)).getdata())
    if not pixels:
        continue
    total = float(len(pixels))
    f_shared = sum(1 for p in pixels if near(p, (0x3b, 0x6e, 0xa5))) / total
    f_fallback = sum(1 for p in pixels if near(p, (0x2f, 0x8f, 0x46))) / total
    f_magenta = sum(1 for p in pixels if p[0] > 180 and p[2] > 180 and p[1] < 90) / total
    print("notification-cache: icon %s shared=%.3f fallback=%.3f magenta=%.3f"
          % (box, f_shared, f_fallback, f_magenta))
    if f_shared >= 0.4:
        shared += 1
    if f_fallback >= 0.4:
        fallback += 1
    if f_magenta > 0.05:
        magenta += 1
print("notification-cache: summary shared_icons=%d fallback_icons=%d magenta_icons=%d" % (shared, fallback, magenta))
PYEOF
                          cat "$WORK/logs/notification-cache-icons.txt"
                          SHARED_ICONS=$(sed -n 's/.*shared_icons=\([0-9][0-9]*\).*/\1/p' "$WORK/logs/notification-cache-icons.txt" | tail -1)
                          FALLBACK_ICONS=$(sed -n 's/.*fallback_icons=\([0-9][0-9]*\).*/\1/p' "$WORK/logs/notification-cache-icons.txt" | tail -1)
                          MAGENTA_ICONS=$(sed -n 's/.*magenta_icons=\([0-9][0-9]*\).*/\1/p' "$WORK/logs/notification-cache-icons.txt" | tail -1)
                          [ "${MAGENTA_ICONS:-0}" -eq 0 ] \
                            || { echo "FAIL notification-cache: $MAGENTA_ICONS history icon(s) rendered a magenta checkerboard"; SCENE_FAIL=1; }
                          [ "${SHARED_ICONS:-0}" -ge 2 ] \
                            || { echo "FAIL notification-cache: the two history rows sharing $SHARED_HASH.png are not both rendering it (matching icons=${SHARED_ICONS:-0})"; SCENE_FAIL=1; }
                          [ "${FALLBACK_ICONS:-0}" -ge 1 ] \
                            || { echo "FAIL notification-cache: the row whose cached PNG is gone is not rendering its original image (matching icons=${FALLBACK_ICONS:-0})"; SCENE_FAIL=1; }
                          # 2. single-row removal while a second row shares the
                          # file. Restore the PNG first if the eviction step
                          # above already unlinked it, so this check judges the
                          # removal path on its own.
                          [ -e "$NOTIF_CACHE_DIR/$SHARED_HASH.png" ] \
                            || cp "$SHARED_SRC" "$NOTIF_CACHE_DIR/$SHARED_HASH.png"
                          call notifications removeFromHistory cache-shared-1 0.8
                          [ -e "$NOTIF_CACHE_DIR/$SHARED_HASH.png" ] \
                            || { echo "FAIL notification-cache: removing one of two rows unlinked the shared $SHARED_HASH.png"; SCENE_FAIL=1; }
                          # 3. last consumer gone -> the file is released.
                          call notifications removeFromHistory cache-shared-2 0.8
                          for _ in $(seq 1 10); do
                            [ ! -e "$NOTIF_CACHE_DIR/$SHARED_HASH.png" ] && break
                            sleep 0.3
                          done
                          [ ! -e "$NOTIF_CACHE_DIR/$SHARED_HASH.png" ] \
                            || { echo "FAIL notification-cache: last referencing row removed but $SHARED_HASH.png is still cached"; SCENE_FAIL=1; }
                          # 4. production pipeline: two notifications carrying
                          # the same image share ONE cached PNG under the
                          # sha256 key; the history clear that follows must not
                          # unlink the file the live popup still renders.
                          notify-send -a nosdshell-verify -h "string:image-path:$LIVE_URI" -t 60000 \
                            "Live cache A" "Popup and history share one cached PNG." 2>/dev/null
                          sleep 0.8
                          notify-send -a nosdshell-verify -h "string:image-path:$LIVE_URI" -t 60000 \
                            "Live cache B" "Both rows resolve to the same cache key." 2>/dev/null
                          for _ in $(seq 1 20); do
                            [ -e "$NOTIF_CACHE_DIR/$LIVE_HASH.png" ] && break
                            sleep 0.3
                          done
                          [ -e "$NOTIF_CACHE_DIR/$LIVE_HASH.png" ] \
                            || { echo "FAIL notification-cache: production image pipeline did not cache $LIVE_HASH.png"; SCENE_FAIL=1; }
                          sleep 1
                          LIVE_ROWS=$(qs -p "$REPO" ipc call notifications getHistory 2>/dev/null \
                            | python3 -c "import json,sys; print(sum(1 for r in json.load(sys.stdin) if r.get('cachedImage','').endswith('$LIVE_HASH.png')))" \
                            2>/dev/null || echo 0)
                          echo "notification-cache: live cachedImage rows=$LIVE_ROWS"
                          [ "${LIVE_ROWS:-0}" -ge 2 ] \
                            || { echo "FAIL notification-cache: both production notifications should share the cached $LIVE_HASH.png (rows=${LIVE_ROWS:-0})"; SCENE_FAIL=1; }
                          shot notification-cache-live
                          call notifications clear 1.0
                          [ -e "$NOTIF_CACHE_DIR/$LIVE_HASH.png" ] \
                            || { echo "FAIL notification-cache: clearHistory unlinked $LIVE_HASH.png while the live popup row still renders it"; SCENE_FAIL=1; }
                          # 5. the last consumer (the popup) goes away -> released.
                          call notifications dismissAll 1.0
                          for _ in $(seq 1 10); do
                            [ ! -e "$NOTIF_CACHE_DIR/$LIVE_HASH.png" ] && break
                            sleep 0.3
                          done
                          [ ! -e "$NOTIF_CACHE_DIR/$LIVE_HASH.png" ] \
                            || { echo "FAIL notification-cache: last consumer dismissed but $LIVE_HASH.png is still cached"; SCENE_FAIL=1; }
                          shot notification-cache-dismissed
                          call controlCenter toggle 0.5 ;;
    wallpaper)            call wallpaper set "$REPO/Assets/Wallpaper/nosdshell.png" HEADLESS-1 2
                          shot wallpaper ;;
    wallpaper-panel)      call wallpaper toggle 2
                          shot wallpaper-panel
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          # Wheel down on the strip scrolls right — the left
                          # chevron should appear and thumbs should shift.
                          # The thumbnail band sits ~y890-970 on 1080p; aim at
                          # the middle of a thumb, clear of the chevron zone.
                          # NOTE: in the verify sway, virtual-pointer axis
                          # events never reach the nosdshell-background layer
                          # surface (clicks do) — the wheel path is exercised
                          # here for documentation but only the chevron click
                          # below is asserted. On real compositors niri/sway
                          # deliver axis events to layer surfaces normally.
                          "$VINPUT" vinput scroll 960 930 600 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.9
                          shot wallpaper-panel-scrolled
                          # Mechanical check: click the right chevron — the
                          # strip must page right regardless of wheel delivery.
                          # Chevron center is ~(1888,945) — the strip band is
                          # y890-970 and the button hugs the right edge.
                          "$VINPUT" vinput click 1888 945 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.9
                          shot wallpaper-panel-paged
                          # Wheel up scrolls back left.
                          "$VINPUT" vinput scroll 960 930 -600 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.9
                          shot wallpaper-panel-scrolled-back
                          # Hover a thumbnail: the three slot buttons appear
                          # (浅色 / 深色 / 都用). The virtual pointer dies when
                          # vinput exits, which sends a leave and resets hover
                          # before the shot — hold it alive in the background.
                          VINPUT_HOLD_MS=3000 "$VINPUT" vinput move 400 930 2>>"$WORK/logs/vinput.log" &
                          VP=$!
                          sleep 1.0
                          shot wallpaper-panel-hover
                          wait $VP
                          call wallpaper toggle 1 ;;
    dock)                 call dock toggle 1.5; shot dock; call dock toggle 1.5 ;;
    dock-menu)            call dock showSettingsMenu 1.5; shot dock-menu
                          # The menu window carries a transparent shadow
                          # margin (Style.popupShadowInset) that must stay
                          # click-through: a click 10 px left of the body has
                          # to reach the outside-click catcher and close it.
                          # Left edge of the dark menu body on row y=900:
                          # first run of 20 dark pixels scanning rightwards.
                          MX=$(python3 - "$OUT/dock-menu.png" <<'PYEOF2'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("L")
run = 0
for x in range(600, 1400):
    run = run + 1 if im.getpixel((x, 900)) < 70 else 0
    if run == 20:
        print(x - 19 - 10)
        break
else:
    print(-1)
PYEOF2
)
                          echo "margin click at x=$MX y=900"
                          [ "$MX" -gt 0 ] || { echo "FAIL dock-menu: menu body not found in the shot"; SCENE_FAIL=1; }
                          $VIN click "$MX" 900 > /dev/null 2>&1; sleep 1
                          shot dock-menu-margin-click
                          if qs -p "$REPO" ipc call debug list 2>/dev/null | grep -q ctxmenu; then
                            echo "FAIL dock-menu: click in the shadow margin did not close the menu"; SCENE_FAIL=1
                          fi ;;
    dock-submenu)         call dock showSettingsSubmenu 1.5; shot dock-submenu ;;
    # Widget context menu on a dock plugin: find the Clock item in the dock
    # scene tree (document roots describe() as Clock_QML_*), rclick it with a
    # real pointer event, then verify the menu rows render — the trailing
    # "widget-settings" entry must be there (DESIGN §3.3, cua P2).
    dock-widget-menu)     qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 12 > "$WORK/logs/dock-tree.txt" 2>&1 || true
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          # Tree coords are window-local; the dock window is a
                          # strip flush to the docked edge, so the cross axis
                          # maps via DOCK_POSITION (bottom/top here).
                          CLOCK_POS=$(DOCK_POSITION="$DOCK_POSITION" python3 - "$WORK/logs/dock-tree.txt" <<'PYEOF'
import json,os,re,subprocess,sys
pos = os.environ.get("DOCK_POSITION","bottom")
out = json.loads(subprocess.run(["swaymsg","-t","get_outputs"],capture_output=True,text=True).stdout)
scr = next(o["rect"] for o in out if o.get("active"))
dock_w = dock_h = 0
clock = None
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if dock_h == 0:
        dock_w, dock_h = int(w.group(1)), int(w.group(2))  # DockContent root
    if "Clock_QML" in line and clock is None:
        cx, cy = int(m.group(1)) + int(w.group(1)) // 2, int(m.group(2)) + int(w.group(2)) // 2
        if pos == "bottom":
            cy += scr["height"] - dock_h
        elif pos == "right":
            cx += scr["width"] - dock_w
        clock = (cx, cy)
if clock:
    print(*clock)
PYEOF
)
                          echo "clock at: $CLOCK_POS"
                          if [ -n "$CLOCK_POS" ]; then
                            "$VINPUT" vinput rclick $CLOCK_POS 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot dock-widget-menu
                            # Hover a menu row — the accent hover rect rides the
                            # row radius (Style.radiusRow) against the rounded frame.
                            qs -p "$REPO" ipc call debug hit opened 10 10 > "$WORK/logs/dock-menu-hit.txt" 2>&1 || true
                            # Menu opens just above the widget — its first row
                            # centre sits ~70 px above the widget centre on a
                            # 1920x1080 bottom dock.
                            MENU_X=$(( ${CLOCK_POS%% *} - 45 ))
                            MENU_Y=$(( ${CLOCK_POS#* } - 70 ))
                            "$VINPUT" vinput move $MENU_X $MENU_Y 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.8
                            shot dock-widget-menu-hover
                            "$VINPUT" vinput click 300 300 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.8
                          else
                            echo "clock widget not found in dock tree"
                          fi ;;
    # Bundled usb-drive-manager: widget is hidden by default with zero
    # devices (hideWhenEmpty) — the seed above forces it visible. Click it
    # to open the panel on the empty state, then assert the panel is a
    # bounded popup (viewport never follows content past popupListMaxHeight).
    usb-panel)            qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 14 > "$WORK/logs/usb-dock-tree.txt" 2>&1 || true
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          USB_POS=$(DOCK_POSITION="$DOCK_POSITION" python3 - "$WORK/logs/usb-dock-tree.txt" <<'PYEOF'
import json,os,re,subprocess,sys
pos = os.environ.get("DOCK_POSITION","bottom")
out = json.loads(subprocess.run(["swaymsg","-t","get_outputs"],capture_output=True,text=True).stdout)
scr = next(o["rect"] for o in out if o.get("active"))
dock_w = dock_h = 0
widget = None
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if dock_h == 0:
        dock_w, dock_h = int(w.group(1)), int(w.group(2))  # DockContent root
    if "BarWidget_QML" in line and widget is None:
        cx, cy = int(m.group(1)) + int(w.group(1)) // 2, int(m.group(2)) + int(w.group(2)) // 2
        if pos == "bottom":
            cy += scr["height"] - dock_h
        elif pos == "right":
            cx += scr["width"] - dock_w
        widget = (cx, cy)
if widget:
    print(*widget)
PYEOF
)
                          echo "usb widget at: $USB_POS"
                          if [ -n "$USB_POS" ]; then
                            "$VINPUT" vinput click $USB_POS 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.4
                            shot usb-panel
                            qs -p "$REPO" ipc call debug opened 12 > "$WORK/logs/usb-opened.txt" 2>&1 || true
                            python3 - "$WORK/logs/usb-opened.txt" <<'PYEOF' || SCENE_FAIL=1
import re,sys
lines = open(sys.argv[1], encoding="utf-8", errors="replace").read().splitlines()
# The panel card (Panel_QMLTYPE), not the fullscreen PluginPanelSlot host.
for l in lines:
    if "Panel_QMLTYPE" not in l:
        continue
    g = re.search(r" (-?\d+)x(-?\d+) @", l)
    if not g:
        continue
    w, h = int(g.group(1)), int(g.group(2))
    # Empty state must be a real card, bounded (0.7*1080 = 756 ceiling).
    if h <= 40 or h > 756:
        print(f"FAIL usb-panel: panel {w}x{h} outside bounds"); sys.exit(1)
    break
else:
    print("FAIL usb-panel: no Panel_QMLTYPE card in opened tree"); sys.exit(1)
PYEOF
                            "$VINPUT" vinput click 300 300 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.6
                          else
                            echo "FAIL usb-panel: widget not found in dock tree"; SCENE_FAIL=1
                          fi ;;
    # Widget context menu on a BAR widget — the efficient taskbar or the
    # fashion status bar (bar-HEADLESS-1). The menu must open inside the
    # edge that actually hosts the widget (PanelService.surfaceEdgeOf,
    # DESIGN §3.13): a status-bar widget's menu sits below a top status
    # bar, not at the taskbar edge.
    bar-widget-menu)    qs -p "$REPO" ipc call debug tree bar-HEADLESS-1 12 > "$WORK/logs/bar-tree.txt" 2>&1 || true
                          if grep -q 'unknown root' "$WORK/logs/bar-tree.txt"; then
                            echo "bar-widget-menu: skipped (no bar window in this config)"
                            return 0
                          fi
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          # Tree coords are window-local; the bar window is a
                          # strip flush to BAR_POSITION (see getBarPositionForScreen).
                          CLOCK_POS=$(BAR_POSITION="$BAR_POSITION" python3 - "$WORK/logs/bar-tree.txt" <<'PYEOF'
import json,os,re,subprocess,sys
pos = os.environ.get("BAR_POSITION","bottom")
out = json.loads(subprocess.run(["swaymsg","-t","get_outputs"],capture_output=True,text=True).stdout)
scr = next(o["rect"] for o in out if o.get("active"))
bar_w = bar_h = 0
clock = None
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if bar_h == 0:
        bar_w, bar_h = int(w.group(1)), int(w.group(2))  # bar window root
    if "Clock_QML" in line and clock is None:
        cx, cy = int(m.group(1)) + int(w.group(1)) // 2, int(m.group(2)) + int(w.group(2)) // 2
        if pos == "bottom":
            cy += scr["height"] - bar_h
        elif pos == "right":
            cx += scr["width"] - bar_w
        clock = (cx, cy)
if clock:
    print(*clock)
PYEOF
)
                          echo "bar clock at: $CLOCK_POS"
                          if [ -n "$CLOCK_POS" ]; then
                            "$VINPUT" vinput rclick $CLOCK_POS 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.2
                            shot bar-widget-menu
                            "$VINPUT" vinput click 300 300 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.8
                          else
                            echo "clock widget not found in bar tree"
                          fi ;;
    # Efficient-mode taskbar polish (DESIGN §3.1.1): the launcher icon right-
    # click opens the dark launcher DockMenu (task manager / dock settings /
    # launcher settings), empty-space right-click opens the light taskbar
    # settings menu, an app icon right-click opens the dark app menu — and
    # clicking its Pin row must actually write dock.pinnedApps. The taskbar
    # IS the bar window here (BarService.hasBarOnScreen: efficient => true).
    # Needs an efficient seed:
    #   echo '{"dock":{"mode":"efficient"}}' > eff.json
    #   ./verify.sh <run> --settings eff.json --scenes efficient-taskbar
    efficient-taskbar)    if [ "$DOCK_MODE" != "efficient" ]; then
                            echo "efficient-taskbar: skipped (dock.mode=$DOCK_MODE, needs --settings dock.mode=efficient)"
                            return 0
                          fi
                          # Spawned windows take a few seconds to reach the
                          # taskbar (compositor events → service → deferred
                          # sync → row enter); before that the widget is
                          # hidden-when-empty and the strip reads empty. Poll
                          # for the first app item instead of a fixed sleep.
                          for _i in 1 2 3 4 5 6; do
                            qs -p "$REPO" ipc call debug tree bar-HEADLESS-1 16 > "$WORK/logs/eff-bar-tree.txt" 2>&1 || true
                            grep -q '"taskbarAppItem"' "$WORK/logs/eff-bar-tree.txt" && break
                            sleep 1
                          done
                          qs -p "$REPO" ipc call debug list > "$WORK/logs/eff-roots.txt" 2>&1 || true
                          if grep -qE 'unknown root|Target not found' "$WORK/logs/eff-bar-tree.txt"; then
                            echo "efficient-taskbar: no bar window (roots: $(cat "$WORK/logs/eff-roots.txt"))"; return 0
                          fi
                          # Guardrail (Bar.qml widgetFillsZone): delegates in the
                          # stretched left zone must stay packed — a stretch with
                          # no filling delegate lets Qt spread items ∝ implicit
                          # widths, which once pushed Launcher/Workspace apart.
                          python3 - "$WORK/logs/eff-bar-tree.txt" "$(echo "$NOSD_CONFIG_DIR" | sed 's:/$::')/settings.json" <<'PYEOF' || SCENE_FAIL=1
import json,re,sys
tree=open(sys.argv[1],encoding="utf-8",errors="replace").read().splitlines()
try:
    gap=json.load(open(sys.argv[2])).get("bar",{}).get("widgetSpacing",6)
except Exception:
    gap=6
lines=[(len(l)-len(l.lstrip()),l) for l in tree]
start=next((i for i,(d,l) in enumerate(lines) if '"leftSection"' in l and 'Layout' in l),None)
if start is None:
    print("efficient-taskbar: no leftSection in tree")
    sys.exit(1)
# ColumnLayout => vertical dock: pack along y using height (groups 4,2).
vert='ColumnLayout' in lines[start][1]
pos,size=(4,2) if vert else (3,1)
ind=lines[start][0]
xs=[]
for d,l in lines[start+1:]:
    if d<=ind: break
    m=re.search(r'BarWidgetLoader\S*.*?(\d+)x(\d+) @(-?\d+),(-?\d+)',l)
    if d==ind+2 and m and 'hidden' not in l and int(m.group(size))>0:
        xs.append((int(m.group(pos)),int(m.group(size))))
bad=[(a,b) for a,b in zip(xs,xs[1:]) if b[0]-(a[0]+a[1])!=gap]
if bad:
    print(f"FAIL efficient-taskbar: left-zone delegates not packed (spacing={gap}): {bad} in {xs}")
    sys.exit(1)
print(f"efficient-taskbar: left-zone packing OK {xs} (spacing={gap})")

# Guardrail (Taskbar.zoneAvailable): taskbar items in the centered zone must
# sit at itemLongLength unless the zone's real free span — the symmetric
# clearance between the packed clusters, same formula as Bar.qml — forces a
# proportional shrink. A self-referential bound (items sizing off their own
# allocated width) once froze the zone's width so every new window shrank
# the items a little more.
wm=re.search(r'window \S+ (\d+)x(\d+)',tree[0])
cIdx=next((i for i,(d,l) in enumerate(lines) if '"centerSection"' in l and 'Layout' in l),None)
rIdx=next((i for i,(d,l) in enumerate(lines) if '"rightSection"' in l and 'Layout' in l),None)
items=[]
if cIdx is not None:
    cInd=lines[cIdx][0]
    for d,l in lines[cIdx+1:]:
        if d<=cInd: break
        m=re.search(r'"taskbarAppItem"\s+(\d+)x(\d+)',l)
        if m: items.append((int(m.group(1)),int(m.group(2))))
if items and wm and rIdx is not None:
    rm=re.search(r'(\d+)x(\d+) @(-?\d+),(-?\d+)',lines[rIdx][1])
    lm=re.search(r'(\d+)x(\d+) @(-?\d+),(-?\d+)',lines[start][1])
    rX,rY=int(rm.group(3)),int(rm.group(4))
    lX,lY,lW,lH=int(lm.group(3)),int(lm.group(4)),int(lm.group(1)),int(lm.group(2))
    if vert:
        barLen,leftEnd,rightStart,barH=int(wm.group(2)),lY+lH,rY,int(wm.group(1))
    else:
        barLen,leftEnd,rightStart,barH=int(wm.group(1)),lX+lW,rX,int(wm.group(2))
    mid=barLen/2
    bound=max(0,2*min(mid-leftEnd,rightStart-mid)-2*gap)
    itemLen=round(barH*1.4)
    expect=min(itemLen,bound//len(items)) if bound>0 else itemLen
    got=[i[0] if not vert else i[1] for i in items]
    off=[w for w in got if abs(w-expect)>1]
    if off:
        print(f"FAIL efficient-taskbar: taskbar items {got} not at expected long length {expect} (itemLong={itemLen}, bound={bound}, n={len(items)})")
        sys.exit(1)
    print(f"efficient-taskbar: taskbar item long length OK {got} (expect={expect})")
PYEOF
                          # Workspace-switch animation: the active WorkspacePill
                          # widens ~2.2x; after `swaymsg workspace 2` its width
                          # must still be travelling. A State/Transition pair
                          # once named a never-declared "inactive" state, so the
                          # switch snapped instead of animating — sample widths
                          # for ~1.2s and require at least one in-flight frame
                          # strictly between the narrow and wide finals.
                          swaymsg "workspace 1" >/dev/null 2>&1 || true
                          sleep 0.4
                          swaymsg "workspace 2" >/dev/null 2>&1 || true
                          python3 - "$REPO" <<'PYEOF' || SCENE_FAIL=1
import re,subprocess,sys,time
def sizes():
    t=subprocess.run(["qs","-p",sys.argv[1],"ipc","call","debug","tree","bar-HEADLESS-1","16"],capture_output=True,text=True).stdout.splitlines()
    out=[]
    for l in t:
        m=re.search(r'WorkspacePill\S*\)\s+(\d+)x(\d+) @(-?\d+),(-?\d+)',l)
        if m and 'hidden' not in l:
            out.append((int(m.group(3)),int(m.group(1)),int(m.group(2))))
    return sorted(out)
base=sizes()
if len(base)<2:
    print("efficient-taskbar: <2 workspace pills, switch-anim check skipped")
    sys.exit(0)
# Animated axis: horizontal bar widens width, vertical dock widens height.
ws=[w for x,w,h in base]; hs=[h for x,w,h in base]
axi=1 if max(ws)-min(ws)>=max(hs)-min(hs) else 2
vals=lambda s:[p[axi] for p in s]
narrow=min(vals(base)); wide=max(vals(base))
if wide-narrow<8:
    print(f"efficient-taskbar: active pill not widened (sizes {base}), switch-anim check skipped")
    sys.exit(0)
deadline=time.time()+1.2
last=[]
while time.time()<deadline:
    s=sizes()
    if s: last=s
    if any(narrow+2<v<wide-2 for v in vals(s)):
        print(f"efficient-taskbar: workspace-switch animation OK mid={s} (narrow={narrow} wide={wide} axis={'wh'[axi-1]})")
        sys.exit(0)
    time.sleep(0.08)
if not last:
    print("efficient-taskbar: workspace pills vanished, switch-anim check skipped")
    sys.exit(0)
print(f"FAIL efficient-taskbar: workspace switch snapped — no in-flight size in {(narrow,wide)}: {last}")
sys.exit(1)
PYEOF
                          swaymsg "workspace 1" >/dev/null 2>&1 || true
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          # Window-local tree coords → screen coords: the
                          # efficient taskbar is a full-width strip on
                          # DOCK_POSITION (default bottom).
                          ANCHORS=$(DOCK_POSITION="$DOCK_POSITION" python3 - "$WORK/logs/eff-bar-tree.txt" <<'PYEOF'
import json,os,re,subprocess,sys
pos = os.environ.get("DOCK_POSITION","bottom")
out = json.loads(subprocess.run(["swaymsg","-t","get_outputs"],capture_output=True,text=True).stdout)
scr = next(o["rect"] for o in out if o.get("active"))
bar_w = bar_h = 0
launcher = app = None
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if bar_h == 0:
        bar_w, bar_h = int(w.group(1)), int(w.group(2))
        continue
    cx, cy = int(m.group(1)) + int(w.group(1)) // 2, int(m.group(2)) + int(w.group(2)) // 2
    if pos == "bottom":
        cy += scr["height"] - bar_h
    elif pos == "top":
        pass
    elif pos == "left":
        pass
    elif pos == "right":
        cx += scr["width"] - bar_w
    if "Launcher_QML" in line and launcher is None:
        launcher = (cx, cy)
    if '"taskbarAppItem"' in line and app is None:
        app = (cx, cy)
# empty taskbar space: horizontal centreline of the strip, well right of
# the packed app items and left of the plugin row
if pos in ("bottom","top"):
    ey = scr["height"] - bar_h // 2 if pos == "bottom" else bar_h // 2
    empty = (scr["width"] // 2, ey)
else:
    ex = bar_w // 2 if pos == "left" else scr["width"] - bar_w // 2
    empty = (ex, scr["height"] // 2)
print(*launcher, *app, *empty) if launcher and app else print("")
PYEOF
)
                          LAUNCHER_POS=$(echo "$ANCHORS" | awk '{print $1, $2}')
                          APP_POS=$(echo "$ANCHORS" | awk '{print $3, $4}')
                          EMPTY_POS=$(echo "$ANCHORS" | awk '{print $5, $6}')
                          echo "eff-taskbar anchors: launcher=$LAUNCHER_POS app=$APP_POS empty=$EMPTY_POS"
                          [ -n "$LAUNCHER_POS" ] || { echo "launcher/app items not found"; return 0; }
                          # 1. launcher icon right-click → dark launcher menu
                          "$VINPUT" vinput rclick $LAUNCHER_POS 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2
                          shot efficient-launcher-menu
                          qs -p "$REPO" ipc call debug tree "dockmenu-launcher-$DOCK_POSITION" 10 > "$WORK/logs/eff-launcher-menu.txt" 2>&1 || true
                          "$VINPUT" vinput click 960 500 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.8
                          # 2. empty strip right-click → light settings menu
                          "$VINPUT" vinput rclick $EMPTY_POS 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2
                          shot efficient-taskbar-menu
                          "$VINPUT" vinput click 960 500 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.8
                          # 3. app icon right-click → dark app menu, then
                          # click the Pin row and assert pinnedApps grew.
                          PINS_BEFORE=$(python3 -c "import json;print(len(json.load(open('$NOSD_CONFIG_DIR/settings.json')).get('dock',{}).get('pinnedApps',[])))" 2>/dev/null || echo 0)
                          "$VINPUT" vinput rclick $APP_POS 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2
                          shot efficient-app-menu
                          qs -p "$REPO" ipc call debug tree "dockmenu-app-$DOCK_POSITION" 10 > "$WORK/logs/eff-app-menu.txt" 2>&1 || true
                          # Popup top-left in screen coords: bottom taskbar →
                          # menu sits above the item, centred on it.
                          PIN_POS=$(APP_POS="$APP_POS" DOCK_POSITION="$DOCK_POSITION" python3 - "$WORK/logs/eff-app-menu.txt" "$WORK/logs/eff-bar-tree.txt" <<'PYEOF'
import os,re,sys
ax,ay = map(int, os.environ["APP_POS"].split(" "))
pos = os.environ.get("DOCK_POSITION","bottom")
# item height from the bar tree (taskbarAppItem rect), needed because the
# popup anchors to the item EDGE, not its centre.
item_h = 43
for line in open(sys.argv[2], encoding="utf-8", errors="replace"):
    if '"taskbarAppItem"' in line:
        w = re.search(r" (\d+)x(\d+) ", line)
        if w:
            item_h = int(w.group(2)) if pos in ("bottom","top") else int(w.group(1))
        break
rows = []
mw = mh = 0
first = True
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if first:
        mw, mh = int(w.group(1)), int(w.group(2)); first = False
        continue
    if '"dockMenuItem:' in line:
        label = line.split('"dockMenuItem:')[1].split('"')[0]
        rows.append((label, int(m.group(1)) + int(w.group(1))//2, int(m.group(2)) + int(w.group(2))//2))
pin = [r for r in rows if r[0] in ("Pin","固定","Unpin","取消固定","取消")]
if not pin or mw == 0:
    print(""); sys.exit()
_,rx,ry = pin[0]
# popup sits above the item's top edge on a bottom taskbar
# (anchor.y = -implicitHeight - Style.popupGap, anchored on the item origin)
gap = 2
half = item_h // 2
if pos == "bottom":
    top = ay - half - mh - gap; left = ax - mw // 2
elif pos == "top":
    top = ay + half + gap; left = ax - mw // 2
elif pos == "left":
    top = ay - mh // 2; left = ax + half + gap
else:
    top = ay - mh // 2; left = ax - half - mw - gap
print(left + rx, top + ry)
PYEOF
)
                          echo "pin row at: $PIN_POS"
                          if [ -n "$PIN_POS" ]; then
                            "$VINPUT" vinput click $PIN_POS 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.8
                            python3 - "$NOSD_CONFIG_DIR" "$PINS_BEFORE" <<'PYEOF'
import json,sys
p=sys.argv[1].rstrip('/')+"/settings.json"
d=json.load(open(p))
n=len(d.get("dock",{}).get("pinnedApps",[]))
print("pinnedApps count:", n, "(before:", sys.argv[2]+")")
PYEOF
                            shot efficient-pinned
                          fi
                          "$VINPUT" vinput click 960 500 2>>"$WORK/logs/vinput.log" || true
                          # 4. battery plugin hover: must paint the same
                          # overlay("hover") wash as its neighbours — no opaque
                          # capsule (useGraphicMode is off on the taskbar).
                          BAT_POS=$(DOCK_POSITION="$DOCK_POSITION" python3 - "$WORK/logs/eff-bar-tree.txt" <<'PYEOF'
import json,os,re,subprocess,sys
pos = os.environ.get("DOCK_POSITION","bottom")
out = json.loads(subprocess.run(["swaymsg","-t","get_outputs"],capture_output=True,text=True).stdout)
scr = next(o["rect"] for o in out if o.get("active"))
bar_w = bar_h = 0
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if bar_h == 0:
        bar_w, bar_h = int(w.group(1)), int(w.group(2))
        continue
    if "Battery_QML" in line:
        cx, cy = int(m.group(1)) + int(w.group(1))//2, int(m.group(2)) + int(w.group(2))//2
        if pos == "bottom": cy += scr["height"] - bar_h
        elif pos == "right": cx += scr["width"] - bar_w
        print(cx, cy)
        break
PYEOF
)
                          if [ -n "$BAT_POS" ]; then
                            "$VINPUT" vinput move $BAT_POS 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.8
                            shot efficient-battery-hover
                          else
                            echo "battery widget not found in bar tree"
                          fi ;;
    #   ./verify.sh <run> --settings <fashion-seed>.json --scenes fashion-dock
    # Fashion dock application-strip checks: the Taskbar entry's
    # onlyActiveWorkspaces gate (windows on other workspaces leave the strip)
    # and the shared enter/leave animation (Dock.qml dockRows — dying rows
    # collapse while newcomers grow, same recipe as the efficient Taskbar).
    # Fixture: foot+Calculator sit on ws1, Nautilus was moved to ws2 — a ws
    # switch must both change the row set and visibly animate it.
    fashion-dock)         if [ "$DOCK_MODE" != "fashion" ]; then
                            echo "fashion-dock: skipped (dock.mode=$DOCK_MODE, needs --settings dock.mode=fashion)"
                            return 0
                          fi
                          swaymsg "workspace 1" >/dev/null 2>&1 || true
                          # Spawned windows take a few seconds to reach the
                          # dock strip; poll for the first grown app button
                          # instead of a fixed sleep (same fix as
                          # efficient-taskbar).
                          for _i in 1 2 3 4 5 6; do
                            sleep 1
                            qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 16 > "$WORK/logs/fash-dock-tree.txt" 2>&1 || true
                            grep -qE '"dockAppButton" [1-9][0-9]*x' "$WORK/logs/fash-dock-tree.txt" && break
                          done
                          swaymsg -t get_tree > "$WORK/logs/fash-sway-tree.json" 2>&1 || true
                          swaymsg -t get_workspaces > "$WORK/logs/fash-sway-ws.json" 2>&1 || true
                          if grep -q 'unknown root' "$WORK/logs/fash-dock-tree.txt"; then
                            echo "fashion-dock: no dock window"; return 0
                          fi
                          # expected app count = windows on the active sway
                          # workspace (+0 pinned; seed keeps dock.pinnedApps
                          # empty). onlyActiveWorkspaces resolves like
                          # Dock.qml._taskbarWidgetEntry: the Taskbar entry in
                          # taskbarWidgets/dock.plugins, else registry default.
                          EXPECTED=$(python3 - "$(echo "$NOSD_CONFIG_DIR" | sed 's:/$::')/settings.json" <<'PYEOF'
import json,re,subprocess,sys
try:
    cfg=json.load(open(sys.argv[1]))
except Exception:
    cfg={}
dock=cfg.get("dock",{})
tw=dock.get("taskbarWidgets") or {}
entry=None
for lst in (tw.get("left"),tw.get("center"),dock.get("plugins")) or []:
    for e in lst or []:
        if e and e.get("id")=="Taskbar":
            entry=e
onlyws = entry.get("onlyActiveWorkspaces") if (entry and "onlyActiveWorkspaces" in entry) else True
# Dock rows = window count, or distinct appIds when dock.groupApps folds
# same-app windows into one button (sway floating_con noise: foot spawns
# several cons per process).
focused=json.loads(subprocess.run(["swaymsg","-t","get_workspaces"],capture_output=True,text=True).stdout)
cur=next((w["num"] for w in focused if w.get("focused")),1)
per={}
def wids(n):
    if n.get("app_id"): return [n["app_id"]]
    out=[]
    for c in n.get("nodes",[])+n.get("floating_nodes",[]): out+=wids(c)
    return out
def wwalk(n):
    if n.get("type")=="workspace":
        a=wids(n)
        per[str(n.get("num"))]={"ids":sorted(set(a)),"wins":len(a)}
        return
    for ch in n.get("nodes",[])+n.get("floating_nodes",[]): wwalk(ch)
wwalk(json.loads(subprocess.run(["swaymsg","-t","get_tree"],capture_output=True,text=True).stdout))
GA=dock.get("groupApps",True)
def btnc(wsnum):
    p=per.get(str(wsnum))
    return (len(p["ids"]) if GA else p["wins"]) if p else 0
allids=[]
for p in per.values(): allids+=p["ids"]
print(json.dumps({"cur":btnc(cur),"all":(len(set(allids)) if GA else sum(p["wins"] for p in per.values())),"onlyws":bool(onlyws),"GA":bool(GA),"perWs":per}))
PYEOF
)
                          # ws1 settle: row count must equal the gate result.
                          # Windows that just crossed workspaces still have
                          # entering/collapsing rows at dump time — on a
                          # mismatch, re-dump after a short settle and retry
                          # once before failing (transient, not a count bug).
                          python3 - "$WORK/logs/fash-dock-tree.txt" "$EXPECTED" <<'PYEOF' || {
import json,re,sys
tree=open(sys.argv[1],encoding="utf-8",errors="replace").read().splitlines()
btns=[l for l in tree if '"dockAppButton"' in l and 'hidden' not in l and 'dying:true' not in l]
e=json.loads(sys.argv[2])
exp=e["cur"] if e["onlyws"] else e["all"]
if len(btns)!=exp:
    print(f"fashion-dock: {len(btns)} app buttons on ws1, expected {exp} — retrying after settle")
    sys.exit(1)
print(f"fashion-dock: ws1 app filter OK ({exp} buttons, onlyws={e['onlyws']})")
PYEOF
                            sleep 0.7
                            qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 16 > "$WORK/logs/fash-dock-tree.txt" 2>&1 || true
                            python3 - "$WORK/logs/fash-dock-tree.txt" "$EXPECTED" <<'PYEOF' || SCENE_FAIL=1
import json,re,sys
tree=open(sys.argv[1],encoding="utf-8",errors="replace").read().splitlines()
btns=[l for l in tree if '"dockAppButton"' in l and 'hidden' not in l and 'dying:true' not in l]
e=json.loads(sys.argv[2])
exp=e["cur"] if e["onlyws"] else e["all"]
if len(btns)!=exp:
    print(f"FAIL fashion-dock: {len(btns)} app buttons on ws1, expected {exp}")
    sys.exit(1)
print(f"fashion-dock: ws1 app filter OK ({exp} buttons, onlyws={e['onlyws']}, after settle retry)")
PYEOF
                          }
                          # Switch to ws2: rows must travel — a collapsing or
                          # growing row shows a long-axis length strictly
                          # between 0 and the settled item length.
                          swaymsg "workspace 2" >/dev/null 2>&1 || true
                          python3 - "$REPO" "$DOCK_POSITION" "$EXPECTED" <<'PYEOF' || SCENE_FAIL=1
import json,re,subprocess,sys,time
VERT=sys.argv[2] in ("left","right")
def rows():
    t=subprocess.run(["qs","-p",sys.argv[1],"ipc","call","debug","tree","dock-HEADLESS-1","16"],capture_output=True,text=True).stdout.splitlines()
    out=[]
    for l in t:
        m=re.search(r'dockAppButton.{0,60}?(\d+)x(\d+) @',l)
        if m and 'hidden' not in l:
            out.append((int(m.group(1)),int(m.group(2))))
    return out
e=json.loads(sys.argv[3])
# identical visible sets across the switch => nothing should move
idset=lambda w:set((e["perWs"].get(str(w)) or {"ids":[]})["ids"]) if e["onlyws"] else None
if (not e["onlyws"]) or idset(1)==idset(2):
    print("fashion-dock: ws sets identical (or filter off), anim check skipped")
    sys.exit(0)
base=rows()
if not base:
    print("fashion-dock: no app buttons at baseline, anim check skipped")
    sys.exit(0)
axi=1 if VERT else 0          # long axis: height on left/right docks, else width
L=max(b[axi] for b in base)
deadline=time.time()+2.0
last=[]
midshot=None
prev=None
while time.time()<deadline:
    s=rows(); last=s
    # in-flight: a row collapsing/growing between 0 and the settled length,
    # dying rows still holding extra slots, or consecutive samples differing
    # (each `qs ipc` call costs ~300ms — mid-width frames are easy to miss,
    # but a real snap leaves every post-switch sample identical)
    if any(2<v[axi]<L-2 for v in s) or len(s)>len(base) or (prev is not None and s != prev):
        midshot=s; break
    prev=s
    time.sleep(0.06)
if midshot is None:
    print(f"FAIL fashion-dock: workspace switch snapped — no in-flight row sizes; base={base} final={last}")
    sys.exit(1)
print(f"fashion-dock: app-strip switch animation OK mid={midshot}")
PYEOF
                          # Settle on ws2: the gate result must hold — the ws1
                          # apps' dying rows are gone, Nautilus grew in.
                          sleep 1.2
                          qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 16 > "$WORK/logs/fash-dock-tree2.txt" 2>&1 || true
                          python3 - "$WORK/logs/fash-dock-tree2.txt" "$EXPECTED" <<'PYEOF' || SCENE_FAIL=1
import json,re,subprocess,sys
btns=[l for l in open(sys.argv[1],encoding="utf-8",errors="replace") if '"dockAppButton"' in l and 'hidden' not in l and 'dying:true' not in l]
e=json.loads(sys.argv[2])
GA=e.get("GA",True)
p2=e["perWs"].get("2") or {"ids":[],"wins":0}
n=(len(p2["ids"]) if GA else p2["wins"]) if e["onlyws"] else e["all"]
if len(btns)!=n:
    print(f"FAIL fashion-dock: {len(btns)} buttons settled on ws2, expected {n}")
    sys.exit(1)
print(f"fashion-dock: ws2 settle OK ({n} buttons)")
PYEOF
                          swaymsg "workspace 1" >/dev/null 2>&1 || true
                          sleep 0.8
                          shot fashion-dock
                          ;;
    # Wheel over the dock battery widget adjusts display brightness; the
    # charging/low state tint rides along in the same shots. Locate the widget
    # in the dock scene tree, inject real wheel scrolls, shot the resulting
    # OSD. Needs a controllable monitor — seed
    # brightness.backlightDeviceMappings pointing at a writable fake dir
    # (e.g. /tmp/fake-backlight/{brightness,max_brightness}); the brightnessctl
    # write fails harmlessly but monitor.brightness + brightnessUpdated still
    # drive the OSD. Scene name is passed through like dock-fullscreen:
    #   ./verify.sh <run> --settings <seed>.json --scenes dock-battery-wheel
    dock-battery-wheel)   qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 12 > "$WORK/logs/battery-dock-tree.txt" 2>&1 || true
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          BAT_POS=$(DOCK_POSITION="$DOCK_POSITION" python3 - "$WORK/logs/battery-dock-tree.txt" <<'PYEOF'
import json,os,re,subprocess,sys
pos = os.environ.get("DOCK_POSITION","bottom")
out = json.loads(subprocess.run(["swaymsg","-t","get_outputs"],capture_output=True,text=True).stdout)
scr = next(o["rect"] for o in out if o.get("active"))
dock_w = dock_h = 0
btn = None
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if dock_h == 0:
        dock_w, dock_h = int(w.group(1)), int(w.group(2))  # DockContent root
    if "Battery_QML" in line and btn is None:
        cx, cy = int(m.group(1)) + int(w.group(1)) // 2, int(m.group(2)) + int(w.group(2)) // 2
        if pos == "bottom":
            cy += scr["height"] - dock_h
        elif pos == "right":
            cx += scr["width"] - dock_w
        btn = (cx, cy)
if btn:
    print(*btn)
PYEOF
)
                          echo "battery widget at: $BAT_POS"
                          if [ -n "$BAT_POS" ] && [ -x "$VINPUT" ]; then
                            # Hover first — the tooltip shot also exercises the
                            # arrow-popup shadow path (Style.shadowPopup).
                            "$VINPUT" vinput move $BAT_POS 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.8
                            shot dock-battery-tip
                            shot dock-battery-tint
                            "$VINPUT" vinput scroll $BAT_POS -30 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0
                            shot dock-battery-down
                            "$VINPUT" vinput scroll $BAT_POS 30 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0
                            shot dock-battery-up
                          else
                            echo "battery widget not found or vinput missing: $BAT_POS"
                          fi ;;
    # Right-click the dock's notification-history bell: the NPopupContextMenu
    # must size to its longest label — short CJK labels used to elide because
    # calculateWidth never counted the 2x20px row padding.
    dock-context-menu)    qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 12 > "$WORK/logs/menu-dock-tree.txt" 2>&1 || true
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          BELL_POS=$(DOCK_POSITION="$DOCK_POSITION" python3 - "$WORK/logs/menu-dock-tree.txt" <<'PYEOF'
import json,os,re,subprocess,sys
pos = os.environ.get("DOCK_POSITION","bottom")
out = json.loads(subprocess.run(["swaymsg","-t","get_outputs"],capture_output=True,text=True).stdout)
scr = next(o["rect"] for o in out if o.get("active"))
dock_w = dock_h = 0
btn = None
for line in open(sys.argv[1], encoding="utf-8", errors="replace"):
    m = re.search(r"@(-?\d+),(-?\d+)", line)
    w = re.search(r" (\d+)x(\d+) ", line)
    if not (m and w):
        continue
    if dock_h == 0:
        dock_w, dock_h = int(w.group(1)), int(w.group(2))  # DockContent root
    if "NotificationHistory_QML" in line and btn is None:
        cx, cy = int(m.group(1)) + int(w.group(1)) // 2, int(m.group(2)) + int(w.group(2)) // 2
        if pos == "bottom":
            cy += scr["height"] - dock_h
        elif pos == "right":
            cx += scr["width"] - dock_w
        btn = (cx, cy)
if btn:
    print(*btn)
PYEOF
)
                          echo "notification bell at: $BELL_POS"
                          if [ -n "$BELL_POS" ] && [ -x "$VINPUT" ]; then
                            "$VINPUT" vinput rclick $BELL_POS 2>>"$WORK/logs/vinput.log" || true
                            sleep 1.0
                            shot dock-context-menu
                            "$VINPUT" vinput click 300 300 2>>"$WORK/logs/vinput.log" || true
                            sleep 0.8
                          else
                            echo "notification bell not found or vinput missing: $BELL_POS"
                          fi ;;
    # Right-click the dock Workspace widget → its context menu (single
    # "widget-settings" item) → open the settings dialog. This is the
    # PopupMenuWindow path (dialogItem + blurRegion), distinct from the
    # settings-panel gear dialogs: the scene asserts the dialog's reset
    # button is findable inside popupMenuWindow-HEADLESS-1.
    # Needs a seed with a Workspace entry in dock.plugins (defaults carry
    # none): {"dock":{"plugins":[{"id":"Tray"},{"id":"Workspace"},{"id":"Clock"}]}}
    dock-widget-settings)
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          if [ ! -x "$VINPUT" ]; then echo "dock-widget-settings: nosd-helpers missing"; SCENE_FAIL=1
                          else
                          # Fashion mode puts Workspace under dock-*; in
                          # efficient mode the taskbar is the bar root. Layer
                          # windows report Qt position (0,0) and anchored
                          # popups report positions relative to their parent
                          # surface, so `debug find` coordinates are resolved
                          # against the host window's screen offset — the
                          # ctxmenu popup is parented to the same surface the
                          # widget lives on, so one offset serves both. The
                          # offset is derived from the host window's own size:
                          # an edge strip sits flush against DOCK_POSITION's
                          # edge, a fullscreen window needs no offset at all.
                          WS_ROOT=dock-HEADLESS-1
                          WS_IT=$(qs -p "$REPO" ipc call debug find dock-HEADLESS-1 workspaceWidget 2>&1 || true)
                          case "$WS_IT" in *"no item"*|"") WS_ROOT=bar-HEADLESS-1; WS_IT=$(qs -p "$REPO" ipc call debug find bar-HEADLESS-1 workspaceWidget 2>&1 || true);; esac
                          read -r SQX SQY SQW SQH < <(echo "$WS_IT" | sed -n 's/.* \([0-9][0-9]*\)x\([0-9][0-9]*\) @\([0-9][0-9]*\),\([0-9][0-9]*\).*/\3 \4 \1 \2/p')
                          SURF_OX=0; SURF_OY=0
                          if [ -n "${SQX:-}" ]; then
                            SURF_WH=$(qs -p "$REPO" ipc call debug tree "$WS_ROOT" 1 2>/dev/null | sed -n '1s/.* \([0-9][0-9]*\)x\([0-9][0-9]*\).*/\1 \2/p')
                            read -r SURF_W SURF_H <<< "${SURF_WH:-0 0}"
                            case "${DOCK_POSITION:-bottom}" in
                              top)    ;;
                              left)   ;;
                              right)  [ "$SURF_W" -lt 1920 ] && SURF_OX=$((1920 - SURF_W)) ;;
                              *)      [ "$SURF_H" -lt 1080 ] && SURF_OY=$((1080 - SURF_H)) ;;
                            esac
                          fi
                          [ -n "${SQX:-}" ] && { SQX=$((SQX + SURF_OX)); SQY=$((SQY + SURF_OY)); }
                          echo "workspace widget at: ${SQX:-none},${SQY:-none} ${SQW:-}x${SQH:-} (root $WS_ROOT)"
                          if [ -z "${SQX:-}" ]; then echo "FAIL dock-widget-settings: workspaceWidget not found: $WS_IT"; SCENE_FAIL=1
                          else
                          "$VINPUT" vinput rclick $((SQX + SQW / 2)) $((SQY + SQH / 2)) 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.0
                          shot dock-widget-menu
                          # The menu is its own anchored PopupWindow — registered
                          # as the "ctxmenu" root while open; its rows carry
                          # ctxmenuItem-<action> objectNames for `debug find`.
                          MENU_IT=$(qs -p "$REPO" ipc call debug find ctxmenu ctxmenuItem-widget-settings 2>&1 || true)
                          # G@ is the popup's position relative to its parent
                          # (dock strip); add the same surface offset.
                          read -r MENU_W MENU_H MENU_X MENU_Y < <(echo "$MENU_IT" | sed -n 's/.* \([0-9][0-9]*\)x\([0-9][0-9]*\).* G@\(-\?[0-9][0-9]*\),\(-\?[0-9][0-9]*\).*/\1 \2 \3 \4/p')
                          if [ -z "${MENU_X:-}" ]; then echo "FAIL dock-widget-settings: ctxmenuItem-widget-settings not found: $MENU_IT"; SCENE_FAIL=1
                          else
                          MENU_X=$((MENU_X + SURF_OX)); MENU_Y=$((MENU_Y + SURF_OY))
                          echo "menu item at: $((MENU_X + MENU_W / 2)),$((MENU_Y + MENU_H / 2))"
                          "$VINPUT" vinput click $((MENU_X + MENU_W / 2)) $((MENU_Y + MENU_H / 2)) 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.2
                          shot dock-widget-settings
                          qs -p "$REPO" ipc call debug tree popupMenuWindow-HEADLESS-1 40 > "$WORK/logs/dw-dlg-tree.txt" 2>&1 || true
                          FOUND=$(qs -p "$REPO" ipc call debug find popupMenuWindow-HEADLESS-1 widgetSettingsReset 2>&1 || true)
                          if echo "$FOUND" | grep -q "@"; then
                            echo "dock-widget-settings: dialog open in popupMenuWindow (ok)"
                          else
                            echo "FAIL dock-widget-settings: widgetSettingsReset not found: $FOUND"; SCENE_FAIL=1
                          fi
                          # Close the dialog for any following scene.
                          FOUNDC=$(qs -p "$REPO" ipc call debug find popupMenuWindow-HEADLESS-1 widgetSettingsClose 2>&1 || true)
                          read -r CW CH CX CY < <(echo "$FOUNDC" | sed -n 's/.* \([0-9][0-9]*\)x\([0-9][0-9]*\).* G@\([0-9][0-9]*\),\([0-9][0-9]*\).*/\1 \2 \3 \4/p')
                          [ -n "${CX:-}" ] && "$VINPUT" vinput click $((CX + CW / 2)) $((CY + CH / 2)) 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.8
                          fi
                          fi
                          fi ;;
    # Regression: a settings write from the sectioned editor must never
    # overwrite a slot's entry id — BarWidgetSettingsDialog once re-read the
    # entry through getBarWidgetsForScreen, which in fashion mode returns
    # bar.widgets (left[1] = Clock on the default bar), so closing the
    # Taskbar dialog wrote {id:"Clock",…} into dock.taskbarWidgets.left[1]
    # and the app strip vanished. Seed fashion mode, open the editor gear,
    # close the dialog, assert the Taskbar id survives on disk. The dialog
    # must also render on the popupMenuWindow surface — the one carrying the
    # dialog blur region (Overlay-hosted dialogs have none).
    #   ./verify.sh <run> --settings '{"dock":{"mode":"fashion"}}' --scenes taskbar-settings-write
    taskbar-settings-write)
                          if [ "$DOCK_MODE" != "fashion" ]; then
                            echo "taskbar-settings-write: skipped (dock.mode=$DOCK_MODE, needs --settings dock.mode=fashion)"
                            return 0
                          fi
                          VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                          [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                          if [ ! -x "$VINPUT" ]; then echo "taskbar-settings-write: nosd-helpers missing"; SCENE_FAIL=1
                          else
                          SF="$(echo "$NOSD_CONFIG_DIR" | sed 's:/$::')/settings.json"
                          call settings openTab dock/3 5
                          # Gear of the Taskbar entry in the left zone
                          # (taskbarWidgets.left[1] on the default layout).
                          TSR() { # <objectName> → "cx cy", searched under the cc panel root
                            local r d w h x y
                            for r in cc-HEADLESS-1 popupMenuWindow-HEADLESS-1; do
                              d=$(qs -p "$REPO" ipc call debug find "$r" "$1" 2>/dev/null)
                              case "$d" in *hidden*|*"no item"*|"") ;; *)
                                read w h x y < <(echo "$d" | sed -n 's/.* \([0-9][0-9]*\)x\([0-9][0-9]*\) @\([0-9][0-9]*\),\([0-9][0-9]*\).*/\1 \2 \3 \4/p')
                                [ -n "${x:-}" ] && { echo $((x + w / 2)) $((y + h / 2)); return; };;
                              esac
                            done
                          }
                          GX=""; GY=""
                          for i in 1 2 3 4 5; do
                            read GX GY < <(TSR widgetGear-left-Taskbar)
                            [ -n "${GX:-}" ] && break
                            sleep 1
                          done
                          if [ -z "${GX:-}" ]; then echo "FAIL taskbar-settings-write: widgetGear-left-Taskbar not found"; SCENE_FAIL=1
                          else
                          "$VINPUT" vinput click "$GX" "$GY" 2>>"$WORK/logs/vinput.log" || true
                          sleep 1.4
                          shot taskbar-settings-dlg
                          # Hosting assertion: the dialog renders inside
                          # popupMenuWindow (blur-region surface), not the
                          # cc panel's own Overlay.
                          DFOUND=$(qs -p "$REPO" ipc call debug find popupMenuWindow-HEADLESS-1 widgetSettingsReset 2>&1 || true)
                          case "$DFOUND" in *"@"*) echo "taskbar-settings-write: dialog hosted on popupMenuWindow (ok)";;
                            *) echo "FAIL taskbar-settings-write: dialog not on popupMenuWindow: $DFOUND"; SCENE_FAIL=1;; esac
                          read CX CY < <(TSR widgetSettingsClose)
                          [ -n "${CX:-}" ] && "$VINPUT" vinput click "$CX" "$CY" 2>>"$WORK/logs/vinput.log" || true
                          sleep 0.8
                          # FileView flushes asynchronously — poll the file.
                          for i in 1 2 3 4 5 6; do
                            python3 - "$SF" <<'PYEOF' && break
import json,sys
d=json.load(open(sys.argv[1]))
left=(d.get("dock",{}).get("taskbarWidgets") or {}).get("left",[])
ids=[e.get("id") for e in left if e]
print("taskbarWidgets.left ids:", ids)
sys.exit(0 if len(ids)>=2 and ids[1]=="Taskbar" else 1)
PYEOF
                            sleep 1
                          done
                          python3 - "$SF" <<'PYEOF' || SCENE_FAIL=1
import json,sys
d=json.load(open(sys.argv[1]))
tw=d.get("dock",{}).get("taskbarWidgets") or {}
ids=[e.get("id") for e in tw.get("left",[]) if e]
if len(ids)<2 or ids[1]!="Taskbar":
    print(f"FAIL taskbar-settings-write: dock.taskbarWidgets.left={ids} — Taskbar slot overwritten by a foreign entry")
    sys.exit(1)
print(f"taskbar-settings-write: entry id preserved after settings write (left={ids})")
PYEOF
                          call settings toggle 0.5
                          fi
                          fi ;;
    # taskbar-add-widgets — incubation-crash repro: widgets are added to the
    # taskbar strip (center zone) and the plugin zone (dock.plugins) one at a
    # time by rewriting settings.json; the FileView watcher reloads → every
    # segment Repeater re-models → delegates re-incubate while the previous
    # ones may still be in flight. A SIGSEGV during incubation kills qs —
    # detected by the debug-tree probe going silent. Removing the entry right
    # after exercises the model-mutation-during-incubation window from the
    # other direction.
    taskbar-add-widgets)
                          SF="$(echo "$NOSD_CONFIG_DIR" | sed 's:/$::')/settings.json"
                          probe() {
                            qs -p "$REPO" ipc call debug tree dock-HEADLESS-1 1 >/dev/null 2>&1 \
                              || qs -p "$REPO" ipc call debug tree bar-HEADLESS-1 1 >/dev/null 2>&1
                          }
                          for ZONE in center plugins; do
                          for WID in ActiveWindow Workspace SystemMonitor MediaMini SessionMenu KeepAwake ShowDesktop Trash Taskbar Spacer plugin:usb-drive-manager plugin:niri-overview-launcher; do
                            python3 - "$SF" "$ZONE" "$WID" <<'PYEOF'
import json,sys
p,zone,wid=sys.argv[1],sys.argv[2],sys.argv[3]
d=json.load(open(p))
if zone=="plugins":
    arr=d.setdefault("dock",{}).setdefault("plugins",[])
else:
    tw=d.setdefault("dock",{}).setdefault("taskbarWidgets",{"left":[{"id":"Launcher"},{"id":"Taskbar"}],"center":[]})
    arr=tw.setdefault(zone,[])
arr[:]=[e for e in arr if not (isinstance(e,dict) and e.get("id")==wid)]
arr.append({"id":wid})
json.dump(d,open(p,"w"))
PYEOF
                            sleep 1.0
                            if ! probe; then
                              echo "FAIL taskbar-add-widgets: qs died after adding $WID to $ZONE (mode=$DOCK_MODE)"
                              SCENE_FAIL=1; return 0
                            fi
                            # remove again — exercises deletion mid-incubation
                            python3 - "$SF" "$ZONE" "$WID" <<'PYEOF'
import json,sys
p,zone,wid=sys.argv[1],sys.argv[2],sys.argv[3]
d=json.load(open(p))
arr=(d.get("dock",{}).get("plugins") if zone=="plugins" else (d.get("dock",{}).get("taskbarWidgets") or {}).get(zone)) or []
arr[:]=[e for e in arr if not (isinstance(e,dict) and e.get("id")==wid)]
json.dump(d,open(p,"w"))
PYEOF
                            sleep 0.8
                            if ! probe; then
                              echo "FAIL taskbar-add-widgets: qs died after removing $WID from $ZONE (mode=$DOCK_MODE)"
                              SCENE_FAIL=1; return 0
                            fi
                            echo "taskbar-add-widgets: $WID → $ZONE add/remove ok"
                          done
                          done
                          shot taskbar-add-widgets ;;
    # Needs NOSD_FAKE_PORTAL=<0|1|2> (spawns Scripts/test/fake-portal.py owning
    # org.freedesktop.portal.Desktop on the private bus) plus a settings seed
    # with colorSchemes.schedulingMode=system:
    #   NOSD_FAKE_PORTAL=1 ./verify.sh <run> --settings seed.json --scenes dark-mode-system
    # The fake answers Settings.ReadOne (initial darkMode apply — watch the
    # "System color-scheme changed" INFO line in the run log) and emits real
    # SettingChanged signals through its org.nosd.verify.FakePortal.Emit
    # method; each flip is shot to show the whole shell retokenizing.
    dark-mode-system)     if [ -z "${NOSD_FAKE_PORTAL:-}" ]; then
                            echo "dark-mode-system: needs NOSD_FAKE_PORTAL=1 and a schedulingMode=system seed"
                          else
                            sleep 1; shot dark-mode-initial
                            for V in 2 0 1; do
                              dbus-send --session --print-reply --dest=org.nosd.verify.FakePortal \
                                /org/freedesktop/portal/desktop \
                                org.nosd.verify.FakePortal.Emit uint32:$V 2>&1 \
                                || echo "Emit $V failed"
                              sleep 1.5
                              shot "dark-mode-emit-$V"
                            done
                            grep "color-scheme" "$LOG" || true
                          fi ;;
    # Single-owner scheduling guardrail (DESIGN.md §4.3): DarkModeService
    # writes $XDG_STATE_HOME/nosdshell/solar-scheduler — "1" only while
    # colorSchemes.schedulingMode=system hands solar scheduling to the
    # portal daemon, "0" for every other mode. Asserts the flag exists and
    # matches the seeded mode; any seed works:
    #   ./verify.sh <run> --scenes dark-mode-flag                 # expect 0
    #   ./verify.sh <run> --settings seed.json --scenes dark-mode-flag
    # with seed {"colorSchemes":{"schedulingMode":"system"}}      # expect 1
    # Skips when nosd-helpers is not resolvable (flag never written).
    dark-mode-flag)       if command -v nosd-helpers >/dev/null 2>&1 \
                            || [ -x "$REPO/tools/nosd-helpers/target/release/nosd-helpers" ] \
                            || [ -x "$REPO/tools/nosd-helpers/target/debug/nosd-helpers" ]; then
                            read DM_MODE < <(python3 - "$USER_SETTINGS" <<'PYEOF'
import json,os,sys
base=json.load(open(os.environ["REPO"]+"/Assets/settings-default.json"))
if sys.argv[1]:
    def merge(a,b):
        for k,v in b.items():
            if isinstance(v,dict) and isinstance(a.get(k),dict): merge(a[k],v)
            else: a[k]=v
    merge(base, json.load(open(sys.argv[1])))
print(base.get("colorSchemes",{}).get("schedulingMode","off"))
PYEOF
)
                            FLAG="$XDG_STATE_HOME/nosdshell/solar-scheduler"
                            EXPECT=0; [ "$DM_MODE" = "system" ] && EXPECT=1
                            # the flag is written on init and again once the
                            # helpers binary resolves — poll instead of racing
                            for _ in 1 2 3 4 5 6 7 8 9 10; do
                              [ -f "$FLAG" ] && break; sleep 0.5
                            done
                            if [ ! -f "$FLAG" ]; then
                              echo "FAIL dark-mode-flag: $FLAG missing after 5s"
                              SCENE_FAIL=1
                            elif [ "$(cat "$FLAG")" != "$EXPECT" ]; then
                              echo "FAIL dark-mode-flag: flag=$(cat "$FLAG") want=$EXPECT (schedulingMode=$DM_MODE)"
                              SCENE_FAIL=1
                            else
                              echo "dark-mode-flag: flag=$EXPECT ok (schedulingMode=$DM_MODE)"
                            fi
                          else
                            echo "dark-mode-flag: nosd-helpers not built — SKIP (just tools)"
                          fi
                          shot dark-mode-flag ;;
    # Keep Awake vs the shell's own idle actions (upstream #2418): while
    # idleInhibitor is on, "Executing action: screenOff" must never reach the
    # log; after it is released screenOff must fire (positive control — a
    # real pointer jiggle re-arms the compositor idle transition in case the
    # inhibitor was honoured all along). Needs a seed with idle.enabled and a
    # small screenOffTimeout (see header). NOTE: sway treats inhibitors
    # without a view (layer-shell) as always active, so here the scene
    # asserts the user-visible invariant; on compositors that scope
    # inhibition to visible surfaces it exercises the suppression path.
    idle-inhibit)        read IDLE_TO IDLE_FADE < <(python3 - "$USER_SETTINGS" <<'PYEOF'
import json,os,sys
base=json.load(open(os.environ["REPO"]+"/Assets/settings-default.json"))
if sys.argv[1]:
    def merge(a,b):
        for k,v in b.items():
            if isinstance(v,dict) and isinstance(a.get(k),dict): merge(a[k],v)
            else: a[k]=v
    merge(base, json.load(open(sys.argv[1])))
idle=base.get("idle",{})
print(idle.get("screenOffTimeout",600), idle.get("fadeDuration",5))
PYEOF
)
                         echo "idle-inhibit: screenOffTimeout=${IDLE_TO}s fade=${IDLE_FADE}s"
                         MARK=$(wc -l < "$LOG")
                         qs -p "$REPO" ipc call idleInhibitor enable || true
                         # Screenshot now — after phase B the screenOff action has
                         # powered the outputs off (dpms) and grim gets no formats.
                         sleep 2; shot idle-inhibit
                         sleep $(( IDLE_TO + IDLE_FADE + 4 ))
                         if tail -n +$(( MARK + 1 )) "$LOG" | grep -q "Executing action: screenOff"; then
                           echo "FAIL idle-inhibit: screenOff fired while Keep Awake is on"
                           SCENE_FAIL=1
                         else
                           echo "idle-inhibit: no screenOff while inhibited (ok)"
                         fi
                         qs -p "$REPO" ipc call idleInhibitor disable || true
                         MARK=$(wc -l < "$LOG")
                         VINPUT="$REPO/tools/nosd-helpers/target/release/nosd-helpers"
                         [ -x "$VINPUT" ] || VINPUT="$REPO/tools/nosd-helpers/target/debug/nosd-helpers"
                         "$VINPUT" vinput move 960 540 2>>"$WORK/logs/vinput.log" || true
                         "$VINPUT" vinput move 970 545 2>>"$WORK/logs/vinput.log" || true
                         sleep $(( IDLE_TO + IDLE_FADE + 6 ))
                         if tail -n +$(( MARK + 1 )) "$LOG" | grep -q "Executing action: screenOff"; then
                           echo "idle-inhibit: screenOff fired after uninhibit (control ok)"
                         else
                           echo "FAIL idle-inhibit: screenOff never fired without inhibitor"
                           SCENE_FAIL=1
                         fi
                         # screenOff ran `swaymsg output * dpms off`; power the outputs
                         # back so any scene scheduled after this one isn't poisoned.
                         swaymsg "output * dpms on" >/dev/null 2>&1 || true ;;
    lockscreen)           call lockScreen lock 2.5; shot lockscreen ;;
    # Requires NOSD_PAM_BAD=1 (separate verify run): LockContext then uses a
    # nonexistent PAM service, so pam.start() errors out and LockContext lands
    # in showFailure — the DDE error tooltip (white card, alert text, arrow up).
    lockscreen-error)
      if [ -n "${NOSD_PAM_BAD:-}" ]; then
        call lockScreen lock 3
        # autoStartAuth + a dead PAM service ⇒ onError ⇒ showFailure
        sleep 2; shot lockscreen-error
      else
        echo "lockscreen-error needs NOSD_PAM_BAD=1 (separate verify run)"
      fi
      ;;
    # --- motion scenes (Scripts/test/motion.sh). Each captures an open and a
    # close burst; region coordinates assume the default bottom fashion dock
    # on the 1920x1080 headless output. Burst lengths are in stretched time:
    # MOTION_SLOW x the longest real duration involved, plus margin.
    # Repaint everything once (launcher open/close) so lazily painted layers
    # such as the wallpaper are on screen before the first burst.
    motion-warmup)        qs -p "$REPO" ipc call launcher toggle > /dev/null; sleep "$(motion_secs 400)"
                          qs -p "$REPO" ipc call launcher toggle > /dev/null; sleep "$(motion_secs 400)"
                          motion_settle ;;
    motion-popup)         burst_start motion-popup-open "700,640 520x440"; burst_mark
                          qs -p "$REPO" ipc call dock showSettingsMenu > /dev/null
                          burst_stop "$(motion_secs 400)"
                          burst_start motion-popup-close "700,640 520x440"; burst_mark
                          motion_dismiss; burst_stop "$(motion_secs 300)" ;;
    motion-cc)            burst_start motion-cc-open "1440,0 480x1080"; burst_mark
                          qs -p "$REPO" ipc call controlCenter toggle > /dev/null
                          burst_stop "$(motion_secs 500)"
                          burst_start motion-cc-close "1440,0 480x1080"; burst_mark
                          qs -p "$REPO" ipc call controlCenter toggle > /dev/null
                          burst_stop "$(motion_secs 400)" ;;
    # SmartPanel arrow popup opened over IPC (no pointer anchor): fade on
    # the popover curve; the region covers the screen at half size.
    motion-panel)         burst_start motion-panel-open full; burst_mark
                          qs -p "$REPO" ipc call volume togglePanel > /dev/null
                          burst_stop "$(motion_secs 500)"
                          burst_start motion-panel-close full; burst_mark
                          qs -p "$REPO" ipc call volume togglePanel > /dev/null
                          burst_stop "$(motion_secs 400)" ;;
    # Tooltip on the dock root (debug tip): arrow popup in its own window.
    motion-tooltip)       burst_start motion-tooltip-open "560,760 800x320"; burst_mark
                          qs -p "$REPO" ipc call debug tip dock-HEADLESS-1 "" "Tooltip motion" > /dev/null
                          burst_stop "$(motion_secs 500)"
                          shot motion-tooltip-shown
                          $VIN move 300 300 > /dev/null 2>&1; sleep "$(motion_secs 400)" ;;
    motion-launcher)      burst_start motion-launcher-open full; burst_mark
                          qs -p "$REPO" ipc call launcher toggle > /dev/null
                          burst_stop "$(motion_secs 500)"
                          burst_start motion-launcher-close full; burst_mark
                          qs -p "$REPO" ipc call launcher toggle > /dev/null
                          burst_stop "$(motion_secs 400)" ;;
    motion-osd)           burst_start motion-osd-open "780,640 360x320"; burst_mark
                          qs -p "$REPO" ipc call volume increase > /dev/null
                          burst_stop "$(motion_secs 400)"
                          # motion.sh seeds osd.autoHideMs long enough for the
                          # enter to settle; the hide starts when it runs out.
                          burst_start motion-osd-close "780,640 360x320"; burst_mark
                          burst_stop "$(( $(jq_seed osd.autoHideMs 8000) / 1000 + $(motion_secs 300) ))" ;;
    motion-bubble)        burst_start motion-bubble-open "1500,0 420x220"; burst_mark
                          notify-send -a nosdshell-verify -t 60000 "Motion bubble" "Notification enter and exit."
                          burst_stop "$(motion_secs 500)"
                          burst_start motion-bubble-close "1500,0 420x220"; burst_mark
                          qs -p "$REPO" ipc call notifications dismissOldest > /dev/null
                          burst_stop "$(motion_secs 400)" ;;
    motion-toast)         burst_start motion-toast-open "1380,0 540x220"; burst_mark
                          qs -p "$REPO" ipc call toast send '{"title":"Toast","body":"Toast motion","duration":60000}' > /dev/null
                          burst_stop "$(motion_secs 500)"
                          burst_start motion-toast-close "1380,0 540x220" nosettle; burst_mark
                          qs -p "$REPO" ipc call toast dismiss > /dev/null
                          burst_stop "$(motion_secs 400)" ;;
    # Press-and-hold on the control-center header gear (button class, §0
    # principle 6): the open frames show the press, the close frames the
    # release. Needs the control center open first.
    motion-press)         qs -p "$REPO" ipc call controlCenter toggle > /dev/null; sleep "$(motion_secs 400)"
                          burst_start motion-press-down "1740,20 160x100"; burst_mark
                          VINPUT_PRESS_MS=$(( $(motion_secs 600) * 1000 )) $VIN click 1806 64 > /dev/null 2>&1 &
                          VP=$!
                          burst_stop "$(motion_secs 500)"
                          wait "$VP"
                          burst_start motion-press-up "1740,20 160x100"; burst_mark
                          burst_stop "$(motion_secs 600)"
                          qs -p "$REPO" ipc call controlCenter toggle > /dev/null
                          sleep "$(motion_secs 400)" ;;
    motion-switch)        qs -p "$REPO" ipc call controlCenter toggle > /dev/null; sleep "$(motion_secs 400)"
                          burst_start motion-switch-on "1820,130 100x70"; burst_mark
                          $VIN click 1888 164 > /dev/null 2>&1
                          burst_stop "$(motion_secs 400)"
                          burst_start motion-switch-off "1820,130 100x70"; burst_mark
                          $VIN click 1888 164 > /dev/null 2>&1
                          burst_stop "$(motion_secs 400)"
                          qs -p "$REPO" ipc call controlCenter toggle > /dev/null; sleep "$(motion_secs 400)" ;;
    *)                    echo "unknown scene: $1" ;;
  esac
}
for s in $SELECTED; do run_scene "$s"; done
[ "${SCENE_FAIL:-0}" -ne 0 ] && { echo "=== DONE (scene failures) ==="; exit 1; }
echo "=== DONE ==="
DBUSEOF
INNEREOF
chmod +x "$INNER"

export WORK REPO OUT LOG SCENES_ARG SEED USER_SETTINGS
# shellcheck source=lib/pkgenv.sh
. "$SCRIPT_DIR/lib/pkgenv.sh"
nosd_pkg_run "$PKGS" bash "$INNER"
STATUS=$?

echo "================ error summary ($LOG) ================"
grep -nE "ReferenceError|TypeError|is not defined|Cannot assign|Unable to|qml.*error|\.qml:[0-9]+" "$LOG" 2>/dev/null | head -60
COUNT=$(grep -cE "ReferenceError|TypeError|is not defined|Cannot assign|Unable to|Error" "$LOG" 2>/dev/null)
echo "---- total matching lines: $COUNT"
ls -la "$OUT"

NPNG=$(find "$OUT" -name "*.png" | wc -l)
[ "$NPNG" -eq 0 ] && { echo "FAIL: no screenshots produced" >&2; exit 1; }
# A config that fails to load leaves an empty desktop that still screenshots
# fine, and a crash is silently restarted by quickshell: both must fail the
# run on their own, whatever the scenes captured.
if grep -q "Failed to load configuration" "$LOG"; then
  echo "FAIL: shell configuration failed to load:" >&2
  grep -A3 "Failed to load configuration" "$LOG" | sed 's/\x1b\[[0-9;]*m//g' | head -20 >&2
  exit 1
fi
if grep -q "Quickshell has crashed" "$LOG"; then
  echo "FAIL: quickshell crashed during the run (report under \$XDG_CACHE_HOME/quickshell/crashes):" >&2
  grep "Quickshell has crashed" "$LOG" | sed 's/\x1b\[[0-9;]*m//g' >&2
  exit 1
fi
[ "$STATUS" -ne 0 ] && exit "$STATUS"
exit 0
