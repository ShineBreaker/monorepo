# termania 架构与分层

## 1. 模块边界与分层规则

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
- **输出字节流在 `render/backend.rs`**：渲染/颜色 bug 的根因常在此层（如 `push_dec_u8` 漏十位导致串色），而非 render 层（见 [DEVELOPMENT.md](DEVELOPMENT.md) 的诊断层级一节）。
- **帧循环 song_pos 基准是 `clock.wall_to_song_ms(Instant::now())`（插值）**：直读 `song_pos_ms()` 的粒度是音频回调周期（设备默认缓冲常 ≥10ms，大于 120fps 帧周期 8.3ms）→ 连续帧读到重复值，note 动画台阶式顿挫（fps 日志反映不出——帧间隔完美但位置不平滑）。插值基准纳秒粒度连续、斜率=实际播放速率。**唯一例外是健康检查**：回调冻结检测必须用直读值（插值外推会按旧斜率继续走，掩盖冻结）。

## 2. 关键文件速查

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
