# term-mania — Agent 实施规范（AGENTS.md）

> 本文件是项目跨会话的**经验沉淀与实施约束**，是后续 agent 修改本项目前的必读，**如果需要的话，请务必及时更新**。
> 所有事实均经源码核对（`crates/`、`justfile`、`config.toml`）。修改判定/渲染/滚动语义后，务必同步本文件并跑 `just gate`。
> 界面与交互设计遵循 [全局设计准则](../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

## 目录

1. [项目概览](#1-项目概览)
2. [构建与环境](#2-构建与环境)
3. [架构边界与分层规则](#3-架构边界与分层规则)
4. [判定系统语义（核心不变量）](#4-判定系统语义核心不变量)
5. [渲染系统约束](#5-渲染系统约束)
6. [输入系统约束](#6-输入系统约束)
7. [配置参考](#7-配置参考configtoml)
8. [测试与诊断](#8-测试与诊断)
9. [诊断与日志](#9-诊断与日志)
10. [已知陷阱与约定](#10-已知陷阱与约定)
11. [关键文件速查](#11-关键文件速查)

---

## 1. 项目概览

**term-mania** 是一个 Linux-first 的终端 osu!mania 固定轨道铺面游玩器（Rust + ratatui + cpal）。核心目标：高帧率、低延迟、无撕裂；判定窗口与 ACC 规则对齐 osu! 官方；autoplay 可稳定取得理论满分（100% ACC / 全 MAX）。

- 单 crate 二进制，入口 `crates/main.rs`（bin 名 `term-mania`），edition 2021，MITNC-1.0。
- 技术栈：`ratatui 0.30`（渲染）、自研 `BufferedBackend`（`render/backend.rs`）、`crossterm 0.29`（终端控制）、`cpal 0.18` + `symphonia 0.6`（音频解码/播放；重采样用 `rubato 5`）、`clap 4`（CLI）、`tracing`（日志）。
- 子命令：`play` / `autoplay` / `menu` / `replay` / `clock-test` / `calibrate`。
- evdev 后端为 feature-gated（`--features evdev`）。
- release profile：`lto=true`、`codegen-units=1`、`strip=true`。

## 2. 构建与环境

### 2.1 强制：Guix + just 包装

**所有构建/测试/运行命令必须经 `just` 包装**，它会注入 Guix System 只读挂载的绕过环境变量：

```sh
just env       # 进入交互式开发环境（rust/cargo/clippy/alsa/pkg-config 齐备）
just build     # debug 构建
just release   # release 构建（lto + strip）
just check     # cargo check（快速类型检查）
just test      # 全部测试
just clippy    # clippy -D warnings（里程碑验收硬门禁）
just fmt-check # fmt --check
just fmt       # 自动格式化
just gate      # build + clippy + test（全量质量门禁，提交前必跑）
```

`justfile` 内置 `gx` 宏统一注入：

```sh
GUIX_STATE_DIRECTORY=$HOME/.cache/guix-state          # guix 临时 profile 写入处
GUIX_DAEMON_SOCKET=/var/guix/daemon-socket/socket    # 重指真实 socket
CARGO_HOME=$HOME/.cache/cargo                        # crate registry/缓存
RUSTFLAGS=-Clinker=gcc                               # gcc-toolchain 无 cc 符号
```

### 2.2 运行命令

```sh
just play "<chart.osu>"          # 真人游玩（路径自动加引号）
just autoplay "<chart.osu>"      # autoplay 预览
just clock "<chart.osu>" 10      # clock-test（可加 --no-audio 无声卡验收）
just run -- <任意参数>            # 透传（含空格路径需自带引号，见 justfile 注释）
just unpack "test/xxx.osz"       # 解压 .osz 到 target/charts/<name>/
```

## 3. 架构边界与分层规则

```
crates/
├── main.rs          入口：CLI 解析、日志初始化、子命令分发
├── main_loop.rs     游玩帧循环主控（held_at、autoplay 注入、miss_scan 调度、
│                    暂停/恢复、结算屏；<1000 行）
├── frame_pacer.rs   FramePacer：绝对时间帧 pacing + 自适应降/升帧状态机
│                    + fps 窗口统计（window 可注入，单测驱动）
├── menu.rs          选曲菜单子命令（扫描/列表/进 run_play）
├── clock_test.rs    clock-test 子命令（音频时钟验收）
├── util.rs          公共工具：mono_now_ns、supported_terminal（统一白名单）、
│                    TerminalGuard（TUI RAII）、lock_recover（Mutex 中毒恢复）、
│                    显示宽度文本布局（is_fullwidth/disp_width/truncate_disp/
│                    line_centered/fill_rect）
├── offset.rs        Offset 偏移配置（audio/visual 分解 + judge_offset 合成，
│                    音画同步语义的统一 owner）
├── chart/
│   └── scroll.rs    滚动积分表（pos_at）⚠ 修改前必读
├── judge/mod.rs     判定引擎（Tap/Hold、missed、settled_hits、windows、judge_offset 内部闭合）
├── render/
│   ├── backend.rs   自研 BufferedBackend（单次 write、DEC2026、push_dec_* 无堆分配）
│   ├── playfield.rs note 渲染、receptor、miss 灰色、滚动线
│   ├── overlays.rs  暂停模态 + 结算面板（纯绘制）
│   └── hud.rs       判定字气泡、状态行、分数/ACC
├── input/
│   ├── mod.rs       SongClock trait（pause/resume 默认空实现）、InputThread、ControlEvent
│   ├── sim.rs       SimClock 墙钟模拟时钟（SongClock 实现，降级路径）
│   ├── kitty.rs     Kitty 协议后端（默认）
│   └── evdev.rs     evdev 内核后端（feature-gated）
├── audio/clock.rs   AudioClock（pause/resume 冻结 song_pos）
├── autoplay.rs      autoplay 事件规划与 due 注入
├── replay.rs        .tmr 回放录制/重放（确定性）
├── calibrate.rs     offset 校准模式
└── config.rs        Config 解析、parse_color、save_audio_offset_ms
```

**分层规则（修改时严格遵守）：**

- **判定逻辑只属 `judge/mod.rs`**：窗口判定、miss/settled 记录、出队。`main_loop.rs` 只负责调度（注入事件、调 `miss_scan`）。
- **offset 语义的 owner 是 `offset.rs` 的 `Offset`（main_loop 持有）**：`judge_offset()` 合成值通过 `Judge::new` / `set_judge_offset` 下沉到 Judge **内部闭合**——`handle_event(event)` 无 offset 参数，`miss_scan(song_pos)` 传未加偏移的原始时刻（内部自加）。游戏内微调走 `offset.adjust_audio(d)` + `judge.set_judge_offset(...)` 成对调用。
- **`judge_line_offset` 只影响渲染（`render/`），不改变判定时刻**（`judge/mod.rs` 完全不感知它）。
- **视觉位置只受 `visual_offset_ms` 影响**：渲染用 `visual_pos = song_pos + visual_offset_ms`（从 `offset.visual_offset_ms()` 读），与判定的 `song_pos + judge_offset` 分离。
- **输出字节流在 `render/backend.rs`**：渲染/颜色 bug 的根因常在此层（如 `push_dec_u8` 漏十位导致串色），而非 render 层（见 §8.2 诊断层级）。
- **帧循环 song_pos 基准是 `clock.wall_to_song_ms(Instant::now())`（插值）**：直读 `song_pos_ms()` 的粒度是音频回调周期（设备默认缓冲常 ≥10ms，大于 120fps 帧周期 8.3ms）→ 连续帧读到重复值，note 动画台阶式顿挫（fps 日志反映不出——帧间隔完美但位置不平滑）。插值基准纳秒粒度连续、斜率=实际播放速率。**唯一例外是健康检查**：回调冻结检测必须用直读值（插值外推会按旧斜率继续走，掩盖冻结）。

## 4. 判定系统语义（核心不变量）

### 4.1 判定线对齐（数学保证）

note 底端到达判定线 = MAX 窗口中心，即 `song_pos == note.time`：

```
head_bottom_px = judge_px - (map.pos_at(note.time) - pos_now)
```

`judge_row = (area.bottom() - 3 + offset).clamp(area.y + 4, area.bottom() - 3)`。`judge_line_offset` 只移动视觉判定线，**不改 note 到线时刻**。

### 4.2 Tap 行为

- **判定即消失**：`song_pos >= note.time` 后不再绘制（不穿过判定线下落）。
- 命中即记入 `settled_hits: HashSet<(u8, u64)>`，渲染端立即消隐。
- 判定字显示在判定线上方 2 行（`JudgementBubble` y = `judge_row - 2`）。

### 4.3 Hold（LN）行为：release 即时尾判 + 超时兜底

头判命中后进入 `Holding`（音符**停留**在判定线，头/身/尾不穿过）。**不再每帧轮询按住态**（旧 `finish_hold` 轮询在 release 不可信时会因 `held_pressed` 恒真而抢判 MAX，导致「松开不 miss / 到尾白嫖 MAX」bug，已删除）。

| 路径               | 触发条件                                                  | 行为                                                                       |
| ------------------ | --------------------------------------------------------- | -------------------------------------------------------------------------- |
| `handle_event(Up)` | release 可信（kitty 协议启用 / evdev）                    | 按松开时刻窗内尾判（提前松开=miss，窗内=命中→`settled_hits`）              |
| `miss_scan`        | release 缺失/不可信（普通 Kitty、tmux 不透传、暂停丢 Up） | 到 `end_time + W_miss` 兜底判 Miss（→`missed`，兑现 HUD「LN 尾判靠超时」） |

- 命中/miss 后音符立即出队，**同一 hold 不可恢复**。
- 关键测试：`hold_release_missing_falls_back_to_timeout_miss`、`hold_release_reliable_settles_to_settled_hits`、`tap_hit_records_settled_hits`。

### 4.4 Miss 反馈

- 已判 Miss 的音符整体变灰（RGB 110,110,110），含头/身/尾 + 后续滚动直到 `end_time`。
- `missed: HashSet<(u8, u64)>`，键为 `(lane, note.time_ms)`。**三种 miss 均记入**：头超时、尾判 miss（松开超窗）、尾超时（兜底）。

### 4.5 输入事件与偏移

- `judge_time = event.song_time_ms + judge_offset`（偏移在 Judge 内部闭合：`handle_event(event)` 无 offset 参数，`miss_scan(song_pos)` 传未加偏移的原始时刻）。
- `judge_offset = config.game.audio_offset_ms + config.game.visual_offset_ms`（`offset.rs` 的 `Offset` 持有并合成，微调用 `adjust_audio` 后 `judge.set_judge_offset` 同步）：
  - `visual_offset_ms`：音画同步，note 视觉与判定窗口**一起**移动（按视觉打谱判定跟随，不影响命中精度）。
  - `audio_offset_ms`：玩家个人判定微调（`calibrate` 校准值 / 游戏内 `-`/`=`）。
- autoplay 完美玩家适配偏移：注入事件时间戳 = `note.time - judge_offset`（`due` 只控注入时机，Judge 内部再加偏移 → **无双重偏移**；「一减一加」是成对不变量，改动须同步）。

## 5. 渲染系统约束

### 5.1 轨道滚动背景

- 首红线前 `pos_at` 按首段速率**反向外推**（`p0 + slope * (t - t0)`，负方向延伸）→ 开头 note 从顶部自然滚下（见 `chart/scroll.rs` 测试 `before_first_point_extrapolates_backwards`）。
- 滚动线 `offset = pos_now.rem_euclid(SCROLL_LINE_SPAN)` —— **必须用 `rem_euclid`**（兼容负值），`%` 会出错。

### 5.2 Receptor 反馈

- **按下瞬间变暗约 100ms**（短反馈，非按住持续变暗）。
- `held_at[lane] = Down 时刻 / Up 清除`；渲染判 `pressed = 按下距今 < 100ms`。
- 判定线下方至屏幕底全部填充轨道色（顶行亮色 + 下方 tint 暗色）。

### 5.3 轨道颜色

- `[colors] lanes = ["r,g,b" | "#rrggbb", ...]`，不足自动循环，非法值忽略。
- `parse_color`（`config.rs`）支持两种格式；缺省回落默认 9 色表。

### 5.4 帧率自适应

- `work_ms` 大（终端/输出慢）→ 自动降帧（120→60→30）；情况好转自动回升。
- `work_ms` 小但 fps 长期低于目标（音频回调抢占 CPU）→ 自动停音频降级墙钟。
- 日志每 5s 输出 `target_fps / fps / work_ms / p50 / p95 / p99 / max_ms`。

## 6. 输入系统约束

- `InputBackend::next_event(deadline) -> Option`（超时化）+ 输入线程 stop 标志 → join 有界 ≤100ms。
- raw mode 下 ISIG 被禁用 → **Ctrl+C 必须在输入层处理**：kitty `Char('c')+CONTROL`、evdev `KEY_C + ctrl_held`、autoplay 直读。
- 后端读错误 500ms 重试不退出线程（结算屏/暂停菜单不卡死）。
- 结算屏任意键退出（`ControlEvent::AnyKey`，kitty/evdev 未映射键上报）。
- 后端选择 `auto | kitty | evdev`；能力探测为白名单制，降级不崩溃，HUD 明示能力缺失（终端兼容矩阵见 README）。

## 7. 配置参考（config.toml）

```toml
[game]
target_fps = 60              # 60 或 120（config.toml 样例为 120，代码默认 60，跑前核对）
scroll_speed = 60.0
audio_offset_ms = 0.0        # 正=判定提前(按键更早)，负=延后；建议用 calibrate 校准
visual_offset_ms = 0.0       # 音画同步（视觉+判定一起偏移；按视觉打谱时与 audio 抵消）
ln_release_leniency_ms = 0.0 # LN 尾判放宽（osu!lazer 为 Tap 2×；本作默认与 Tap 同窗）
judge_line_offset = 0        # 判定线行偏移（负=上移；只改视觉不改判定时刻）
volume_master / volume_music / volume_hitsound
fail_enabled = true

[keys.4k]  lanes = ["d","f","j","k"]
[keys.7k]  lanes = ["s","d","f","space","j","k","l"]
[windows]   # 省略则用 OD 公式（半宽 ms）；可覆盖 max/n300/n200/n100/n50/miss
[input]     backend = "auto" | "kitty" | "evdev"
[colors]    lanes = ["r,g,b" | "#rrggbb", ...]
```

## 8. 测试与诊断

### 8.1 关键单测（语义守护，改动判定/渲染/backend 后必跑）

| 模块                  | 测试                                                                                                                                                                                                                                           |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `judge/mod.rs`        | `hold_release_missing_falls_back_to_timeout_miss`、`hold_release_reliable_settles_to_settled_hits`、`tap_hit_records_settled_hits`、`missed_notes_tracked_for_gray_render`、`visual_offset_syncs_judgement_with_audio_calibration`             |
| `render/playfield.rs` | `note_bottom_reaches_judge_line_at_note_time`、`tap_hidden_after_judgement_time`、`settled_hold_hidden_before_end_time`、`half_block_boundary_colors_correct`、`no_cross_lane_color_contamination`、`note_full_width_consistent_across_phases` |
| `render/backend.rs`   | `push_dec_u8_matches_format_for_all_values`（穷举 0..255）、`rgb_sgr_emits_dim_yellow_not_mangled`（SGR 必含 `38;2;127;105;40` 且绝不含 `127;15;40`）                                                                                          |
| `render/hud.rs`       | `judgement_bubble_follows_judge_line`                                                                                                                                                                                                          |
| `chart/scroll.rs`     | `before_first_point_extrapolates_backwards`、`multi_redline_changes_slope`                                                                                                                                                                     |
| `config.rs`           | `parse_color_*`、`save_audio_offset_preserves_comments_and_other_fields`                                                                                                                                                                       |

### 8.2 诊断层级（验证渲染/颜色 bug 的金标准）

> 核心教训：串色根因曾在 **backend 字节流层**（`push_dec_u8` 漏十位），而非 render 层；tmux、PIL、空 buffer 红队均给出过假阴性/假阳性。

| 层级                      | 手段                                                                       | 可靠性            | 备注                                                                                                                                                  |
| ------------------------- | -------------------------------------------------------------------------- | ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| **L1 纯逻辑单测**         | 穷举输入对比确定性输出（如 `push_dec_u8` 对比 `format!`）                  | **最高**          | 不依赖终端、无浮点/归类歧义。**首选**                                                                                                                 |
| **L2 进程内 buffer 直读** | draw 闭包内 `f.buffer_mut()` 读 `Color::Rgb` 精确等值                      | 高                | 零归类、零 PIL。但 buffer 是「本帧全态」，可能掩盖跨帧累积 bug                                                                                        |
| **L3 终端真机像素**       | `grim` 截图 + 精确 RGB 计数（用「不存在的精确值」如 `(127,15,40)` 作信号） | **高（真值）**    | 禁止用欧氏距离/最近锚归类（会自相矛盾）                                                                                                               |
| **L4 终端模拟**           | 标准状态机回放 ANSI 流                                                     | 中                | 需精确模拟目标终端（kitty）的流式 SGR 累积                                                                                                            |
| **tmux capture-pane**     | 抓备用屏 ANSI                                                              | **结构高/颜色低** | 纯文本 `-p` 验证结构（note 是否渲染/布局）可用；判颜色/bg 对错时 tmux 对 Reset 用自家黑掩盖串色（**禁用纯文本判色**），改用 `-e` 抓 SGR `grep '48;2'` |
| **即兴 PIL 脚本**         | 临时写的像素扫描                                                           | **极低**          | 同一脚本不同实现给出相反结论（≥3 次），比不写更糟                                                                                                     |
| **空 buffer 红队**        | `Playfield::render` 画到 `Buffer::empty`                                   | 低                | 永远不走 ratatui 双缓冲/diff 路径，漏报跨帧累积、backend bug、**运行时遍历顺序 bug**（单测全过 ≠ 实机正常）                                           |

**渲染/颜色 bug 标准排查流程**：先用 L1 锁死函数语义 → L1 清白则用 L2 读 buffer 全态二分 render-vs-backend → L2 清白则铁证 bug 在 backend 字节流，用 L3 grim 精确像素计数 + **before/after 同 bin 对照**验证修复。

### 8.3 终端内验收（tmux）

- 用 `tmux -S <sock>` 显式 socket + `kill-server` 清场；脚本加 `set -u`。
- pane 内先 `stty cols 80 rows 24` 修正 pty winsize（默认 47 列异常）。
- 游戏跑完进入**结算屏等键**时画面静止是**正常现象**（勿误判冻结），按 `q` 退出。
- `tmux capture-pane` 的**分层用法**（§8.2 说它对颜色不可靠，但并非完全无用）：
  - **结构验证可用**：`capture-pane -p` 纯文本足以确认「note 是否渲染」「布局是否崩」「note 是否在滚动」——这类结构性问题不必动用 L3 grim。
  - **颜色/bg 验证用 `-e`**：`capture-pane -e -p` 保留 ANSI SGR 序列，`grep '48;2;r;g;b'` 确认 cell 的 bg 是否为预期值（修复串色时的首选，比 L3 grim 轻量）。
  - **禁用的是**：用纯文本 capture 判断颜色对错（tmux 对 Reset/无显式 bg 用自家默认黑，掩盖串色）。
- ⚠ **渲染/遍历逻辑改动后，单元测试通过 ≠ 实机画面正确**（单测用 `Buffer::empty` 干净起点，测不出运行时双缓冲时序与遍历顺序 bug）——**必须 tmux 看实际画面**。fps/work_ms 日志只验证"快不快"，不验证"对不对"。
- justfile 提供 `tmux-clock` / `tmux-autoplay` / `tmux-play` / `tmux-shot` / `tmux-kill`（同一 recipe 内完成创建→等待→抓取，因 shell 调用间不保活 tmux server）。

### 8.4 测试代码约定

- `Playfield::new` 需传 `&missed` **和** `&settled_hits`（用 `&Default::default()` 或 `&HashSet::new()`）。
- `default_lane_colors()` 调用**不要加 `&`**（clippy `needless_borrow`）。
- `save_audio_offset_ms_at` 路径可注入，便于测试。

## 9. 诊断与日志

- **日志路径解析顺序**（`init_logging`，`crates/main.rs`）：
  `$XDG_STATE_HOME/term-mania` → 当前目录 `./term-mania/` → `/tmp/term-mania/`，全部不可写则降级 stderr。
- 本机实际路径：`~/.local/state/term-mania/term-mania.log.YYYY-MM-DD`（**跨日滚动**，查最新日期文件；`logs/` 与 `./term-mania/` 是 gitignore 的备选目录）。
- `RUST_LOG=debug` 开启调试；`RUST_LOG=trace` 全量。
- **验证陷阱**：
  - **验证对象与想象不一致**：grim 截到的 bin 可能是旧的 → 假阳性「修好了」。**必须核对 bin mtime = 刚编出的时间**。
  - **bwrap 私有 /tmp**：Guix shell 启动的程序写 `/tmp` 宿主读不到（沙箱隔离）。进程内诊断钩子必须写到绑定挂载的 cwd 区（如 `target/vc/`）。
  - **像素↔cell 映射错位**：全屏 3072 下 playfield 居中布局的 lane 像素列与 buffer cell 列差一个常量偏移（15px/cell），硬取前必须用 receptor 键床 4 色块标定。
- `test/text_art.txt`：UI 三列布局草图（左状态 / 中轨道 / 右状态）。

## 10. 已知陷阱与约定

| 陷阱                           | 正确做法                                                                                                                                           |
| ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| **f64 作 HashSet/HashMap 键**  | 用 `u64` 毫秒或字符串（`missed`/`settled_hits` 键 = `(u8, u64)`）                                                                                  |
| **滚动线取模**                 | 用 `rem_euclid`，不能用 `%`（负值外推段）                                                                                                          |
| **tracing 日志位置**           | 首选 `$XDG_STATE_HOME/term-mania/`（本机 `~/.local/state/term-mania/`），非 `./term-mania/`                                                        |
| **tmux capture-pane**          | 结构验证可用（`-p`）；颜色/bg 用 `-e` 抓 SGR（grep `48;2`）；纯文本判颜色才禁用（见 §8.3）                                                         |
| **`target_fps` 不一致**        | 跑前核对实际 `config.toml`（默认 60，样例 120）                                                                                                    |
| **判定线 offset**              | 只改视觉位置，不改判定时刻（勿在 judge 层引用）                                                                                                    |
| **release 不可信**             | 走 `miss_scan` 超时兜底，勿恢复轮询 `finish_hold`                                                                                                  |
| **反向遍历 + break 优化**      | 先纸上推演第一个迭代元素是否就触发 break（`.rev()` 起点在边界另一端，最易第一个就 break 致全不画）                                                 |
| **移除铺底 widget 致文本串色** | 文本 `Style` 多为 `fg(..)` 无 bg；移除全屏铺底后 cell bg=Reset，流式 SGR 沿用上一条 bg → 串色。需给文本区单独铺底（如 `Bg(HUD_BG)` 只铺 HUD 两列） |
| **渲染改动只看 fps 日志**      | fps/work_ms 只验证"快不快"，不验证"对不对"；单测用 `Buffer::empty` 测不出运行时 bug——**必须 tmux 看画面**                                          |
| **note 动画顿挫但 fps 满帧**    | 帧循环 song_pos 用 `wall_to_song_ms` 插值基准（直读 `song_pos_ms` 是音频回调周期台阶）；健康检查例外，须直读（见 §3）                              |
| **串色/颜色 bug**              | 先查 `render/backend.rs` 字节流（`push_dec_*`），再查 render 层                                                                                    |
| **trait 默认空实现被旁路**      | 动态分发（`Arc<dyn Trait>`）调用的方法必须写在 trait impl 里；误放 inherent 方法会静默走 trait 默认空实现（SimClock::pause 曾因此致降级模式暂停失效，回归测试 `sim_clock_pause_freezes_via_dyn_song_clock`） |

## 11. 关键文件速查

| 文件                         | 职责                                                                                                                          |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `crates/main_loop.rs`        | 游玩帧循环、控制事件、`held_at`、autoplay 注入、`miss_scan` 调度、暂停/恢复、结算屏、settled_hits 传渲染 |
| `crates/frame_pacer.rs`      | `FramePacer`：帧 pacing（clock_nanosleep）、自适应降/升帧状态机、fps 窗口统计（含单测）                |
| `crates/offset.rs`           | `Offset` 偏移配置：audio/visual 分解、`judge_offset()` 合成、`adjust_audio` 微调（clamp ±200）          |
| `crates/util.rs`             | `mono_now_ns`、`supported_terminal` 统一白名单、`TerminalGuard`（TUI RAII）、`lock_recover`、显示宽度文本布局 |
| `crates/menu.rs`             | 选曲菜单子命令（递归扫描 .osu、列表、Enter 进 `run_play`）                                              |
| `crates/clock_test.rs`       | clock-test 子命令：音频时钟健康验收（xrun/漂移报告）                                                    |
| `crates/input/sim.rs`        | `SimClock` 墙钟模拟时钟（降级路径；pause/resume 走 trait，勿放 inherent）                                |
| `crates/judge/mod.rs`        | Tap/Hold 判定、`missed`/`settled_hits` 集合、windows、`handle_event`/`miss_scan`（judge_offset 内部闭合）|
| `crates/render/backend.rs`   | 自研 `BufferedBackend`、单次 write、DEC2026、`push_dec_u8`/`push_dec_u16` 无堆分配                                            |
| `crates/render/playfield.rs` | note 渲染、receptor 填充、miss 灰色、滚动线、`judge_line_offset`、settled_hits 消隐                                           |
| `crates/render/hud.rs`       | 判定字气泡（跟随判定线 `y = judge_row - 2`）、状态行、分数/ACC                                                                |
| `crates/render/overlays.rs`  | 暂停模态（三色按钮）+ 结算面板（评级/统计）纯绘制                                                                            |
| `crates/chart/scroll.rs`     | 滚动位置积分表、首红线前反向外推（`pos_at`）                                                                                  |
| `crates/config.rs`           | Config 结构、`parse_color`、`save_audio_offset_ms(_at)`                                                                       |
| `crates/input/mod.rs`        | `SongClock` trait、`InputThread`、`ControlEvent`（含 `AnyKey`）                                                               |
| `crates/input/kitty.rs`      | Kitty 后端（poll+read 轮询、Ctrl+C 处理）                                                                                     |
| `crates/input/evdev.rs`      | evdev 后端（feature-gated，内核时间戳）                                                                                       |
| `crates/audio/clock.rs`      | `AudioClock` pause/resume（冻结 song_pos）                                                                                    |
| `crates/calibrate.rs`        | offset 校准（节拍器跟拍 → 统计 mean/std → 建议 `audio_offset` → 写 config）                                                   |
| `crates/autoplay.rs`         | autoplay 事件 `plan_events` / `due` 注入                                                                                      |
| `crates/replay.rs`           | `.tmr` 回放录制/重放（确定性）                                                                                                |

---

**维护约定**：修改判定/渲染/滚动/backend 语义后，同步更新对应章节并跑 `just gate`；新增事实须先核对源码再写入，避免过时信息误导后续 agent。
