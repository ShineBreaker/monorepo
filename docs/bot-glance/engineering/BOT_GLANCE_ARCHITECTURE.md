# `bot-glance` 目标架构与拆包重构

> 状态：阶段 0–4 已落地（现状以代码为准），阶段 5 未开始。共享 API、Port 黑盒契约测试工具、DSH/Alma 独立 adapter crate、adapter-owned 配置 schema 与通用窗口目标路由已建立；静态 adapter / launcher 注册和内置设置控件仍由应用组装，DSH adapter 独占协议服务。后续治理项见 [BACKLOG.md](BACKLOG.md)。
> 前置基线：阶段 0（`tooling/release.py` 修复、`v1.3.3` 文档对齐）已完成；`dsh-glance-v1.3.3` 是旧命名空间下最后一个发布 tag。
> 设计权威：[docs/DESIGN.md](../../DESIGN.md) 是 UI/UX 最高准则；本文只记录 `bot-glance` 的架构、接口与验收门禁。当前实现契约见 [SPEC.md](../SPEC.md)，决策历史见 [DECISIONS.md](DECISIONS.md)，任务池见 [BACKLOG.md](BACKLOG.md)。

## 1. 本体定位与后端范围

- **`bot-glance`** 是带有助手功能的轻量原生桌面宠物：桌宠/悬浮徽章、Quick Prompt、One Step、Big Bang、Toast、托盘、原生设置中心与后端管理。DSH WebKit 工作区由独立 `dsh-glance` 应用提供；本体只通过配置的前端 launcher 派发 `dsh://` 链接，不依赖 WebKitGTK。
- **后端优先级**（D21）：
  - **Tier 1（阶段 1–3 落地）**：**Alma**（原生多 Persistent Bot，本地 HTTP + WS，支持插件开关一键安装）与 **DSH / DS-Bot**（现有 DSH Workspace + DS-Bot 本地 HTTP/SSE）。
  - **Tier 2（阶段 5，后续阶段）**：**MiniMax Code**（`mcode` v0.8.5 无对外本地 Bot HTTP/WS 服务，仅暴露 `mcode acp` stdio JSON-RPC 与 Plugin Hooks）作为 ACP 准 Bot 代理适配，不伪装成多 Bot 原生后端。
- **TUI 独立**（D22）：原 `--tui` 已拆为独立顶层项目 `apps/agents/dsh-tui/`，作为 DSH / DS-Bot 的纯终端客户端，零 GTK/WebKit/GStreamer、零对 `bot-glance` 的依赖、完全自包含。
- **干净切换（D24）**：`dsh-glance` → `bot-glance` 不保留 `~/.config/dsh-glance` 与 `DSH_GLANCE_*` 兼容层；新命名空间为 `~/.config/bot-glance` 与 `BOT_GLANCE_*`。

## 2. 仓库拆包拓扑

```mermaid
flowchart TD
    subgraph BG["apps/agents/bot-glance/ (Cargo Workspace)"]
        API["crates/bot-glance-backend-api<br/>BackendPort · domain types · config schema"]
        CORE["crates/bot-glance-core<br/>BackendManager · app services · i18n"]
        TESTKIT["crates/bot-glance-backend-testkit<br/>black-box conformance assertions"]
        APP["crates/bot-glance<br/>GTK4 · Layer-Shell · GStreamer<br/>桌宠/徽章 · Quick Prompt · One Step · Big Bang · Toast · 托盘<br/>原生设置中心 · DSH dsh:// launcher"]
        PLUGINS["plugins/<br/>Alma 桥接插件 · bot-glance-dsh-plugin<br/>（驱动宿主 + DS Bot 界面/主题适配）"]
        DSH["bot-glance-dsh-adapter<br/>DSH / DS-Bot protocol translation"]
        ALMA["bot-glance-alma-adapter<br/>Alma HTTP / WS / socket translation"]
        ROUTER["BackendWindowRouter<br/>generic window targets + registered launchers"]
    end
    DSH_FRONTEND["apps/agents/dsh-glance/<br/>WebKit workspace · DSH 外观插件"]
    TUI["apps/agents/dsh-tui/ (独立顶层项目)<br/>ratatui · crossterm · 零 GUI 依赖 · 零 bot-glance 依赖"]
    APP --> CORE
    APP --> API
    APP --> DSH
    APP --> ALMA
    APP --> ROUTER
    CORE --> API
    TESTKIT --> API
    APP & CORE & DSH & ALMA -. dev-only .-> TESTKIT
    DSH --> API
    ALMA --> API
    DSH --> CORE
    ALMA --> CORE
    APP -. dsh:// .-> DSH_FRONTEND
    MCODE["MiniMax Code ACP 适配器"] -. 阶段 5 .-> API
    APP -. 后端开关一键安装 .-> PLUGINS
```

| 位置 | 包/二进制 | 职责与边界 | 构建/发布 |
| --- | --- | --- | --- |
| `apps/agents/bot-glance/crates/bot-glance-backend-api` | `bot-glance-backend-api`（lib） | 唯一多后端领域 Port、领域类型、适配器配置 schema 与规范化校验契约；不依赖 core 或任何 adapter。 | Workspace 内部库，随 `bot-glance` 版本发布 |
| `apps/agents/bot-glance/crates/bot-glance-backend-testkit` | `bot-glance-backend-testkit`（lib） | 所有适配器复用的黑盒 Port 契约断言和运行时测试替身；工作区内只依赖 backend API。 | Workspace 内部测试工具库 |
| `apps/agents/bot-glance/crates/bot-glance-core` | `bot-glance-core`（lib） | `BackendManager`、共享文件与领域服务；管理器只接受对象安全 Port，不依赖具体 adapter。禁止持有后端协议、认证与会话实现。禁止依赖 GTK、WebKit、GStreamer、ratatui。 | Workspace 内部库，随 `bot-glance` 版本发布 |
| `apps/agents/bot-glance/crates/bot-glance-dsh-adapter`、`bot-glance-alma-adapter` | 独立 backend adapters（lib） | 分别翻译 DSH / DS-Bot 与 Alma 协议，提供所属后端 config schema，依赖 API 与现存 core 服务；互不依赖。 | Workspace 内部库，随 `bot-glance` 版本发布 |
| `apps/agents/bot-glance/crates/bot-glance` | `bot-glance`（bin） | GTK4 + Layer-Shell + GStreamer 桌宠本体；应用配置、原生设置中心、后端管理、DSH 外部前端 launcher。具体 adapter 只在应用组装入口注册，常用操作通过 core Port 分派。 | `tooling/project-matrix.toml`：`ci_profile = "rust-desktop"`，`release_profile = "bot-glance"`，`release_prefixes = ["bot-glance-v"]` |
| `apps/agents/bot-glance/plugins/` | 随包附带的纯 JS/TS 插件 | `bot-glance-alma-plugin`（Alma 桥接与宠物工具）与 `bot-glance-dsh-plugin`（驱动宿主；DS Bot 界面与主题适配）；Alma 插件与 bot-glance 同版本发布 | 打包进 Guix、`.deb`、`.rpm`、`.AppImage` 与对应源目录 |
| `apps/agents/dsh-glance/` | 独立 DSH WebKit 前端 | DSH 外观插件、主窗口与连接向导；只服务 DSH 前端，不含 DS Bot 适配；不由 bot-glance 后端安装或管理 | 独立项目、版本与 CI/release 入口 |
| `apps/agents/dsh-tui/` | `dsh-tui`（bin） | 独立自包含的 DSH Workspace + DS-Bot Bot 纯终端客户端；保留现有 TUI 输入、渲染、OSC 7501、审批/提问与测试。零 GTK/WebKit/GStreamer，零 `bot-glance` 依赖。 | 独立 `justfile`；`ci_profile = "rust"`（不装桌面系统库）；`release_prefixes = ["dsh-tui-v"]`；独立 release profile 与源码归档 |

阶段 1–4 已完成：`bot-glance` Cargo Workspace 与独立 `dsh-tui` 已登记；共享后端契约、adapter crate、conformance testkit、schema 验证、窗口目标路由与模块依赖检查已落地。DSH WebKit 应用继续作为独立 `apps/agents/dsh-glance/` 存在并管理自身前端与插件。根级注册落地于 `tooling/project-matrix.toml`、`tooling/release.py`、`.github/workflows/{monorepo-ci,release}.yml`、`modules/monorepo/packages/`、`site/` 与 `.github/dependabot.yml`；历史 `dsh-glance-v*` tag 保留。

## 3. Shared Backend Port Contract

模块只暴露以下契约；UI 与插件不得直接拼 HTTP/WS 或解析后端私有载荷。所有外部输入在入口校验一次，内部传递已定型的类型；无界重试或吞错降级一律禁止。

### 3.1 `BackendAdapter`

- 元数据与能力：`id`、`display_name`、`capabilities`（`multi_bot`、`streaming`、`approvals`、`questions`、`workspace_mode`、`pet_control_tool`）；扩展 id 必须是最多 32 字节、无连续短横线的规范小写 ASCII kebab-case。
- `detect()`：零配置探测本机状态，返回 `NotInstalled | Stopped | NeedsAuth | Ready { bots_count }`。例如 Alma 探测 `~/.config/alma/native-server-*.pid` + `/api/health`；DSH 探测 `dsh.home`、`dsh web` 与 DS-Bot。
- `PluginInstaller`：`plugin_state()` → `NotInstalled | InstalledDisabled | Active | Outdated`；`enable_backend()` 是由适配器实现的幂等生命周期操作，可安装/更新插件，也可对外部管理的服务返回成功空操作；不能假定每个后端都拥有随包插件。`disable_backend()` 停止适配器支持的实时连接/插件，`uninstall_plugin()` 由支持它的适配器实现。

### 3.2 `BotClient` 与事件流

- `list_bots() -> Vec<BotProfile>`（统一 `backend_id`、`bot_id`、`name`、`slug`、`avatar/color`、`state`）。
- `send_message(target_bot, text, attachments)`、`fetch_history(target_bot, cursor)`、`respond_action(id, answer)`、`cancel_run(run_id)`。
- `subscribe() -> Stream<BotEvent>`：
  - `StatusChanged { backend, bot_id, state: Idle | Working | NeedsInput | Done | Error, summary, title?: String, task?: String }`：驱动桌宠动画、气泡、提醒条与徽章。使用同后端 Bot 档案名、事件标题或本地化的未命名会话，不用内部 ID 当标题。Alma 适配器为 WS 事件查询并短时缓存 `GET /api/threads/:id` 的标题。`task` 是独立的工具摘要或驱动方提供的可见短句，不作会话标题。插件通过[应用级驱动服务](../DRIVER.md)接入，不依附任何单个后端的订阅生命周期。
  - `StreamDelta { backend, run_id, conversation_id, kind: Text | Thinking | ToolProgress, chunk }`；事件携带来源后端和可选会话目标，会话标识与 run id 分离，UI 不从全局活动目标猜测路由归属。
  - `ActionRequired(PendingAction::Approval | UserQuestion)`：桌面弹原生卡片/Toast，TUI 弹交互模态。
  - `PetDirective(PetAction)`：`PetAction::{Emote { name }, Say { text }, Remind { text, after_secs }}`，允许后端插件让桌宠执行动作、说话或发起提醒。
- 工作区能力目前没有独立的 `WorkspaceClient` trait：是否支持工作区由 `BackendCapabilities::workspace_mode` 声明，目标识别由适配器提供；DSH 工作区操作仍经 DSH bridge，其他适配器按自己的 Port 实现发送；`dsh-tui` 不依赖 `bot-glance-core`，其 DSH/DS-Bot 客户端自包含。
- 约束：`crates/bot-glance-core` 的模块边界由脚本检查，禁止反向依赖任何 GUI/终端层；领域逻辑不写入共享公共路径。

### 3.3 对象安全注册与扩展配置

- `BackendRegistration<T>` 把 `BackendAdapter`、`PluginInstaller` 与 `BotClient` 收敛为对象安全 `BackendPort`；应用组合入口注册 `Vec<Arc<dyn BackendPort>>`，`BackendManager` 检查重复 id 后统一分派操作、按 id 订阅事件流，不导入任何具体适配器类型或 id。
- `BackendId` 保留 DSH/Alma 内置 id，并以固定容量 `BackendName` 表示扩展 id。配置保留 `[backends.dsh]` / `[backends.alma]` 内置节与 `[backends.<id>]` 扩展表；schema 描述字段类型、必填、默认值及约束，默认保留未知 TOML 字段。当前应用仍只在组合入口注册 DSH、Alma；通用 schema 不是动态表单，扩展后端 UI 暂不自动生成。
- 注册时必须用 `BackendsConfig::adapter_values(id)` 读取适配器字段；`enabled` 是应用开关，不送入私有 schema。DSH 的历史 `[dsh]` 和 `[pet]` 绑定仅由组合入口提供给 `DshOptions`。禁止让 manager 或适配器依赖完整 `Config`。
- DSH 的 `can_enable_without_auth` 与工作区目标识别由适配器声明。`BackendManager` 不引用具体 adapter 或内置 id；统一操作与按 id 的事件订阅均通过 Port；通用 `BackendWindowTarget` / `BackendWindowRouter` 把目标选择与窗口协议解耦，各 launcher 处理各自深链、激活及事件标识回退。DSH 前端启动配置和重连入口仍由应用显式组装；当前 adapter 是独立静态 crate，不是动态插件 ABI。
- DSH adapter 与 Alma adapter 已位于独立 crate，统一依赖 `bot-glance-backend-api`，adapter 间禁止相互依赖；`bot-glance-backend-testkit` 提供黑盒 Port 契约断言和 `MockBackend`，重复 id 注册和 manager 的订阅/关停由 `bot-glance-core` 自身测试验证，避免 testkit 反向依赖实现层。通用窗口 router 只含目标选择与 launcher 分派；内置 launcher 在 `main.rs::configured_window_router` 注册，Port 在同一文件的 `create_backend_registry` 注册。DSH adapter 持有 `DshConfig`、`retry`、`auth`、`dsh_client`、`ds_bot`、`session_tracker`、`work_status` 与 `dsh_link`；core 提供共用的文件、脱敏与基址校验工具。

## 4. 设置三权分立

| 归属 | 包含内容 | 变化 |
| --- | --- | --- |
| **A. `bot-glance` 原生设置中心** | 桌宠开关/选宠/图层/素材下载管理、徽章尺寸/透明度/图标、Quick Prompt 默认目录与自动轮换、长按拖动阈值、Toast 停留时长、界面语言、DSH 前端启动开关、助手交互默认项 | 已从 `bot-glance-dsh-plugin` 完整迁出；不依赖任何后端即可配置桌宠。日常配置统一走 `--open-settings` 的六页原生设置中心；DSH 的 WebKit 主窗口及首次连接向导由独立 `dsh-glance` 所有。 |
| **B. `bot-glance` 后端管理页（原生）** | DSH / Alma 与已注册扩展后端的状态、一键启停、连接诊断、默认 Bot 选择、适配器专属端点/凭据、插件修复/重装 | 已作为原生设置中心「后端与插件」页落地；共同操作经注册表调度，扩展后端只需新增适配器并在组合入口注册，专属设置由该适配器实现。 |
| **C. DSH 外观插件（瘦身保留在 DSH 内）** | `theme.palette`、`theme.variant`、`theme.custom_colors`、`main_window.opacity`、`main_window.blur`、`main_window.blur_radius`、`main_window.inject_transparent_css`（归 `dsh-glance`）；DS-Bot 主题接管与侧栏毛玻璃适配由 `bot-glance-dsh-plugin` 承担（消费 DSH 外观插件发布的外观快照） | 已实施：`lib/schema.js` 只保留这 7 个外观字段（默认值与 `config.rs` 一致，热重载）；不再维护跨语言 26 字段全量配置 UI/契约。保留 `webserver/entry-url` 监听写 `launch-url`（`0600`）的自动登录同步与损坏 bundle 清理 |

配置写入继续遵守既有的独占创建、`0600`、原子 rename、失败清理契约；DSH 外观插件只读写外观字段，未知键保留。

## 5. 原生 GTK4 设置与后端开关 UI 规格

严格遵循 [docs/DESIGN.md](../../DESIGN.md)（奥卡姆剃刀、关注点分离、渐进披露、2–3 级实心表面、90/9/1 色彩守恒、无边框/无粉彩噪音、唯一主 CTA、即时反馈锁宽、双模对比度与 IME 兼容），复用意图统一的实心令牌，不新造并行设计体系。

- **信息架构**：单一 960×720（最小 820×600）设置窗口，左侧分组侧栏含 6 个带图标导航项：连接（**后端与插件**）、桌宠（**外观**、**额度与提醒**、**台词包**）、助手（**助手与交互**）、系统（**通用与关于**）；每页顶部为页面图标 + 标题/一句描述，内容为图标设置行卡片。外观页含大尺寸静态预览与形象缩略图网格；额度页含进度条 + 阈值刻度概览（低于阈值/耗尽切换语义色）；后端页为大状态卡；助手页含交互速览。窗口关闭按钮与键盘 `Esc` 可预期退出；焦点环可见，全流程 `Tab`/`Shift+Tab`/方向键可达。
- **后端与插件页**：每个已注册后端一行，关闭时只展示「名称 + 探测摘要 + Switch」；开关开启后平滑展开「默认 Bot 选择 / 适配器支持的配置 / 插件状态与修复」，超过 1 层的高级参数收进单个「高级」折叠区。通用信息不分叉后端类型，专属配置由适配器负责。
- **开关即连通**：拨动 Switch 后行内呈现定宽加载态（保持宽度、透明占位 + 居中 Spinner，零布局抖动），执行幂等 `enable_backend()`；失败时原位给出三要素报错（失败什么 + 原因 + 下一步），并提供「重试」「查看日志」按钮，禁止盲盒弹窗。
- **快捷输入多 Bot 切换**：桌宠 Quick Prompt 面板增加极简 Bot 切换芯片（跟随最近活跃 Bot / 固定指定），与现有模型芯片同一交互层级，不增加二级菜单。
- **视觉与可访问性硬门槛**：2–3 级实心表面，禁止大面积毛玻璃做文字容器；≤1% 强调色，禁止紫色光晕/霓虹/无故呼吸点；正文对比度 ≥ 4.5:1（大号与图标 ≥ 3:1），辅助字号 ≥ 12px 且不用 opacity 降透明造灰；图标按钮热区 ≥ 44px；常规动效 ≤ 250ms 且可打断；所有拦截 Enter 提交的表单判断 IME 组合态（`isComposing` / `keyCode === 229`）；按钮文案为「动词 + 对象」。

## 6. Alma 混合桥接与插件规格

- **主通道**：本地 HTTP（默认 `127.0.0.1:23001`）负责 Bot/DM/Send/History 与控制（`GET /api/bots`、`POST /api/bots/:id/dm`、`POST /api/threads/:id/send`、`run-status` 等）；无鉴权本地 WS `ws://127.0.0.1:23001/ws/threads` 负责实时流（`message_delta`、`message_added`、`subagent_*`、`generation_completed|error|stopped`）。
- **探测**：`detect()` 检查 `~/.config/alma/native-server-*.pid` 与 `/api/health`，支持端口/端点覆盖（高级区）。
- **`bot-glance-alma-plugin`（零 `node_modules`）**：随包分发 `manifest.json` + `main.ts`（Alma 内置 Bun 自动编译）。`enable_backend()` 调 `POST /api/plugins {sourcePath, source: "global"}` 安装到 `~/.config/alma/plugins/bot-glance/`，覆盖旧版后调 `POST /api/plugins/bot-glance/enable` 与 `POST /api/plugins/refresh`，最后校验 `GET /api/plugins/bot-glance` 返回 `"status": "enabled"`。
- **插件增强层**：订阅 `chat.message.willSend`、`chat.message.didReceive`、`tool.didExecute`、`tool.onError`、`thread.activated`、`chat.subagent.didComplete`、`app.willQuit`，经本机回环/Unix socket 推给本体；在 Alma 聊天框注册工具栏状态按钮（显示连接态，点击唤起快捷输入或切换专注/静音）；注册供 Alma Bot 调用的 `pet_notify` / `pet_express` 工具，映射为 core `PetAction::{Say, Emote, Remind}`（notify → Say；express → Emote + 可选 Say）。插件不可用时主通道仍可降级工作，不得阻塞对话。
- **阶段 3 核验结论（已落档）**：Alma 不提供 approvals/questions 协议（`approvals`/`questions` 能力为 `false`，`respond_action` 返回 `Unavailable`）；取消生成经 WS `/ws/threads` 发送 `stop_generation`。Alma 没有可靠的窗口聚焦 API，`activate_thread` 仅调用 `POST /api/threads/:id/activate` 并在 UI 提示切到 Alma 窗口，不伪造桌面聚焦；结论见 `DECISIONS.md` D25–D27。
- **桌宠联动**：Quick Prompt 支持多 Bot 切换；Toast 与状态气泡响应 Alma 实时事件；Alma 后端不启用 WebKit6 主窗口。

## 7. 插件所有权与生命周期

- **DSH 外观插件**：源文件归 `apps/agents/dsh-glance/plugins/`，由独立 DSH frontend 项目构建、安装与升级；只服务 DSH 前端与外观设置项，不再包含 DS Bot 适配；bot-glance 不管理其 bundle 或设置 schema。
- **DS Bot 界面与主题适配**：`bot-glance` 专注 bot 的链接，DS Bot 相关适配归 `apps/agents/bot-glance/plugins/bot-glance-dsh-plugin/`（同包分块 `lib/client.dsbot.js`）：主题接管、设置壳与 `.bt-` 选择器适配都在这里；它消费 `dsh-glance` 插件通过 `window.__dshGlanceAppearance` / `dsh-glance:appearance` 发布的外观快照，不反向依赖其实现。
- **Alma 工具插件**：`apps/agents/bot-glance/plugins/bot-glance-alma-plugin/` 由 `AlmaBackend::enable_backend()` 通过 Alma API 安装/启用/刷新，随 bot-glance 同版本发布。
- **后端生命周期契约**：UI 通过 manager 调用通用方法；插件管理属于 adapter 的可选实现能力，不得将“每个后端都有随包插件”当成公共假设。

## 8. 里程碑与验收门禁

| 阶段 | 范围 | 验收门禁 |
| --- | --- | --- |
| **0（历史基线）** | 修复旧版 DSH 插件 release 同步问题，并准备改名拆包前的 `v1.3.3` 基线 | 这是旧 `dsh-glance` 发布工作记录，不描述当前 bot-glance 的插件归属；后续版本事实由当前项目 `scripts/release.mjs` 和根 release 注册表维护 |
| **1（Workspace 拆包与改名基建，已完成）** | `apps/agents/bot-glance/` Cargo Workspace（`bot-glance-core` + `bot-glance` + `plugins/`）；`apps/agents/dsh-tui/` 独立顶层项目；干净改名（配置/环境变量/插件/桌面入口/Guix/CI/Release/site/skills/nosdshell/`.gitattributes`/dependabot）；`project-matrix.toml` 与 `release.py` 通用 Rust Workspace 支持 | 拆包、改名与根级注册已在 `feat/bot-glance-integration` 完成；`just check`、workflow 校验（ruby 经 `guix shell`）、`just ci bot-glance`、`just ci dsh-tui`、两份 release dry-run 与旧引用检索（历史 CHANGELOG/tag 除外）经集成验收；配置/环境变量无旧命名兼容回退 |
| **2（统一后端抽象 + 原生设置中心，已落地）** | 落地 `BackendPort`/`BackendRegistration`/`BackendManager` 与 DSH/Alma adapters；原生 GTK4 六页设置中心；DSH UI 插件归独立 `dsh-glance` 项目 | core 零 GUI 依赖、管理器不依赖具体后端、共享 conformance suite 与统一 adapter shutdown 有机器检查；adapter config schema 已定义并由应用验证，通用扩展配置 UI 尚未实现；图形可访问性验收未在本次自动化环境执行 |
| **3（Alma 后端端到端，实现与 mock 验证完成）** | 核验结论落档；Alma HTTP+WS 适配器；`bot-glance-alma-plugin` 一键安装/启停/热刷新/宠物工具；桌宠多 Bot 切换与实时事件 | `AlmaBackend`（HTTP 控制 + WS `/ws/threads` + Unix Socket 宠物桥）单测覆盖流式、`stop_generation` 取消、`PetDirective` 与插件安装/降级路径；零依赖 Alma 插件与 Quick Prompt 多 Bot 芯片落地；实机 Alma 服务开关闭环与抓包证据需真机验证，本轮未执行 |
| **4（`dsh-tui` 独立收尾，已拆出并注册）** | 独立顶层项目保留 DSH Workspace + DS-Bot Bot 能力与现有 TUI 测试；独立 `rust` CI 与 `dsh-tui-v` 发布流程 | 项目、`justfile`、`project-matrix.toml` 注册与 `release.yml` 源码发布 job 已就绪；`just ci dsh-tui`、`just release dsh-tui 0.1.0 --dry-run` 由集成验收运行；PTY 冒烟、`ldd` 依赖树检查与终端真机交互尚未在本轮执行 |
| **5（MiniMax Code 准 Bot 代理，后续阶段）** | `mcode acp` stdio JSON-RPC 适配层 + `~/.minimax/plugins/bot-glance/` Hooks 插件一键安装；定位为单持久会话/工作区代理 Bot | 未开始；在独立阶段评审纳入后实施，ACP 会话/权限/取消转发测试与插件安装状态校验通过前不对用户暴露开关 |

所有阶段遵守：本地原子提交、经 `just check` 与受影响项目 `just ci`、SHA-256 Git 对象格式（不按 40 位哈希假设）、发版与推送仅在用户明确授权时执行。
