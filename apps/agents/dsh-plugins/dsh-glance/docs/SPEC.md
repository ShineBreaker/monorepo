# `dsh-glance` 工程规格说明书（SPEC）

本文档是 `dsh-glance` 的唯一权威工程规范。目标面向严格按规范执行的自动化编程 Agent 与人类开发者：**所有架构边界、依赖版本、协议细节、容错参数与分阶段验收标准均已锁定，禁止擅自更改技术栈、臆造 DSH 接口或跳过验收直接合并提交。**

## 1. 项目定位与核心准则

- **项目与可执行文件名称**：`dsh-glance`
- **工作目录**：当前目录（`.`），假设执行前已 `cd` 至项目根目录。
- **核心定位**：连接本机已安装并运行的 DeepSeek Harness（DSH）`dsh web` 服务的**极轻量原生桌面伴侣与 WebView 壳**。
- **核心设计准则**：
  1. **原生悬浮窗零 WebView（极致轻量）**：常驻桌面的悬浮挂件（桌宠形态）完全用原生 GTK4 + `gtk4-layer-shell` 实现，**绝不加载 WebKit**。仅运行悬浮窗时目标常驻内存 ~20–40MB。
  2. **主窗口按需加载 + 空闲销毁**：完整 DSH WebUI（含插件生态）由主窗口内的 `webkit6::WebView` 承载，绝不重绘 DSH 界面。WebView 仅在主窗口首次打开时延迟创建；主窗口关闭后**不立即销毁**，而是隐藏并启动空闲计时器（默认 **10 分钟 / 600 秒**，可通过配置开关控制），超时后彻底销毁 WebView 释放 ~423MB WebKit 进程内存。
  3. **单进程单实例**：整个 `dsh-glance` 以单实例守护进程运行，命令行再次调用仅通过 GTK4 Application IPC 路由指令到已有实例，绝不起第二套 WebKit。
  4. **全栈 Guix 管理 + `just` 封装**：开发环境、全部原生 C/Wayland 依赖、Rust 工具链、构建与最终打包均由 Guix 管理（`manifest.scm` + `guix.scm`），常用开发与校验命令统一封装在 `justfile` 中。
  5. **原子化提交**：每完成一个功能里程碑并通过校验，立即执行一次规范的 `git commit`。

## 2. 已验证的技术栈与硬性依赖约束

以下结论已由原型实测验证，直接采信，**禁止重做可行性论证或随意升级冲突版本**：

| 组件 | 锁定版本 / 要求 | 硬性原因 |
| :--- | :--- | :--- |
| Rust GTK4 | `gtk = { package = "gtk4", version = "0.10" }` | `webkit6 0.5` 绑定 `gtk4-sys 0.10`，不可用 0.9 或 0.11 |
| Rust WebKit6 | `webkit6 = "0.5"` | 已验证兼容 Guix `webkitgtk` 与透明背景/CSS 注入 API |
| Rust Layer-Shell | `gtk4-layer-shell = "0.7"` | 0.8/0.9 依赖 `gtk4 0.11`，会触发依赖冲突；必须锁 0.7 |
| 原生 C/Wayland 依赖 | `gtk+`, `webkitgtk`, `gtk4-layer-shell` (1.3.0), `wayland`, `wayland-protocols` (1.49), `pkg-config`, `xz`, `libtiff` | 全部由 Guix 提供 |
| 辅助开发工具 | `rust`, `rust:cargo`, `just`, `git`, `gcc-toolchain` | 全部纳入 `manifest.scm` |
| WebKit 内存基线 | 主窗口开启时 ~423MB（主进程 ~152MB + WebProcess ~171MB + NetworkProcess ~98MB） | 引擎固有开销，不承诺更低；靠按需创建 + 空闲销毁控制日常占用 |

### 强制防踩坑规则

1. **原型只读参考**：`~/.config/Cindy/owners/bc4f4e92f16c2954d009/bots/cindy-default/workspace/dsh-shell-proto/` 中的 `rust/{Cargo.toml,Cargo.lock,src/main.rs}`、`dsh-shell.py`、`transparent.css` 仅供只读参考，**绝对不要修改原型目录内的任何文件**。
2. **DSH 源码参考（禁止猜接口）**：
   - 将 DSH 源码仓库 clone 至 `./references/dsh/`，并在 `.gitignore` 中严格忽略 `references/`。
   - 在编写任何 DSH HTTP/WebSocket/SSE 客户端代码之前，**必须先阅读 `./references/dsh/` 中的真实路由、鉴权、创建会话、事件推送代码**，并在 `./references/DSH_API_NOTES.md`（不进 git）中整理出真实接口契约。
   - 如果环境变量 `DSH_REPO_URL` 未设置且 `./references/dsh/` 不存在，先向用户询问 DSH 仓库 URL，绝不臆造 URL 或 API 路径。
3. **链接顺序硬约束**：当编译路径需要直接链接 `libwayland-client`（仅 GTK < 4.24 降级分支）时，`build.rs` 必须保证 `gtk4-layer-shell` 链接顺序排在 `wayland-client` **之前**（`libgtk4-layer-shell` 会 shim Wayland 入口符号，顺序错误会导致 layer-shell 静默失效）。
4. **安全与隐私边界**：
   - 绝不修改 DSH 本体，绝不修改 niri 配置文件。
   - 绝不把 `~/.local/share/dsh/remote-web-ui-registry/web.json` 的内容、token 或个人 `config.toml` 写入仓库或提交到 git。
   - 日志中打印 URL 或凭据时，**必须对 token 打码**（例如仅保留后 4 位：`?token=***a1b2`）。

## 3. 总体架构与模块划分

### 3.1 推荐目录结构

```text
.
├── Cargo.toml
├── Cargo.lock
├── manifest.scm                # Guix 全栈开发环境清单
├── guix.scm                    # Guix 完整打包定义（含 wrap-program 与 .desktop）
├── justfile                    # 高频开发/检查/运行/打包指令封装
├── .gitignore                  # 忽略 target/, references/, 本地配置等
├── README.md
├── assets/
│   └── dsh-glance.desktop      # 桌面启动入口模板
├── build.rs                    # 条件探测 GTK4 版本；< 4.24 时调用 wayland-scanner
└── src/
    ├── main.rs                 # 入口、单实例 Application、CLI 参数路由
    ├── config.rs               # TOML 配置读写、默认值、环境变量覆盖、坐标回写
    ├── registry.rs             # 读取 DSH web.json 凭据、token 脱敏
    ├── retry.rs                # 5 次线性退避重连状态机（5s/10s/15s/20s/25s）
    ├── dsh_client.rs           # 原生 DSH HTTP/SSE/WS 客户端（新建会话、事件监听）
    ├── blur.rs                 # 自持毛玻璃（GTK >= 4.24 CSS / < 4.24 Wayland FFI）
    ├── widget/
    │   ├── mod.rs              # 悬浮窗生命周期与状态协调
    │   ├── pill.rs             # gtk4-layer-shell 桌宠挂件、状态灯、自定义 PNG/SVG
    │   ├── drag.rs             # 左键长按自由拖动 + 屏幕边界钳制 + 坐标持久化
    │   ├── prompt_panel.rs     # 点击展开的原生输入框 + 文件拖放（路径提取）
    │   └── toast.rs            # 会话提问/出错/完成原生提醒浮条
    └── main_window/
        ├── mod.rs              # 延迟加载 WebKit6 主窗口 + 空闲销毁计时器
        ├── webview.rs          # 双层透明、CSS 注入、Cookie 鉴权、快捷键
        └── error_page.rs       # 重试中 / 5 次失败后的友好错误页与手动重试按钮
```

### 3.2 单实例与 CLI 路由

- 使用 `gtk4::Application`（`application_id = "org.dsh.Glance"`，`ApplicationFlags::HANDLES_COMMAND_LINE`）。
- 支持的命令行参数：
  - `dsh-glance`（无参数）：启动常驻进程，显示原生悬浮挂件；若配置 `main_window.open_on_startup = true` 则同时打开主窗口（默认 `false`，保持启动极轻）。
  - `dsh-glance --open-main`：打开（或前置聚焦）主窗口。
  - `dsh-glance --open-session <SESSION_ID>`：打开主窗口并导航至指定会话。
  - `dsh-glance --toggle-prompt`：展开/收起悬浮窗的快捷提示词输入框（便于绑定 niri 全局快捷键）。
  - `dsh-glance --quit`：优雅退出常驻进程。

## 4. 关键子系统详细设计

### 4.1 凭据读取与 5 次线性退避重试

1. **凭据来源**：读取 `${DSH_HOME}/remote-web-ui-registry/web.json`（默认 `~/.local/share/dsh/remote-web-ui-registry/web.json`），解析 JSON `{"id": "...", "secret": "..."}`。
   - 禁止抓 `dsh web` stdout、禁止要求手抄 token、禁止硬编码凭据。
2. **连接与重试策略（严格锁定）**：
   - 当首次连接失败、读取 `web.json` 失败、或连接中断时，进入 `Connecting / Retrying` 状态。
   - **最大重试次数**：**5 次**。
   - **退避间隔**：线性递增，第 $k$ 次重试等待 $5 \times k$ 秒（$k \in \{1, 2, 3, 4, 5\}$）：
     - 第 1 次重试：等待 **5 秒**
     - 第 2 次重试：等待 **10 秒**
     - 第 3 次重试：等待 **15 秒**
     - 第 4 次重试：等待 **20 秒**
     - 第 5 次重试：等待 **25 秒**
   - **每次重试前必须重新从磁盘读取 `web.json`**，以自动适配 `dsh web` 重启导致的 token 轮换。
   - **报错时机**：前 5 次重试期间仅在悬浮窗和主窗口显示柔和的“连接中 / 第 $k$/5 次重试”状态，**绝不提前弹错误页**；只有当第 5 次重试仍然失败后，才切换到 `Error` 状态，向用户报告具体原因（`web.json` 缺失 / 解析失败 / `dsh web` 不可达）并提供**“立即重试”**按钮（点击后重置计数器从头开始）。

### 4.2 原生 DSH 客户端（`src/dsh_client.rs`）

- 运行在独立后台 `tokio` 运行时线程，通过 `async_channel` 与 GTK4 主线程单向/双向通信，**绝不阻塞 GTK UI 线程**。
- 鉴权方式：依据 `./references/dsh/` 实际代码实现（使用 `web.json` 中的 `secret` 完成 `GET /?token=<secret>` Cookie 交换或对应 API Header 鉴权，以 DSH 源码为准）。
- 必须实现的 3 项能力：
  1. **健康检查与凭据校验**：供 `retry.rs` 判断 `dsh web` 是否就绪。
  2. **发起新会话（Quick Prompt）**：接收用户输入文本 + 可选的本地文件路径列表。**拖入的文件直接传递本机绝对路径**（无需走 HTTP 文件上传；按 `./references/dsh/` 的会话消息格式将路径清晰附带在上下文/提示词中），提交后让 DSH 立即创建新会话并开始执行。
  3. **会话状态订阅**：优先使用 DSH 原生 WebSocket / SSE 事件流（若 DSH 仅支持轮询则采用低频轮询作为降级），将事件归一化为以下枚举推送给 UI：
     - `SessionEvent::Working { session_id, title }`
     - `SessionEvent::NeedsInput { session_id, title, summary }`（提问 / 等待审批）
     - `SessionEvent::Error { session_id, title, message }`（执行出错）
     - `SessionEvent::Done { session_id, title }`（任务完成）

### 4.3 自持毛玻璃（`src/blur.rs`，不依赖 niri 全局规则）

编译与启动阶段必须执行 **GTK4 版本自适应策略**，彻底规避 GTK 4.24 重复绑定协议导致崩溃的问题：

1. **分支 A：GTK >= 4.24（优先）**
   - GTK 4.24 已原生绑定 Wayland `ext-background-effect-v1` 并通过 CSS `backdrop-filter` 同步模糊区域。
   - **禁止**手动调用 `ext_background_effect_manager_v1::get_background_effect()`（会触发 Wayland 协议错误杀掉客户端）。
   - 直接通过 GTK4 CSS 对需要毛玻璃的窗口/浮层类施加 `backdrop-filter: blur(<radius>px);` 即可原生生效。
2. **分支 B：GTK < 4.24（Wayland FFI 降级实现）**
   - `build.rs` 使用 Guix 提供的 `wayland-scanner` 与 `wayland-protocols`（`staging/ext-background-effect/ext-background-effect-v1.xml`）生成 C client 绑定并编译链接。
   - 在窗口 `realize` 后通过 `gdk_wayland_display_get_wl_display()` 与 `gdk_wayland_surface_get_wl_surface(gtk_native_get_surface(window))` 获取底层指针。
   - **安全要求**：创建独立的 `wl_event_queue` + `wl_proxy_create_wrapper` 完成 registry 探测与 `wl_display_roundtrip_queue`，禁止在 GTK 默认事件队列上做阻塞 roundtrip。
   - 确认 `ext_background_effect_manager_v1` 广播的 `capabilities` 包含 `Blur` 位后，调用 `get_background_effect()` → `wl_compositor.create_region()` → `set_blur_region(region)` → `wl_surface.commit()`。
   - 监听窗口尺寸变化事件，resize 时重新生成对应大小的 `wl_region` 并更新提交。
   - 若 compositor 未提供该协议或无 `Blur` 能力，记录一条 INFO 日志并优雅降级为纯半透明，不报错不崩溃。

### 4.4 原生桌宠悬浮窗（`src/widget/`）

1. **Layer-Shell 初始化**：
   - 使用 `gtk4-layer-shell = "0.7"` 初始化悬浮窗，`Layer::Top`（可配置为 `Overlay`），`namespace = "dsh-glance-widget"`，`exclusive_zone = 0`。
   - 收起态 `KeyboardMode::None`（绝不抢占用户焦点）；展开快捷输入框时切换为 `KeyboardMode::OnDemand`，收起时立刻恢复 `KeyboardMode::None`。
   - 锚点统一绑定 `Edge::Left` + `Edge::Top`，通过动态设置 `(margin_left, margin_top)` 控制屏幕任意位置。首次启动若未保存坐标，默认放置在主显示器右下角（距右边与底边各留 `24px`）。
2. **左键短按 vs 左键长按任意拖动（手势解耦）**：
   - 使用 `gtk4::GestureLongPress`（阈值默认 `280ms`）与拖动/指针移动事件协同：
     - **左键短按（< 280ms 且位移 < 6px）**：展开/收起快捷提示词输入面板。
     - **左键长按（>= 280ms）**：进入拖动模式（视觉上轻微放大或显示高亮描边提示“可拖动”），随鼠标移动实时更新 `set_margin(Edge::Left, x)` 与 `set_margin(Edge::Top, y)`，坐标实时钳制在当前显示器宽高范围内；松开左键后退出拖动模式，并**自动将新 `(x, y)` 持久化写入 `~/.config/dsh-glance/config.toml`**。
   - **右键点击**：弹出轻量原生菜单（打开主窗口、重置到右下角、立即重连、退出）。
3. **外观与自定义皮肤预留**：
   - 默认形态：极简圆润毛玻璃徽章（默认 `52x52px`，带透明层与自持 blur），通过 CSS class 表达 6 种状态：
     - `.state-idle`：柔和半透（不打扰）
     - `.state-connecting`：缓慢中性呼吸
     - `.state-working`：青蓝色平滑呼吸脉冲（有多个运行中会话时显示小角标数字）
     - `.state-needs-input`：琥珀色醒目脉冲（表示有会话在提问/等确认）
     - `.state-error`：柔和红色高亮
     - `.state-done`：翠绿色短暂高亮
   - **自定义图片位**：读取配置 `widget.icon_path`（支持 `.png` / `.svg`）。当路径存在且有效时，用 `gtk4::Picture` / `gdk_pixbuf` 按原始纵横比渲染自定义桌宠图标，状态指示退化为外圈细光环或右下角小状态点，方便用户日后零改代码换肤。
4. **点击输入与文件拖放（Quick Prompt）**：
   - 展开的原生面板（同样透明毛玻璃，自动根据悬浮窗在屏幕上的位置决定向上/向下、向左/向右展开，防止超出屏幕边界）包含：
     - 已拖入文件的路径标签条（每个路径带 `×` 可移除）
     - 多行/单行原生提示词输入框（`Enter` 发送，`Shift+Enter` 换行，`Esc` 收起）
     - 发送按钮 + “在主窗口打开”快捷图标
   - **拖放支持**：在悬浮徽章和展开面板上均挂载 `gtk4::DropTarget`（接受 `gdk::FileList` 及 `text/uri-list` 降级）。拖入文件悬停时高亮边框；松手后提取每个文件的本地绝对路径，添加到路径标签条并自动展开输入面板、聚焦输入框，用户补一句提示词回车即可派发新会话。
5. **非侵入式状态提醒（Toast）**：
   - 当收到 `NeedsInput`、`Error`、`Done` 事件时，在悬浮徽章旁侧弹出紧凑的原生毛玻璃提醒条（显示会话标题 + 简短状态，例如“等待你的回复”/“任务出错”/“已完成”）。
   - `Done` 提醒默认 6 秒自动淡出；`NeedsInput` 与 `Error` 保持可见直到用户点击或手动关闭。
   - 点击提醒条直接触发“打开主窗口并跳转到该会话”。

### 4.5 延迟加载 WebView 主窗口（`src/main_window/`）

1. **普通窗口**：标准 XDG toplevel，不使用 layer-shell。无多余装饰（可配置是否显示极简透明头部栏或纯无边框）。
2. **双层透明**：
   - 窗口层：GTK CSS `window.dsh-main { background-color: transparent; }` + `WebView::set_background_color(&RGBA::new(0.0, 0.0, 0.0, 0.0))` + 可配置 opacity（默认 `0.90`）。
   - 页面层：`UserContentManager::add_style_sheet(UserStyleSheet::new("html, body { background: transparent !important; }", ...))`，由配置项 `main_window.inject_transparent_css` 控制（默认 `true`）。
   - 毛玻璃由 `src/blur.rs` 统一施加。
3. **鉴权与会话直达**：
   - 首次加载 URL 为 `${DSH_URL}/?token=<secret>`，让 WebKit 自动完成 `303` 重定向与签名 Cookie 写入。
   - 打开特定会话时，若 Cookie 已建立则直接跳转会话 URL（路由规则以 `./references/dsh/` 为准），否则先完成鉴权再跳转。
4. **关闭隐藏与 10 分钟空闲销毁（核心轻量化机制）**：
   - 拦截主窗口 `close-request`：隐藏窗口（`set_visible(false)`）并返回 `Propagation::Stop`，不退出整个应用。
   - 若配置 `main_window.idle_destroy_enabled = true`（默认开启）：启动一次性定时器 `main_window.idle_destroy_secs`（默认 `600` 秒）。
   - 在定时器到期前若用户重新打开主窗口：立即取消定时器，秒开恢复原画面。
   - 若完整空闲满 10 分钟未再次打开：从窗口容器中移除并 drop `webkit6::WebView` 实例（释放 WebKitWebProcess / WebKitNetworkProcess），记录日志 `Main WebView destroyed after idle timeout`。下次打开主窗口时重新懒加载创建。
5. **内置快捷键**：`Ctrl+=` / `Ctrl+-` / `Ctrl+0` 缩放、`F5` / `Ctrl+R` 刷新、`Ctrl+W` 隐藏主窗口。

## 5. 配置文件规范

配置文件路径：`${XDG_CONFIG_HOME:-~/.config}/dsh-glance/config.toml`（不进 git；首次启动若不存在则自动写入带注释的默认配置）。环境变量 `DSH_URL` 与 `DSH_HOME` 优先级高于配置文件。

```toml
[dsh]
url = "http://127.0.0.1:3080"
home = "~/.local/share/dsh"
retry_max_attempts = 5
retry_step_secs = 5

[main_window]
width = 1100
height = 760
opacity = 0.90
blur = true
blur_radius = 20
inject_transparent_css = true
open_on_startup = false
idle_destroy_enabled = true
idle_destroy_secs = 600

[widget]
enabled = true
layer = "top"                  # "top" 或 "overlay"
size = 52
opacity = 0.92
blur = true
blur_radius = 16
long_press_ms = 280
pos_x = -1                     # -1 表示首次启动自动对齐主屏右下角
pos_y = -1
icon_path = ""                 # 可选：自定义 .png / .svg 路径，留空使用默认徽章
done_toast_secs = 6
```

## 6. 全栈 Guix 与 `justfile` 工程规范

### 6.1 `manifest.scm`（全栈开发环境）

包含以下全部包，确保 `guix shell -m manifest.scm` 内无需依赖宿主系统库即可编译运行：
- `rust`, `rust:cargo`（如 Guix 默认 `rust` 版本低于 crate MSRV，在 `manifest.scm` 中显式选用更高版本 `rust` 变体，先在 Phase 0 实测验证）
- `just`, `git`, `pkg-config`, `gcc-toolchain`
- `gtk+`, `webkitgtk`, `gtk4-layer-shell`, `wayland`, `wayland-protocols`, `xz`, `libtiff`

### 6.2 `guix.scm`（全栈可复现打包）

- 使用 `(guix build-system cargo)` 与 Guix 新 Rust 打包模型的 `(cargo-inputs-from-lockfile "Cargo.lock")`（**严禁使用已废弃的 `#:cargo-inputs`**）。
- 源码使用 `(local-file %source-dir #:recursive? #t #:select? (git-predicate %source-dir))`，确保 `target/` 与 `references/` 不会被卷入构建上下文。
- 在自定义 `install-extras` / `wrap` 构建阶段中：
  1. 安装 `assets/dsh-glance.desktop` 到 `$out/share/applications/dsh-glance.desktop`。
  2. 使用 `wrap-program` 封装 `$out/bin/dsh-glance`，注入 WebKitGTK 与 GTK4 在 Guix 环境下运行所需的环境变量（如 `XDG_DATA_DIRS`、`GIO_EXTRA_MODULES`、WebKit 辅助进程路径等），使 `guix build -f guix.scm` 产出物可直接脱离 `guix shell` 独立运行。

### 6.3 `justfile`（Agent 与开发者统一入口）

`justfile` 需自动检测 `$GUIX_ENVIRONMENT`：若已在 Guix shell 中则直接执行命令，否则自动前缀 `guix shell -m manifest.scm --`。必须提供以下 recipe：

| Recipe | 作用 |
| :--- | :--- |
| `just shell` | 进入全栈 Guix 开发 shell |
| `just probe` | 打印 `rustc`、`cargo`、`gtk4`、`webkitgtk-6.0`、`gtk4-layer-shell` 版本 |
| `just check` | 执行 `cargo check` |
| `just fmt` / `just fmt-check` | 代码格式化 / 格式检查 |
| `just clippy` | `cargo clippy --all-targets -- -D warnings` |
| `just test` | 执行全部单元测试与集成测试 |
| `just build` | 编译 release 二进制 |
| `just run *ARGS` | 运行 debug 版 `dsh-glance`（开启友好日志） |
| `just run-release *ARGS` | 运行 release 版 `dsh-glance` |
| `just verify` | 提交前一键门禁：`fmt-check` + `clippy` + `test` + `check` |
| `just guix-build` | 执行 `guix build -f guix.scm` 验证完整打包 |
| `just guix-install` | 执行 `guix package -f guix.scm` 安装到用户 profile |

## 7. 分阶段实现与原子 Commit 计划

**严格执行纪律**：按以下顺序逐个里程碑推进。每个里程碑完成后，**必须先跑通对应的验证命令与 `just verify`**，确认无编译警告、无测试失败后，立刻用规范的 Conventional Commit 消息执行一次 `git commit`，再进入下一里程碑。禁止把多个里程碑攒成一个大 commit。

### Milestone 0：环境初始化、Guix 清单、justfile 与 DSH 源码勘探
- **交付物**：初始化 git 仓库、`.gitignore`（含 `target/`、`references/`、`*.local.toml`）、`manifest.scm`、`justfile`、最小可编译 `Cargo.toml` + `src/main.rs`；clone DSH 源码至 `./references/dsh/` 并产出 `./references/DSH_API_NOTES.md`（不进 git，记录真实接口与 `gtk4` 版本探测结果）。
- **验收**：`just probe` 输出完整版本清单；`just verify` 通过。
- **Commit**：`chore: bootstrap Guix manifest, justfile, and Rust project skeleton`

### Milestone 1：配置系统、DSH Registry 读取与 5 次线性退避状态机
- **交付物**：`src/config.rs`、`src/registry.rs`、`src/retry.rs` 及完整单元测试。
- **验收**：单元测试覆盖：环境变量覆盖配置、坐标回写保留其他字段、token 日志脱敏、`web.json` 缺失报错、5 次退避间隔严格等于 `[5, 10, 15, 20, 25]` 秒且每次重试回调触发重新读取凭据。`just verify` 通过。
- **Commit**：`feat(core): add TOML config, DSH registry reader, and 5-step linear retry`

### Milestone 2：原生 DSH HTTP 与事件流客户端
- **交付物**：`src/dsh_client.rs`（严格依据 `./references/DSH_API_NOTES.md` 实现），支持健康检查、携带本地路径新建会话、监听会话 `Working / NeedsInput / Error / Done` 状态。
- **验收**：单元测试覆盖路径上下文拼接与事件反序列化；对本机运行中的 `dsh web`（或 mock server 测试）验证鉴权与会话创建可用。`just verify` 通过。
- **Commit**：`feat(dsh-api): implement native DSH session and event stream client`

### Milestone 3：单实例 Application 与 CLI IPC 路由
- **交付物**：`src/main.rs` 接入 `gtk4::Application` 单实例、日志初始化（含 token 脱敏检查）、`--open-main` / `--open-session` / `--toggle-prompt` / `--quit` 指令分发。
- **验收**：重复启动 `dsh-glance` 不会产生第二个进程，CLI 子命令能被主进程准确接收并打印日志。`just verify` 通过。
- **Commit**：`feat(app): add single-instance GtkApplication and CLI IPC routing`

### Milestone 4：自持毛玻璃模块（GTK 4.24 CSS / Wayland FFI 自适应）
- **交付物**：`build.rs` + `src/blur.rs`，根据 `gtk4` 版本自动走 GTK 4.24 原生 CSS `backdrop-filter` 或 `< 4.24` 的 `ext-background-effect-v1` 客户端绑定（含独立 `wl_event_queue`、resize 同步、无协议时优雅降级）。
- **验收**：启动日志准确打印所用 blur 后端及可用状态；在关闭 niri 全局 blur 规则的情况下，测试透明窗口呈现真实毛玻璃效果。`just verify` 通过。
- **Commit**：`feat(blur): add self-contained background blur with GTK version detection`

### Milestone 5：延迟加载 WebKit6 主窗口与 10 分钟空闲销毁
- **交付物**：`src/main_window/{mod.rs,webview.rs,error_page.rs}`，实现双层透明、自持 blur、凭据自动登录、重试中/5 次失败后错误页、快捷键、关闭隐藏 + 可配置 10 分钟空闲销毁 WebView。
- **验收**：
  1. 仅启动悬浮窗模式时不产生 `WebKitWebProcess`。
  2. 打开主窗口后正常加载完整 DSH WebUI，背景透明 + 毛玻璃生效。
  3. 临时把 `idle_destroy_secs` 设为 `5` 测试：关窗 5 秒后 WebKit 进程消失，内存回落；再次打开主窗口能重新加载恢复。
  4. 停掉 `dsh web` 验证 5 次重试后才展示错误页，点击“立即重试”可恢复。
  5. `just verify` 通过。
- **Commit**：`feat(main-window): add lazy WebKit6 main window with blur and idle teardown`

### Milestone 6：原生桌宠悬浮窗、左键长按自由拖动与自定义图标位
- **交付物**：`src/widget/{mod.rs,pill.rs,drag.rs}`，实现 `gtk4-layer-shell` 角落悬浮徽章、6 种状态视觉、左键长按自由拖动任意位置 + 屏幕钳制 + 自动持久化坐标、右键菜单、自定义 PNG/SVG 图标加载。
- **验收**：悬浮窗常驻不抢焦点；左键长按可拖到屏幕任意位置并重启保留位置；配置自定义 PNG/SVG 可正常渲染；关掉主窗口后常驻内存保持在低位（无 WebKit 进程）。`just verify` 通过。
- **Commit**：`feat(widget): add native layer-shell ambient widget with long-press drag`

### Milestone 7：快捷输入面板、文件拖放（路径直传）与会话状态提醒
- **交付物**：`src/widget/{prompt_panel.rs,toast.rs}`，打通点击展开输入框、拖入文件自动提取绝对路径并作为标签附加、回车直接新建 DSH 会话、监听 `NeedsInput / Error / Done` 弹出原生提醒条、点击提醒条在主窗口直达对应会话。
- **验收**：
  1. 左键短按悬浮窗弹出输入框并获得焦点，`Esc` 收起且交还焦点。
  2. 从文件管理器拖入本地文件到悬浮窗，正确显示路径标签，输入提示词提交后 DSH 成功新建会话并开始工作。
  3. 会话触发提问/出错/完成时悬浮窗状态与提醒条准确响应，点击可直达主窗口对应会话。
  4. `just verify` 通过。
- **Commit**：`feat(widget): add quick-prompt panel, file drop, and session notifications`

### Milestone 8：全栈 Guix 打包、桌面入口与 README
- **交付物**：`guix.scm`（`cargo-inputs-from-lockfile` + `wrap-program`）、`assets/dsh-glance.desktop`、`README.md`（安装、Guix 构建、配置说明、niri 快捷键绑定示例）。
- **验收**：`just verify` 通过；`just guix-build` 构建成功且生成的二进制脱离 `guix shell` 可直接运行；`git status` 干净且无任何凭据或 `references/` 文件被跟踪。
- **Commit**：`build(guix): add full-stack guix.scm package, desktop entry, and README`
