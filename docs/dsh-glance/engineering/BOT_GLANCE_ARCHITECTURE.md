# `bot-glance` 目标架构与拆包重构

> 状态：已拍板（决策 D21–D24），实施契约为本文。  
> 前置基线：先完成阶段 0（`tooling/release.py` 修复、`v1.3.3` 文档对齐）并发布 `dsh-glance-v1.3.3`，再在独立任务分支执行本重构。  
> 设计权威：[docs/DESIGN.md](../../DESIGN.md) 是 UI/UX 最高准则；本文只记录 `bot-glance` 的架构、接口与验收门禁。当前实现契约见 [SPEC.md](../SPEC.md)，决策历史见 [DECISIONS.md](DECISIONS.md)，任务池见 [BACKLOG.md](BACKLOG.md)。

## 1. 本体定位与后端范围

- **`bot-glance`** 是带有助手功能的轻量原生桌面宠物：桌宠/悬浮徽章、Quick Prompt、One Step、Big Bang、Toast、托盘、原生设置中心与后端管理。DSH WebKit6 主窗口降级为 DSH 专属的按需可选能力（编译期 feature `dsh-webview` 可关闭），Alma 后端完全不依赖 WebKit6。
- **后端优先级**（D21）：
  - **Tier 1（阶段 1–3 落地）**：**Alma**（原生多 Persistent Bot，本地 HTTP + WS，支持插件开关一键安装）与 **DSH / DS-Bot**（现有 DSH Workspace + DS-Bot 本地 HTTP/SSE）。
  - **Tier 2（阶段 5，后续阶段）**：**MiniMax Code**（`mcode` v0.8.5 无对外本地 Bot HTTP/WS 服务，仅暴露 `mcode acp` stdio JSON-RPC 与 Plugin Hooks）作为 ACP 准 Bot 代理适配，不伪装成多 Bot 原生后端。
- **TUI 独立**（D22）：当前 `--tui` 拆为独立顶层项目 `apps/agents/dsh-tui/`，作为 DSH / DS-Bot 的纯终端客户端，零 GTK/WebKit/GStreamer、零对 `bot-glance` 的依赖、完全自包含。
- **干净切换（D24）**：`dsh-glance` → `bot-glance` 不保留 `~/.config/dsh-glance` 与 `DSH_GLANCE_*` 兼容层；新命名空间为 `~/.config/bot-glance` 与 `BOT_GLANCE_*`。

## 2. 仓库拆包拓扑

```mermaid
flowchart TD
    subgraph BG["apps/agents/bot-glance/ (Cargo Workspace)"]
        CORE["crates/bot-glance-core<br/>零 GTK / WebKit / GStreamer<br/>BackendAdapter · BotClient · PluginInstaller · 配置 · i18n · 后端适配"]
        APP["crates/bot-glance<br/>GTK4 · Layer-Shell · GStreamer<br/>桌宠/徽章 · Quick Prompt · One Step · Big Bang · Toast · 托盘<br/>原生设置中心 & 后端管理 · 可选 WebKit6"]
        PLUGINS["plugins/<br/>DSH 外观插件 · DS-Bot 外观插件 · Alma 桥接与宠物工具插件"]
    end
    TUI["apps/agents/dsh-tui/ (独立顶层项目)<br/>ratatui · crossterm · 零 GUI 依赖 · 零 bot-glance 依赖"]
    APP --> CORE
    CORE --> DSH["DSH / DS-Bot 适配器"]
    CORE --> ALMA["Alma 适配器 (HTTP + WS)"]
    CORE -. 阶段 5 .-> MCODE["MiniMax Code ACP 适配器"]
    APP -. 后端开关一键安装 .-> PLUGINS
    TUI --> DSH
```

| 位置 | 包/二进制 | 职责与边界 | 构建/发布 |
| --- | --- | --- | --- |
| `apps/agents/bot-glance/crates/bot-glance-core` | `bot-glance-core`（lib） | 统一 `BackendAdapter`、`BotClient`、`PluginInstaller`、`BotEvent`、配置/凭据/i18n、后端适配器。禁止依赖 GTK、WebKit、GStreamer、ratatui。 | Workspace 内部库，随 `bot-glance` 版本发布 |
| `apps/agents/bot-glance/crates/bot-glance` | `bot-glance`（bin） | GTK4 + Layer-Shell + GStreamer 桌宠本体；原生设置中心、后端管理、可选 WebKit6（仅 DSH，feature `dsh-webview`）。只通过 core 访问后端。 | `tooling/project-matrix.toml`：`ci_profile = "rust-desktop"`，`release_profile = "bot-glance"`，`release_prefixes = ["bot-glance-v"]` |
| `apps/agents/bot-glance/plugins/` | 随包附带的纯 JS/TS 插件 | `bot-glance-theme-plugin`（DSH 外观）、`bot-glance-dsbot-plugin`（DS-Bot 外观）、`bot-glance-alma-plugin`（Alma 桥接与宠物工具）。不另设独立 semver，随本体版本发布。 | 随主包同版本交付；打包进 Guix、`.deb`、`.rpm`、`.AppImage` 与对应源目录 |
| `apps/agents/dsh-tui/` | `dsh-tui`（bin） | 独立自包含的 DSH Workspace + DS-Bot Bot 纯终端客户端；保留现有 TUI 输入、渲染、OSC 7501、审批/提问与测试。零 GTK/WebKit/GStreamer，零 `bot-glance` 依赖。 | 独立 `justfile`；`ci_profile = "rust"`（不装桌面系统库）；`release_prefixes = ["dsh-tui-v"]`；独立 release profile 与源码归档 |

改造完成后删除 `apps/agents/dsh-glance/`，文档目录与站内链接同步更名为 `docs/bot-glance/`。阶段 1 必须一并更新仓内全部旧引用：`tooling/project-matrix.toml`、`tooling/release.py`（支持通用 Rust Workspace 多包/多清单版本同步）、`.github/workflows/{monorepo-ci,release}.yml`、`modules/monorepo/packages/`（拆为 `bot-glance.scm` 与 `dsh-tui.scm`）、`nosdshell` 主题模板、`.agents/skills/debug-main-window`、`site/`、`.gitattributes`、`.github/dependabot.yml`。旧 `dsh-glance-v*` tag 只作历史保留。

## 3. `bot-glance-core` Trait 契约

模块只暴露以下契约；UI 与插件不得直接拼 HTTP/WS 或解析后端私有载荷。所有外部输入在入口校验一次，内部传递已定型的类型；无界重试或吞错降级一律禁止。

### 3.1 `BackendAdapter`

- 元数据与能力：`id`、`display_name`、`capabilities`（`multi_bot`、`streaming`、`approvals`、`questions`、`workspace_mode`、`webview_host`、`pet_control_tool`）。
- `detect()`：零配置探测本机状态，返回 `NotInstalled | Stopped | NeedsAuth | Ready { bots_count }`。例如 Alma 探测 `~/.config/alma/native-server-*.pid` + `/api/health`；DSH 探测 `dsh.home`、`dsh web` 与 DS-Bot。
- `PluginInstaller`：`plugin_state()` → `NotInstalled | InstalledDisabled | Active | Outdated`；`enable_backend()` 幂等执行“探测服务 → 安装/更新内嵌插件 → 启用并热刷新 → 校验连通”；`disable_backend()` 断开实时连接并按需停用插件（保留配置）；`uninstall_plugin()` 为显式次级动作，需带风险说明的确认。

### 3.2 `BotClient` 与事件流

- `list_bots() -> Vec<BotProfile>`（统一 `backend_id`、`bot_id`、`name`、`slug`、`avatar/color`、`state`）。
- `send_message(target_bot, text, attachments)`、`fetch_history(target_bot, cursor)`、`respond_action(id, answer)`、`cancel_run(run_id)`。
- `subscribe() -> Stream<BotEvent>`：
  - `StatusChanged { backend, bot_id, state: Idle | Working | NeedsInput | Done | Error, summary }`：驱动桌宠动画、状态气泡、Toast 与 TUI/托盘状态。
  - `StreamDelta { run_id, kind: Text | Thinking | ToolProgress, chunk }`。
  - `ActionRequired(PendingAction::Approval | UserQuestion)`：桌面弹原生卡片/Toast，TUI 弹交互模态。
  - `PetDirective(PetAction)`：允许后端插件让桌宠执行动作、说话或发起提醒。
- 可选扩展 `WorkspaceClient`：只由支持工作区的后端实现（DSH native；MiniMax ACP 在阶段 5）。`dsh-tui` 不依赖 `bot-glance-core`，其 DSH/DS-Bot 客户端自包含。
- 约束：`crates/bot-glance-core` 的模块边界由脚本检查，禁止反向依赖任何 GUI/终端层；领域逻辑不写入共享公共路径。

## 4. 设置三权分立

| 归属 | 包含内容 | 变化 |
| --- | --- | --- |
| **A. `bot-glance` 原生设置中心** | 桌宠开关/选宠/图层/素材下载管理、徽章尺寸/透明度/图标、Quick Prompt 默认目录与自动轮换、长按拖动阈值、Toast 停留时长、界面语言、启动行为、主窗口尺寸与空闲释放、助手交互默认项 | 从 `dsh-glance-plugin` 完整迁出；不依赖任何后端即可配置桌宠。原生设置不再向用户强推多步主题/语言向导（遵循 DESIGN §3 智能默认），只保留按需的后端连接入口 |
| **B. `bot-glance` 后端管理页（原生）** | 后端列表（Alma / DSH & DS-Bot / 阶段 5 的 MiniMax Code）、一键启停开关（自动装插件 + 连通）、连接状态与诊断、默认对话 Bot 选择器、端点/凭据覆盖、插件修复/重装 | 取代旧版 5 步纯 DSH 首次向导，升级为多后端即插即用面板 |
| **C. DSH 外观插件（瘦身保留在 DSH 内）** | `theme.palette`、`theme.variant`、`theme.custom_colors`、`main_window.opacity`、`main_window.blur`、`main_window.blur_radius`、`main_window.inject_transparent_css`；DS-Bot 侧栏毛玻璃适配由独立 DS-Bot 外观插件承担 | 从约 2879 行瘦身；不再维护跨语言 26 字段全量配置 UI/契约。保留 `webserver/entry-url` 监听写 `launch-url`（`0600`）的自动登录同步与损坏 bundle 清理 |

配置写入继续遵守既有的独占创建、`0600`、原子 rename、失败清理契约；DSH 外观插件只读写外观字段，未知键保留。

## 5. 原生 GTK4 设置与后端开关 UI 规格

严格遵循 [docs/DESIGN.md](../../DESIGN.md)（奥卡姆剃刀、关注点分离、渐进披露、2–3 级实心表面、90/9/1 色彩守恒、无边框/无粉彩噪音、唯一主 CTA、即时反馈锁宽、双模对比度与 IME 兼容），复用意图统一的实心令牌，不新造并行设计体系。

- **信息架构**：单一设置窗口，左侧 4 个平铺导航项：**后端与插件**、**宠物与形象**、**助手与交互**、**通用**；每页只承担一类操作（保存/配置 vs 浏览/诊断分离）。窗口关闭按钮与键盘 `Esc` 可预期退出；焦点环可见，全流程 `Tab`/`Shift+Tab`/方向键可达。
- **后端与插件页**：每个后端一行，关闭时只展示「名称 + 探测摘要 + Switch」；开关开启后平滑展开「默认 Bot 选择 / 端点高级项 / 插件状态与修复」，超过 1 层的高级参数收进单个「高级」折叠区。
- **开关即连通**：拨动 Switch 后行内呈现定宽加载态（保持宽度、透明占位 + 居中 Spinner，零布局抖动），执行幂等 `enable_backend()`；失败时原位给出三要素报错（失败什么 + 原因 + 下一步），并提供「重试」「查看日志」按钮，禁止盲盒弹窗。
- **快捷输入多 Bot 切换**：桌宠 Quick Prompt 面板增加极简 Bot 切换芯片（跟随最近活跃 Bot / 固定指定），与现有模型芯片同一交互层级，不增加二级菜单。
- **视觉与可访问性硬门槛**：2–3 级实心表面，禁止大面积毛玻璃做文字容器；≤1% 强调色，禁止紫色光晕/霓虹/无故呼吸点；正文对比度 ≥ 4.5:1（大号与图标 ≥ 3:1），辅助字号 ≥ 12px 且不用 opacity 降透明造灰；图标按钮热区 ≥ 44px；常规动效 ≤ 250ms 且可打断；所有拦截 Enter 提交的表单判断 IME 组合态（`isComposing` / `keyCode === 229`）；按钮文案为「动词 + 对象」。

## 6. Alma 混合桥接与插件规格

- **主通道**：本地 HTTP（默认 `127.0.0.1:23001`）负责 Bot/DM/Send/History 与控制（`GET /api/bots`、`POST /api/bots/:id/dm`、`POST /api/threads/:id/send`、`run-status` 等）；无鉴权本地 WS `ws://127.0.0.1:23001/ws/threads` 负责实时流（`message_delta`、`message_added`、`subagent_*`、`generation_completed|error|stopped`）。
- **探测**：`detect()` 检查 `~/.config/alma/native-server-*.pid` 与 `/api/health`，支持端口/端点覆盖（高级区）。
- **`bot-glance-alma-plugin`（零 `node_modules`）**：随包分发 `manifest.json` + `main.ts`（Alma 内置 Bun 自动编译）。`enable_backend()` 调 `POST /api/plugins {sourcePath, source: "global"}` 安装到 `~/.config/alma/plugins/bot-glance/`，覆盖旧版后调 `POST /api/plugins/bot-glance/enable` 与 `POST /api/plugins/refresh`，最后校验 `GET /api/plugins/bot-glance` 返回 `"status": "enabled"`。
- **插件增强层**：订阅 `chat.message.willSend`、`chat.message.didReceive`、`tool.didExecute`、`tool.onError`、`thread.activated`、`chat.subagent.didComplete`、`app.willQuit`，经本机回环/Unix socket 推给本体；在 Alma 聊天框注册工具栏状态按钮（显示连接态，点击唤起快捷输入或切换专注/静音）；注册供 Alma Bot 调用的 `pet_notify` / `pet_express` 工具，映射为 `PetDirective`。插件不可用时主通道仍可降级工作，不得阻塞对话。
- **阶段 3 前置实机核验（约 10 分钟抓包）**：取消生成端点、工具审批/提问响应端点、拉起/聚焦 Alma 主窗口机制。若无窗口聚焦 API，降级为 `POST /api/threads/:id/activate` 并提示切到 Alma 窗口，不伪造能力。核验结论写入 `DECISIONS.md` 后再编码。
- **桌宠联动**：Quick Prompt 支持多 Bot 切换；Toast 与状态气泡响应 Alma 实时事件；Alma 后端不启用 WebKit6 主窗口。

## 7. DSH 插件瘦身规格

- **`plugins/bot-glance-theme-plugin`**（原 `dsh-glance-plugin`）：只保留 DSH 外观配置页与路由、theme token/外壳样式注入、`webserver/entry-url` 自动同步 `launch-url`、`engines.dsh` 校验与损坏 bundle 清理。移除桌宠设置、素材下载、全量配置表单与对应 host 端点；不再维护跨语言 26 字段契约。
- **`plugins/bot-glance-dsbot-plugin`**（原 `dsh-glance-dsbot-plugin`）：纯浏览器端、无宿主路由与构建步骤；只在 `window.__dshGlanceShell` 存在时生效，负责 DS Bot 0.4.16 设置意图搜索保留当前页背景、完整设置铺满窗口、左侧栏毛玻璃与主画布配色一致。
- **安装与刷新**：原生后端管理页与向导通过 `dsh plugin --profile web add file:...` 安装/刷新两个插件，先找安装前缀（`share/bot-glance/{plugin,dsbot-plugin}`）再回退源目录；启动刷新保持“只在已安装时刷新、不擅自安装”的原则。两插件随本体版本发布，版本同步由新的 Workspace 发布脚本统一校验。

## 8. 里程碑与验收门禁

| 阶段 | 范围 | 验收门禁 |
| --- | --- | --- |
| **0（已完成基线准备）** | 修复 `tooling/release.py` 缺少 `dsh-glance-dsbot-plugin/package.json` 同步；对齐 `v1.3.3` 文档；落盘本文档与 `DECISIONS.md`/`BACKLOG.md` 条目 | `python3 -m unittest tooling/test_release.py tooling/test_monorepo_registry.py`、`just check`、`just ci dsh-glance`、`node apps/agents/dsh-glance/scripts/release.mjs check`、`python3 tooling/release.py dsh-glance 1.3.3 --dry-run` 全部通过。正式发布 `dsh-glance-v1.3.3` 由独立验收阶段执行 |
| **1（Workspace 拆包与改名基建，独立分支）** | `apps/agents/bot-glance/` Cargo Workspace（`bot-glance-core` + `bot-glance` + `plugins/`）；`apps/agents/dsh-tui/` 独立顶层项目；干净改名（配置/环境变量/插件/桌面入口/Guix/CI/Release/site/skills/nosdshell/`.gitattributes`/dependabot）；`project-matrix.toml` 与 `release.py` 通用 Rust Workspace 支持 | `just check`；`just ci bot-glance` 与 `just ci dsh-tui` 通过；`dsh-tui` 依赖树不含 `gtk4`/`webkit6`/`gstreamer`；仓内旧命名引用检索清零（历史 CHANGELOG 与旧 tag 除外）；无旧配置/环境变量兼容回退 |
| **2（统一后端抽象 + 原生设置中心 + 插件瘦身）** | 落地 `BackendAdapter`/`BotClient`/`PluginInstaller` 与 DSH/DS-Bot 适配器；原生 GTK4 四页设置中心与后端管理页；DSH 插件瘦身为外观插件；模块边界脚本覆盖 core | `bot-glance-core` 零 GUI 依赖单测通过；原生设置 UI 键盘/IME/双模对比度/热区检查与截图验收（图形验证使用虚拟桌面）；插件契约测试与版本检查通过；DSH 外观配置热重载与 `launch-url` 同步回归通过 |
| **3（Alma 后端端到端）** | 10 分钟实机抓包结论落档；Alma HTTP+WS 适配器；`bot-glance-alma-plugin` 一键安装/启停/热刷新/宠物工具；桌宠多 Bot 切换与实时事件 | Alma 实机开关闭环（探测→安装→启用→连通校验）与失败原位报错；mock HTTP/WS 单测覆盖流式、取消、审批/提问与 `PetDirective`；插件安装失败/降级路径测试；实机抓包证据记录在案 |
| **4（`dsh-tui` 独立收尾）** | 独立顶层项目保留 DSH Workspace + DS-Bot Bot 能力与现有 TUI 测试；独立 `rust` CI 与 `dsh-tui-v` 发布流程 | `just ci dsh-tui` 在无 GTK/WebKit 的环境通过；PTY 冒烟与现有离线测试全绿；二进制 `ldd` 无 GTK/WebKit/GStreamer；`just release dsh-tui` dry-run 通过 |
| **5（MiniMax Code 准 Bot 代理，后续阶段）** | `mcode acp` stdio JSON-RPC 适配层 + `~/.minimax/plugins/bot-glance/` Hooks 插件一键安装；定位为单持久会话/工作区代理 Bot | 在独立阶段评审纳入后实施；ACP 会话/权限/取消转发测试与插件安装状态校验通过，未通过前不对用户暴露开关 |

所有阶段遵守：本地原子提交、经 `just check` 与受影响项目 `just ci`、SHA-256 Git 对象格式（不按 40 位哈希假设）、发版与推送仅在用户明确授权时执行。
