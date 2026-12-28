# `dsh-tui` 工程规格说明书（SPEC）

本文档是 `dsh-tui` 的唯一权威工程规范。目标面向严格按规范执行的自动化编程 Agent 与人类开发者：架构边界、依赖约束、协议行为与验收标准均以本文为准。

## 1. 项目定位

- **项目与可执行文件名称**：`dsh-tui`（Cargo package `dsh-tui`，二进制 `target/debug/dsh-tui`）。
- **定位**：从 `dsh-glance --tui` 拆分出的独立顶层项目，作为 DeepSeek Harness Workspace 与 DS-Bot 本地 API 的自包含纯终端客户端。
- **零 GUI 依赖**：禁止依赖 GTK4、GDK/Wayland、GIO/GLib、gtk4-layer-shell、GStreamer、WebKit 或任何 `build.rs`/Wayland C FFI；`cargo tree` 中不得出现 `gtk`、`webkit`、`gstreamer`、`wayland`。不依赖 `bot-glance`/`dsh-glance` 的任何源码或运行时组件。
- **自包含**：DSH 客户端、DS-Bot 客户端、凭据读取、配置解析、i18n 与全部 TUI 代码都在本仓库内；共享的只有 monorepo 工程入口（`justfile`、`modules/` 中的开发期 Guix 包定义）。
- **UI/UX 最高准则**：[`docs/DESIGN.md`](../DESIGN.md)。终端形态遵循 opencode 风格对话壳、90/9/1 色彩守恒与清晰的模式切换；具体布局与快捷键见 [`GUIDE.md`](GUIDE.md)。

## 2. 命令行契约

```text
dsh-tui [DIR]
dsh-tui -h | --help
dsh-tui -V | --version
```

- 不带参数或带一个目录参数 `DIR` 时进入终端界面；`DIR` 支持 `~` 与相对路径，展开后必须是已存在目录，否则在进入 raw mode 前报错退出。
- `--tui` 不是本应用的选项；旧 `dsh-glance` 的 `--tui` 入口已随本次拆分从桌面本体移除，`dsh-tui` 直接以无参数或目录参数启动。
- stdin 与 stdout 必须都是交互式 TTY，否则报错 `1`，不写 OSC 序列、不进入 raw mode。
- 退出码契约：

| 退出码 | 含义 |
| :--- | :--- |
| `0` | 正常空闲状态且无弹层/帮助/活跃 run 时按 `Ctrl+Q` |
| `1` | 非 TTY、终端初始化/渲染失败，或启动配置错误页 `Ctrl+Q` 退出（`StartupError`） |
| `2` | 命令行参数错误（未知选项、多余参数、无效/不存在/非目录的 `DIR`） |
| `130` | `Ctrl+C` 或 SIGINT |
| `143` | SIGTERM |

- 所有退出路径统一恢复终端：关闭 raw mode、bracketed paste、鼠标捕获，弹出 kitty 键盘协议增强标志，重置背景色，离开备用屏并显示光标（含 panic hook/Drop 兜底）。

## 3. 模式与功能

### 3.1 工作区模式（默认，原生 DSH）

- 通过 `connect_for_tui` 连接本机 `dsh web`：只读加载凭据、交换 launch URL 得到会话 cookie（不落盘）、`session/list` 健康检查。
- `/api/remote.mux` 维持 `$events`、`workspace/follow` 与当前会话的 `session/follow` 三条流；`$events/result` 回应 Host 下发的 approval / user-question waterfall。
- 打开 opencode 风格主页：五分行 `dsh-tui` ASCII Logo、居中输入框、底部 `Chat / Bot` 模式切换与右下角 `dsh-tui <version>`。支持原生会话创建/恢复/重命名/分叉/归档/置顶/取消、工作区分组、模型选择、`commands/list` + `commands/execute`、审批/提问弹层、鼠标输入、页内加载历史与自动跟随。
- 文本渲染：Markdown 由 `tui-markdown` 渲染；fenced code block（包含 `mermaid` 围栏）一律按语法高亮代码渲染，不内嵌 Mermaid 图形渲染器，流式不完整输入不 panic。

### 3.2 Bot 模式（DS-Bot 本地 API）

- 后台桥线程使用 Tokio current-thread runtime 与 reqwest；启动时检查 `GET /v1/health` 与 `GET /v1/bots`（瞬时网络/429/5xx 最多重试 3 次、1/2/4 秒退避；401/403/400/404/409 立即失败）。
- 选中 bot 后从 `GET /v1/bots/{id}/messages?limit=200` 加载长期对话历史；发送/续流使用 `send_message_stream` 与 `subscribe_run_events`（SSE）；支持取消（`cancel_run`）、续流（`Last-Event-ID`）、审批/提问应答（`respond_run`）与 `canRespondViaApi=false`/`secret`/`browser_hold`/`view` 边界提示。
- Bot 侧栏在 ≥48 列停靠（宽度 16/20/24 列），更窄终端隐藏，`Ctrl+B` 切换；错误以本地化标题、脱敏详情与引导展示。

### 3.3 OSC 7501 程序状态

- 上报 `app=dsh-tui`，状态 `idle` / `working` / `blocked` / `done` / `error`；`blocked` 携带 `permission` / `question` / `auth`。
- 仅在 stdout 是交互式 TTY 且 `DSH_TUI_PROGRAM_STATUS` 未关闭时写出；该变量按字面读取不 trim：未设置或空 → 启用；大小写不敏感 `1`/`true`/`yes`/`on` → 启用；其它值（含 `0`/`false`/`no`/`off` 或带多余空格）→ 禁用。
- 不做能力探测，不发送 `progress` 或 `state=clear`；已完成/失败仅在本轮实时观测到 working 后上报，历史/投影状态不触发 `done`/`error`。

## 4. 配置与凭据（只读）

- **配置目录**：`${XDG_CONFIG_HOME:-~/.config}/dsh-tui`（无效或相对路径按未设置回退；`XDG_CONFIG_HOME` 与 `HOME` 都不可用时报告无配置目录）。
- **配置文件**：`config.toml` 只读，永不创建或改写。只识别以下字段：
  - `[dsh]`：`url`（HTTP(S) 且禁止 URL 内凭据）、`home`、`retry_max_attempts = 5`、`retry_step_secs = 5`（固定值，其它值报错）。
  - `[pet]` 中的 DS-Bot 字段：`ds_bot_enabled`、`ds_bot_id`、`ds_bot_endpoint`（空或本机 `http://127.0.0.1|localhost|[::1]`）、`ds_bot_token`。
  - `[ui].language`：`zh-CN` / `en` / `auto`。
- 文件缺失时回退到环境变量（`DSH_URL`、`DSH_HOME`、`DS_BOT_API_ENDPOINT`、`DS_BOT_API_TOKEN`）、候选 DSH home（配置的 `dsh.home`、`$DSH_HOME`、`~/.local/share/dsh`、`~/.dsh`、`~/.ds-bot` 的 `bot/api-endpoint.json`）与系统 locale；不写任何文件。
- **凭据路径**：优先读取 `~/.config/dsh-tui/launch-url` 与 `~/.config/dsh-tui/session`；对应文件缺失时只读探测 `~/.config/bot-glance/launch-url` 与 `~/.config/bot-glance/session`。同类凭据逐目录查找，遇到首个非“文件不存在”的错误立即上报，不吞错。
- 凭据文件必须是当前用户独占的普通文件（拒绝符号链接、命名管道、组/其他用户可读），大小 ≤ 8 KiB；`launch-url` 可解析 `dsh web: ...` 启动行，`session` 必须是匹配当前 authority 且未过期的 DSH cookie JSON。TUI 从不写回新 cookie 或 `launch-url`。
- **环境变量**：
  - `DSH_TUI_LANG`：`zh-CN` / `en` / `auto`（优先级：环境变量 > `[ui].language` > 系统 locale > `zh-CN`）。
  - `DSH_TUI_THEME`：`dark` / `light`（覆盖 `COLORFGBG` 检测，缺省暗色）；`NO_COLOR` 非空时退回默认前景/背景色。
  - `DSH_TUI_PROGRAM_STATUS`：OSC 7501 门控。
  - `DS_BOT_API_ENDPOINT` / `DS_BOT_API_TOKEN`、`DSH_URL`、`DSH_HOME`。

## 5. 工程约束

- **依赖**：`Cargo.toml` 固定 `edition = "2021"`、`rust-version = "1.96"`、`license-file = "LICENSE"`；继承 ohmyrust clippy lints（`undocumented_unsafe_blocks`、`missing_safety_doc`、`allow_attributes_without_reason`、`dbg_macro`、`todo`、`await_holding_lock`、`fn_params_excessive_bools`）。
- **模块边界**：`src/tui/**` 只依赖纯领域模块（`ds_bot`、`config`、`i18n`、`auth`、`dsh_client`）与终端/网络 crate；`auth`/`config`/`retry`/`ds_bot`/`dsh_client`/`i18n` 不反向依赖 TUI。无 GUI crate。
- **i18n**：`src/i18n/locales/{zh-CN,en}` 仅含 `core.json`（凭据/连接公共错误）与 `tui.json`（终端界面），每组以 `core.` / `tui.` 为前缀；双语键集合与占位符集合必须一致。`scripts/check-i18n.mjs` 校验字典对齐、源码 key 引用存在且无未用 key，并禁止测试模块之外未登记的硬编码中文文案（若存在 `scripts/i18n-allowlist.json` 则按文件与字面量精确放行）。
- **只读纪律**：`auth.rs`、`config.rs` 不提供写盘路径；不保存令牌、cookie、launch URL 到日志或临时文件。
- **许可证**：代码采用 `MITNC-1.0`（`LicenseRef-MITNC-1.0`，见根 [`LICENSE`](../../apps/agents/dsh-tui/LICENSE)）。目前不内嵌任何独立许可的第三方源码；`tui-markdown` 等通过 crates.io 依赖使用并按上游许可分发，且不包含内嵌 Mermaid 渲染器。

## 6. 验收门槛

- `just ci`（位于 `apps/agents/dsh-tui`）通过：`fmt-check`、`node scripts/check-i18n.mjs`、`clippy --all-targets -- -D warnings`、`cargo test --locked`、`cargo check --locked`、`node ../../../tooling/scripts/release.mjs check`。
- `cargo tree | grep -iE 'gtk|webkit|gstreamer|wayland'` 无输出（退出码 1）。
- `./target/debug/dsh-tui --help` 与 `--version` 输出正常且不依赖 TTY；非 TTY 启动返回 `1`，参数错误返回 `2`，`Ctrl+Q` 返回 `0`，`Ctrl+C`/SIGINT 返回 `130`，SIGTERM 返回 `143`。
- 所有凭据/配置读取测试使用临时目录，DSH 客户端测试使用本地 mock TCP HTTP/WebSocket，不依赖真实 `dsh web`、DS-Bot 或图形显示。
