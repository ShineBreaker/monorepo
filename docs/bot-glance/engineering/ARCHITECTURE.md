# 当前架构地图

本文描述当前代码的实际边界，不替代 `docs/bot-glance/SPEC.md`。规格中的承诺若与代码不一致，以代码的实际行为为准，并记入 [规范化任务池](BACKLOG.md)。目标架构与阶段契约见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md)。

## 运行时与依赖方向

```mermaid
flowchart TD
    CLI["CLI 与 GTK Application<br/>crates/bot-glance/src/main.rs"] --> BRIDGE["DSH 连接桥<br/>core: dsh_client.rs"]
    CLI --> STATUS["主窗口（可选 dsh-webview feature）<br/>crates/bot-glance/src/main_window/"]
    CLI --> SETTINGS["原生 GTK4 设置中心（四页）<br/>crates/bot-glance/src/settings/"]
    CLI --> CFG["配置与热重载<br/>core: config.rs"]
    CLI --> WIDGET["原生悬浮组件<br/>crates/bot-glance/src/widget/"]
    CLI --> TRAY["系统托盘<br/>crates/bot-glance/src/tray.rs"]
    CLI --> ONBOARD["首次引导领域逻辑<br/>core: onboarding.rs"]
    CLI --> RUNTIME["多后端运行时<br/>backend_runtime.rs → BackendManager"]
    RUNTIME --> DSHB["DshBackend 事件桥接<br/>core: backend/dsh.rs"]
    RUNTIME --> ALMA["AlmaBackend HTTP + WS + Unix Socket<br/>core: backend/alma.rs"]
    BRIDGE --> TRACKER["会话状态折叠<br/>core: session_tracker.rs"]
    BRIDGE --> AUTH["凭据与 launch URL<br/>core: auth.rs"]
    BRIDGE --> RETRY["线性重试<br/>core: retry.rs"]
    BRIDGE --> DSBOT["DS-Bot 本地 API 客户端<br/>core: ds_bot.rs"]
    DSHB --> BRIDGE
    STATUS --> WEBVIEW["按需加载 WebView<br/>main_window/webview.rs"]
    WIDGET --> PET["原生桌宠子系统<br/>crates/bot-glance/src/pet/"]
    PET --> PLAYER["VP9 alpha 播放与素材定位<br/>pet/player.rs + core: pet_assets.rs"]
    SETTINGS --> PETDL["桌宠素材原生下载<br/>pet/download.rs"]
    PET --> PETDL
    STATUS --> WIZARD["欢迎向导与连接页<br/>main_window/onboarding.rs"]
    WIZARD --> ONBOARD
    STYLE["样式安装<br/>style.rs"] --> STATUS
    STYLE --> WIDGET
    BLUR["毛玻璃后端<br/>blur.rs, blur/wayland.rs"] --> STATUS
    CLI --> DSBOT
    DSBOT --> LOCAL["DS-Bot 本地 API<br/>127.0.0.1:17830"]
    SETTINGS --> CFG
    ALMA --> LOCALALMA["Alma 本地 HTTP + WS<br/>127.0.0.1:23001"]
    CORE["crates/bot-glance-core<br/>backend/ 契约与实现 · pet 基础类型 · i18n"] --> BRIDGE
    CORE --> DSBOT
```

Workspace 边界：`crates/bot-glance-core` 是零 GUI 库，只包含配置、凭据、重试、DSH/DS-Bot 客户端、会话跟踪、i18n、引导、桌宠状态/素材领域逻辑，以及 `backend/` 的多后端契约与实现（`BackendAdapter`/`BotClient`/`PluginInstaller`、`BackendManager`、`DshBackend`、`AlmaBackend`）。`crates/bot-glance` 是 GTK4 + Layer-Shell + GStreamer 桌面二进制，依赖 core，不反向暴露给 core；WebKit6 由 `dsh-webview` feature 隔离（`default = ["blur-fallback", "dsh-webview"]`），关闭后主窗口走 `main_window_stub.rs`，`--open-main` / `--open-session` 改为打开设置中心后端页，程序仍以桌宠/徽章/托盘运行。`plugins/` 下有三个插件：`bot-glance-dsh-plugin`（纯 JS DSH 外观插件，仅 7 个外观字段 + `launch-url` 同步）、`bot-glance-dsbot-plugin`（纯 JS DS Bot 页面适配）、`bot-glance-alma-plugin`（零第三方依赖 Alma 桥接，经 Alma API 安装，暴露 `pet_notify`/`pet_express`）。`scripts/check-module-boundaries.mjs` 强制检查 core 零 GUI/TUI 依赖与工作区零 TUI 残留。

## 权威来源

| 概念 | 当前权威实现 | 说明 |
| --- | --- | --- |
| 规格与里程碑 | `docs/bot-glance/SPEC.md` | 项目级唯一规范；实施细节以代码实际行为为准 |
| 目标架构与阶段契约 | `docs/bot-glance/engineering/BOT_GLANCE_ARCHITECTURE.md` | Workspace 拆分、多后端契约与验收门禁 |
| 配置字段、默认值、校验、位置写回 | `crates/bot-glance-core/src/config.rs` + `crates/bot-glance/src/settings/` + `plugins/bot-glance-dsh-plugin/lib/schema.js` | 原生设置页与 DSH 外观插件共用 `config.toml`；`Config::save_full` 保留未知节与既有位置；DSH 插件只读写 7 个外观字段 |
| 配置目录与私有文件权限 | `crates/bot-glance-core/src/auth.rs` 的 `config_dir` + `plugins/bot-glance-dsh-plugin/lib/config-file.js` 的 `resolveConfigDirectory` | 两侧都实现 XDG/HOME 规则，目录统一为 `bot-glance` |
| 多后端契约与实现 | `crates/bot-glance-core/src/backend/{mod,manager,dsh,alma}.rs` | 契约（`BackendId`、`BackendCapabilities`、`BackendDetection`、`PluginState`、`BotProfile`、`BotRunState`、`BotEvent`、`PendingAction`、`PetAction::{Say,Emote,Remind}` 与 `BackendAdapter`/`BotClient`/`PluginInstaller`）及 `BackendManager`、`DshBackend`（DSH bridge 事件桥接）、`AlmaBackend`（HTTP 控制 + WS `/ws/threads` + Unix Socket 宠物桥；打开 Alma 会话走 `alma://thread/<id>` 桌面深链） |
| 多后端运行时与 Quick Prompt 目标路由 | `crates/bot-glance/src/backend_runtime.rs` | `BackendManager` 事件泵、动态启停后端、Quick Prompt 多 Bot 目标状态（`Auto` / 固定 `backend + bot_id`）与 Alma 线程激活回调 |
| DSH API 与事件契约 | `references/DSH_API_NOTES.md` | 忽略在 git 外，源自本机 DSH 源码快照 |
| 登录 URL、cookie 形状与 authority | `crates/bot-glance-core/src/auth.rs` | WebView 与原生桥都消费这里的解析结果 |
| 连接状态与事件 | `crates/bot-glance-core/src/dsh_client.rs` + `session_tracker.rs` | 桥负责传输与生命周期；事件折叠器独占状态规则，`BridgeSnapshot`/`BridgeEvent`/`SessionEvent` 是跨模块契约 |
| 桌宠领域逻辑 | `crates/bot-glance-core/src/status.rs`、`pet.rs`、`pet_assets.rs` + `crates/bot-glance/src/pet/{config,flow,physics}.rs` | 状态归约与素材定位在 core；窗口与动画生命周期在桌面 crate |
| 设置页字段与校验 | `crates/bot-glance/src/settings/{model,backends_page,pet_page,assistant_page,general_page}.rs` + `plugins/bot-glance-dsh-plugin/lib/schema.js` | 原生四页设置中心是日常配置权威（`--open-settings`）；DSH 外观插件仅 7 个外观字段（`main_window.opacity/blur/blur_radius/inject_transparent_css`、`theme.palette/variant/custom_colors`） |
| TOML 文档读写 | `plugins/bot-glance-dsh-plugin/lib/toml.js` | 保留未知键，不保留注释与排版 |
| 首次引导状态、插件清单与探测 | `crates/bot-glance-core/src/onboarding.rs` | `ui-state` 文件与 DSH web profile 探测；不写 `config.toml`；启动只按 `main_window.open_on_startup`，向导仅在 DSH 主窗口打开且未完成时显示 |
| 桌宠素材来源与直接下载 | `crates/bot-glance-core/src/pet_assets.rs`、`crates/bot-glance/src/pet/download.rs`、`crates/bot-glance/src/settings/pet_page.rs` | 原生 Rust 下载 `dsh-pet` v0.4.14（npm/jsDelivr）到 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`；向导与设置中心共用 |
| 原生设置中心四页 | `crates/bot-glance/src/settings/` | 后端与插件、宠物与形象、助手与交互、通用；不依赖 WebKit，关闭 `dsh-webview` 仍编译运行 |
| DS-Bot 本地 API 与运行模型 | `crates/bot-glance-core/src/ds_bot.rs` | 端点/token 发现、`DsBotEndpoint` 脱敏 Debug、health/bots、历史分页、增量 `SseDecoder`、只读 run 事件与 `PendingAction`、流式发送/续流/查询/respond/cancel |
| 核心模块边界 | `scripts/check-module-boundaries.mjs` | 强制 core 零 GTK/WebKit/GStreamer/UI/TUI 依赖与引用、桌面领域模块不反向依赖 UI、工作区零 `tui/` 残留 |
| 桌面模块边界 | `scripts/check-module-boundaries.mjs` | 桌面领域模块（`pet/{config,flow,geometry,physics,watch}.rs`）不得引用 GTK/WebKit/GLib/GIO/`gtk4-layer-shell`/widget/main_window/tray |

## 核心状态所有权

- `crates/bot-glance/src/main.rs` 持有应用级 `Rc<Config>`、主窗口、悬浮组件、托盘、状态快照和命令通道；`LAST_BRIDGE_STATUS` 是主窗口晚创建时的状态补发来源。启动只按 `main_window.open_on_startup` 决定是否打开主窗口；`dsh_main_available()` = `dsh-webview` feature 且 `backends.dsh.enabled`，否则 `--open-main` / `--open-session` 打开设置中心后端页。已不再有 `--tui` 分流。
- `crates/bot-glance/src/backend_runtime.rs` 持有 `BackendManager`（`DshBackend` + `AlmaBackend`）、后台 tokio 线程上的命令/事件泵、Quick Prompt 多 Bot 目标状态与 Alma 线程激活回调；没有启用任何后端时不建立连接，桌宠/徽章与托盘照常运行。
- `crates/bot-glance/src/settings/` 持有四页原生设置窗口与模型；保存通过 `Config::save_full` 写回并热重载，启用后端走幂等 `enable_backend()`（探测 → 安装/更新随包插件 → 连接校验）。
- `crates/bot-glance/src/main_window/mod.rs` 持有可见性、页面栈、WebView 生命周期、空闲计时器和待打开会话；关闭窗口只隐藏，空闲计时到期才释放 WebView。`main_window_stub.rs` 在关闭 `dsh-webview` feature 时提供相同的 `MainWindow` 接口占位。
- `crates/bot-glance/src/widget/mod.rs` 持有会话状态汇总、位置、拖拽与面板/提醒协调；会话被删除或桥重连时清空旧状态。
- `crates/bot-glance/src/pet/mod.rs` 持有桌宠实例集合、窗口生命周期和动画驱动；每个实例的几何、物理与动画状态由 `pet/flow.rs` 及领域模块管理。
- `crates/bot-glance-core/src/dsh_client.rs` 持有连接桥、调用 ID、重连计时和 mux 流；`session_tracker.rs` 持有标题、运行中、等待回答三组状态，把 DSH 事件折叠成 `SessionEvent`。UI 只通过通道接收事件，不直接调用网络客户端。
- `crates/bot-glance-core/src/onboarding.rs` 持有 `ui-state` 读写、插件探测与安装进程（`Glance` = DSH 外观插件、`GlanceAdapter` = DS Bot 适配、`DsBot`、`Pet` 素材四项）；启动不再因未完成引导而强行打开主窗口，只有 DSH 主窗口打开且引导未完成时才显示五步向导。`crates/bot-glance/src/pet/download.rs` 负责 Rust 侧原生下载与原子替换（向导与设置中心共用），并在下载后即时切换原生桌宠；首次连上后仍触发一次性悬浮窗提示。
- `crates/bot-glance-core/src/config.rs` 与 `auth.rs` 以 `bot-glance` 命名空间读写配置与凭据（不再读取 `dsh-glance` 旧目录/旧环境变量）；`config.rs` 的 pet id 校验与 JSONC 清理复用 `crates/bot-glance-core/src/pet.rs`。`config.rs` 还包含 `[backends]`/`[backends.dsh]`/`[backends.alma]` 配置（Alma URL 仅允许 loopback `http://` 并规范化尾斜杠；`Config::save_full` 保留未知节与既有位置）。`UiConfig::default` 的语言默认值为 `zh-CN`（`DEFAULT_LANGUAGE`），`ui.language` 仅接受 `zh-CN`/`en`/`auto`；设置中心通用页提供这 3 个选项，重启生效，`BOT_GLANCE_LANG` 优先级最高。
- `crates/bot-glance-core/src/backend/` 是多后端契约与实现的唯一来源：`mod.rs` 契约类型、`manager.rs` `BackendManager`、`dsh.rs` `DshBackend` 事件桥接、`alma.rs` `AlmaBackend`（HTTP 控制 + WS `/ws/threads` + `$XDG_RUNTIME_DIR/bot-glance-alma.sock` 宠物桥，socket 权限 0600）；桌面层按能力分支，不按后端名硬编码特例。Alma 不提供 approvals/questions（`respond_action` 返回 `Unavailable`），取消运行经 WS `stop_generation`；激活线程只调用 `POST /api/threads/:id/activate`，不伪造桌面聚焦。
- `plugins/bot-glance-dsh-plugin`（DSH 外观插件，7 个外观字段 + `launch-url` 同步）与 `plugins/bot-glance-dsbot-plugin`（DS-Bot 页面适配）为纯 JS 插件，零 `node_modules` 构建；`plugins/bot-glance-alma-plugin`（`manifest.json` + `main.ts`）为零第三方依赖 Alma 桥接，`pet_notify` / `pet_express` 映射为 core `PetAction::{Say, Emote, Remind}`，由 `AlmaBackend::enable_backend()` 通过 Alma API 安装/更新/启停。

已确认的重复实现与偏离统一记在 [规范化任务池](BACKLOG.md)。
