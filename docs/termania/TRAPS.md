# termania 已知陷阱与约定

| 陷阱                           | 正确做法                                                                                                                                           |
| ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| **f64 作 HashSet/HashMap 键**  | 用 `u64` 毫秒或字符串（`missed`/`settled_hits` 键 = `(u8, u64)`）                                                                                  |
| **滚动线取模**                 | 用 `rem_euclid`，不能用 `%`（负值外推段）                                                                                                          |
| **tracing 日志位置**           | 首选 `$XDG_STATE_HOME/term-mania/`（本机 `~/.local/state/term-mania/`），非 `./term-mania/`                                                        |
| **tmux capture-pane**          | 结构验证可用（`-p`）；颜色/bg 用 `-e` 抓 SGR（grep `48;2`）；纯文本判颜色才禁用（见 [DEVELOPMENT.md](DEVELOPMENT.md) 的终端内验收一节）            |
| **`target_fps` 不一致**        | 跑前核对实际 `config.toml`（默认 60，样例 120）                                                                                                    |
| **判定线 offset**              | 只改视觉位置，不改判定时刻（勿在 judge 层引用）                                                                                                    |
| **release 不可信**             | 走 `miss_scan` 超时兜底，勿恢复轮询 `finish_hold`                                                                                                  |
| **反向遍历 + break 优化**      | 先纸上推演第一个迭代元素是否就触发 break（`.rev()` 起点在边界另一端，最易第一个就 break 致全不画）                                                 |
| **移除铺底 widget 致文本串色** | 文本 `Style` 多为 `fg(..)` 无 bg；移除全屏铺底后 cell bg=Reset，流式 SGR 沿用上一条 bg → 串色。需给文本区单独铺底（如 `Bg(HUD_BG)` 只铺 HUD 两列） |
| **渲染改动只看 fps 日志**      | fps/work_ms 只验证"快不快"，不验证"对不对"；单测用 `Buffer::empty` 测不出运行时 bug——**必须 tmux 看画面**                                          |
| **note 动画顿挫但 fps 满帧**    | 帧循环 song_pos 用 `wall_to_song_ms` 插值基准（直读 `song_pos_ms` 是音频回调周期台阶）；健康检查例外，须直读（见 [ARCHITECTURE.md](ARCHITECTURE.md) 的分层规则） |
| **串色/颜色 bug**              | 先查 `render/backend.rs` 字节流（`push_dec_*`），再查 render 层                                                                                    |
| **trait 默认空实现被旁路**      | 动态分发（`Arc<dyn Trait>`）调用的方法必须写在 trait impl 里；误放 inherent 方法会静默走 trait 默认空实现（SimClock::pause 曾因此致降级模式暂停失效，回归测试 `sim_clock_pause_freezes_via_dyn_song_clock`） |
