# term-mania

终端 osu!mania 固定轨道铺面游玩器（Linux-first）。高帧率、低延迟、无撕裂；
支持真人游玩与 autoplay，判定窗口与 ACC 规则与 osu! 官方一致，autoplay 可稳定
取得理论满分（100% ACC / 全 MAX）。

## 构建

开发环境由 Guix 声明（`manifest.scm`），所有构建/测试/运行命令经 `just` 包装：

```sh
just env        # 进入开发环境（guix shell）
just build      # debug 构建
just gate       # 质量门禁：build + clippy -D warnings + test
just release    # release 构建（lto + strip）
just test       # 全部测试
```

本机 Guix System 的 `/var/guix` 与 `$HOME` 为只读挂载，`justfile` 已封装：
`GUIX_STATE_DIRECTORY`、`GUIX_DAEMON_SOCKET`、`CARGO_HOME`、`RUSTFLAGS=-Clinker=gcc`
（gcc-toolchain 不提供 `cc` 符号）。新终端请用 `just env` 进入。

evdev 后端为 feature-gated：

```sh
just run --features evdev -- play --input-backend evdev <chart.osu>   # 调试
cargo build --release --features evdev
```

## 用法

```sh
term-mania play <chart.osu>                 # 真人游玩（d/f/j/k 4K；s/d/f/space/j/k/l 7K）
term-mania autoplay <chart.osu>             # 自动游玩（同一判定管线）
term-mania menu [dir]                       # 选曲菜单（扫描目录递归 *.osu）
term-mania replay <file.tmr>                # 回放录制（无头，确定性）
term-mania clock-test <chart.osu> --seconds 30 [--no-audio]
term-mania calibrate [--bpm 120]           # offset 校准：跟拍按键 → 统计 → 写入 config.toml
```

游玩内快捷键：

| 键                      | 功能                             |
| ----------------------- | -------------------------------- |
| d/f/j/k（4K）/ 7K 键位  | 按下/松开音符键                  |
| Esc                     | 暂停/恢复（音频停流 + 时钟冻结） |
| q / Ctrl+C              | 退出（任意时刻，含结算屏）       |
| r（暂停菜单）/ 结算屏 R | 重试本谱                         |
| F3                      | 帧时间直方图 + hitsound 触发延迟 |
| `-` / `=`               | 实时微调判定 offset（±1ms）      |
| `_` / `+`（Shift）      | 实时微调判定 offset（±10ms）     |

游玩中 HUD 状态行显示 `offset:`（当前 **audio** 实时值，即 `-`/`=` 调整量，不含 visual）
与 `dev:`（平均带符号命中偏差，公式含 audio+visual；按视觉打谱时 visual 抵消，调 audio 使 dev→0 即最优；或用 `calibrate` 命令直接测量）。

游玩结束自动录制回放到 `replays/`（.tmr：JSON lines，首行 `#chart:` 指向铺面）。

## 配置（config.toml）

```toml
[game]
target_fps = 60            # 60 或 120
scroll_speed = 20.0
audio_offset_ms = 0.0      # 正 = 判定提前（按键需更早）；负 = 判定延后。建议用 calibrate 命令校准
visual_offset_ms = 0.0     # 音画同步：note 视觉与判定窗口**一起**提前/延后（按视觉打谱时与 audio 抵消，命中精度由 audio 决定）
ln_release_leniency_ms = 0.0
volume_master = 0.8
volume_music = 0.7
volume_hitsound = 1.0
fail_enabled = true

[keys.4k]
lanes = ["d", "f", "j", "k"]

[keys.7k]
lanes = ["s", "d", "f", "space", "j", "k", "l"]

[windows]                  # 省略则用 OD 公式（半宽 ms）
# max = 16.5

[input]
backend = "auto"           # auto | kitty | evdev

[colors]                   # 轨道颜色自定义（每轨 "r,g,b" 或 "#rrggbb"，不足循环）
lanes = ["255,80,80", "80,160,255", "255,210,80", "80,255,160", "255,130,255", "80,230,255", "255,160,80", "180,180,255", "255,255,255"]
```

### 自定义

- **判定线位置**：`[game] judge_line_offset`（行，**负 = 上移**；默认 0 在底部，只有上移空间）——不同习惯的玩家可把判定线移到屏幕中部附近
- **轨道颜色**：`[colors] lanes` 每轨一色（"r,g,b" 或 "#rrggbb"），不足循环；note、receptor、判定字统一使用
- **receptor 按下反馈**：轨道被按下时键床自动变暗（LN 按住期间持续，Tap 按下瞬间）

### 偏移校准方法（音画分离）

**两个偏移分工明确**（判定总偏移 = `audio_offset_ms + visual_offset_ms`）：

| 配置项             | 作用                                                                                         | 怎么调                                                           |
| ------------------ | -------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| `visual_offset_ms` | **音画同步**：note 视觉位置与判定窗口**一起**提前/延后（调它按视觉打谱判定跟随，不影响命中） | 调到 note 到线时刻与音乐节拍对齐                                 |
| `audio_offset_ms`  | **玩家个人判定微调**（`calibrate` 校准值）                                                   | `term-mania calibrate` 或游戏内 `-`/`=`（HUD `dev:` ≈ 0 即最优） |

**`term-mania calibrate`**（不依赖音频设备，节拍器跟拍 30 次）：

1. 界面中央判定线上每拍闪现 `●`（默认 120 BPM，`--bpm` 可调）；
2. 看到 `●` 立即按任意字母/数字键；同拍重复按键丢弃；
3. 完成后显示 `mean`/`std` 与**建议 `audio_offset`**（= -mean：判定窗口延后到实际按键时刻）；
4. 按 Enter 写入 config.toml（保留其它字段与注释），q 放弃。

**游戏内微调**：`-`/`=`（±1ms）、`_`/`+`（±10ms）实时调整 `audio_offset`；
HUD 状态行 `offset:` 显示当前值、`dev:` 显示平均命中偏差（含 visual）——调到 ≈ 0 即最优。

**语义**：`audio_offset_ms` 正值 = 判定提前（按键需更早）；负值合法（判定延后）。
`visual_offset_ms` 同时作用于视觉与判定——玩家按视觉打谱时两者抵消，
判定精确由 `audio_offset` 控制，因此**校准值在任何 `visual_offset` 下都直接生效**。

### 帧率

- `target_fps`：渲染目标帧率（默认 60；120 需要终端能跟上，60Hz 终端设 120 无益反而增加输出压力）
- **自适应**：帧处理耗时（含终端输出）持续超帧周期 60% → 自动降帧（120→60→30），
  画面更流畅；若帧率长期低于目标但处理耗时正常（音频回调抢占 CPU）→ 自动停音频降级墙钟
- 日志每 5s 输出 `fps / work_ms（帧处理耗时）/ p50 / p95 / p99 / max_ms（帧间隔分布）`，
  定位卡顿用 `work_ms`：大 = 终端/输出慢；小但 fps 低 = 音频回调抢占

## 终端兼容矩阵（实测/白名单）

| 终端            | Kitty 键盘协议               | DEC 2026 同步 | 备注                                                     |
| --------------- | ---------------------------- | ------------- | -------------------------------------------------------- |
| kitty           | ✓                            | ✓             | 推荐                                                     |
| foot            | ✓                            | ✓             |                                                          |
| WezTerm         | ✓                            | ✓             |                                                          |
| Alacritty ≥0.13 | ✓                            | ✓             |                                                          |
| Ghostty         | ✓                            | ✓             | 2026+增量异常时用 `--full-redraw`                        |
| tmux            | 需 `set -g extended-keys on` | 部分          | 协议不透传时降级普通模式（LN 尾判不可靠，HUD 有 ⚠ 警告） |
| 其它            | ✗ 降级                       | ✗             | LN 尾判靠超时 Miss 兜底                                  |

能力探测为白名单制；降级不崩溃，HUD 明示能力缺失。

## evdev udev 规则（可选低延迟后端）

```udev
SUBSYSTEM=="input", KERNEL=="event*", ATTRS{name}=="*", MODE="0660", GROUP="input", TAG+="uaccess"
```

安装后重插键盘；`play --input-backend evdev`（或 config `backend = "evdev"`）。
权限失败会自动回落 Kitty。evdev 输入→判定延迟 < 2 ms（内核时间戳 + poll 阻塞，无轮询延迟）。

## 与 osu! 官方行为的有意差异（v1.0）

1. LN 尾判窗口 = Tap 窗口（osu!lazer 为 Tap 的 2×；stable 与 Tap 相同），
   可用 `ln_release_leniency_ms` 放宽。
2. 简化 ScoreV2 = `round(acc × 1_000_000)`，无 combo 分段权重；ACC 公式与官方一致
   （320 分制，LN 计 2 次判定）。
3. hitsound 最小可用：样本存在则播，否则静默（无 keysound 继承链）。
4. 血条为查表近似（Miss −0.08 / 命中 +0.01），非官方 HP 公式。
5. 滚动速度常数 K 为推导值（SCROLL_K=0.36），无 osu 客户端对照校准，手感可能有差。
6. 帧率指标（60fps、p99 抖动 < 2ms）仅 Linux 强制；macOS/Windows 尽力降级。

## 测试素材

`test/*.osz` 为本地素材（不入库）。解压：

```sh
just unpack "test/xxx.osz"     # → target/charts/<name>/
```
