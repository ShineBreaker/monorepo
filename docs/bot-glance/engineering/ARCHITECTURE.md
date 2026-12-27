# 当前架构地图

本文描述当前代码的实际边界，不替代 `docs/bot-glance/SPEC.md`。规格中的承诺若与代码不一致，以代码的实际行为为准，并记入 [规范化任务池](BACKLOG.md)。目标架构与阶段契约见 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md)。

## 运行时与依赖方向

```mermaid
flowchart TD
    CLI["CLI 与 GTK Application<br/>crates/bot-glance/src/main.rs"] --> BRIDGE["DSH 连接桥<br/>core: dsh_client.rs"]
    CLI --> STATUS["主窗口（可选 dsh-webview feature）<br/>crates/bot-glance/src/main_window/"]
    CLI --> CFG["配置与热重载<br/>core: config.rs"]
    CLI --> WIDGET["原生悬浮组件<br/>crates/bot-glance/src/widget/"]
    CLI --> TRAY["系统托盘<br/>crates/bot-glance/src/tray.rs"]
    CLI --> ONBOARD["首次引导领域逻辑<br/>core: onboarding.rs"]
    BRIDGE --> TRACKER["会话状态折叠<br/>core: session_tracker.rs"]
    BRIDGE --> AUTH["凭据与 launch URL<br/>core: auth.rs"]
    BRIDGE --> RETRY["线性重试<br/>core: retry.rs"]
    BRIDGE --> DSBOT["DS-Bot 本地 API 客户端<br/>core: ds_bot.rs"]
    STATUS --> WEBVIEW["按需加载 WebView<br/>main_window/webview.rs"]
    WIDGET --> PET["原生桌宠子系统<br/>crates/bot-glance/src/pet/"]
    PET --> PLAYER["VP9 alpha 播放与素材定位<br/>pet/player.rs + core: pet_assets.rs"]
    PET --> PETDL["桌宠素材直接下载<br/>pet/download.rs + plugins/bot-glance-dsh-plugin/lib/pet-download.js"]
    STATUS --> WIZARD["欢迎向导与连接页<br/>main_window/onboarding.rs"]
    WIZARD --> ONBOARD
    STYLE["样式安装<br/>style.rs"] --> STATUS
    STYLE --> WIDGET
    BLUR["毛玻璃后端<br/>blur.rs, blur/wayland.rs"] --> STATUS
    CLI --> DSBOT
    DSBOT --> LOCAL["DS-Bot 本地 API<br/>127.0.0.1:17830"]
    CORE["crates/bot-glance-core<br/>backend/ 契约 · pet 基础类型 · i18n"] --> BRIDGE
    CORE --> DSBOT
```

Workspace 边界：`crates/bot-glance-core` 是零 GUI 库，只包含配置、凭据、重试、DSH/DS-Bot 客户端、会话跟踪、i18n、引导、桌宠状态/素材领域逻辑与 `backend/` 多后端契约。`crates/bot-glance` 是 GTK4 + Layer-Shell + GStreamer 桌面二进制，依赖 core，不反向暴露给 core；WebKit6 由 `dsh-webview` feature 隔离（`default = ["blur-fallback", "dsh-webview"]`），关闭后主窗口走 `main_window_stub.rs`，程序仍以桌宠/徽章/托盘运行。`plugins/` 下的两个纯 JS 插件是 DSH 宿主扩展，通过宿主 Fetch 路由读写同一份 `config.toml`，并通过 `webserver/entry-url` 写入 `launch-url`；`scripts/check-module-boundaries.mjs` 强制检查 core 零 GUI/TUI 依赖与工作区零 TUI 残留。

## 权威来源

| 概念 | 当前权威实现 | 说明 |
| --- | --- | --- |
| 规格与里程碑 | `docs/bot-glance/SPEC.md` | 项目级唯一规范；实施细节以代码实际行为为准 |
| 目标架构与阶段契约 | `docs/bot-glance/engineering/BOT_GLANCE_ARCHITECTURE.md` | Workspace 拆分、多后端契约与验收门禁 |
| 配置字段、默认值、校验、位置写回 | `crates/bot-glance-core/src/config.rs` + `plugins/bot-glance-dsh-plugin/lib/schema.js` | Rust 与插件必须逐字段保持一致，现由双方测试各自覆盖 |
| 配置目录与私有文件权限 | `crates/bot-glance-core/src/auth.rs` 的 `config_dir` + `plugins/bot-glance-dsh-plugin/lib/config-file.js` 的 `resolveConfigDirectory` | 两侧都实现 XDG/HOME 规则，目录统一为 `bot-glance` |
| 多后端领域契约 | `crates/bot-glance-core/src/backend/mod.rs` | `BackendId`、`BackendCapabilities`、`BackendDetection`、`PluginState`、`BotProfile`、`BotRunState`、`BotEvent`、`PendingAction`、`PetAction` 与 `BackendAdapter`/`BotClient`/`PluginInstaller` |
| DSH API 与事件契约 | `references/DSH_API_NOTES.md` | 忽略在 git 外，源自本机 DSH 源码快照 |
| 登录 URL、cookie 形状与 authority | `crates/bot-glance-core/src/auth.rs` | WebView 与原生桥都消费这里的解析结果 |
| 连接状态与事件 | `crates/bot-glance-core/src/dsh_client.rs` + `session_tracker.rs` | 桥负责传输与生命周期；事件折叠器独占状态规则，`BridgeSnapshot`/`BridgeEvent`/`SessionEvent` 是跨模块契约 |
| 桌宠领域逻辑 | `crates/bot-glance-core/src/status.rs`、`pet.rs`、`pet_assets.rs` + `crates/bot-glance/src/pet/{config,flow,physics}.rs` | 状态归约与素材定位在 core；窗口与动画生命周期在桌面 crate |
| 设置页元数据 | `plugins/bot-glance-dsh-plugin/lib/schema.js` | 浏览器渲染与字段校验共用 |
| TOML 文档读写 | `plugins/bot-glance-dsh-plugin/lib/toml.js` | 保留未知键，不保留注释与排版 |
| 首次引导状态、插件清单与探测 | `crates/bot-glance-core/src/onboarding.rs` | `ui-state` 文件与 DSH web profile 探测；不写 `config.toml` |
| 桌宠素材来源与直接下载 | `crates/bot-glance-core/src/pet_assets.rs`、`crates/bot-glance/src/pet/download.rs`、`plugins/bot-glance-dsh-plugin/lib/pet-download.js`、`pets.js` | 管理目录 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`；Rust 与 JS 同规则，管理素材不叠加 dsh-pet 用户主配置 |
| DS-Bot 本地 API 与运行模型 | `crates/bot-glance-core/src/ds_bot.rs` | 端点/token 发现、`DsBotEndpoint` 脱敏 Debug、health/bots、历史分页、增量 `SseDecoder`、只读 run 事件与 `PendingAction`、流式发送/续流/查询/respond/cancel |
| 核心模块边界 | `scripts/check-module-boundaries.mjs` | 强制 core 零 GTK/WebKit/GStreamer/UI/TUI 依赖与引用、桌面领域模块不反向依赖 UI、工作区零 `tui/` 残留 |
| 桌面模块边界 | `scripts/check-module-boundaries.mjs` | 桌面领域模块（`pet/{config,flow,geometry,physics,watch}.rs`）不得引用 GTK/WebKit/GLib/GIO/`gtk4-layer-shell`/widget/main_window/tray |

## 核心状态所有权

- `crates/bot-glance/src/main.rs` 持有应用级 `Rc<Config>`、主窗口、悬浮组件、托盘、状态快照和命令通道；`LAST_BRIDGE_STATUS` 是主窗口晚创建时的状态补发来源。已不再有 `--tui` 分流。
- `crates/bot-glance/src/main_window/mod.rs` 持有可见性、页面栈、WebView 生命周期、空闲计时器和待打开会话；关闭窗口只隐藏，空闲计时到期才释放 WebView。`main_window_stub.rs` 在关闭 `dsh-webview` feature 时提供相同的 `MainWindow` 接口占位。
- `crates/bot-glance/src/widget/mod.rs` 持有会话状态汇总、位置、拖拽与面板/提醒协调；会话被删除或桥重连时清空旧状态。
- `crates/bot-glance/src/pet/mod.rs` 持有桌宠实例集合、窗口生命周期和动画驱动；每个实例的几何、物理与动画状态由 `pet/flow.rs` 及领域模块管理。
- `crates/bot-glance-core/src/dsh_client.rs` 持有连接桥、调用 ID、重连计时和 mux 流；`session_tracker.rs` 持有标题、运行中、等待回答三组状态，把 DSH 事件折叠成 `SessionEvent`。UI 只通过通道接收事件，不直接调用网络客户端。
- `crates/bot-glance-core/src/onboarding.rs` 持有 `ui-state` 读写、插件探测与安装进程；`main.rs` 在首次启动时把主窗口置于向导页、监视下载好的桌宠素材并即时切换原生桌宠，并在首次连上后触发一次性悬浮窗提示。`crates/bot-glance/src/pet/download.rs` 负责 Rust 侧下载与原子替换，`plugins/bot-glance-dsh-plugin/lib/pet-download.js` 负责设置页发起的同路径下载。
- `crates/bot-glance-core/src/config.rs` 与 `auth.rs` 以 `bot-glance` 命名空间读写配置与凭据（不再读取 `dsh-glance` 旧目录/旧环境变量）；`config.rs` 的 pet id 校验与 JSONC 清理复用 `crates/bot-glance-core/src/pet.rs`。
- `crates/bot-glance-core/src/backend/mod.rs` 是多后端契约的唯一来源；桌面层按能力分支，不按后端名硬编码特例；现有 DSH client 通过 core 对外暴露。
- `plugins/bot-glance-dsh-plugin`（DSH 外观/设置）与 `plugins/bot-glance-dsbot-plugin`（DS-Bot 外观）为纯 JS 插件，不依赖 `node_modules` 构建。

已确认的重复实现与偏离统一记在 [规范化任务池](BACKLOG.md)。
