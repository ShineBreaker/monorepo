# termania 行为规格

本文件是 term-mania 的判定、渲染、输入与配置的行为契约；改动这些语义时同步更新本文件并跑 `just gate`。

## 1. 判定系统语义（核心不变量）

### 1.1 判定线对齐（数学保证）

note 底端到达判定线 = MAX 窗口中心，即 `song_pos == note.time`：

```
head_bottom_px = judge_px - (map.pos_at(note.time) - pos_now)
```

`judge_row = (area.bottom() - 3 + offset).clamp(area.y + 4, area.bottom() - 3)`。`judge_line_offset` 只移动视觉判定线，**不改 note 到线时刻**。

### 1.2 Tap 行为

- **判定即消失**：`song_pos >= note.time` 后不再绘制（不穿过判定线下落）。
- 命中即记入 `settled_hits: HashSet<(u8, u64)>`，渲染端立即消隐。
- 判定字显示在判定线上方 2 行（`JudgementBubble` y = `judge_row - 2`）。

### 1.3 Hold（LN）行为：release 即时尾判 + 超时兜底

头判命中后进入 `Holding`（音符**停留**在判定线，头/身/尾不穿过）。**不再每帧轮询按住态**（旧 `finish_hold` 轮询在 release 不可信时会因 `held_pressed` 恒真而抢判 MAX，导致「松开不 miss / 到尾白嫖 MAX」bug，已删除）。

| 路径               | 触发条件                                                  | 行为                                                                       |
| ------------------ | --------------------------------------------------------- | -------------------------------------------------------------------------- |
| `handle_event(Up)` | release 可信（kitty 协议启用 / evdev）                    | 按松开时刻窗内尾判（提前松开=miss，窗内=命中→`settled_hits`）              |
| `miss_scan`        | release 缺失/不可信（普通 Kitty、tmux 不透传、暂停丢 Up） | 到 `end_time + W_miss` 兜底判 Miss（→`missed`，兑现 HUD「LN 尾判靠超时」） |

- 命中/miss 后音符立即出队，**同一 hold 不可恢复**。
- 关键测试：`hold_release_missing_falls_back_to_timeout_miss`、`hold_release_reliable_settles_to_settled_hits`、`tap_hit_records_settled_hits`。

### 1.4 Miss 反馈

- 已判 Miss 的音符整体变灰（RGB 110,110,110），含头/身/尾 + 后续滚动直到 `end_time`。
- `missed: HashSet<(u8, u64)>`，键为 `(lane, note.time_ms)`。**三种 miss 均记入**：头超时、尾判 miss（松开超窗）、尾超时（兜底）。

### 1.5 输入事件与偏移

- `judge_time = event.song_time_ms + judge_offset`（偏移在 Judge 内部闭合：`handle_event(event)` 无 offset 参数，`miss_scan(song_pos)` 传未加偏移的原始时刻）。
- `judge_offset = config.game.audio_offset_ms + config.game.visual_offset_ms`（`offset.rs` 的 `Offset` 持有并合成，微调用 `adjust_audio` 后 `judge.set_judge_offset` 同步）：
  - `visual_offset_ms`：音画同步，note 视觉与判定窗口**一起**移动（按视觉打谱判定跟随，不影响命中精度）。
  - `audio_offset_ms`：玩家个人判定微调（`calibrate` 校准值 / 游戏内 `-`/`=`）。
- autoplay 完美玩家适配偏移：注入事件时间戳 = `note.time - judge_offset`（`due` 只控注入时机，Judge 内部再加偏移 → **无双重偏移**；「一减一加」是成对不变量，改动须同步）。

## 2. 渲染系统约束

### 2.1 轨道滚动背景

- 首红线前 `pos_at` 按首段速率**反向外推**（`p0 + slope * (t - t0)`，负方向延伸）→ 开头 note 从顶部自然滚下（见 `chart/scroll.rs` 测试 `before_first_point_extrapolates_backwards`）。
- 滚动线 `offset = pos_now.rem_euclid(SCROLL_LINE_SPAN)` —— **必须用 `rem_euclid`**（兼容负值），`%` 会出错。

### 2.2 Receptor 反馈

- **按下瞬间变暗约 100ms**（短反馈，非按住持续变暗）。
- `held_at[lane] = Down 时刻 / Up 清除`；渲染判 `pressed = 按下距今 < 100ms`。
- 判定线下方至屏幕底全部填充轨道色（顶行亮色 + 下方 tint 暗色）。

### 2.3 轨道颜色

- `[colors] lanes = ["r,g,b" | "#rrggbb", ...]`，不足自动循环，非法值忽略。
- `parse_color`（`config.rs`）支持两种格式；缺省回落默认 9 色表。

### 2.4 帧率自适应

- `work_ms` 大（终端/输出慢）→ 自动降帧（120→60→30）；情况好转自动回升。
- `work_ms` 小但 fps 长期低于目标（音频回调抢占 CPU）→ 自动停音频降级墙钟。
- 日志每 5s 输出 `target_fps / fps / work_ms / p50 / p95 / p99 / max_ms`。

## 3. 输入系统约束

- `InputBackend::next_event(deadline) -> Option`（超时化）+ 输入线程 stop 标志 → join 有界 ≤100ms。
- raw mode 下 ISIG 被禁用 → **Ctrl+C 必须在输入层处理**：kitty `Char('c')+CONTROL`、evdev `KEY_C + ctrl_held`、autoplay 直读。
- 后端读错误 500ms 重试不退出线程（结算屏/暂停菜单不卡死）。
- 结算屏任意键退出（`ControlEvent::AnyKey`，kitty/evdev 未映射键上报）。
- 后端选择 `auto | kitty | evdev`；能力探测为白名单制，降级不崩溃，HUD 明示能力缺失（终端兼容矩阵见 README）。

## 4. 配置参考（config.toml）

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
