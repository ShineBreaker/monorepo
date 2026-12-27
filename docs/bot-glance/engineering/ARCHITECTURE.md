# 当前架构地图

本文描述当前代码的实际边界，不替代 `docs/bot-glance/SPEC.md`。规格中的承诺若与代码不一致，以代码的实际行为为准，并记入 [规范化任务池](BACKLOG.md)。目标架构与阶段契约见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md)。

## 运行时与依赖方向

```mermaid
flowchart TD
    CLI["CLI 与 GTK Application<br/>crates/bot-glance/src/main.rs"] --> BRIDGE["DSH 连接桥<br/>core: dsh_client.rs"]
    CLI --> FRONTEND["DSH frontend launcher<br/>crates/bot-glance/src/dsh_frontend.rs"]
    FRONTEND --> DSHGLANCE["standalone dsh-glance<br/>dsh://open / dsh://session/<id>"]
    CLI --> SETTINGS["原生 GTK4 设置中心（四页）<br/>crates/bot-glance/src/settings/"]
    CLI --> CFG["配置与热重载<br/>core: config.rs"]
    CLI --> WIDGET["原生悬浮组件<br/>crates/bot-glance/src/widget/"]
    CLI --> TRAY["系统托盘<br/>crates/bot-glance/src/tray.rs"]
    CLI --> UI_STATE["界面提示状态<br/>core: ui_state.rs"]
    CLI --> RUNTIME["多后端运行时<br/>backend_runtime.rs → BackendManager"]
    RUNTIME --> MANAGER["BackendManager<br/>core: backend/manager.rs · BackendPort only"]
    RUNTIME -. composition and adapter-specific bridge .-> DSHB["DshBackend<br/>core: backend/dsh.rs"]
    RUNTIME -. composition and adapter-specific stream .-> ALMA["AlmaBackend<br/>core: backend/alma.rs"]
    BRIDGE --> TRACKER["会话状态折叠<br/>core: session_tracker.rs"]
    BRIDGE --> AUTH["凭据与 launch URL<br/>core: auth.rs"]
    BRIDGE --> RETRY["线性重试<br/>core: retry.rs"]
    BRIDGE --> DSBOT["DS-Bot 本地 API 客户端<br/>core: ds_bot.rs"]
    DSHB --> BRIDGE
    WIDGET --> PET["原生桌宠子系统<br/>crates/bot-glance/src/pet/"]
    PET --> PLAYER["VP9 alpha 播放与素材定位<br/>pet/player.rs + core: pet_assets.rs"]
    SETTINGS --> PETDL["桌宠素材原生下载<br/>pet/download.rs"]
    PET --> PETDL
    STYLE["样式安装<br/>style.rs"] --> WIDGET
    BLUR["毛玻璃后端<br/>blur.rs, blur/wayland.rs"] --> WIDGET
    CLI --> DSBOT
    DSBOT --> LOCAL["DS-Bot 本地 API<br/>127.0.0.1:17830"]
    SETTINGS --> CFG
    ALMA --> LOCALALMA["Alma 本地 HTTP + WS<br/>127.0.0.1:23001"]
    MANAGER --> PORT["BackendPort / BackendRegistration<br/>core: backend/mod.rs"]
    DSHB --> PORT
    ALMA --> PORT
    CORE["crates/bot-glance-core<br/>backend/ 契约、管理器与适配器 · pet 基础类型 · i18n"] --> BRIDGE
    CORE --> DSBOT
```

Workspace 边界：`crates/bot-glance-core` 是零 GUI/TUI 库，包含领域契约、DSH/DS-Bot 协议客户端、配置和当前 DSH/Alma 内置适配器。`BackendManager` 仅依赖对象安全 `BackendPort`；适配器实例由桌面应用组合入口注册，管理器不按具体后端分支。`scripts/check-module-boundaries.mjs` 检查 core 零 GUI/TUI 依赖，并阻止管理器引用 DSH/Alma 适配器或内置 id。扩展 id 与扩展配置可被解析和保存，但生产组合入口当前只注册 DSH、Alma；配置详情表单、外部插件发现/动态装载、所有运行时目标路由也尚未完全泛化。DSH/Alma 适配器文件目前仍与通用契约同处 core crate；这提供了管理器级依赖反转，不等于独立 crate 或动态插件 ABI。`crates/bot-glance` 是 GTK4 + Layer-Shell + GStreamer 桌面二进制，不依赖 WebKit；DSH 工作区由独立 `apps/agents/dsh-glance/` 接管，通过 `dsh://` 深链唤起。

## 权威来源

| 概念 | 当前权威实现 | 说明 |
| --- | --- | --- |
| 规格与里程碑 | `docs/bot-glance/SPEC.md` | 项目级唯一规范；实施细节以代码实际行为为准 |
| 目标架构与阶段契约 | `docs/bot-glance/engineering/BOT_GLANCE_ARCHITECTURE.md` | Workspace 拆分、多后端契约与验收门禁 |
| 本体配置字段、默认值、校验、位置写回 | `crates/bot-glance-core/src/config.rs` + `crates/bot-glance/src/settings/` | `Config::save_full` 保留未知节与既有位置；DSH 外观配置独立归 `apps/agents/dsh-glance/` |
| 本体配置目录与私有文件权限 | `crates/bot-glance-core/src/auth.rs` | 本体路径遵循 XDG/HOME 规则，目录为 `bot-glance`；DSH 前端配置由独立项目维护 |
| 多后端契约与注册表 | `crates/bot-glance-core/src/backend/{mod,manager}.rs` | `BackendId`、能力、检测、Bot/事件/错误模型与对象安全 `BackendPort`；`BackendRegistration` 适配 RPITIT traits；`BackendManager` 处理注册、去重、统一分派与 shutdown |
| 当前内置适配器 | `crates/bot-glance-core/src/backend/{dsh,alma}.rs` | DSH bridge/DS-Bot 与 Alma HTTP/WS/Unix Socket 协议的归一化实现；目前与契约同 crate，生产启动固定注册 DSH、Alma |
| 多后端运行时与 Quick Prompt 目标路由 | `crates/bot-glance/src/backend_runtime.rs` | `BackendManager` 事件泵、运行时启停、Quick Prompt 多 Bot 目标状态（`Auto` / 固定 `backend + bot_id`）；DSH 前端打开和 Alma 线程深链仍在应用层显式分发 |
| DSH API 与事件契约 | `references/DSH_API_NOTES.md` | 忽略在 git 外，源自本机 DSH 源码快照 |
| DSH 登录 URL、cookie 形状与 authority | `crates/bot-glance-core/src/auth.rs` | DSH bridge/适配器消费统一解析结果；DSH 前端窗口由 `dsh-glance` 自己持有 |
| 连接状态与事件 | `crates/bot-glance-core/src/dsh_client.rs` + `session_tracker.rs` | 桥负责传输与生命周期；事件折叠器独占状态规则，`BridgeSnapshot`/`BridgeEvent`/`SessionEvent` 是跨模块契约 |
| 桌宠领域逻辑 | `crates/bot-glance-core/src/status.rs`、`pet.rs`、`pet_assets.rs` + `crates/bot-glance/src/pet/{config,flow,physics}.rs` | 状态归约与素材定位在 core；窗口与动画生命周期在桌面 crate |
| 设置页字段与校验 | `crates/bot-glance/src/settings/{model,backends_page,pet_page,assistant_page,general_page}.rs` + `crates/bot-glance-core/src/config.rs` | 原生四页设置中心是本体配置入口；DSH 外观插件与 schema 位于独立 `apps/agents/dsh-glance/`。内置 DSH/Alma 专属设置仍由应用页分支呈现，扩展后端 UI schema 尚未统一 |
| DSH 插件 TOML 文档读写 | `apps/agents/dsh-glance/plugins/dsh-glance-plugin/lib/toml.js` | 保留未知键，不保留注释与排版；不属于 bot-glance workspace |
| 桌面伴侣一次性提示状态 | `crates/bot-glance-core/src/ui_state.rs` | 独立 `ui-state` 文件，不写入 `config.toml`；只保留 `widget_hint_shown` |
| 桌宠素材来源与直接下载 | `crates/bot-glance-core/src/pet_assets.rs`、`crates/bot-glance/src/pet/download.rs`、`crates/bot-glance/src/settings/pet_page.rs` | 原生 Rust 下载 `dsh-pet` v0.4.14（npm/jsDelivr）到 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`；向导与设置中心共用 |
| 原生设置中心四页 | `crates/bot-glance/src/settings/` | 后端与插件、宠物与形象、助手与交互、通用；不依赖 WebKit |
| DS-Bot 本地 API 与运行模型 | `crates/bot-glance-core/src/ds_bot.rs` | 端点/token 发现、`DsBotEndpoint` 脱敏 Debug、health/bots、历史分页、增量 `SseDecoder`、只读 run 事件与 `PendingAction`、流式发送/续流/查询/respond/cancel |
| 核心模块边界 | `scripts/check-module-boundaries.mjs` | 强制 core 零 GTK/WebKit/GStreamer/UI/TUI 依赖与引用、桌面领域模块不反向依赖 UI、工作区零 `tui/` 残留 |
| 桌面模块边界 | `scripts/check-module-boundaries.mjs` | 桌面领域模块（`pet/{config,flow,geometry,physics,watch}.rs`）不得引用 GTK/WebKit/GLib/GIO/`gtk4-layer-shell`/widget/main_window/tray |

## 核心状态所有权

- `crates/bot-glance/src/main.rs` 持有 GTK Application、配置、悬浮组件、托盘、DSH bridge 与 CLI 命令入口；没有 bot-glance 内部 DSH WebView 主窗口。`dsh_main_available()` 表示 DSH 后端启用且所配外部 frontend 当前受支持；`--open-main` / `--open-session` 在不可用时打开后端设置页。启动开关只拉起外部 DSH frontend。
- `crates/bot-glance/src/backend_runtime.rs` 持有 `BackendManager`（当前启动时注册 `DshBackend` + `AlmaBackend`）、后台 tokio 线程命令/事件泵和 Quick Prompt 多 Bot 目标状态。发送、Bot 汇总和 adapter shutdown 经 Port；打开目标和部分重连/设置行为仍区分内置 DSH/Alma。没有启用后端时不建立连接，桌宠/徽章与托盘照常运行。
- `crates/bot-glance/src/settings/` 持有四页原生设置窗口与模型；保存通过 `Config::save_full` 写回并热重载，启用操作经适配器 `enable_backend()`，仅由实际支持安装插件的适配器执行安装。
- `crates/bot-glance/src/widget/mod.rs` 持有会话状态汇总、位置、拖拽与面板/提醒协调；会话被删除或桥重连时清空旧状态。
- `crates/bot-glance/src/pet/mod.rs` 持有桌宠实例集合、窗口生命周期和动画驱动；每个实例的几何、物理与动画状态由 `pet/flow.rs` 及领域模块管理。
- `crates/bot-glance-core/src/dsh_client.rs` 持有连接桥、调用 ID、重连计时和 mux 流；`session_tracker.rs` 持有标题、运行中、等待回答三组状态，把 DSH 事件折叠成 `SessionEvent`。UI 只通过通道接收事件，不直接调用网络客户端。
- `crates/bot-glance-core/src/ui_state.rs` 只持有伴侣提示的一次性 `ui-state` 标记；DSH 前端窗口和连接向导归 `apps/agents/dsh-glance/`。`crates/bot-glance/src/pet/download.rs` 负责 Rust 侧原生下载与原子替换，并在下载后即时切换原生桌宠；首次连上后仍触发一次性悬浮窗提示。
- `crates/bot-glance-core/src/config.rs` 以 `bot-glance` 命名空间读写本体配置；它保留 DSH/Alma 专用节，并通过 `[backends.<id>]` / `BackendsConfig.additional` 支持扩展项与未知 TOML 字段。`Config::save_full` 保留未知节与既有位置。Alma URL 仅允许 loopback `http://` 并规范化尾斜杠；`UiConfig::default` 的语言默认值为 `zh-CN`，`ui.language` 仅接受 `zh-CN`/`en`/`auto`。
- `crates/bot-glance-core/src/backend/` 是通用契约、管理器和当前内置适配器的来源；管理器本身只按 `BackendPort` 分派，但应用运行时的 DSH 外部 frontend 和 Alma 会话窗口操作仍包含内置后端特例。Alma 不提供 approvals/questions（`respond_action` 返回 `Unavailable`），取消运行经 WS `stop_generation`。
- `apps/agents/dsh-glance/plugins/` 拥有 DSH 外观与 DS-Bot 页面插件；`apps/agents/bot-glance/plugins/bot-glance-alma-plugin/` 是随本体发布的零第三方依赖 Alma 桥接插件，`pet_notify` / `pet_express` 映射为 core `PetAction::{Say, Emote, Remind}`，由 `AlmaBackend::enable_backend()` 通过 Alma API 安装/更新/启停。

已确认的重复实现与偏离统一记在 [规范化任务池](BACKLOG.md)。
