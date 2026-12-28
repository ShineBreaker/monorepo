# 当前架构地图

本文描述当前代码的实际边界，不替代 `docs/bot-glance/SPEC.md`。规格中的承诺若与代码不一致，以代码的实际行为为准，并记入 [规范化任务池](BACKLOG.md)。目标架构与阶段契约见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md)。

## 运行时与依赖方向

```mermaid
flowchart TD
    CLI["CLI 与 GTK Application<br/>crates/bot-glance/src/main.rs"]
    RUNTIME --> BRIDGE["DSH 连接桥<br/>DSH adapter: dsh_client.rs"]
    CLI --> FRONTEND["DSH frontend launcher<br/>crates/bot-glance/src/dsh_frontend.rs"]
    FRONTEND --> DSHGLANCE["standalone dsh-glance<br/>dsh://open / dsh://session/<id>"]
    CLI --> SETTINGS["原生 GTK4 设置中心（六页）<br/>crates/bot-glance/src/settings/"]
    CLI --> CFG["配置与热重载<br/>desktop: config.rs"]
    CLI --> WIDGET["原生悬浮组件<br/>crates/bot-glance/src/widget/"]
    CLI --> TRAY["系统托盘<br/>crates/bot-glance/src/tray.rs"]
    CLI --> UI_STATE["界面提示状态<br/>core: ui_state.rs"]
    CLI --> RUNTIME["多后端运行时<br/>backend_runtime.rs → BackendManager"]
    RUNTIME --> MANAGER["BackendManager<br/>core: backend/manager.rs · BackendPort only"]
    CLI -. create_backend_registry .-> DSHB["DshBackend<br/>crates/bot-glance-dsh-adapter"]
    CLI -. create_backend_registry .-> ALMA["AlmaBackend<br/>crates/bot-glance-alma-adapter"]
    BRIDGE --> EVENTS["工具事件与群聊中继归约<br/>DSH adapter: work_status.rs"]
    EVENTS --> STATE["工作状态与会话聚合<br/>core: status.rs"]
    BRIDGE --> TRACKER["会话状态折叠<br/>DSH adapter: session_tracker.rs"]
    BRIDGE --> AUTH["凭据与 launch URL<br/>DSH adapter: auth.rs"]
    BRIDGE --> RETRY["线性重试<br/>DSH adapter: retry.rs"]
    BRIDGE --> DSBOT["DS-Bot 本地 API 客户端<br/>DSH adapter: ds_bot.rs"]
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
    MANAGER --> PORT["BackendPort / BackendRegistration<br/>bot-glance-backend-api"]
    DSHB --> PORT
    ALMA --> PORT
    DSHB --> CORE["bot-glance-core<br/>共享基础设施"]
    ALMA --> CORE
    CORE --> PORT
    AUTH --> FILES["私有文件与脱敏<br/>core: security.rs"]
    CFG --> FILES
```

Workspace 边界：`bot-glance-backend-api` 唯一持有共享 Port / 领域类型；`bot-glance-core` 持有 `BackendManager` 和通用领域服务；DSH 与 Alma 协议翻译分别位于独立 `bot-glance-dsh-adapter` / `bot-glance-alma-adapter` crate，彼此不依赖，应用组合入口显式注册。适配器声明并验证自己的 `[backends.<id>]` schema，未知配置字段仍保留。`scripts/check-module-boundaries.mjs` 机器检查 API/core 不依赖具体 adapter、adapter 只依赖 API/core 且彼此不依赖、Manager 的操作与按 id 订阅只按 Port 分派。Quick Prompt 与 Toast 使用通用 `BackendWindowTarget` / `BackendWindowRouter`，DSH / Alma 的深链语义由分离的 launcher 处理。生产仍静态注册两个内置 adapter，不加载动态 ABI。`crates/bot-glance` 是 GTK4 + Layer-Shell + GStreamer 桌面二进制，不依赖 WebKit；DSH 工作区由独立 `apps/agents/dsh-glance/` 接管。

## 权威来源

| 概念 | 当前权威实现 | 说明 |
| --- | --- | --- |
| 规格与里程碑 | `docs/bot-glance/SPEC.md` | 项目级唯一规范；实施细节以代码实际行为为准 |
| 目标架构与阶段契约 | `docs/bot-glance/engineering/BOT_GLANCE_ARCHITECTURE.md` | Workspace 拆分、多后端契约与验收门禁 |
| 本体配置字段、默认值、校验、位置写回 | `crates/bot-glance/src/config.rs` + `crates/bot-glance/src/settings/` | `Config::save_full` 保留未知节与既有位置；DSH 外观配置独立归 `apps/agents/dsh-glance/` |
| 应用路径、日志脱敏与 Rust 私有文件写入 | `crates/bot-glance-core/src/security.rs` | 本体路径遵循 XDG/HOME 规则，目录为 `bot-glance`；DSH 前端配置由独立项目维护 |
| 多后端契约 | `crates/bot-glance-backend-api/src/lib.rs` | `BackendId`、能力、检测、Bot/事件/错误模型、对象安全 `BackendPort` 与 adapter-owned 配置 schema 校验契约 |
| 注册与调度 | `crates/bot-glance-core/src/backend/manager.rs` | `BackendManager` 仅按 `BackendPort` 注册、去重、统一分派、按 id 订阅与 shutdown，不导入具体适配器 |
| 内置适配器 | `crates/bot-glance-dsh-adapter/src/lib.rs`、`crates/bot-glance-alma-adapter/src/lib.rs` | 各自归一化 DSH / DS-Bot 与 Alma 协议；共用 `crates/bot-glance-backend-testkit` 黑盒 conformance 断言 |
| 运行时及窗口组合 | `crates/bot-glance/src/main.rs`、`crates/bot-glance/src/backend_runtime.rs` | `create_backend_registry` 注册 Port；`configured_window_router` 注册窗口；运行时按 id 调度，`EventBot` 统一匹配 Bot 名称与会话 |
| 窗口协议 | `crates/bot-glance/src/window_router.rs`、`crates/bot-glance/src/window_router/alma.rs`、`crates/bot-glance/src/window_router/dsh.rs` | router 负责注册、可用性、分派；launcher 负责事件标识解释、深链与激活，不在核心分叉 |
| DSH API 与事件契约 | `references/DSH_API_NOTES.md` | 忽略在 git 外，源自本机 DSH 源码快照 |
| DSH 登录 URL、cookie 形状与 authority | `crates/bot-glance-dsh-adapter/src/auth.rs` | DSH adapter 消费统一解析结果；DSH 前端窗口由 `dsh-glance` 自己持有 |
| 连接状态与事件 | `crates/bot-glance-dsh-adapter/src/dsh_client.rs` + `session_tracker.rs` | DSH bridge 负责传输与生命周期；事件折叠器持有会话状态规则 |
| 后端配置字段与验证 | `bot-glance-backend-api::BackendConfigSchema` + 两个 adapter 的 `backend_config_schema()` | 应用提取 `enabled`，`BackendsConfig::adapter_values` 交付剩余字段，adapter 按自身 schema 校验；未知字段保留；原生 UI 目前仍有 DSH/Alma 专属编辑控件 |
| DSH 插件 TOML 文档读写 | `apps/agents/dsh-glance/plugins/dsh-glance-plugin/lib/toml.js` | 保留未知键，不保留注释与排版；不属于 bot-glance workspace |
| 桌面伴侣一次性提示状态 | `crates/bot-glance-core/src/ui_state.rs` | 独立 `ui-state` 文件，不写入 `config.toml`；只保留 `widget_hint_shown` |
| 桌宠素材来源与直接下载 | `crates/bot-glance-core/src/pet_assets.rs`、`crates/bot-glance/src/pet/download.rs`、`crates/bot-glance/src/settings/pet_page.rs` | 原生 Rust 下载 `dsh-pet` v0.4.14（npm/jsDelivr）到 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`；向导与设置中心共用 |
| 原生设置中心六页 | `crates/bot-glance/src/settings/` | 分组侧栏：后端与插件、外观、额度与提醒、台词包、助手与交互、通用与关于；不依赖 WebKit |
| DS-Bot 本地 API 与运行模型 | `crates/bot-glance-dsh-adapter/src/ds_bot.rs` | 端点/token 发现、`DsBotEndpoint` 脱敏 Debug、health/bots、历史分页、增量 `SseDecoder`、只读 run 事件与 `PendingAction`、流式发送/续流/查询/respond/cancel |
| 核心模块边界 | `scripts/check-module-boundaries.mjs` | 强制 core 零 GTK/WebKit/GStreamer/UI/TUI 依赖与引用、桌面领域模块不反向依赖 UI、工作区零 `tui/` 残留 |
| 桌面模块边界 | `scripts/check-module-boundaries.mjs` | 桌面领域模块（`pet/{config,flow,geometry,physics,watch}.rs`）不得引用 GTK/WebKit/GLib/GIO/`gtk4-layer-shell`/widget/main_window/tray |

## 核心状态所有权

- `crates/bot-glance/src/main.rs` 持有 GTK Application、配置、悬浮组件、托盘、桥状态快照与 CLI 命令入口；没有 bot-glance 内部 DSH WebView 主窗口。`dsh_main_available()` 表示 DSH 后端启用且所配外部 frontend 当前受支持；`--open-main` / `--open-session` 在不可用时打开后端设置页。启动开关只拉起外部 DSH frontend。
- `crates/bot-glance/src/backend_runtime.rs` 持有 `BackendManager`、单工作线程 Tokio 运行时、按注册 id 管理的订阅任务、DSH bridge 和 Quick Prompt 目标。只有启用且已注册的后端可接收消息和向 UI 投递事件；DSH 常驻的内存订阅不发起连接。工作区桥仅消费所属 adapter 声明的工作区目标。原生会话事件直接驱动伴侣，最近活跃记录工作区 Bot 而非会话 id；DS-Bot 状态通过 Port 投递。停用时清除该后端目标、工作态和提醒。
- `crates/bot-glance/src/settings/` 持有六页原生设置窗口与模型；保存通过 `Config::save_full` 写回并热重载，启用操作经适配器 `enable_backend()`，仅由实际支持安装插件的适配器执行安装。
- `crates/bot-glance/src/widget/mod.rs` 持有会话状态汇总、位置、拖拽与面板/提醒协调；会话被删除或桥重连时清空旧状态。
- `crates/bot-glance/src/pet/mod.rs` 持有桌宠实例集合、窗口生命周期和动画驱动；每个实例的几何、物理与动画状态由 `pet/flow.rs` 及领域模块管理。
- `crates/bot-glance-dsh-adapter/src/dsh_client.rs` 持有连接桥、调用 ID、重连计时和 mux 流；`session_tracker.rs` 持有标题、运行中、等待回答三组状态，把 DSH 事件折叠成 `SessionEvent`。UI 只通过通道接收事件，不直接调用网络客户端。
- `crates/bot-glance-core/src/ui_state.rs` 只持有伴侣提示的一次性 `ui-state` 标记；DSH 前端窗口和连接向导归 `apps/agents/dsh-glance/`。`crates/bot-glance/src/pet/download.rs` 负责 Rust 侧原生下载与原子替换，并在下载后即时切换原生桌宠；首次连上后仍触发一次性悬浮窗提示。
- `crates/bot-glance/src/config.rs` 以 `bot-glance` 命名空间读写本体配置；它保留 DSH/Alma 专用节，并通过 `[backends.<id>]` / `BackendsConfig.additional` 支持扩展项与未知 TOML 字段。`Config::save_full` 保留未知节与既有位置。Alma URL 仅允许 loopback `http://` 并规范化尾斜杠；`UiConfig::default` 的语言默认值为 `zh-CN`，`ui.language` 仅接受 `zh-CN`/`en`/`auto`。
- `crates/bot-glance-core/src/backend/` 持有通用管理器与注册；唯一领域契约归 `bot-glance-backend-api`，DSH 与 Alma 协议适配分别归独立 crate。管理器只按 `BackendPort` 分派；应用运行时的 DSH 外部 frontend 和 Alma 会话窗口操作仍包含内置后端集成。Alma 不提供 approvals/questions（`respond_action` 返回 `Unavailable`），取消运行经 WS `stop_generation`。
- `apps/agents/dsh-glance/plugins/` 拥有 DSH 外观与 DS-Bot 页面插件；`apps/agents/bot-glance/plugins/bot-glance-alma-plugin/` 是随本体发布的零第三方依赖 Alma 桥接插件，`pet_notify` / `pet_express` 映射为 core `PetAction::{Say, Emote, Remind}`，由 `AlmaBackend::enable_backend()` 通过 Alma API 安装/更新/启停。

## 后端能力与降级

以各 adapter 的 `capabilities()` 和 `config_schema()` 为准；窗口能力由桌面 launcher 独立声明。

| 后端 | 消息与事件 | 差异与降级 | 窗口 |
| --- | --- | --- | --- |
| DSH / DS-Bot | 工作区桥与 mux；Bot 本地 HTTP/SSE | 工作区保留单桥；DS-Bot 支持审批与提问；插件由独立前端管理 | DSH 前端或会话 |
| Alma | HTTP、WS、Unix Socket | 无审批与提问，返回 `Unavailable`；无增强插件时主通道仍可用 | Alma 主窗口或线程 |
| 扩展 | 实现 Port 并在应用注册 | 按能力协商；未知配置键值保留 | 没有 launcher 时隐藏入口 |

已确认的重复实现与偏离统一记在 [规范化任务池](BACKLOG.md)。
