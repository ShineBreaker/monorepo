#!/usr/bin/env bash
# Performance benchmark for nosDshell — one invocation = one measurement round.
#
# Usage:
#   Scripts/test/bench.sh            # run one round, print the metric lines
#   NOSD_BENCH_DIR=/tmp/x Scripts/test/bench.sh
#   NOSD_BENCH_IDLE_WINDOW=5 Scripts/test/bench.sh   # idle window seconds
#   NOSD_BENCH_REPO=/path/to/old-shell-source Scripts/test/bench.sh
#       # 对照组：种子（settingsVersion）与 `qs -p` 取该目录的 shell 源码，
#       # 采样器（lib/bench-idle.py）、夹具测试与本脚本的其它辅助仍取本脚本
#       # 所在仓库，两面口径因此完全一致。旧版布局里的额外二进制
#       # （tools/*/target/release 之类）由调用者自己加进 PATH；本脚本只按被测
#       # 仓库里存在与否补 PATH 与 QML_IMPORT_PATH，不猜旧布局。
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
#   metric: idle_tree_rss_mb = <float>
#   metric: idle_pss_mb = <float>
#   metric: idle_tree_pss_mb = <float>
#   metric: idle_swap_mb = <float>
#   metric: idle_tree_swap_mb = <float>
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
#     在一个不被打扰的窗口（NOSD_BENCH_IDLE_WINDOW 秒，默认 5）内测量：窗口
#     在 6 s 稳定期之后开始，在第一次打开面板之前结束。此时没有我们的 IPC
#     调用在途，启动器处于关闭状态，读 /proc 完全被动——采样期间不触碰 shell。
#     窗口是这些数字能在轮次之间比较的前提：一直重复的告警或定时器（隐藏的
#     面板还在转、图片一直加载失败）会落在有界区间里，而不是变成一个随本轮
#     耗时增长的计数。只比较 NOSD_BENCH_IDLE_WINDOW 相同的轮次：下面每个空闲
#     指标都是每窗口值。这里不设阈值，由调用方比较轮次。
#
#     采样器在 Scripts/test/lib/bench-idle.py，夹具测试是
#     Scripts/test/test-bench-idle.py（假 /proc 树，每轮 bench.sh 开始前都会
#     自动跑一次）。采样口径与观察边界（轮询粒度、短命子进程、不可读文件、
#     窗口计时起点）只在那个文件的模块文档里定义，这里不复制，避免两处漂移。
#
#     idle_cpu_pct       主进程在整个窗口内的 CPU 时间，按单核百分比计，对
#                        /proc/<pid>/task/*/schedstat 第一字段（真正落在 CPU
#                        上的纳秒数）的每个线程求和。/proc/<pid>/schedstat
#                        只有主线程，会漏掉 QSGRenderThread 这类渲染/工作线程；
#                        /proc/<pid>/stat 的 utime+stime 以 10 ms 为刻度，分辨
#                        不出几个百分点的空闲负载。多线程负载可以超过 100 %。
#     idle_tree_cpu_pct  同一套全线程求和，范围是 shell 进程树：shell 加全部
#                        后代，每个进程/线程恰好算一次（进程领导者是 status
#                        中 Tgid 等于自身 pid 的条目，线程不会被当成子进程再
#                        算一遍）。每线程差值以 (pid, 进程启动时间, tid) 为键，
#                        复用的 pid 不会继承旧基线。短命子进程见采样器文档。
#     idle_rss_mb        窗口结束时主进程的 VmRSS。
#     idle_pss_mb        主进程 smaps_rollup 的 Pss——共享页按使用方均摊，是
#                        shell 的真实占用，而不是把每个共享 Qt 页按映射各算
#                        一次的数字。
#     idle_swap_mb       窗口结束时主进程的 VmSwap。
#     idle_tree_rss_mb   窗口结束时 shell 进程树（主进程加全部后代）的 VmRSS
#     idle_tree_pss_mb   之和 / Pss 之和 / VmSwap 之和，单位与上面三个主进程
#     idle_tree_swap_mb  指标相同。只看主进程会把 daemon、helper 这类子进程的
#                        内存漏掉；RSS 会重复计算共享页，PSS 按使用者分摊。
#                        主进程三个读数（旧指标语义完全不变）之外，每个进程要
#                        VmRSS、VmSwap、Pss 三项齐全才计入合计：读不全的子进程
#                        将 pid 写进 stderr 并放弃整轮，不报偏低的合计。
#                        僵尸已释放地址空间，跳过而非算缺失。内存是窗口结束时
#                        的一次瞬时快照，和 child_proc_count 一样不能用来断言
#                        窗口内没有 fork。
#     child_proc_count   各采样时刻观测到的 shell 存活后代数（不含 shell 自身
#                        与僵尸，线程不算进程），取采样最大值：循环重启的子进程
#                        躲不过相邻两次采样，但完全活在两次轮询之间的子进程观测
#                        不到。它是采样下界，不是 fork 计数：0 只说明每次快照都
#                        没撞上，不能证明没有 fork。子进程名打在 stderr 上作诊断。
#     qml_warn_count     窗口起止字节偏移之间 shell 日志里 QML 层发出的完整
#                        WARN 行：`WARN scene:`、`WARN qml:`（我们的 Logger.w）、
#                        `WARN: qs:@/qs/…` 和 `WARN: Process failed to start`
#                        （QML Process 元素起不来的 helper，例如缺 wlsunset）。qs
#                        的 stdout 和 stderr 都重定向到 $LOG，两路一起归一化；
#                        Qt 会给标签上色，所以匹配前先去掉 ANSI SGR 序列（否则
#                        `WARN scene:` 永远匹配不到，告警风暴会读成 0）。起始
#                        位置在窗口偏移之前的行不计入，窗口末尾没写完的行不做
#                        猜测。Quickshell 自己的 C++/portal 噪声（qt.qpa.*、
#                        quickshell.*、polkit、portal 注册）随环境而定且每轮
#                        相同，故意不计。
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
# 本脚本所在仓库：采样器、夹具测试与 lib/* 始终取这里，对照旧 shell 时两边的
# 测量口径才是同一套。
SCRIPT_REPO="$(cd "$SCRIPT_DIR/../.." && pwd)"
# 被测 shell 源目录：种子（Commons/Settings.qml 的 settingsVersion）与
# `qs -p` 取它。默认是本仓库，可用 NOSD_BENCH_REPO 指向只读旧 shell 源树。
REPO="${NOSD_BENCH_REPO:-$SCRIPT_REPO}"
if [ ! -f "$REPO/Commons/Settings.qml" ]; then
  echo "refusing to run: 被测 shell 源目录 '$REPO' 里没有 Commons/Settings.qml（NOSD_BENCH_REPO?）" >&2; exit 2
fi
REPO="$(cd "$REPO" && pwd)" || exit 2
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
PKGS="${QS_PKG:-quickshell-nosd-git} nosd-daemon nosd-qml-bridge sway dbus grim pipewire wireplumber
font-google-noto font-google-noto-sans-cjk papirus-icon-theme adwaita-icon-theme
qtwayland qtmultimedia qt5compat qtimageformats coreutils python"

# --- inner script ------------------------------------------------------------
INNER="$WORK/inner-bench.sh"
cat > "$INNER" <<'INNEREOF'
#!/usr/bin/env bash
set -uo pipefail
cd "$WORK"

# 在 guix shell 内部（它会重排 PATH/QML_IMPORT_PATH）优先使用被测 shell 检出
# 的 nosd-daemon 和 bridge 插件，避免测到旧构建的 Guix 包。路径按被测仓库
# 是否存在来探测；旧布局的 tools/*/target/release 由调用者自己加进 PATH。
for _b in release debug; do
  if [ -x "$REPO/rust/target/$_b/nosd-daemon" ]; then
    export PATH="$REPO/rust/target/$_b:$PATH"
    break
  fi
done
if [ -f "$REPO/bridge/build/qml/Nosd/Core/libnosd_core_plugin.so" ]; then
  export QML_IMPORT_PATH="$REPO/bridge/build/qml${QML_IMPORT_PATH:+:$QML_IMPORT_PATH}"
fi

# 每轮基准开始前在私有 guix 包环境（nosd_pkg_run）里跑一次采样器夹具测试：
# 采样逻辑或边界退化时直接失败退出，本轮不产出任何指标行，不依赖人工记忆，
# 也不改 lint / just 门禁。夹具取自本脚本所在仓库（SCRIPT_REPO），不随
# NOSD_BENCH_REPO 换版本。
python3 "$SCRIPT_REPO/Scripts/test/test-bench-idle.py" >&2 \
  || { echo "FATAL: bench-idle 采样器夹具测试失败，本轮不产出指标" >&2; exit 1; }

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
# 采样器同样取自 SCRIPT_REPO：对照组只换被测 shell，不换测量口径。
python3 "$SCRIPT_REPO/Scripts/test/lib/bench-idle.py" \
  "$QS_PID" "$IDLE_WINDOW" "$LOG" > "$WORK/idle-metrics.txt" \
  || { echo "FATAL: 空闲采样失败" >&2; exit 1; }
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
[ "$(wc -l < "$WORK/idle-metrics.txt" 2>/dev/null || echo 0)" -eq 10 ] \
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

export WORK SCRIPT_REPO REPO LOG METRICS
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
