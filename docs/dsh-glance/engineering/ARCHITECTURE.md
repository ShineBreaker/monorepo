# 当前架构地图

本文描述当前代码的实际边界，不替代 `docs/dsh-glance/SPEC.md`。规格中的承诺若与代码不一致，以代码的实际行为为准，并记入 [规范化任务池](BACKLOG.md)。

## 运行时与依赖方向

```mermaid
flowchart TD
    CLI["命令行与 GTK Application（--tui 提前分流）<br/>main.rs"] --> BRIDGE["DSH 连接桥<br/>dsh_client.rs"]
    CLI --> STATUS["窗口与状态系统<br/>main_window/mod.rs"]
    CLI --> CFG["配置与热重载<br/>config.rs"]
    CLI --> WIDGET["原生悬浮组件<br/>widget/"]
    CLI --> TRAY["系统托盘<br/>tray.rs"]
    CLI --> ONBOARD["首次引导领域逻辑<br/>onboarding.rs"]
    CLI --> TUI["终端形态入口与事件循环<br/>tui/mod.rs"]
    BRIDGE --> TRACKER["会话四态折叠<br/>session_tracker.rs"]
    BRIDGE --> AUTH["凭据与 launch URL<br/>auth.rs"]
    BRIDGE --> RETRY["线性重试<br/>retry.rs"]
    BRIDGE --> DSBOT["DS-Bot 本地 API 客户端<br/>ds_bot.rs"]
    STATUS --> WEBVIEW["按需加载 WebView<br/>main_window/webview.rs"]
    STATUS --> ERROR["状态页与错误页<br/>main_window/error_page.rs"]
    WIDGET --> PET["原生桌宠子系统<br/>pet/"]
    PET --> PLAYER["VP9 alpha 播放与素材定位<br/>pet/player.rs, pet/assets.rs"]
    PET --> PETDL["桌宠素材直接下载<br/>pet/download.rs + pet-download.js"]
    PET --> WL["Wayland 输入区<br/>pet/wayland_input.rs"]
    STATUS --> WIZARD["欢迎向导与连接页<br/>main_window/onboarding.rs"]
    WIZARD --> ONBOARD
    STYLE["样式安装<br/>style.rs"] --> STATUS
    STYLE --> WIDGET
    BLUR["毛玻璃后端<br/>blur.rs, blur/wayland.rs"] --> STATUS
    TUI --> TUIAPP["TUI 纯状态机<br/>tui/app.rs"]
    TUI --> TUIRENDER["ratatui 绘制<br/>tui/render.rs"]
    TUIAPP --> TUINATIVE["工作区模式纯状态机<br/>tui/native.rs"]
    TUI --> TUINATIVEBRIDGE["原生 DSH 后台 Tokio 桥<br/>tui/native_bridge.rs"]
    TUINATIVEBRIDGE --> BRIDGE
    TUIRENDER --> TUIMD["消息 Markdown 渲染<br/>tui/markdown.rs"]
    TUIMD --> TUIMERMAID["Mermaid 图表<br/>tui/mermaid/（源自 anomalyco/opencode，MIT）"]
    TUI --> TUIINPUT["多行输入与 CJK 宽度<br/>tui/input.rs"]
    TUI --> TUIBRIDGE["TUI 后台 Tokio 桥<br/>tui/bridge.rs"]
    TUI --> TUIOSC["OSC 7501 编码/推导/门控<br/>tui/osc7501.rs + tui/status.rs"]
    TUI --> TUICFG["只读配置与错误脱敏<br/>tui/config.rs + tui/error.rs"]
    TUI --> TERM["终端生命周期与统一恢复<br/>tui/terminal.rs"]
    TUIAPP --> TUIOSC
    TUIBRIDGE --> DSBOT
    TUICFG --> CFG
    TUICFG --> AUTH
    TUICFG --> DSBOT
    CLI --> DSBOT
    DSBOT --> LOCAL["DS-Bot 本地 API<br/>127.0.0.1:17830"]
```

所有 GTK 构件在首次初始化 GTK 的线程上使用；连接桥与桌宠素材下载各自在独立 Tokio 线程运行。插件是独立 JavaScript 进程外的 DSH 设置扩展，通过宿主 Fetch 路由读写同一份配置文件、启动桌宠素材下载（`/api/dsh-glance/pet-assets`），并通过 `webserver/entry-url` 写入 `launch-url`。

终端形态 `--tui [DIR]` 在主线程事件循环中独占 crossterm/ratatui 终端（含鼠标捕获）、绘制与 OSC stdout 写入；`tui/bridge.rs`（Bot 模式）在独立 `tui-bridge` 线程运行 current-thread Tokio runtime 与 reqwest/SSE，`tui/native_bridge.rs`（工作区模式）在独立线程运行 current-thread Tokio runtime、原生 DSH RPC 与 `/api/remote.mux` 订阅，两者都通过无界 `async_channel` 与主线程交换命令与事件。`src/tui/` 只依赖纯领域模块（`ds_bot`/`config`/`i18n`/`auth`/`dsh_client`）与终端/网络 crate，不引用 GTK/WebKit/UI 层；`scripts/check-module-boundaries.mjs` 强制此边界（`dsh_client` 在 TUI 允许集内）。`main.rs` 仅在首个参数为 `--tui` 时于 GTK/WebKit 初始化前进入 `tui::run`，不注册 GApplication，因此不参与桌面守护进程的单实例 IPC。

## 权威来源

| 概念 | 当前权威实现 | 说明 |
| --- | --- | --- |
| 规格与里程碑 | `docs/dsh-glance/SPEC.md` | 项目级唯一规范；实施细节以代码实际行为为准 |
| 配置字段、默认值、校验、位置写回 | `src/config.rs` + `dsh-glance-plugin/lib/schema.js` | Rust 与插件必须逐字段保持一致，现由双方测试各自覆盖 |
| 配置目录与私有文件权限 | `src/auth.rs` 的 `config_dir` + `dsh-glance-plugin/lib/config-file.js` 的 `resolveConfigDirectory` | 两侧都实现 XDG/HOME 规则；插件的 launch URL 同步复用配置目录 |
| DSH API 与事件契约 | `references/DSH_API_NOTES.md` | 忽略在 git 外，源自本机 DSH 源码快照 |
| 登录 URL、cookie 形状与 authority | `src/auth.rs` | WebView 与原生桥都消费这里的解析结果 |
| 连接状态与事件 | `src/dsh_client.rs` + `src/session_tracker.rs` | 桥负责传输与生命周期；事件折叠器独占四态规则，`BridgeSnapshot`/`BridgeEvent`/`SessionEvent` 是跨模块契约 |
| 桌宠领域逻辑 | `src/pet/config.rs`、`flow.rs`、`physics.rs`、`status.rs` | 文件较大但职责相对集中；`pet/mod.rs` 负责窗口与生命周期 |
| 设置页元数据 | `dsh-glance-plugin/lib/schema.js` | 浏览器渲染与字段校验共用 |
| TOML 文档读写 | `dsh-glance-plugin/lib/toml.js` | 保留未知键，不保留注释与排版 |
| 首次引导状态、插件清单与探测 | `src/onboarding.rs` | `ui-state` 文件与 DSH web profile 探测；不写 `config.toml` |
| 桌宠素材来源与直接下载 | `src/pet/assets.rs`、`src/pet/download.rs`、`dsh-glance-plugin/lib/pet-download.js`、`pets.js` | 管理目录 `${XDG_DATA_HOME:-~/.local/share}/dsh-glance/pet-assets`；Rust 与 JS 同规则，管理素材不叠加 dsh-pet 用户主配置 |
| DS-Bot 本地 API 与运行模型 | `src/ds_bot.rs` | 供桌宠快捷输入路由与 `tui/bridge.rs` 共用：端点/token 发现、`DsBotEndpoint` 脱敏 Debug、health/bots、历史分页、增量 `SseDecoder`、只读 run 事件与 `PendingAction`、流式发送/续流/查询/respond/cancel；既有 `list_bots`/`send_message` 语义保留 |
| 终端形态与 OSC 7501 契约 | `docs/dsh-glance/SPEC.md` §4.10 + `src/tui/` | `osc7501.rs` 纯编码/状态推导/latch/去重/门控，`status.rs` 门控与 stdout 写入，`terminal.rs` 统一恢复（含 Show 光标）/panic/信号，`config.rs` 只读配置，`clipboard.rs` 剪贴板读取与路径规整，`error.rs` UiError/SecretRedactor；`app.rs` 不持有终端/网络/线程；`native.rs` 独占工作区模式目录/会话/模型/流式/审批归约，`native_bridge.rs` 独占原生 DSH 连接与 mux 任务 |
| 终端 i18n 分组 | `src/i18n/locales/{zh-CN,en}/tui.json` + `src/tui/` | `tui.` 前缀仅由 `src/tui/**` 使用；`scripts/check-i18n.mjs` 的 `RUST_GROUPS`/`rustOwnership` 校验 |
| TUI 模块依赖边界 | `scripts/check-module-boundaries.mjs` | 在 15 个领域模块（含 `ds_bot`、`i18n/{mod,locale,message}`）之外递归扫描 `src/tui/**/*.rs`，禁止 GTK/WebKit/UI 层依赖，`crate::` 仅允许 `ds_bot`/`config`/`i18n`/`auth`/`ds_client`/`tui`（其中 `dsh_client` 为 TUI 显式允许项，禁止反向引用 UI 层） |

## 核心状态所有权

- `src/main.rs` 持有应用级 `Rc<Config>`、主窗口、悬浮组件、托盘、状态快照和命令通道；`LAST_BRIDGE_STATUS` 是主窗口晚创建时的状态补发来源。
- `src/main_window/mod.rs` 持有可见性、页面栈、WebView 生命周期、空闲计时器和待打开会话；关闭窗口只隐藏，空闲计时到期才释放 WebView。`src/main_window/onboarding.rs` 持有欢迎向导与连接页的控件，状态与插件安装结果回写主窗口页面选择。
- `src/widget/mod.rs` 持有会话状态汇总、位置、拖拽与面板/提醒协调；会话被删除或桥重连时清空旧状态。
- `src/pet/mod.rs` 持有桌宠实例集合、窗口生命周期和动画驱动；每个实例的几何、物理与动画状态由 `pet/flow.rs` 及领域模块管理。
- `src/dsh_client.rs` 持有连接桥、调用 ID、重连计时和 mux 流；`src/session_tracker.rs` 持有标题、运行中、等待回答三组状态，把 DSH 事件折叠成 `SessionEvent`。UI 只通过通道接收事件，不直接调用网络客户端。
- `src/onboarding.rs` 持有 `ui-state` 读写、插件探测与安装进程；`main.rs` 在首次启动时把主窗口置于向导页、监视下载好的桌宠素材并即时切换原生桌宠，并在首次连上后触发一次性悬浮窗提示。`src/pet/download.rs` 负责 Rust 侧下载与原子替换，`dsh-glance-plugin/lib/pet-download.js` 负责设置页发起的同路径下载。
- `src/main.rs` 在读取原始参数后仅对首个 `--tui` 提前分流：设置语言后调用 `tui::run`，不初始化 `gtk4::Application`、日志或 GTK/WebKit；其余路径保持既有守护进程单实例与 CLI IPC。`src/ds_bot.rs` 继续是 DS-Bot 本地 API 的权威实现（端点发现、token 解析、错误类型、SSE 解码、run/respond/cancel），供现有快捷输入桥与 `tui/bridge.rs` 共用；`src/dsh_client.rs` 的原生 RPC/mux 客户端由 `tui/native_bridge.rs` 通过 `connect_for_tui(configured_base)` 复用（不写回登录 cookie）；`src/config.rs` 在 TUI 中只用于只读加载已有文件（`Config::load_existing_from_path_with_env` 单次读取，不在 TUI 中创建或写回）。
- `src/tui/mod.rs` 持有前台事件循环、终端会话 `TerminalSession`、`StatusEmitter`、`BridgeHandle` 与 `NativeBridgeHandle` 及退出清理顺序（先恢复终端，再发送两座 bridge `Shutdown`）；每轮排空两路事件、发送 `pending_commands`/`pending_native_commands`、只调用一次 `terminal.draw`、在帧后写出 `pending_osc` 并处理退出/信号/输入（按键、粘贴、鼠标、缩放）。
- `src/tui/app.rs` 独占纯 UI 状态：当前模式（Workspace/Bot）与切换、工作区/Bot 两套连接阶段、bot 列表与选中项、带稳定 `EntryId` 的会话时间线（历史合并/分页/本地流式条目）、`ActiveRun` 阶段与 pending、`ModalState`/`NativeModal` 交互、输入/滚动/帮助/notice、鼠标命中区 `hit_regions`/`ClickAction`、`OscTracker` 与待发送命令/OSC 序列；`tui/native.rs` 持有工作区模式纯状态（catalog/workspaces/sessions/时间线/运行/模态/审批提问）；两者都不持有终端、网络、线程或 stdout，因此状态机可纯单测。
- `src/tui/bridge.rs` 持有 Bot 模式后台 Tokio 运行时与 reqwest 客户端、catalog/流任务及 respond/cancel 后台任务；`src/tui/native_bridge.rs` 持有工作区模式 DSH 连接、`$events`/`workspace/follow`/`session/follow` mux 任务与 `models/catalog`/`session/*`/`workspace/create`/`$events/result` 等 RPC；`src/tui/config.rs` 持有只读 `TuiRuntimeConfig` 解析（缺失回退 env/候选 home、不写盘）；`src/tui/error.rs` 独占 `UiError`/`ConfigProblem`/`SecretRedactor` 的本地化与脱敏；`src/tui/osc7501.rs` 持有纯 OSC 编码/校验/`OscTracker`/门控，`src/tui/status.rs` 只在主线程帧后锁 stdout 写出，`src/tui/terminal.rs` 持有统一恢复原语/`RestoreOnce`/panic hook/信号标志，`src/tui/render.rs`、`src/tui/theme.rs`、`src/tui/input.rs` 与 `src/tui/clipboard.rs` 分别负责 opencode 布局基准的双模式布局/绘制（工作区首页含自有 6 行 ASCII Art logo 与左下“对话 / Bot”切换、工作区折叠时间线与代码差异卡片、Bot 模式左侧机器人栏、工作区右侧侧栏、提示框、页脚模式 chip、弹层、鼠标命区；无顶栏）、opencode 暗/亮语义色板与输入布局（聊天多行编辑器 + 弹层单行 `tui-input` + CJK 宽度换行）、系统剪贴板读取与路径规整（Ctrl+V/中键文字、file URI 与已有路径、图片落 0600 临时文件并返回路径，仅调用系统 `wl-paste`/`xclip`）；消息正文由 `src/tui/markdown.rs`（`tui-markdown` + 自定义 `StyleSheet`）渲染，`mermaid` 代码块交给独立子模块 `src/tui/mermaid/`（移植自 anomalyco/opencode `packages/cli-rs/crates/mermaid`，MIT，许可证见该目录 `LICENSE`）。

## 模块规模与观察

当前 Rust 源码约 92,000 行，其中 `src/tui/` 约 38,900 行（含移植的 Mermaid 模块约 18,200 行及工作区模式 `native.rs`/`native_bridge.rs` 约 3,100 行），`src/pet/` 与 `src/dsh_client.rs` 仍占主要体量。测试已覆盖纯逻辑与 GTK 可运行路径，真机验收以 `#[ignore]` 测试保留；TUI 另含 `tui-input`/`MultilineInput`/`ratatui TestBackend`、工作区状态机/桥、鼠标命区、opencode 首页/会话布局、mock DSH 协议与 DS-Bot mock、Markdown/Mermaid 渲染与 OSC 7501 单测，不依赖真实 DS-Bot/DSH 会话。

已确认的重复实现与偏离统一记在 [规范化任务池](BACKLOG.md)。本轮未进行目录搬迁或大规模拆分，原因是当前提交已经通过完整校验，先以小批、可回滚的改动收敛行为与规范，再考虑结构性拆分。
