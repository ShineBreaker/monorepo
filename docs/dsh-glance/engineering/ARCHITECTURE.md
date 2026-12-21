# 当前架构地图

本文描述当前代码的实际边界，不替代 `docs/dsh-glance/SPEC.md`。规格中的承诺若与代码不一致，以代码的实际行为为准，并记入 [规范化任务池](BACKLOG.md)。

## 运行时与依赖方向

```mermaid
flowchart TD
    CLI["命令行与 GTK Application<br/>main.rs"] --> BRIDGE["DSH 连接桥<br/>dsh_client.rs"]
    CLI --> STATUS["窗口与状态系统<br/>main_window/mod.rs"]
    CLI --> CFG["配置与热重载<br/>config.rs"]
    CLI --> WIDGET["原生悬浮组件<br/>widget/"]
    BRIDGE --> TRACKER["会话四态折叠<br/>session_tracker.rs"]
    BRIDGE --> AUTH["凭据与 launch URL<br/>auth.rs"]
    BRIDGE --> RETRY["线性重试<br/>retry.rs"]
    STATUS --> WEBVIEW["按需加载 WebView<br/>main_window/webview.rs"]
    STATUS --> ERROR["状态页与错误页<br/>main_window/error_page.rs"]
    WIDGET --> PET["原生桌宠子系统<br/>pet/"]
    PET --> PLAYER["VP9 alpha 播放与素材定位<br/>pet/player.rs, pet/assets.rs"]
    PET --> PETDL["桌宠素材直接下载<br/>pet/download.rs + pet-download.js"]
    PET --> WL["Wayland 输入区<br/>pet/wayland_input.rs"]
    CLI --> TRAY["系统托盘<br/>tray.rs"]
    CLI --> ONBOARD["首次引导领域逻辑<br/>onboarding.rs"]
    STATUS --> WIZARD["欢迎向导与连接页<br/>main_window/onboarding.rs"]
    WIZARD --> ONBOARD
    STYLE["样式安装<br/>style.rs"] --> STATUS
    STYLE --> WIDGET
    BLUR["毛玻璃后端<br/>blur.rs, blur/wayland.rs"] --> STATUS
```

所有 GTK 构件在首次初始化 GTK 的线程上使用；连接桥与桌宠素材下载各自在独立 Tokio 线程运行。插件是独立 JavaScript 进程外的 DSH 设置扩展，通过宿主 Fetch 路由读写同一份配置文件、启动桌宠素材下载（`/api/dsh-glance/pet-assets`），并通过 `webserver/entry-url` 写入 `launch-url`。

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

## 核心状态所有权

- `src/main.rs` 持有应用级 `Rc<Config>`、主窗口、悬浮组件、托盘、状态快照和命令通道；`LAST_BRIDGE_STATUS` 是主窗口晚创建时的状态补发来源。
- `src/main_window/mod.rs` 持有可见性、页面栈、WebView 生命周期、空闲计时器和待打开会话；关闭窗口只隐藏，空闲计时到期才释放 WebView。`src/main_window/onboarding.rs` 持有欢迎向导与连接页的控件，状态与插件安装结果回写主窗口页面选择。
- `src/widget/mod.rs` 持有会话状态汇总、位置、拖拽与面板/提醒协调；会话被删除或桥重连时清空旧状态。
- `src/pet/mod.rs` 持有桌宠实例集合、窗口生命周期和动画驱动；每个实例的几何、物理与动画状态由 `pet/flow.rs` 及领域模块管理。
- `src/dsh_client.rs` 持有连接桥、调用 ID、重连计时和 mux 流；`src/session_tracker.rs` 持有标题、运行中、等待回答三组状态，把 DSH 事件折叠成 `SessionEvent`。UI 只通过通道接收事件，不直接调用网络客户端。
- `src/onboarding.rs` 持有 `ui-state` 读写、插件探测与安装进程；`main.rs` 在首次启动时把主窗口置于向导页、监视下载好的桌宠素材并即时切换原生桌宠，并在首次连上后触发一次性悬浮窗提示。`src/pet/download.rs` 负责 Rust 侧下载与原子替换，`dsh-glance-plugin/lib/pet-download.js` 负责设置页发起的同路径下载。

## 模块规模与观察

当前代码约 47,800 行，其中 Rust 约 46,000 行。`src/pet/` 与 `src/dsh_client.rs` 占主要体量。测试已覆盖纯逻辑与 GTK 可运行路径，真机验收以 `#[ignore]` 测试保留。

已确认的重复实现与偏离统一记在 [规范化任务池](BACKLOG.md)。本轮未进行目录搬迁或大规模拆分，原因是当前提交已经通过完整校验，先以小批、可回滚的改动收敛行为与规范，再考虑结构性拆分。
