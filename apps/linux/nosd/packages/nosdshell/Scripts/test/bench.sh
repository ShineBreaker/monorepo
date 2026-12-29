#!/usr/bin/env bash
# Performance benchmark for nosDshell — one invocation = one measurement round.
#
# Usage:
#   Scripts/test/bench.sh            # run one round, print the metric lines
#   NOSD_BENCH_DIR=/tmp/x Scripts/test/bench.sh
#   NOSD_BENCH_IDLE_WINDOW=5 Scripts/test/bench.sh   # idle window seconds
#
# stdout carries EXACTLY the machine-parseable metric lines (written last, from
# a file, so dbus-activated helper processes that inherit stdout cannot pollute
# them; everything else goes to stderr). QS_PKG may select another Quickshell
# package, but it must provide every QML module imported by shell.qml:
#   metric: startup_ms = <int>
#   metric: panel_toggle_ms = <int>
#   metric: idle_cpu_pct = <float>
#   metric: idle_tree_cpu_pct = <float>
#   metric: idle_rss_mb = <float>
#   metric: idle_pss_mb = <float>
#   metric: idle_swap_mb = <float>
#   metric: child_proc_count = <int>
#   metric: qml_warn_count = <int>
#
# No line is printed when any measurement fails: the round exits non-zero
# instead, so a caller can never mistake a broken run for a cheap one.
#
# Metric definitions (the judgement calls are deliberate, documented here):
#
#   startup_ms
#     From the epoch-ms just before forking `qs -p <repo>` to the moment the
#     shell log contains the SECOND "---------------------------" separator.
#     The first separator is shell.qml's root Component.onCompleted (engine
#     alive, settings not yet loaded); the second one is the main UI Loader's
#     Component.onCompleted (shell.qml:97) which only runs after I18n +
#     Settings + ShellState finished loading and the whole UI tree
#     (Background/Dock/OSD/Launcher windows/...) has been instantiated — i.e.
#     "the shell is up". Log polling runs at 20 ms granularity, so the figure
#     carries up to ~20 ms of quantisation noise. Verified equivalent to the
#     IPC-ready gate verify.sh uses (the deferred IPCService.init fires a
#     Qt.callLater after that same separator), but without the ~100 ms/call
#     `qs ipc` process overhead in the polling loop.
#
#   panel_toggle_ms
#     End-to-end "open the launcher panel" latency: from the epoch-ms just
#     before issuing `qs ipc call launcher toggle` to the first screenshot in
#     which the screen-centre crop (760,390 400x300) differs from the
#     pre-open baseline hash. The launcher is a fullscreen surface, so the
#     first pixel change in that crop == the panel's first animated frame has
#     been rendered and composited — this is the "panel visible" judgement.
#     The crop deliberately avoids the bar edges (the clock ticks every
#     second); with desktopWidgets disabled the centre is a static wallpaper
#     while no panel is open, so hash equality/exclusivity is unambiguous.
#     Polling = grim crop (~25 ms, measured on headless sway) + md5sum +
#     10 ms sleep, so granularity is ~40 ms; the figure also includes the
#     `qs ipc` client process startup + socket round trip (tens of ms,
#     constant across runs). Slightly pessimistic in absolute terms, honest
#     for before/after comparisons: everything from IPC delivery through QML
#     binding evaluation, delegate construction, first-frame render and
#     composition lands inside the measured window.
#     One warm-up open/close runs first (the very first open pays cold
#     delegate/icon caches), then 3 measured opens with the MEDIAN reported.
#     Each close is polled until the crop returns to the baseline hash (the
#     close fade holds the surface mapped briefly) plus a 0.3 s settle, so
#     rounds never overlap.
#
#   idle_* / child_proc_count / qml_warn_count
#     Measured over one untouched window (NOSD_BENCH_IDLE_WINDOW seconds,
#     default 5) that starts after the 6 s settle and ends before the first
#     panel open: no IPC call of ours is in flight, the launcher is closed, and
#     reading /proc is passive — the shell is never poked while it is sampled.
#     The window is what makes these numbers comparable between runs: a
#     warning or a timer that repeats forever (a hidden panel spinning, an
#     image that keeps failing to load) shows up as a rate, not as a count that
#     grows with how long the round happened to take.
#
#     idle_cpu_pct       main process CPU time over the window, as a percentage
#                        of ONE core. /proc/<pid>/stat's utime+stime tick at
#                        10 ms, far too coarse for a shell idling at a few
#                        percent, so the sample is /proc/<pid>/schedstat field
#                        1 (nanoseconds actually spent on a CPU).
#     idle_tree_cpu_pct  the same sum over the shell process tree: the shell
#                        plus every descendant, including helpers that only
#                        exist for part of the window (a 1 Hz sample loop
#                        accumulates per-pid deltas, so a short-lived child that
#                        exits mid-window still contributes what it burned).
#     idle_rss_mb        main process VmRSS at the end of the window.
#     idle_pss_mb        main process Pss from smaps_rollup — shared pages split
#                        over their users, i.e. the shell's real footprint
#                        rather than the number that counts every shared Qt
#                        page once per map.
#     idle_swap_mb       main process VmSwap at the end of the window.
#     child_proc_count   descendants of the shell (the shell itself excluded)
#                        seen alive during the window; the maximum over the
#                        samples, so a child that is restarted in a loop cannot
#                        hide between two samples.
#     qml_warn_count     WARN lines emitted by the QML layer inside the window:
#                        `WARN scene:`, `WARN qml:` (our Logger.w),
#                        `WARN: qs:@/qs/…` and `WARN: Process failed to start`
#                        (a QML Process element launching a helper that is not
#                        there, e.g. a missing cava). Qt colourises the tag, so
#                        the line is matched after stripping SGR sequences.
#                        Quickshell's own C++/portal noise (qt.qpa.*,
#                        quickshell.*, polkit, the portal registration) is
#                        environment-dependent and identical in every run, so
#                        it is deliberately not counted.
#
# Environment notes:
#   - Same isolation as Scripts/test/verify.sh: dbus-run-session, headless
#     sway (WLR_BACKENDS=headless), HOME/XDG_* redirected into NOSD_BENCH_DIR
#     (default /tmp/nosd-bench), user session never touched. Only PIDs this
#     script started are killed on exit.
#   - Renders through the headless-sway software rasteriser: absolute values
#     are pessimistic vs a real GPU session; relative deltas are the point.
#   - Fake .desktop entries (same set as verify.sh) are seeded so the
#     launcher grid renders a realistic delegate population.
#   - No foot windows are spawned (the dock runs with an empty toplevel set)
#     to keep the round free of extra process jitter.
#   - sway exposes no layer-surface query (no get_layers IPC type, layer
#     shells absent from get_tree — both verified), hence the screenshot
#     polling above.
#
# Repetition protocol: the CALLER runs this script 3 times and takes the
# per-metric median for the final number. When establishing a BASELINE,
# first run one throwaway round to warm the environment (guix shell pull,
# disk caches): a cold first round reports startup_ms systematically higher
# than every later round, which poisons before/after comparisons.
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$SCRIPT_DIR/../.." && pwd)"
WORK="${NOSD_BENCH_DIR:-/tmp/nosd-bench}"
LOG="$WORK/logs/bench.log"
METRICS="$WORK/metrics.txt"

# --- safety: never wipe real dirs (mirrors verify.sh) -----------------------
WORK_REAL=$(readlink -f "$WORK" 2>/dev/null || echo "$WORK")
case "$WORK_REAL" in
  /|"$HOME"|"$HOME"/*|/etc|/usr|/gnu|/run/user/*|"")
    echo "refusing to run: NOSD_BENCH_DIR resolves to unsafe path '$WORK_REAL'" >&2; exit 2 ;;
esac

rm -rf "$WORK"/{config,cache,state,data,home,runtime,logs,sway} "$METRICS"
mkdir -p "$WORK"/{logs,home,config,cache,state,data,runtime,sway}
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

# --- seed fake .desktop apps (same set as verify.sh) ------------------------
bash "$SCRIPT_DIR/lib/seed-desktop-apps.sh" "$XDG_DATA_HOME/applications" bench || exit 1

# --- seed settings.json / shell-state.json (no wizard, no telemetry) --------
# Same rationale as verify.sh — settings.json existing at all keeps the setup
# wizard away; telemetry/changelog popups disabled; shell-state marks the
# changelog/telemetry intro as seen. settingsVersion is read from
# Commons/Settings.qml (the single source): a stale number runs migrations,
# which rewrite the seed.
SEED_SV=$(sed -n 's/.*readonly property int settingsVersion: *\([0-9][0-9]*\).*/\1/p' "$REPO/Commons/Settings.qml")
cat > "$NOSD_CONFIG_DIR/settings.json" <<EOF
{"settingsVersion":$SEED_SV,"dock":{"hideMode":"keep-showing","onlySameOutput":false},"general":{"telemetryEnabled":false,"showChangelogOnStartup":false}}
EOF
cat > "$NOSD_CACHE_DIR/shell-state.json" <<'EOF'
{"changelogState":{"lastSeenVersion":"4.7.8"},"telemetry":{"instanceId":"bench"},"notificationsState":{"lastSeenTs":0}}
EOF

# --- minimal headless sway config -------------------------------------------
cat > "$WORK/sway/config" <<'EOF'
output * resolution 1920x1080 position 0 0
output * bg #1d2430 solid_color
EOF

# The shell imports Quickshell.Services.Keyring, which is only provided by the
# nosDshell fork. Keep QS_PKG overridable for upstream-only smoke tests, but
# benchmark the shipped runtime by default so the baseline exercises the real
# configuration instead of failing before the first metric.
PKGS="${QS_PKG:-quickshell-nosd-git} sway dbus grim pipewire wireplumber
font-google-noto font-google-noto-sans-cjk papirus-icon-theme adwaita-icon-theme
qtwayland qtmultimedia qt5compat qtimageformats coreutils python"

# --- inner script ------------------------------------------------------------
INNER="$WORK/inner-bench.sh"
cat > "$INNER" <<'INNEREOF'
#!/usr/bin/env bash
set -uo pipefail
cd "$WORK"

dbus-run-session -- bash <<'DBUSEOF'
set -uo pipefail

now_ms() { date +%s%3N; }

# Both separators are Logger.i("Shell", "---...") lines; counting lines keeps
# this robust against the ANSI colour codes Logger wraps them in.
ready_sep_count() { grep -c -- '---------------------------' "$LOG" 2>/dev/null || true; }

# Screen-centre crop hash: the launcher is fullscreen, the crop avoids the
# ticking bar clock, desktopWidgets are off and the wallpaper is static, so
# the centre changes iff a panel (or its fade) is on screen.
#
# The hash is only produced for a screenshot that actually exists: piping grim
# straight into md5sum would turn a failed capture into the well-known hash of
# the empty string, which is non-empty and would make two broken captures look
# like "the screen did not change".
CENTER_GEOM="760,390 400x300"
center_hash() {
  local shot="$WORK/crop.png"
  rm -f "$shot"
  grim -g "$CENTER_GEOM" "$shot" 2>/dev/null || return 0
  [ -s "$shot" ] || return 0
  md5sum < "$shot" | cut -d' ' -f1
}

# Scrub compositor-detection env inherited from the invoking session (verify.sh).
unset NIRI_SOCKET HYPRLAND_INSTANCE_SIGNATURE LABWC_PID
export XDG_CURRENT_DESKTOP=sway

QS_PID=""; SWAY_PID=""; PW_PID=""; WP_PID=""
cleanup() {
  [ -n "$QS_PID" ]   && { qs -p "$REPO" kill >/dev/null 2>&1; kill "$QS_PID" 2>/dev/null; }
  [ -n "$WP_PID" ]   && kill "$WP_PID" 2>/dev/null
  [ -n "$PW_PID" ]   && kill "$PW_PID" 2>/dev/null
  [ -n "$SWAY_PID" ] && { swaymsg exit >/dev/null 2>&1; kill "$SWAY_PID" 2>/dev/null; }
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
echo "SWAYSOCK=$SWAYSOCK WAYLAND_DISPLAY=$WAYLAND_DISPLAY" >&2
swaymsg "output HEADLESS-1 resolution 1920x1080 position 0 0" 2>/dev/null || swaymsg create_output 2>/dev/null
for EXTRA_OUT in $(swaymsg -t get_outputs 2>/dev/null | grep -o '"name":[[:space:]]*"[^"]*"' | grep -o '"[^"]*"[[:space:]]*$' | tr -d '"' | grep -v '^HEADLESS-1$'); do
  swaymsg "output $EXTRA_OUT disable" 2>/dev/null
done

# pipewire on the private bus so AudioService takes its normal startup path
pipewire    > "$WORK/logs/pipewire.log"   2>&1 & PW_PID=$!
wireplumber > "$WORK/logs/wireplumber.log" 2>&1 & WP_PID=$!
sleep 1

# --- metric 1: startup_ms ----------------------------------------------------
T0=$(now_ms)
qs -p "$REPO" > "$LOG" 2>&1 &
QS_PID=$!
STARTUP_MS=""
for i in $(seq 1 1500); do
  if [ "$(ready_sep_count)" -ge 2 ] 2>/dev/null; then
    STARTUP_MS=$(( $(now_ms) - T0 ))
    break
  fi
  kill -0 "$QS_PID" 2>/dev/null || { echo "FATAL: qs exited early — see $LOG" >&2; exit 1; }
  sleep 0.02
done
[ -n "$STARTUP_MS" ] || { echo "FATAL: shell never became ready in time" >&2; exit 1; }
echo "startup: ready after ${STARTUP_MS} ms (second log separator)" >&2

# sanity: IPC must answer once ready (not part of the timing)
qs -p "$REPO" ipc call state all >/dev/null 2>&1 || { echo "FATAL: IPC not answering after ready" >&2; exit 1; }

# settle: let the deferred-service Qt.callLater block + delayedInitTimer (1.5 s)
# finish so toggle measurements run against a steady shell
sleep 6

# --- metrics 3..9: the idle window --------------------------------------------
# Nothing in here talks to the shell: it reads /proc and the shell's own log,
# both passively. Definitions are in the header comment.
#
# The shell links libjemalloc.so.2, so jemalloc's MALLOC_CONF — not glibc's
# MALLOC_ARENA_MAX/… — is the knob that can move the memory metrics. Nothing is
# baked in here: the A/B run for Phase 0 measured no effect inside the run-to-run
# spread. Echo whatever the caller set so a comparison run documents itself.
echo "allocator env: MALLOC_CONF=${MALLOC_CONF:-<unset>} MALLOC_ARENA_MAX=${MALLOC_ARENA_MAX:-<unset>} MALLOC_MMAP_THRESHOLD_=${MALLOC_MMAP_THRESHOLD_:-<unset>}" >&2
IDLE_WINDOW="${NOSD_BENCH_IDLE_WINDOW:-5}"
python3 - "$QS_PID" "$IDLE_WINDOW" "$LOG" > "$WORK/idle-metrics.txt" <<'PYIDLE' || { echo "FATAL: idle sampling failed" >&2; exit 1; }
import os, re, sys, time

root_pid = int(sys.argv[1])
window = float(sys.argv[2])
log_path = sys.argv[3]

# QML-layer warnings: the engine's own scene warnings, our Logger.w lines, the
# `qs:@/qs/...` form Qt uses for warnings raised inside an image item, and the
# Process element failing to launch a helper. Quickshell's C++/portal warnings
# (qt.qpa.*, quickshell.*, polkit, the portal registration) are environment
# noise and stay out.
#
# Qt colourises the tag, so "WARN scene:" never appears literally in the log:
# the bytes are ESC[33m  WARN ESC[97m scene ESC[0m: ... Strip SGR sequences
# before matching — matching the raw line counts zero and reports a silent
# shell as a clean one.
ANSI_RE = re.compile(rb"\x1b\[[0-9;]*m")
WARN_RE = re.compile(rb"^\s*WARN (?:scene|qml):|^\s*WARN: (?:qs:@/qs/|Process failed to start)")


def comm(pid):
    try:
        with open("/proc/%d/comm" % pid, "rb") as fh:
            return fh.read().strip().decode("utf-8", "replace")
    except OSError:
        return "?"


def descendants(pid):
    """Every live descendant of pid (pid itself excluded), via ppid links."""
    kids = {}
    for name in os.listdir("/proc"):
        if not name.isdigit():
            continue
        try:
            with open("/proc/%s/stat" % name, "rb") as fh:
                data = fh.read()
            # comm carries spaces and parentheses: ppid sits after the last ')'
            ppid = int(data[data.rfind(b")") + 2:].split()[1])
        except (OSError, ValueError, IndexError):
            continue
        kids.setdefault(ppid, []).append(int(name))
    out, stack = [], list(kids.get(pid, ()))
    while stack:
        p = stack.pop()
        out.append(p)
        stack.extend(kids.get(p, ()))
    return out


def cpu_ns(pid):
    """/proc/<pid>/schedstat field 1: ns actually spent on a CPU."""
    try:
        with open("/proc/%d/schedstat" % pid, "rb") as fh:
            return int(fh.read().split()[0])
    except (OSError, ValueError, IndexError):
        return None


def kb(path, key):
    try:
        with open(path) as fh:
            for line in fh:
                if line.startswith(key):
                    return float(line.split()[1]) / 1024.0
    except OSError:
        pass
    return None


start_main = cpu_ns(root_pid)
if start_main is None:
    sys.exit("shell pid %d has no readable schedstat" % root_pid)

last = {root_pid: start_main}
main_ns = 0
tree_ns = 0
max_children = 0
child_names = []
log_off = os.path.getsize(log_path)
warns = 0

t0 = time.monotonic()
while True:
    time.sleep(0.5)
    kids = descendants(root_pid)
    pids = [root_pid] + kids
    if len(kids) > max_children:
        max_children = len(kids)
        child_names = sorted(comm(p) for p in kids)
    cur = {}
    for p in pids:
        v = cpu_ns(p)
        if v is not None:
            cur[p] = v
    for p, v in cur.items():
        prev = last.get(p)
        if prev is not None and v >= prev:
            delta = v - prev
            tree_ns += delta
            if p == root_pid:
                main_ns += delta
    # Drop exited pids: a recycled pid would otherwise inherit a stale
    # baseline and be credited with the new process's whole lifetime.
    last = cur
    if time.monotonic() >= t0 + window:
        break
elapsed = time.monotonic() - t0
if elapsed <= 0:
    sys.exit("idle window collapsed")

# Everything the shell logged during the window, counting only complete lines
# (a half-written line stays for the next read).
with open(log_path, "rb") as fh:
    fh.seek(log_off)
    chunk = fh.read()
end = chunk.rfind(b"\n")
if end >= 0:
    warns = sum(1 for line in chunk[:end].split(b"\n")
                if WARN_RE.search(ANSI_RE.sub(b"", line)))

# Diagnostic only (stderr): which helpers were alive during the window.
print("idle children at max: %d %s" % (max_children, " ".join(child_names)), file=sys.stderr)

status = "/proc/%d/status" % root_pid
rss = kb(status, "VmRSS:")
swap = kb(status, "VmSwap:")
pss = kb("/proc/%d/smaps_rollup" % root_pid, "Pss:")
if rss is None or swap is None or pss is None:
    sys.exit("shell pid %d memory readback failed (rss=%s swap=%s pss=%s)"
             % (root_pid, rss, swap, pss))

pct = lambda ns: ns / (elapsed * 1e9) * 100.0
for key, value in (
        ("idle_cpu_pct", "%.2f" % pct(main_ns)),
        ("idle_tree_cpu_pct", "%.2f" % pct(tree_ns)),
        ("idle_rss_mb", "%.1f" % rss),
        ("idle_pss_mb", "%.1f" % pss),
        ("idle_swap_mb", "%.1f" % swap),
        ("child_proc_count", "%d" % max_children),
        ("qml_warn_count", "%d" % warns),
):
    print("%s=%s" % (key, value))
PYIDLE
echo "idle window ${IDLE_WINDOW}s: $(tr '\n' ' ' < "$WORK/idle-metrics.txt")" >&2

# calibration (diagnostic only, stderr): median round trip of a no-op IPC call
# — the fixed `qs ipc` client-process cost that every panel_toggle_ms sample
# carries on top of the actual shell-side open latency.
IPC_OH=""
for r in 1 2 3; do
  T=$(now_ms)
  qs -p "$REPO" ipc call state all >/dev/null 2>&1
  IPC_OH="$IPC_OH$(( $(now_ms) - T ))
"
done
IPC_OH_MED=$(printf '%s' "$IPC_OH" | sort -n | sed -n '2p')
echo "ipc_overhead(state all) median: ${IPC_OH_MED} ms (included in every panel_toggle_ms sample)" >&2

# --- metric 2: panel_toggle_ms ------------------------------------------------
# NOSD_BENCH_PANEL picks which panel the toggle metric drives:
#   launcher (default) — fullscreen launcher, centre crop
#   controlCenter      — DDE control centre, right-side crop (panel spans
#                        roughly x>=1440 on the 1920x1080 headless output)
PANEL_TARGET="${NOSD_BENCH_PANEL:-launcher}"
case "$PANEL_TARGET" in
  launcher)      IPC_TARGET="launcher";      CENTER_GEOM="760,390 400x300" ;;
  controlCenter) IPC_TARGET="controlCenter"; CENTER_GEOM="1500,450 300x300" ;;
  *) echo "FATAL: unknown NOSD_BENCH_PANEL '$PANEL_TARGET' (launcher|controlCenter)" >&2; exit 1 ;;
esac
echo "panel target: $IPC_TARGET, crop: $CENTER_GEOM" >&2

BASE=$(center_hash)
[ -n "$BASE" ] || { echo "FATAL: baseline screenshot failed" >&2; exit 1; }

open_ms() { # echoes the measured open latency, fails (rc 1) on timeout
  local t0 cur
  t0=$(now_ms)
  qs -p "$REPO" ipc call "$IPC_TARGET" toggle >/dev/null 2>&1
  for i in $(seq 1 100); do
    cur=$(center_hash)
    if [ -n "$cur" ] && [ "$cur" != "$BASE" ]; then
      echo $(( $(now_ms) - t0 ))
      return 0
    fi
    sleep 0.01
  done
  return 1
}
close_and_wait() { # close, then poll until the centre is back to wallpaper
  qs -p "$REPO" ipc call "$IPC_TARGET" toggle >/dev/null 2>&1
  for i in $(seq 1 100); do
    local cur; cur=$(center_hash)
    [ "$cur" = "$BASE" ] && break
    sleep 0.01
  done
  sleep 0.3
}

# warm-up open/close: pays the cold delegate/icon caches, not measured
open_ms >/dev/null || { echo "FATAL: warm-up open timed out" >&2; exit 1; }
close_and_wait

SAMPLES=""
for r in 1 2 3; do
  V=$(open_ms) || { echo "FATAL: measured open #$r timed out" >&2; exit 1; }
  echo "panel_toggle round $r: ${V} ms" >&2
  SAMPLES="$SAMPLES$V
"
  close_and_wait
done
MEDIAN=$(printf '%s' "$SAMPLES" | sort -n | sed -n '2p')
echo "panel_toggle samples(ms): $(printf '%s' "$SAMPLES" | tr '\n' ' ')median=$MEDIAN" >&2

# --- metrics land in a file; the outer script owns stdout --------------------
# All-or-nothing: an incomplete idle sample aborts the round instead of
# emitting a partial metric set that a caller could read as a real result.
[ "$(wc -l < "$WORK/idle-metrics.txt" 2>/dev/null || echo 0)" -eq 7 ] \
  || { echo "FATAL: idle metrics incomplete — see $WORK/idle-metrics.txt" >&2; exit 1; }
{
  printf 'metric: startup_ms = %s\nmetric: panel_toggle_ms = %s\n' "$STARTUP_MS" "$MEDIAN"
  while IFS='=' read -r idle_key idle_value; do
    printf 'metric: %s = %s\n' "$idle_key" "$idle_value"
  done < "$WORK/idle-metrics.txt"
} > "$METRICS"
echo "metrics written to $METRICS" >&2
DBUSEOF
INNEREOF
chmod +x "$INNER"

export WORK REPO LOG METRICS
# stdout is reserved for the metric lines re-emitted below; everything the
# inner run prints (including dbus-activated helpers) already goes to stderr
# or log files.
# shellcheck source=lib/pkgenv.sh
. "$SCRIPT_DIR/lib/pkgenv.sh"
nosd_pkg_run "$PKGS" bash "$INNER" >&2
STATUS=$?
if [ "$STATUS" -ne 0 ] || [ ! -s "$METRICS" ]; then
  echo "FATAL: benchmark round failed (status $STATUS), see $WORK/logs/" >&2
  exit 1
fi
cat "$METRICS"
exit 0
