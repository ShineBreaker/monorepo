# termania 构建与开发

## 1. 构建与环境

### 1.1 强制：Guix + just 包装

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

### 1.2 运行命令

```sh
just play "<chart.osu>"          # 真人游玩（路径自动加引号）
just autoplay "<chart.osu>"      # autoplay 预览
just clock "<chart.osu>" 10      # clock-test（可加 --no-audio 无声卡验收）
just run -- <任意参数>            # 透传（含空格路径需自带引号，见 justfile 注释）
just unpack "test/xxx.osz"       # 解压 .osz 到 target/charts/<name>/
```

## 2. 测试与诊断

### 2.1 关键单测（语义守护，改动判定/渲染/backend 后必跑）

| 模块                  | 测试                                                                                                                                                                                                                                           |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `judge/mod.rs`        | `hold_release_missing_falls_back_to_timeout_miss`、`hold_release_reliable_settles_to_settled_hits`、`tap_hit_records_settled_hits`、`missed_notes_tracked_for_gray_render`、`visual_offset_syncs_judgement_with_audio_calibration`             |
| `render/playfield.rs` | `note_bottom_reaches_judge_line_at_note_time`、`tap_hidden_after_judgement_time`、`settled_hold_hidden_before_end_time`、`half_block_boundary_colors_correct`、`no_cross_lane_color_contamination`、`note_full_width_consistent_across_phases` |
| `render/backend.rs`   | `push_dec_u8_matches_format_for_all_values`（穷举 0..255）、`rgb_sgr_emits_dim_yellow_not_mangled`（SGR 必含 `38;2;127;105;40` 且绝不含 `127;15;40`）                                                                                          |
| `render/hud.rs`       | `judgement_bubble_follows_judge_line`                                                                                                                                                                                                          |
| `chart/scroll.rs`     | `before_first_point_extrapolates_backwards`、`multi_redline_changes_slope`                                                                                                                                                                     |
| `config.rs`           | `parse_color_*`、`save_audio_offset_preserves_comments_and_other_fields`                                                                                                                                                                       |

### 2.2 诊断层级（验证渲染/颜色 bug 的金标准）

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

### 2.3 终端内验收（tmux）

- 用 `tmux -S <sock>` 显式 socket + `kill-server` 清场；脚本加 `set -u`。
- pane 内先 `stty cols 80 rows 24` 修正 pty winsize（默认 47 列异常）。
- 游戏跑完进入**结算屏等键**时画面静止是**正常现象**（勿误判冻结），按 `q` 退出。
- `tmux capture-pane` 的**分层用法**（§2.2 说它对颜色不可靠，但并非完全无用）：
  - **结构验证可用**：`capture-pane -p` 纯文本足以确认「note 是否渲染」「布局是否崩」「note 是否在滚动」——这类结构性问题不必动用 L3 grim。
  - **颜色/bg 验证用 `-e`**：`capture-pane -e -p` 保留 ANSI SGR 序列，`grep '48;2;r;g;b'` 确认 cell 的 bg 是否为预期值（修复串色时的首选，比 L3 grim 轻量）。
  - **禁用的是**：用纯文本 capture 判断颜色对错（tmux 对 Reset/无显式 bg 用自家默认黑，掩盖串色）。
- ⚠ **渲染/遍历逻辑改动后，单元测试通过 ≠ 实机画面正确**（单测用 `Buffer::empty` 干净起点，测不出运行时双缓冲时序与遍历顺序 bug）——**必须 tmux 看实际画面**。fps/work_ms 日志只验证"快不快"，不验证"对不对"。
- justfile 提供 `tmux-clock` / `tmux-autoplay` / `tmux-play` / `tmux-shot` / `tmux-kill`（同一 recipe 内完成创建→等待→抓取，因 shell 调用间不保活 tmux server）。

### 2.4 测试代码约定

- `Playfield::new` 需传 `&missed` **和** `&settled_hits`（用 `&Default::default()` 或 `&HashSet::new()`）。
- `default_lane_colors()` 调用**不要加 `&`**（clippy `needless_borrow`）。
- `save_audio_offset_ms_at` 路径可注入，便于测试。

## 3. 诊断与日志

- **日志路径解析顺序**（`init_logging`，`crates/main.rs`）：
  `$XDG_STATE_HOME/term-mania` → 当前目录 `./term-mania/` → `/tmp/term-mania/`，全部不可写则降级 stderr。
- 本机实际路径：`~/.local/state/term-mania/term-mania.log.YYYY-MM-DD`（**跨日滚动**，查最新日期文件；`logs/` 与 `./term-mania/` 是 gitignore 的备选目录）。
- `RUST_LOG=debug` 开启调试；`RUST_LOG=trace` 全量。
- **验证陷阱**：
  - **验证对象与想象不一致**：grim 截到的 bin 可能是旧的 → 假阳性「修好了」。**必须核对 bin mtime = 刚编出的时间**。
  - **bwrap 私有 /tmp**：Guix shell 启动的程序写 `/tmp` 宿主读不到（沙箱隔离）。进程内诊断钩子必须写到绑定挂载的 cwd 区（如 `target/vc/`）。
  - **像素↔cell 映射错位**：全屏 3072 下 playfield 居中布局的 lane 像素列与 buffer cell 列差一个常量偏移（15px/cell），硬取前必须用 receptor 键床 4 色块标定。
- `test/text_art.txt`：UI 三列布局草图（左状态 / 中轨道 / 右状态）。
