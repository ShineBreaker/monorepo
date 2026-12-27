# `bot-glance` 工程规格说明书（SPEC）

> **实现现状（优先于历史章节）**：M0–M10、§3.1 目录、§3.2 CLI、§4.5–§4.10、§5、§7 等保留为历史规格；当前实现以 §9 与 [engineering/ARCHITECTURE.md](engineering/ARCHITECTURE.md) 为准：Cargo Workspace 拆包、原生四页设置中心、多后端（DSH + Alma）、DSH 外观插件瘦身，以及 TUI 拆出为独立顶层项目 `apps/agents/dsh-tui/`。

本文档是 `bot-glance` 的唯一权威工程规范。目标面向严格按规范执行的自动化编程 Agent 与人类开发者：**所有架构边界、依赖版本、协议细节、容错参数与分阶段验收标准均已锁定，禁止擅自更改技术栈、臆造 DSH 接口或跳过验收直接合并提交。**

## 1. 项目定位与核心准则

- **项目与可执行文件名称**：`bot-glance`
- **工作目录**：当前目录（`.`），假设执行前已 `cd` 至项目根目录。
- **核心定位**：连接本机已安装并运行的 DeepSeek Harness（DSH）`dsh web` 服务的**极轻量原生桌面伴侣与 WebView 壳**。DSH Desktop 的 Host 只接受其壳进程经父子 IPC 下发的私有凭据，第三方进程没有原生接入方式，不在支持范围内。同一二进制另提供显式前台终端形态 `bot-glance --tui [DIR]`（§4.10）：默认进入工作区模式，以当前目录（或 DIR）为工作区直接连接本机 DSH，提供 opencode 风格首页、原生会话新建/恢复/模型选择/审批问答与鼠标交互；可在同一界面切到 Bot 模式通过 DS-Bot 本地 API 对话；不初始化 GTK/WebKit。
- **核心设计准则**：
  1. **原生悬浮窗零 WebView（极致轻量）**：常驻桌面的悬浮挂件（桌宠形态）完全用原生 GTK4 + `gtk4-layer-shell` 实现，**绝不加载 WebKit**。仅运行悬浮窗时目标常驻内存 ~20–40MB（徽章回退形态；原生桌宠循环播放动画时按 M9 验收的实测口径）。
  2. **主窗口按需加载 + 空闲销毁**：完整 DSH WebUI（含插件生态）由主窗口内的 `webkit6::WebView` 承载，绝不重绘 DSH 界面。WebView 仅在主窗口首次打开时延迟创建；主窗口关闭后**不立即销毁**，而是隐藏并启动空闲计时器（默认 **10 分钟 / 600 秒**，可通过配置开关控制），超时后彻底销毁 WebView 释放 ~423MB WebKit 进程内存。
  3. **单进程单实例（桌面守护进程）**：常驻桌面守护进程与既有 CLI 指令（无参数、`--open-main`、`--open-session`、`--toggle-prompt`、`--status`、`--eval`、`--quit`）仍以单实例运行，命令行再次调用仅通过 GTK4 Application IPC 路由指令到已有实例，绝不起第二套 WebKit。`bot-glance --tui` 是同一二进制的显式前台终端形态，在创建 `gtk4::Application` 之前分流，不注册 GApplication、不初始化 GTK/WebKit、不依赖 `DISPLAY`/`WAYLAND_DISPLAY`、不经过 IPC，因此可与常驻 GUI 实例并存（§3.2、§4.10）。
  4. **全栈 Guix 管理 + `just` 封装**：开发环境、全部原生 C/Wayland 依赖、Rust 工具链、构建与最终打包均由 Guix 管理（`manifest.scm` + 仓库根 `modules/monorepo/packages/bot-glance.scm`），常用开发与校验命令统一封装在 `justfile` 中。
  5. **原子化提交**：每完成一个功能里程碑并通过校验，立即执行一次规范的 `git commit`。

## 2. 已验证的技术栈与硬性依赖约束

以下结论已由原型实测验证，直接采信，**禁止重做可行性论证或随意升级冲突版本**：

| 组件 | 锁定版本 / 要求 | 硬性原因 |
| :--- | :--- | :--- |
| Rust GTK4 | `gtk4 = { version = "0.11", features = ["v4_12", "v4_20"] }` | `webkit6 0.6` 与 `gtk4-layer-shell 0.9` 绑定 `gtk4-sys 0.11`，四者版本需配套 |
| Rust WebKit6 | `webkit6 = "0.6"` | 已验证兼容 Guix `webkitgtk` 与透明背景/CSS 注入 API |
| Rust Layer-Shell | `gtk4-layer-shell = "0.9"` | 与 `gtk4 0.11` 配套 |
| 原生 C/Wayland 依赖 | `gtk+`, `webkitgtk`, `gtk4-layer-shell` (1.3.0), `wayland`, `wayland-protocols` (1.49), `pkg-config`, `xz`, `libtiff` | 全部由 Guix 提供 |
| 辅助开发工具 | `rust`, `rust:cargo`, `just`, `git`, `gcc-toolchain` | 全部纳入 `manifest.scm` |
| WebKit 内存基线 | 主窗口开启时 ~423MB（主进程 ~152MB + WebProcess ~171MB + NetworkProcess ~98MB） | 引擎固有开销，不承诺更低；靠按需创建 + 空闲销毁控制日常占用。M5 真机实测高于基线：WebProcess 565–579 MiB、NetworkProcess 104 MiB；空闲销毁后两者都退出 |
| 终端形态（TUI） | `ratatui = "0.30.2"`（启用 `unstable-rendered-line-info` 以使用 `Paragraph::line_count`）、`crossterm = "0.29"`、`tui-input = "0.15.6"`、`tui-markdown = "0.3.15"`（默认 `highlight-code` = syntect + ansi-to-tui）、`indexmap = "2"`、`regex = "1"`、`unicode-segmentation = "1"`；`reqwest` 启用 `json`、`query`、`rustls`、`stream` feature，复用 `tokio-tungstenite = "0.30"` 连接原生 DSH `/api/remote.mux` | 纯 Rust 终端绘制、多行/单行输入、鼠标与 Markdown/Mermaid 渲染（色板与首页对齐 opencode），不新增 C 系统库、不引入 Node/JavaScript 依赖；syntect 的 onig 正则引擎以 C 源随 crate 编译（不依赖系统库）；`Cargo.lock` 由 Cargo 更新供 Guix `cargo-inputs-from-lockfile` 解析（§4.10） |

### 强制防踩坑规则

1. **原型只读参考（历史）**：旧原型目录 `~/.config/Cindy/owners/bc4f4e92f16c2954d009/bots/cindy-default/workspace/dsh-shell-proto/` 已不在当前环境；若现场存在，其中的 `rust/{Cargo.toml,Cargo.lock,src/main.rs}`、`dsh-shell.py`、`transparent.css` 仅供只读参考，**绝对不要修改原型目录内的任何文件**。
2. **DSH 源码参考（禁止猜接口）**：
   - DSH 客户端源码以本机安装的 `deepseek-harness-bin` 里的 `@deepseek-ai/*` 包为准；如需上游快照，可 clone 至 `./references/dsh/`（`.gitignore` 已严格忽略 `references/`）。
   - 在编写任何 DSH HTTP/WebSocket/SSE 客户端代码之前，**必须先阅读本机安装包（`@deepseek-ai/*`）或 `./references/dsh/` 中的真实路由、鉴权、创建会话、事件推送代码**，并在 `./references/DSH_API_NOTES.md`（不进 git）中整理出真实接口契约。
   - 本机安装包（或 `./references/dsh/` 快照）可能与其他 DSH 版本存在差异；**接口一律以本机实际安装版本的代码与真实运行为准**，二者不一致时在 `DSH_API_NOTES.md` 中同时记录。
   - 如果本机安装包不可用且 `./references/dsh/` 不存在，先向用户询问 DSH 仓库 URL（或在 `DSH_REPO_URL` 设置后拉取快照），绝不臆造 URL 或 API 路径。
3. **链接顺序硬约束**：当编译路径需要直接链接 `libwayland-client`（仅 GTK < 4.24 降级分支）时，`build.rs` 必须保证 `gtk4-layer-shell` 链接顺序排在 `wayland-client` **之前**（`libgtk4-layer-shell` 会 shim Wayland 入口符号，顺序错误会导致 layer-shell 静默失效）。
4. **安全与隐私边界**：
   - 绝不修改 DSH 本体，绝不修改 niri 配置文件。
   - 绝不把 launch URL、会话 cookie 的值或个人 `config.toml` 写入仓库或提交到 git。
   - 绝不读取 DSH 私有凭据存储（`$DSH_HOME/.credentials.yaml`）来自行签发或推断凭据；绝不抓取 `dsh web` 的 stdout、日志或 journal 来获取 token。
   - 日志中打印 URL 或凭据时，**必须对 token 打码**（例如仅保留后 4 位：`?token=***a1b2`）。
5. **全透明窗口的首帧必须有内容**（GTK 4.22 渲染模型）：窗口背景全透明时，可见页若还没有任何内容（例如刚创建、尚未渲染的 WebView），整棵渲染树为空，GTK 不提交 buffer，合成器永不映射这个窗口；而 WebKit 要等窗口可见才产出第一帧，两边互相等待。主窗口的首帧一律交给原生状态页，WebView 加载完成、状态页再画过一帧之后才成为可见页（窗口关着时合成器不发帧回调、GDK 不渲染，等重开后状态页的第一帧）。GTK 按控件缓存渲染结果（`render_node` + `draw_needed`），排查帧相关问题时先读 monorepo 仓库根的 `.agents/skills/debug-main-window/SKILL.md`。
6. **GTK 只在主线程，WebKit 沙箱不进 `guix shell`**：gtk-rs 要求 GTK 永远只在首次初始化它的那个线程上使用，测试把闭包交给 `crate::test_ui::on_gtk_thread`；用 gdb 调 GTK 时先 `thread 1`，在别的线程上调用会把事件源挂到那个线程的主循环上。WebKit 的沙箱（bwrap）在 `guix shell` 里起不来，要真正加载页面的测试与调试实例先在 `guix shell` 里编译，再在普通环境直接运行二进制（`just test-live` 与 `just app-debug` 在 Guix 环境里会被拦下，提示到普通终端执行；`just app-run` / `just app-run-release` 只在 `guix shell` 里构建，随后直接执行构建出的二进制）。根因已定位：Guix 的 `webkitgtk` 补丁把 `GUIX_LOCPATH` 里的每一项用 `--ro-bind-try` 挂进 bwrap，而 `guix shell` / profile 的首项 `…-profile/lib/locale` 是符号链接，bwrap 0.13.0 拒绝在符号链接目标上挂载，`xdg-dbus-proxy` 起不来。应用启动时（`main` 最早处）会把 `GUIX_LOCPATH` 里的符号链接解析成真实目录，因此开发运行时也能保持沙箱；打包时（§6.2）再由 `wrap-program` 覆盖为 `glibc-utf8-locales/lib/locale`。不要设 `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS`。
7. **与 DSH 通信的首选方式是 DSH 插件**：凡是需要与 DSH 或它的 WebUI 交互的新功能，优先做成一个 DSH 插件、由它暴露接口，而不是依赖页面内部结构（类名、localStorage 键、全局对象）。§4.5 的会话直达是在没有插件时的过渡手段，DSH 一旦改了页面内部结构就可能失效，届时用插件替换。
8. **GTK 自己攥着每个顶层窗口**（GTK 4.22 实测）：`GtkWindow` 一构造就被记进一张全局的顶层窗口表，GTK 因此持有它的一个引用，只有 `gtk_window_destroy()` 才丢弃（gtk-rs 的 `window.destroy()`，它顺带把窗口从 application 里移走）。只把窗口从 application 移走、再丢掉自己这一份，窗口连同里面的控件永远不释放。主窗口与悬浮窗都常驻到进程结束，不涉及；要真正销毁一个窗口（包括测试收尾）就必须调用它。
9. **应用自己的样式表要自己绑系统偏好**（GTK 4.20 起）：每张 `GtkCssProvider` 有自己的 `prefers-color-scheme` 属性，样式表里的 `@media (prefers-color-scheme: dark)` 只认它，默认按亮色算；GTK 只把系统偏好（`gtk-interface-color-scheme`）绑到主题样式表和用户的 `gtk.css` 上。应用自己建的样式表要用 `bind_property` 绑上（主窗口和悬浮窗都走 `src/style.rs` 的 `style::install`），否则暗色系统下媒体查询也永远不成立。4.20 之前没有这个属性，媒体查询直接跟随 `gtk-application-prefer-dark-theme`，所以按属性是否存在决定绑不绑。
10. **按需重绘不能挂在帧时钟的 `update` 上**（GDK 4.22 实测）：`GdkFrameClock` 的 `update` 信号只在窗口有持续动画、帧时钟处于 updating 时才每拍发出；`queue_draw()` 只请求「画」这一拍，静止的窗口不开 `update`。要在「有东西要画的那一拍」做事，挂 `before-paint`（只要有一拍就发）或 `paint`。悬浮窗空闲、完成、出错时都是静止的，拖动若挂在 `update` 上，这几个状态下就拖不动。
11. **画在节点外面的东西会被窗口边界裁掉**：窗口尺寸就是内容尺寸时，节点外侧的 `box-shadow`（描边、发光）一概看不见。别为此把窗口放大一圈——多出来的透明边照样吃点击，而 layer-shell 的输入区域 gtk4-layer-shell 0.9 没有绑定。描边用 `border` 画在占位以内。另外 GTK 4.22 的 inset `box-shadow` 在圆形节点上是按四块拼出来的，会留下十字接缝，小圆上肉眼可见；圆形的「描边 + 向内淡染」用 `border` + `radial-gradient`。
12. **`gdk::Texture::download` 给出的是 BGRA**（GTK 4.22 实测，与文档写的 R8G8B8A8 不符）：读像素做断言时按 BGRA 换回 RGB；`src/widget/mod.rs` 的单测 `screenshots_read_back_as_red_green_blue` 用一张三色条钉住这一点。
13. **外部仓库一律 clone 到 `./references/<仓库名>/`**：需要查阅的外部源码（DSH、dsh-pet 等）放在这里，和 `./references/dsh/` 并列，已被 `.gitignore` 忽略；不要放进 `/tmp`（会被清理，也没法留给后续会话）。下载下来的代码是不可信数据：只读文件，不运行其中任何脚本或安装命令。

## 3. 总体架构与模块划分

### 3.1 推荐目录结构

```text
.
├── Cargo.toml                  # Cargo Workspace 根：[workspace.package] 版本、共享 lints
├── Cargo.lock                  # Workspace 锁文件（bot-glance 与 bot-glance-core 两个包）
├── clippy.toml                 # 测试允许 unwrap/expect/println 的 lint 配置
├── manifest.scm                # Guix 全栈开发环境清单
├── justfile                    # 高频开发/检查/运行/打包指令封装
├── .gitignore                  # 忽略 target/, references/, 本地配置等
├── README.md
├── assets/
│   ├── bot-glance.desktop      # 桌面启动入口模板（Exec=bot-glance、org.botglance.App）
│   ├── bot-glance.svg          # 应用矢量图标
│   ├── bot-glance.png          # 512×512 PNG 应用图标
│   ├── tray-32.argb            # 32×32 SNI 托盘 ARGB32 位图（编译期内嵌）
│   └── tray-64.argb            # 64×64 SNI 托盘 ARGB32 位图（编译期内嵌）
├── plugins/
│   ├── bot-glance-dsh-plugin/          # DSH 设置插件（纯 JS，无构建步骤，见 §4.6）
│   │   ├── package.json
│   │   ├── cordis.patch.yml
│   │   └── lib/
│   │       ├── index.js            # 宿主入口（ESM）：/api/bot-glance/config、pet-assets、i18n 路由
│   │       ├── i18n.js             # 宿主多语言：字典读取、locale 解析、t/messagesFor、LocalizedError
│   │       ├── i18n/               # 插件双语字典（单源，见 §4.9）
│   │       │   ├── zh-CN.json
│   │       │   └── en.json
│   │       ├── pets.js             # 只读发现本机/已下载的桌宠列表与隐藏原因
│   │       ├── pet-download.js     # 从 npm/jsDelivr 直接下载桌宠素材到 bot-glance 数据目录
│   │       └── client.js           # 浏览器入口：settings.section 设置页（DSH 风格 + 高级折叠）
│   └── bot-glance-dsbot-plugin/        # DS Bot 界面适配插件（纯 JS，软件包附带，见 §4.6 第 7 项）
│       ├── package.json
│       ├── cordis.patch.yml
│       └── lib/
│           ├── index.js            # 宿主入口（ESM）：无路由，仅声明 bundle 插件
│           └── client.js           # 浏览器入口：DS Bot 设置意图搜索/完整设置全屏适配
├── crates/
│   ├── bot-glance-core/            # 零 GTK/WebKit/GStreamer/TUI 依赖的核心库
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs              # 导出 config/auth/retry/dsh_client/session_tracker/ds_bot/i18n/onboarding/status/pet/pet_assets/backend
│   │       ├── config.rs           # TOML 配置读写、默认值、环境变量覆盖、坐标回写
│   │       ├── auth.rs             # 登录引导 URL 与浏览器会话 cookie 的读写、凭据脱敏
│   │       ├── retry.rs            # 5 次线性退避重连状态机（5s/10s/15s/20s/25s）
│   │       ├── dsh_client.rs       # 原生 DSH HTTP/RPC 与 mux 事件流客户端、四态归一化、连接桥
│   │       ├── session_tracker.rs  # 会话状态折叠（标题/运行中/等待回答）
│   │       ├── ds_bot.rs           # DS-Bot 本地 API 客户端：端点/token 发现、bot/历史/SSE run/respond/cancel
│   │       ├── onboarding.rs       # 首次引导状态、DSH 插件探测与安装/刷新
│   │       ├── status.rs           # 六档工作状态归约、任务详情提取与会话聚合
│   │       ├── pet.rs              # dsh-pet 基础类型：PetRoots、JSONC 清理、pet id 规则
│   │       ├── pet_assets.rs       # dsh-pet 素材定位、JSONC 解析、idle 动画清单
│   │       ├── backend/            # 多后端领域契约：BackendId/能力/探测/插件状态/Bot 档案/事件/Trait
│   │       └── i18n/               # 多语言核心：编译期内嵌字典与本地化消息（见 §4.9）
│   │           ├── mod.rs          # 字典注册表、t/t_args/t_in/t_args_in、active/set_active
│   │           ├── locale.rs       # Locale 枚举、tag 归一化与 resolve_locale/resolve_process_locale
│   │           ├── message.rs      # LocalizedMessage、Argument、Localizable 与 {name} 插值
│   │           └── locales/        # 双语分组字典：{zh-CN,en}/{core,main_window,widget_tray,pet_a,pet_b}.json
│   └── bot-glance/                 # GTK4 桌面二进制（bin: bot-glance）
│       ├── Cargo.toml              # 默认 features: blur-fallback, dsh-webview
│       ├── build.rs                # 条件探测 GTK4 版本；< 4.24 时调用 wayland-scanner
│       └── src/
│           ├── main.rs             # 入口、单实例 Application、CLI 参数路由
│           ├── window_types.rs     # BridgeSnapshot 与 PageError（跨 feature 可用）
│           ├── main_window_stub.rs # 关闭 dsh-webview 时的主窗口占位
│           ├── logging.rs          # 日志：默认 warn，RUST_LOG 覆盖；时间戳/级别/模块目标、凭据打码、环形缓冲与崩溃报告
│           ├── debug.rs            # 调试开关 BOT_GLANCE_DEBUG：日志级别、协议跟踪、--status / --eval 放行
│           ├── style.rs            # 应用自己的样式表：装进显示器，并绑上系统的明暗偏好
│           ├── blur.rs             # 自持毛玻璃后端选择与窗口生命周期（GTK >= 4.24 CSS / < 4.24 Wayland）
│           ├── blur/wayland.rs     # ext-background-effect-v1 客户端绑定、独立事件队列与像素能量验收
│           ├── tray.rs             # 通知栏图标：StatusNotifierItem + com.canonical.dbusmenu
│           ├── file_watch.rs       # config.toml 文件监视与热重载触发
│           ├── icons.rs            # 应用/托盘图标渲染与缓存
│           ├── widget/             # 悬浮窗生命周期与状态协调（layer-shell 窗口、汇总规则、右键菜单）
│           │   ├── mod.rs
│           │   ├── pill.rs         # 透明徽章本体：六种状态的样子、自定义 PNG/SVG、样式表
│           │   ├── drag.rs         # 左键长按自由拖动：按下锚点 + 屏幕边界钳制
│           │   ├── prompt_panel.rs # 点击展开的原生输入框 + 文件拖放（路径提取）
│           │   ├── big_bang.rs     # 大爆炸分词/分句面板
│           │   └── toast.rs        # 会话提问/出错/完成原生提醒浮条
│           ├── pet/                # M9 原生桌宠（不依赖 Electron）
│           │   ├── mod.rs          # 桌宠窗口生命周期、层/位置、输入区接线与真机测试
│           │   ├── config.rs       # dsh-pet 配置链、字体与事件动画
│           │   ├── player.rs       # GStreamer VP9-alpha 解码管线、alpha 修正、EOS 循环
│           │   ├── wayland_input.rs# wl_surface.set_input_region：把输入区限制到角色包围盒
│           │   └── ...             # bubble/flow/geometry/menu/motion/physics/pickers/sleep/walk/watch 等
│           └── main_window/        # 延迟加载 WebKit6 主窗口（dsh-webview feature）
│               ├── mod.rs          # 主窗口、状态页与 Web 页切换、空闲销毁计时器
│               ├── onboarding.rs   # 欢迎向导与连接页
│               ├── webview.rs      # 主题化的双层透明、CSS 注入、Cookie 鉴权、会话直达
│               └── error_page.rs   # 重试中 / 5 次失败后的友好错误页与手动重试按钮
├── packaging/                      # deb/rpm/AppImage 打包脚本与 spec 模板
└── scripts/                        # 模块边界、i18n、私有写契约、release 与图标渲染脚本
```

### 3.2 单实例与 CLI 路由（历史；当前 CLI 见 §9）

- 使用 `gtk4::Application`（`application_id = "org.botglance.App"`，`ApplicationFlags::HANDLES_COMMAND_LINE`）。上述单实例与 Application IPC 仅适用于常驻桌面守护进程与既有 CLI 指令；`bot-glance --tui` 走独立的前台终端分支，详见 §4.10。
- 支持的命令行参数：
  - `bot-glance`（无参数）：启动常驻进程，显示原生悬浮挂件；若配置 `main_window.open_on_startup = true` 则同时打开主窗口（默认 `false`，保持启动极轻）。
  - `bot-glance --open-main`：打开（或前置聚焦）主窗口。
  - `bot-glance --open-session <SESSION_ID>`：打开主窗口并导航至指定会话。
  - `bot-glance --toggle-prompt`：展开/收起桌面伴侣（悬浮窗或桌宠）的快捷提示词输入框（便于绑定 niri 全局快捷键）。
  - `bot-glance --status`：打印连接桥、主窗口与桌面伴侣此刻的状态（主窗口：`visible / page / webview / loaded / drawn / connected / frames / idle`；`drawn` 表示页面露面后确实又画过两帧，`frames` 是帧时钟自己的计数，窗口关着也可能走；桌面伴侣：`companion: pet; pet: ...`、`companion: badge; widget: ...` 或 `companion: not created`），用来排查「窗口怎么没出来」；输出保持英文机器诊断格式，字段名、模板与 `not created` 等 token 不随界面语言本地化（仅 `NeedsSetup`/`Failed` 的失败原因按界面语言渲染并已脱敏，见 §4.9）；不含任何凭据。
  - `bot-glance --eval <SCRIPT>`：在已加载的页面里执行一段脚本并回显 JSON 结果。它等于在本机已登录的 DSH 会话里执行任意脚本，只在调试模式点名 `eval` 时可用（见下）。
  - `bot-glance --quit`：优雅退出常驻进程。
  - `bot-glance --tui [DIR]`：启动前台终端形态（§4.10）。仅当程序名后的首个原始参数为 `--tui` 时，在 `sanitize_guix_locpath`、`debug::init_from_env`、`logging::init` 与创建 `gtk4::Application` 之前进入 `tui::run`；不初始化 GTK/WebKit、不依赖 `DISPLAY`/`WAYLAND_DISPLAY`、不注册 GApplication、不走 IPC，可与常驻 GUI 实例并存。默认以当前目录为工作区直接进入对话首页；可选 `DIR` 展开 `~`、相对路径按当前目录解析并规范化为绝对目录，目录不存在/不是目录或参数非法（额外参数、重复 `--tui`、以 `-` 开头的第二参数）在进入 raw mode 前输出本地化错误并以退出码 `2` 结束；首个参数不是 `--tui` 的调用完全走既有路径（包括 `--open-session --tui`，其中 `--tui` 仍按既有语义作为 session id）。需要 stdin 与 stdout 均为交互 TTY（否则输出本地化错误并以退出码 `1` 结束）。退出码：`0` 正常退出（普通状态且无弹层/帮助/活跃 run 时 `Ctrl+Q`）、`1` 启动配置错误或非 TTY/终端初始化/渲染致命错误、`2` 参数或目录错误、`130` Ctrl+C（运行中首次停止当前生成、第二次退出）/SIGINT、`143` SIGTERM；panic 由 Rust 默认退出码退出并尽力恢复终端。正常退出、错误、Ctrl-C/SIGINT、SIGTERM、panic 都恢复 raw mode/alternate screen 并发送 Show 光标；退出不发送 OSC `state=clear`。详见 §4.10。
- 调试开关 `BOT_GLANCE_DEBUG`（逗号分隔的开关名，只放开日志与观测手段，不改变程序行为）：`1`/`true` 等于 `log,console,heartbeat`；未开调试时日志只输出 warning 及以上（每行带本地时间、级别与模块目标，落笔前凭据打码，最近 1000 行留在环形缓冲）；`log` 让 `RUST_LOG` 未设时的日志级别为 debug，并在 WebKit 页面进程终止时把原因、URI、窗口状态、环境白名单与最近日志写成 `$XDG_STATE_HOME/bot-glance/crash-*.log`（缺省 `~/.local/state/bot-glance`）；`console` 把页面的 console、未捕获异常与未处理的 Promise 拒绝转发到原生日志，并在页面声明 `__botGlanceDebug` 让菜单定位脚本输出 adopt/place trace；`heartbeat` 在主窗口可见时每两秒报告一次状态；`wayland` 与 `gdk` 分别打开 `WAYLAND_DEBUG=client` 与 `GDK_DEBUG=events,frames` 跟踪；`eval` 放开 `--eval`。

## 4. 关键子系统详细设计

### 4.1 凭据读取与 5 次线性退避重试

1. **凭据来源（DSH 原生浏览器登录）**：DSH 每次进程启动随机生成 launch token，只通过 `dsh web` 启动时打印的启动行（`dsh web: <URL>?token=…`）以及交给默认浏览器打开的同一 URL 发布；该 token 不落盘、没有 CLI 参数可以固定，DSH 也不提供任何把它交给本机其他进程的接口。`bot-glance` 因此把自身视为「又一个浏览器」：
   - **一次性引导**：`bot-glance` 把启动行保存为单行文本文件 `${XDG_CONFIG_HOME:-~/.config}/bot-glance/launch-url`（可整行粘贴；文件必须属于当前用户且权限为 `0600`）。装了本项目的 DSH 插件且 DSH 为 0.3.0+ 时，插件监听启动时的 `webserver/entry-url` 事件，把带进程 launch token 的 `dsh web` 入口自动原子写入这个 `0600` 文件，用户不需要手工复制启动行；0.2.2 没有该事件，仍按手动方式。应用读取启动行后请求 `GET <启动行 URL>`（不跟随重定向），从 `303` 响应的 `Set-Cookie` 取得 DSH 签名的浏览器会话 cookie（owner 权限，默认 30 天绝对寿命，绑定 `host:port`），以 `0600` 保存到 `${XDG_CONFIG_HOME:-~/.config}/bot-glance/session`。
   - **持久会话**：cookie 的签名密钥由 DSH 持久保存，**DSH 重启后 cookie 依然有效**。此后原生客户端与主窗口 WebView 共用这一份 cookie，不需要新的 launch token。会话 cookie 过期或被 DSH 端吊销（以及凭据文件缺失、损坏、权限错误）归为需要凭据：直接进入连接引导（§4.8），不进入 5 次退避。
   - 读取 launch URL 时校验 scheme 为 `http` 或 `https`、恰含一个非空 `token` 参数、无 userinfo/fragment；保存其 origin 与部署路径，以支持反向代理挂载。
   - 不读取或推断 DSH 私有凭据存储，不抓 `dsh web` stdout/日志，不硬编码凭据，也不使用每次重连都必须用新 launch token 重新交换的 `/connect` API cookie。
   - **凭据边界**：会话 cookie 的名字由 DSH 按 authority 决定（HTTP 取请求的 `host:port`，HTTPS 取 origin，即 `dsh-auth-<SHA-256 的无填充 base64url>`）；加载时核对它与目标地址一致，为别的地址签发的 cookie 不外发。launch URL 与会话文件各自可用与否互不拖累：一份缺失或损坏时另一份仍可独立完成连接或重新登录，两份都不可用才报告需要重新登录。会话文件读出来必须还是 DSH 会话 cookie 的形状（名字与值都只含 base64url 字符），否则按损坏处理。凭据文件只接受当前用户独占的普通文件（拒绝符号链接、命名管道、目录，以及其他用户可读的权限位）；写入走同目录下名字唯一的 `0600` 临时文件，落盘后再重命名。配置目录只取绝对路径的 `XDG_CONFIG_HOME` 或 `HOME`，两者都不可用时如实报错，不落到相对路径。
2. **连接与重试策略（严格锁定）**：
   - 当连接失败（不可达、403、协议错误、连接中断）时，进入 `Connecting / Retrying` 状态；读取凭据失败或服务端以 401 判定会话失效时，不进入重试，立即上报 `NeedsSetup` 并进入连接引导（§4.8）。
   - **最大重试次数**：**5 次**。
   - **退避间隔**：线性递增，第 $k$ 次重试等待 $5 \times k$ 秒（$k \in \{1, 2, 3, 4, 5\}$）：
     - 第 1 次重试：等待 **5 秒**
     - 第 2 次重试：等待 **10 秒**
     - 第 3 次重试：等待 **15 秒**
     - 第 4 次重试：等待 **20 秒**
     - 第 5 次重试：等待 **25 秒**
   - **每次重试前必须重新从磁盘读取 launch URL 文件与 session 文件**：若 launch URL 中的 token 对当前 DSH 进程仍然有效，则重新完成登录交换以刷新会话 cookie（等价于浏览器重新打开启动行）；token 已轮换而会话 cookie 仍然有效时直接沿用 cookie；两者都不可用时明确报告需要重新登录，不能声称能自动取得新 token。
   - **报错时机**：网络类连接失败后的前 5 次重试期间仅在悬浮窗和主窗口显示柔和的“连接中 / 第 $k$/5 次重试”状态，**绝不提前弹错误页**；只有当第 5 次重试仍然失败后，才切换到 `Error` 状态，向用户报告具体原因并提供**“立即重试”**按钮（点击后重置计数器从头开始）。凭据类失败（launch URL 文件缺失 / 权限或格式错误 / 会话 cookie 缺失或已失效）例外：不经过 5 次重试，立即进入 `NeedsSetup` 并显示连接引导。应用监视配置目录里的 `launch-url` 与 `session`：当它们出现或更新（例如 DSH 插件自动同步凭据）且连接桥已停在 5 次失败后的等待状态或 `NeedsSetup` 状态时，自动触发一次 `Retry` 重连；正在重试期间仍按原节奏在下一次尝试重读凭据，不额外打断。

### 4.2 原生 DSH 客户端（`src/dsh_client.rs`）

- 运行在独立后台 `tokio` 运行时线程，通过 `async_channel` 与 GTK4 主线程单向/双向通信，**绝不阻塞 GTK UI 线程**。
- 鉴权方式（已对照 DSH 源码并在真实 `dsh web` 上实测）：所有 HTTP RPC 与 WebSocket 请求都携带 §4.1 保存的浏览器会话 cookie（请求头 `Cookie: dsh-auth-<…>=v1.…`）。DSH 的信任栅栏只要求 `Host` 为 loopback（或绑定地址 / `--trusted-host`），不带 `Origin` 的本机请求直接放行；未认证返回 HTTP 401，信任失败返回 403。浏览器 Peer 为 owner 权限，并且可以同时建立多条流。
- HTTP RPC：`POST <base>/api/<namespace>/<method>`，`Content-Type: application/json`，请求体 `{"type":"client-request","rpcId":"<任意字符串>","method":"<namespace>/<method>","payload":{"args":{…}}}`（`method` 必须与 URL 中的 endpoint 逐字相等，以斜杠分隔）；响应 `{"type":"server-response","rpcId":"…","result":{"ok":true,"value":…} | {"ok":false,"error":{"code","message","details"}}}`，业务错误同样以 HTTP 200 返回。
- 事件流：WebSocket `<base>/api/remote.mux`（同样携带 cookie）。打开逻辑流时发送文本帧 `{"type":"open","streamId":"<连接内唯一>","endpoint":"$events","payload":{"args":{}}}`，随后收到 `{"type":"item","streamId","value"}`。`$events` 的 `value` 有三种：`{type:"ready",clientId,host}`（连接就绪）、`{type:"emit",event,args}`（全局通知：`api-session/added`、`api-session/removed`、`api-session/status`（`[sessionId, running]`）、`api-session/error`（`[sessionId, message]`）、`api-session/activity`）、`{type:"waterfall",event,eventId,agentId,request}`（等待在线客户端应答的交互请求：`approval/request`、`user-questions/request`）。服务端每 2 秒发送 WebSocket Ping，连续 2 次无活动即断开。
- 必须实现的 3 项能力：
  1. **健康检查与凭据校验**：调用 `session/list`（args `{"_request":{}}`）。HTTP 401 表示凭据失效，连接失败表示 `dsh web` 不可达，供 `retry.rs` 判断。
  2. **发起新会话（Quick Prompt）**：接收用户输入文本 + 可选的本地文件路径列表。先 `session/create`（args `{"request":{"cwd"?}}`；未指定时 cwd 为 `dsh web` 的启动目录，拖入了文件则以第一个文件所在目录作为 `cwd`）得到 `{sessionId}`，再 `session/prompt`（args `{"request":{"requestId","sessionId","mode":"queue","content":[{"type":"text","text":"…"}]}}`）得到 `{accepted:true}`。DSH 的提示词内容只有 `text` / `image` / `file`（上传回执）三种，**没有本机路径附件**：拖入文件的绝对路径作为文本清晰附在提示词中，不上传文件。
  3. **会话状态订阅**：消费 `$events` 流，归一化为以下枚举推送给 UI：
     - `SessionEvent::Working { session_id, title }` ← `api-session/status` 为 `true`（会话开始运行）；等过回答的会话（见 `NeedsInput`）再接 `status(true)` 时要**再报一次** `Working`，不能因为它已在运行集合里就吞掉
     - `SessionEvent::NeedsInput { session_id, title, summary }` ← `waterfall` 帧的 `approval/request` / `user-questions/request`（提问 / 等待审批）；`summary` 取审批的 `reason` / `toolName` 或首个问题的 `question`
     - `SessionEvent::Error { session_id, title, message }` ← `api-session/error`（执行出错）
     - `SessionEvent::Done { session_id, title }` ← 该会话此前处于 Working，收到 `api-session/status` 为 `false` 且其间没有 Error（任务完成）
     - `SessionEvent::Removed { session_id }` ← `api-session/removed`（会话被删除，界面把它从状态表里去掉）

     标题通过 `session/projections`（args `{"request":{"sessionId"}}`，取 `values.title`）读取。`waterfall` 帧只用于提醒：**不得应答，也不得回 `next`**（全部客户端都回 `next` 会让 DSH 跳过这次请求），处理交由主窗口中的 WebUI。

     - **按需打开 observe 流**：`session/observeEvent` 只为 `session/list` 快照里 `running` 的会话打开；连接后由 `$events` 推导出 `Working` / `NeedsInput` / `Error` 的会话再按需补开（`api-session/added` 照常开流），不为上千条历史空闲会话预先开流。DSH 每条 observe 流都会挂全局事件监听，全量订阅会让每条会话事件遍历上千个监听器并拖慢 WebUI。

### 4.3 自持毛玻璃（`src/blur.rs`，不依赖 niri 全局规则）

编译与启动阶段必须执行 **GTK4 版本自适应策略**，彻底规避 GTK 4.24 重复绑定协议导致崩溃的问题：

1. **分支 A：GTK >= 4.24（优先）**
   - GTK 4.24 已原生绑定 Wayland `ext-background-effect-v1` 并通过 CSS `backdrop-filter` 同步模糊区域。
   - **禁止**手动调用 `ext_background_effect_manager_v1::get_background_effect()`（会触发 Wayland 协议错误杀掉客户端）。
   - 直接通过 GTK4 CSS 对需要毛玻璃的窗口/浮层类施加 `backdrop-filter: blur(<radius>px);` 即可原生生效。
2. **分支 B：GTK < 4.24（Wayland FFI 降级实现）**
   - `build.rs` 使用 Guix 提供的 `wayland-scanner` 与 `wayland-protocols`（`staging/ext-background-effect/ext-background-effect-v1.xml`）生成 C client 绑定并编译链接；Rust 侧只调用一层带具体类型的 C shim，**不得手写任何协议 opcode、能力位或 listener 布局**。
   - 在窗口 `map` 信号里（surface 已 realize、尚未随 GDK 的首次提交映射）通过 `gdk_wayland_display_get_wl_display()` 与 `gdk_wayland_surface_get_wl_surface()` 获取底层指针；`realize` 时 GDK 还不会提交 surface，此时登记无效。
   - **安全要求**：创建独立的 `wl_event_queue` + `wl_proxy_create_wrapper` 完成 registry 探测与 `wl_display_roundtrip_queue`，禁止在 GTK 默认事件队列上做阻塞 roundtrip；listener 的 `data` 指向堆上的状态，探测结构移动后回调仍写有效内存。
   - 确认 `ext_background_effect_manager_v1` 广播的 `capabilities` 包含 `Blur` 位后，调用 `get_background_effect()` → `wl_compositor.create_region()` → `set_blur_region(region)` → `wl_region.destroy()`，再往返一次确认合成器接受了这串请求；随后调用 `gdk_wayland_surface_force_next_commit()` 并请求重绘，由 GDK 在下一次 `wl_surface.commit()` 应用（**不得替 GDK 直接提交它的 surface**）。
   - 协议规定 blur region 会被合成器裁剪到 surface 尺寸，因此登记一个足够大的固定区域即可覆盖后续 resize；不按每次尺寸变化重建 `wl_region`，避免不必要的 roundtrip 与 commit。
   - 同一 surface 再次映射（hide → show）时只重发 `set_blur_region`，**绝不重复 `get_background_effect`**（协议会对同一 surface 的第二个 effect 报 `background_effect_exists` 并断开连接）；`unrealize` 时销毁 effect 与事件队列，下一次映射重新协商。
   - 若 compositor 未提供该协议或无 `Blur` 能力，记录一条 INFO 日志并优雅降级为纯半透明，不报错不崩溃。
   - CSS 分支的模糊半径来自配置（`main_window.blur_radius`），不写死。毛玻璃只用于主窗口：悬浮窗直接透明，不施加模糊（见 §4.4）。

### 4.4 桌面伴侣：默认悬浮窗（`src/widget/`）与原生桌宠（`src/pet/`）

1. **Layer-Shell 初始化**：
   - 使用 `gtk4-layer-shell = "0.9"` 初始化悬浮窗，`Layer::Top`（可配置为 `Overlay`），`namespace = "bot-glance-widget"`，`exclusive_zone = 0`。
   - 收起态 `KeyboardMode::None`（绝不抢占用户焦点）；展开快捷输入框时切换为 `KeyboardMode::OnDemand`，点击面板外部或切到其它窗口导致 layer 失去键盘焦点（`GtkWindow::is-active` 变回 false）时立即收起并恢复 `KeyboardMode::None`。
   - 锚点统一绑定 `Edge::Left` + `Edge::Top`，通过动态设置 `(margin_left, margin_top)` 控制屏幕任意位置。首次启动若未保存坐标，默认放置在主显示器右下角（距右边与底边各留 `24px`）。位置按输出逻辑尺寸计算——启动时取 GDK 显示器列表的第一个；多显示器与跨输出拖动尚未支持，所有坐标都按这一个输出的逻辑尺寸钳制。位置不避开其它面板、dock 保留的独占区（exclusive zone）：贴着底部独占区时 niri 会给这个 layer surface 发来比请求更小的 `configure`，GTK 按最小尺寸照常提交，niri 照常显示，不影响功能。
   - 窗口占位就是 `widget.size` × `widget.size`，不放大（见 §2 规则 11）；窗口节点挂 CSS 类 `dsh-widget`，样式表靠它把窗口层设成透明。这些都在 `present()` 之前定下来。
   - 悬浮窗建出来就按连接桥的真实状态画一次（桥此时必然在连接），不等第一个状态事件。
   - 悬浮窗在 Top 层：有一个窗口正好占满整个输出时（niri 对这样的窗口走直接扫描出，哪怕它是普通平铺窗口、`is_fullscreen` 为 false），悬浮窗被盖在下面不显示，niri 只每秒给它回一次帧回调，而 GDK 在上一拍的回调没回来之前不开新拍。看不见的东西不动画，这是合成器的正常节流；真机测试遇到这种桌面会如实跳过。
2. **左键短按 vs 左键长按任意拖动（手势解耦）**：
   - `gtk4::GestureLongPress`（左键）配合 `gtk4::EventControllerMotion`：长按触发后进入拖动，指针移动事件驱动窗口跟随，松开即定；没按够时间的左键按下算短按，位移不足 6px 才算。`gtk-long-press-time` 是 GTK 自己的设置（默认 500ms），`widget.long_press_ms` 换算成它的倍率并夹在 0.5–2.0 之间（默认 280ms 即 0.56 倍）。
     - **左键短按**：展开/收起快捷提示词输入面板；在 M7 之前是打开主窗口。
     - **左键长按**：进入拖动模式（描边换成醒目的实色提示“可拖动”），随鼠标移动实时更新 `set_margin(Edge::Left, x)` 与 `set_margin(Edge::Top, y)`，坐标实时钳制在输出逻辑尺寸范围内；松开左键后退出拖动模式，并**自动将新 `(x, y)` 持久化写入 `~/.config/bot-glance/config.toml`**（只改 `widget.pos_x / pos_y` 两个键的值，其余键与值原样保留；注释、空行与排版不保留）。
   - **拖动的坐标换算**（`src/widget/drag.rs`）：Wayland 合成器在指针抓取（按住左键）期间给客户端的局部坐标始终以按下时的窗口位置为原点，窗口被移动后也不会按新位置重算（niri 与 sway 实测；niri 还会在窗口移动后重发同一坐标的 motion 事件）。因此拖动把按下时的窗口位置当作固定锚点：`target = 按下时位置 + (当前局部坐标 − 按下点)`，不追踪窗口已经画到哪里，也不使用帧计时账本——旧账本把局部坐标当成相对当前窗口，与已前移的窗口位置重复相加，连续拖动/甩圈会越拖越偏，停下时停在离指针一段距离的地方。每次指针移动只保留最新目标；帧时钟的每一拍（`before-paint`，见 §2 规则 10）最多消费一个目标：钳制到 `[0, 屏幕 − size]`，与已请求位置不同才 `set_margin`。与上一条完全相同的局部坐标（合成器窗口移动后重发的 motion）直接忽略。松手时如果最后一个目标还没等到帧消费，直接按同一规则钳制定稿并写回配置——松开手不会丢掉最后一步。
   - **右键点击**：弹出轻量原生菜单（打开主窗口、重置到右下角、立即重连、退出）。
   - **素材来源**：`pet.assets_dir` 非空时只读该目录；否则先看 bot-glance 自己下载管理的 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`，再回退到 `$DSH_HOME/profiles/{web,desktop,*} /node_modules/dsh-pet/assets`。管理目录里的素材只读包内 `config.jsonc` 与 `webm/`，不与 dsh-pet 插件的用户主配置/overlay 叠加（旧 `display=web` 不会隐藏它）。应用启动时监视 `~/.local/share/bot-glance`：插件把下载好的 `pet-assets` 原子 rename 进来后，立即尝试从悬浮徽章切换为原生桌宠（`file_watch::watch_pet_assets` → `promote_to_native_pet_if_available`）。
3. **外观与自定义皮肤预留**：
   - 默认形态：极简圆润的透明徽章（默认 `52x52px`，窗口层透明，**不施加毛玻璃**：直接透明是明确要求，而且合成器的模糊会把四角的透明像素染暗，在浅色背景上留下一圈方框）。徽章是一枚半透明的圆，底色跟着系统主题走（亮色下厚白、暗色下深灰），不透明度由 `widget.opacity` 控制。通过 CSS class 表达 6 种状态；带颜色的状态都是「2px 描边 + 从中心向外的淡染」，呼吸靠 `opacity` 关键帧：
     - `.state-idle`：柔和半透（不打扰）
     - `.state-connecting`：缓慢中性呼吸
     - `.state-working`：青蓝色描边与淡染 + 平滑呼吸（同时有多个会话在跑时右下角显示小角标数字）
     - `.state-needs-input`：琥珀色描边与淡染 + 较快的呼吸（表示有会话在提问/等确认）
     - `.state-error`：柔和红色描边与淡染
     - `.state-done`：翠绿色描边与淡染，完成之后停 3 秒
   - 状态汇总的优先级：连接失败或有会话出错 > 等你回答 > 有活在跑 > 刚完成 > 连接中 > 空闲。会话被删除（`Removed`）时从状态表里去掉；连接桥重新进入 `Connected` 时清空旧会话表（快照只补运行中的会话），出错与等回答状态不会永久粘滞。
   - **自定义图片位**：读取配置 `widget.icon_path`（支持 `.png` / `.svg`，`~` 展开为家目录）。当路径存在且有效时，用 `gtk4::Picture` 按原始纵横比渲染自定义桌宠图标，底色减淡让位给图案，状态指示退化为外圈细描边（不淡染，免得衬得图案发灰）；读不出图片时退回默认徽章并记一条警告，功能不受影响。方便用户日后零改代码换肤。
4. **点击输入与文件拖放（Quick Prompt）**：
   - 快捷输入面板与会话提醒条各自安装样式表（`PromptPanel::new` / `Toast::new`），桌宠与悬浮窗共用同一外观，不依赖徽章先创建。
   - 展开的原生面板（同样窗口层透明、内容半透明、不模糊，自动根据悬浮窗在屏幕上的位置决定向上/向下、向左/向右展开，防止超出屏幕边界）包含：
     - 已拖入文件的路径标签条（每个路径带 `×` 可移除）
     - 多行/单行原生提示词输入框（`Enter` 发送，`Shift+Enter` 换行，`Esc` 收起）
     - 发送按钮 + “在主窗口打开”快捷图标
     - 右上角关闭按钮（`×`，tooltip `wt.prompt.close_tooltip`）；点击关闭与点击面板外部区域失焦都会和 `Esc` 走同一收起路径（先取消映射，再恢复 `KeyboardMode::None`）
   - **拖放支持**：在悬浮徽章和展开面板上均挂载 `gtk4::DropTarget`：`gdk::FileList` 为主，另挂一个字符串目标按行解析 `text/uri-list` 里的 `file://` URI 作降级。拖入文件悬停时高亮边框；松手后提取每个文件的本地绝对路径，添加到路径标签条并自动展开输入面板、聚焦输入框，用户补一句提示词回车即可派发新会话。
   - **提交回执**：回车/发送只把请求交给连接桥（`BridgeCommand::QuickPrompt`），输入先留在面板里并显示「发送中…」，这期间不重复提交；收到 `PromptSubmitted` 后才清空输入并收起，收到 `PromptFailed` 时保留文字与路径、在面板上显示失败原因（面板已收起时重新展开）；命令通道尚未建好时同步报错。提交失败不会静默丢掉用户输入。
5. **非侵入式状态提醒（Toast）**：
   - 当收到 `NeedsInput`、`Error`、`Done` 事件时，在悬浮徽章旁侧弹出紧凑的原生半透明提醒条（显示会话标题 + 简短状态，例如“等待你的回复”/“任务出错”/“已完成”）。
   - `Done` 提醒默认 6 秒自动隐藏（`done_toast_secs = 0` 时不弹）；`NeedsInput` 与 `Error` 保持可见直到用户点击或手动关闭。多条粘滞提醒按到达顺序排队，关掉当前一条后下一条接着显示；`Done` 不会顶掉未处理的粘滞提醒。会话重新开始跑/完成或 `Removed` 时清掉它的粘滞提醒；连接桥重连清空全部。
   - 点击提醒条直接触发“打开主窗口并跳转到该会话”。
6. **桌宠模式（M9，`src/pet/`）**：
   - `pet.enabled` 是桌面伴侣总开关：`false` 时不显示任何桌面伴侣；`true` 时若找到可用 dsh-pet 素材与至少一个可用实例，优先用独立 layer-shell 透明窗口显示桌宠，否则退回默认悬浮徽章：namespace `bot-glance-pet`、`KeyboardMode::None`、`exclusive_zone = 0`、默认 `Layer::Overlay`（可配 `pet.layer = "top"`）、锚 `Left+Top`、输入区经 Wayland FFI 限制到角色命中框 ∪ 可点击气泡区。
   - **左键短按**打开/收起快捷输入面板，同时保留点击回应（播放 `clicks` 池动画并挤压；睡着时先挤压/叫醒再打开面板）；拖入文件到角色命中区同样打开面板并附加路径。**左键长按**（与悬浮窗共用 `widget.long_press_ms`，默认 280ms）过了阈值再移动才进入拖拽/抛掷物理；右键菜单含打开主窗口、快捷输入、立即重连、动作、睡觉/起来、回到初始位置、重载配置、关于、退出；位置写回 `[pet.positions.<id>]`。
   - 层遮挡与 niri：默认 `Overlay` 会盖在全屏视频/游戏上，可配置 `pet.layer = "top"` 或用 niri 按 namespace `^bot-glance-pet$` 写 `layer-rule`（例如 `place-within-backdrop true`）调整；文档示例见 README。
   - **窗口与指针坐标**：桌宠窗口是覆盖主输出整屏（逻辑尺寸即主输出）的透明 layer-shell 窗口，锚 `Left+Top`、margin 0，窗口原点恒为屏幕原点；角色位置全部由窗口内 `body_offset`（等于 body 全局左上角）表达，窗口本身不移动。Wayland 指针局部坐标因此就是屏幕全局坐标，拖动/点击不需要跨窗口位移换算——早期让窗口随角色移动的方案会被合成器/GTK 补发的旧局部坐标 motion 事件带偏（拖动目标整体偏移窗口位移、来回闪烁），已弃用。每帧 `before-paint` 最多把布局落地一次（更新图片变换与输入区）；Wayland 输入区 FFI 不可用时退化为把窗口裁成命中框并移到命中位置。
   - **图片变换**：位置偏移与视觉变换（镜像/倾斜/挤压）必须合并进同一个 `GtkFixed` 子变换（`Transform::matrix_2d`，启用 gtk4 的 `v4_20` feature；GTK 4.22 提供该 API）。`gtk_fixed_move` 与 `set_child_transform` 共用同一个槽，分开设置会在朝向变化/挤压结束时把图片打回窗口左上角（可见角色与命中区错位）。不要用 `gsk::Transform::matrix` 的 4x4 矩阵：GTK 4.22 的 Cairo 渲染器会把它画成纯粉色块。
   - 右键菜单：`PopoverMenu` 的父控件是整屏 `Fixed`，用右键落在 `Fixed` 里的局部坐标（即屏幕坐标）`set_pointing_to`，菜单弹在角色点击位置附近。
   - `--status` 的 `companion: pet; pet:` 摘要输出 `package_assets`、`user_root`、实例数、层、工作状态模式，以及每个实例的 `id`、`assetRoot`、`extra`、尺寸、动画、输入区、睡觉/工作状态、气泡与窗口位置；默认悬浮窗形态输出 `companion: badge; widget: position=(x, y) running=n sessions=m`。
   - pet pack 契约与上游差异见 §7 M9「硬性约束」：非 main 条目严格使用 `pet/<前缀>-animation/` 平铺动画根且不回落主素材链；`pets` 缺失/空/全跳过时主条目回退内置默认宠物、非主 pack 条目跳过并告警（不克隆 `id="main"`）。

### 4.5 延迟加载 WebView 主窗口（`src/main_window/`；历史路径，现为 `crates/bot-glance/src/main_window/`，且仅在 `dsh-webview` feature + `backends.dsh.enabled` 时可用，见 §9）

1. **普通窗口**：标准 XDG toplevel，不使用 layer-shell。不画标题栏或头部栏：关闭靠 `Ctrl+W` 或合成器（niri 本来就没有标题栏），移动与缩放同样交给合成器。
2. **双层透明与官方插件性能层**：
   - 窗口层：GTK CSS `window.dsh-main { background-color: transparent; }` + `WebView::set_background_color(&RGBA::new(0.0, 0.0, 0.0, 0.0))`。开启 `main_window.inject_transparent_css = true` 时，窗口自身保持 `opacity = 1.0`（避免把页面文字、图标与控件一起压淡），由透明外壳样式表结合 `main_window.opacity` 控制背景有效不透明度并在热重载时同步更新样式表与外壳标记脚本；关闭 `inject_transparent_css` 时才回退到窗口整体 `opacity`。
   - 页面层与官方插件优化：用户样式表（`UserContentManager::add_style_sheet`，`UserStyleLevel::User`）使 `html, body` 透明；应用框架（主画布）用主题 `--dsw-alias-bg-base` 以单层 `color-mix` 按 `main_window.opacity` 计算半透明底色，侧栏列（`_sidebarCol`）再叠一层 `--dsw-specific-sidebar-fill`；侧栏层按“净不透明度比主画布高 8%（亮）/ 14%（暗）”由 `1 - (1 - base) * (1 - layer)` 反解，默认 0.90 对应主画布 86%/56%、侧栏层 59%/32%，合成后侧栏约 94%/70%，保持侧栏与主会话的层级对比且两侧都透出毛玻璃（避免 `:has()` 与侧栏直接照抄 alpha 叠加成实心），同时通过启动脚本暴露 `window.__botGlanceShell` 与隐藏窗口暂停钩子 `window.__botGlanceSetPaused(paused)`（主窗口隐藏时挂起页面 CSS 动画/过渡，降低 `WebKitWebProcess` 后台 CPU）。在 DSH 0.3+ 中，内置 `bot-glance-dsh-plugin` 客户端仅在 `window.__botGlanceShell` 存在时启用 `ctx.theme.overrideTokens('bot-glance:shell', ...)` 与外壳样式层：把宿主官方全屏设置页（`[data-shortcut-modal="settings"][class$="_panel"]`）改为铺满窗口并复用主画布半透明底色与 Wayland 毛玻璃模糊，小尺寸确认弹窗与菜单保持紧凑纯色弹层；DS Bot 的界面与设置适配由软件包附带的另一个插件 `bot-glance-dsbot-plugin` 负责（见 §4.6 第 7 项），核心样式与主插件不写 `.bt-` 选择器；同时把配色覆盖表预计算为静态 hex/rgba（消除 100+ 运行期 `color-mix()` 计算），避免普通浏览器访问 `dsh web` 受影响。
   - 兼容与菜单定位修正（始终注入，不随 `main_window.inject_transparent_css` 关闭）：
     - 透明底色的令牌回退链末端是设置插件注入的 `--base00`（画布，主画布与全屏设置面板）与 `--base01`（侧栏），再末端才是写死的主题色；这样 U1 主题切换后透明层随配色走，插件未注入时首帧用写死色降级。
     - WebKitGTK 2.50.3 对 DSH 菜单的两处绘制缺陷——0×0 的 `position: fixed` 锚点（`[style*="anchor-name"][style*="width: 0px"][style*="height: 0px"]`）上的 `position-anchor` 浮层扩成 1px 并 `pointer-events: none`；`[role="menu"] [class$="_itemLabel"]` 改为 `overflow: visible` + `text-overflow: clip`。
     - 菜单定位脚本（`WEBKIT_MENU_SCRIPT`，文档开始加载时注入，并在节点移除时清理 `ResizeObserver`）：接管 `position: fixed` 的 `[data-menu-material]` 浮层中声明了 `data-anchor-side`（`top`/`bottom`）或由 `position-area` 定位的菜单（DSH 0.4 的模型选择浮层 `[data-model-menu]` 属于后者）：关掉内核的 `position-area`、`position-try-fallbacks` 与纵向自对齐，按上下可用空间用 `anchor()` 显式写 inset（`position-area` 菜单横向保留原来的对齐边，并按自身 margin 计间距）；触发器的 `anchor-name` 写在样式表里而不是内联样式时，按计算值查找锚点。脚本同时在文档开始时包装 `Element.prototype.setAttribute`，忽略 `aria-activedescendant` 写入，绕开 WebKitGTK 2.50.3 的 AT-SPI `ActiveDescendantChanged` 空指针崩溃（模型菜单搜索框随悬停/键盘高亮改写该属性；高亮与键盘导航走 React 状态，不依赖 DOM 属性）。同时在初始化与 DOM 变化时为宿主官方全屏设置页容器（只认以 `_panel` 结尾的 `[data-shortcut-modal="settings"]`）同步 `data-bot-glance-fullpanel` 属性；DS Bot 的设置意图对话框由 `bot-glance-dsbot-plugin` 单独维护全屏属性，不在此列。
   - 字体：WebKit 的 WebProcess 运行在 bwrap 沙箱里，看不到用户 `fontconfig` 的通用族别名（`sans-serif`/`serif`/`monospace` 会全部落到同一个等宽兜底字体，字形像等宽且基线偏高）。UI 进程在创建 WebView 后用 Pango 按系统 fontconfig 把这三个通用族解析成真实字体族名，再写入 `WebSettings` 的 default / sans-serif / serif / monospace 字体族，使主窗口字体与浏览器一致。隔离 `XDG_CONFIG_HOME` 调试主窗口时，要同时让该目录下能读到用户的 `fontconfig/fonts.conf`（软链即可），否则 UI 进程也解析不到别名。
   - 毛玻璃由 `src/blur.rs` 统一施加，受配置项 `main_window.blur` 控制。
   - 原生页（状态/错误、欢迎向导、连接页）整页铺一层与 WebView 页面外壳同强度的遮罩：亮色主题 `alpha(#ffffff, 0.86)`、暗色主题 `alpha(#151517, 0.50)`；状态/错误页不套卡片，遮罩本身就是带色背景，转圈/标题/说明/重试按钮垂直水平居中直接叠在其上（文字亮色 `#1f2329`、暗色 `#ececf1`）。欢迎向导与独立连接页的半透明卡片叠在遮罩上（亮色白底 88%、深色文字 `#1f2329`；暗色 `#1c1c24` 底 82%、`#ececf1` 文字），顶部提示条亮色白底 92%、暗色 `#1c1c24` 86%。WebView 页不套这层遮罩——页面自己的注入 CSS 已画了 86%/50% 的外壳底色，套两份会叠成双层白底。样式表里的 `prefers-color-scheme` 媒体查询按 §2 第 9 条绑到系统偏好上。DSH 页面默认也跟随系统：它读取 WebKit 报给页面的 `prefers-color-scheme`。
   - 首帧规则（见 §2 第 5 条）：主窗口是一个四页的 `GtkStack`（原生状态页 / Web 页 / 欢迎向导页 / 连接页；后两页见 §4.8）。WebView 挂进窗口后可见页仍是状态页；页面发出 `load_changed(Finished)`、连接桥处于已连接、而且状态页在这之后又画过一帧，才切到 Web 页。窗口关着时没有帧：加载完成的页面等重开后，状态页画完第一帧才露面。帧只认窗口可见期间画出来的——窗口关着时帧时钟可能照样走完一轮，但 GDK 不渲染。页面成为可见页之后再画两帧才算真的露面（切过去的那一帧页面进程多半还没交出第一帧）：露面过的页面重新打开窗口时原样恢复，没露面过的先收回状态页。`load_failed` 之后 WebKit 照样会发 Finished，所以加载失败只认 `load_failed`、页面进程意外退出，以及加载完成时页面仍停在空白页（§4.5 第 6 条），不认 Finished。
3. **鉴权与会话直达**：
   - WebView 使用独占的 `WebContext`（也就是独占一个进程池）与临时的 `NetworkSession`：默认 `WebContext` 的进程池活到进程结束，网络进程不会退出；独占的池随 WebView 一起销毁，页面进程与网络进程才都会退出。WebKit 不往磁盘落任何数据。
   - WebView 创建后，把 §4.1 保存的会话 cookie 注入其 cookie 管理器（`CookieManager::add_cookie`），再导航到启动行里的基址（`auth::dsh_base`：启动行的地址优先于配置，与连接桥是同一条规则）。不依赖当前进程的 launch token，因此 DSH 重启后重新创建的 WebView 仍处于登录态。
   - 打开特定会话（`--open-session <SESSION_ID>`）：先记下待打开的会话，等页面加载完成后直达一次，绝不重复。DSH WebUI 没有会话级 URL 路由（服务端只渲染根路径这一份 SPA）；DSH 0.3.0 起 bot-glance 插件通过可选注入 `uiWorkspace` 把 `window.__botGlanceOpenSession(id) => ctx.uiWorkspace.openSession(id)` 暴露到页面（旧版 DSH 没有该服务时不暴露，插件卸载时清理）。直达脚本优先调用它做 SPA 切换，不整页刷新；插件尚未就绪或旧版 DSH 才回退到写入 `localStorage['dsh.sessions.current']`（`{ sessionId }`）再 `location.reload()` 的旧路径（只影响接下来的一次加载）。
4. **关闭隐藏与 10 分钟空闲销毁（核心轻量化机制）**：
   - 拦截主窗口 `close-request`：隐藏窗口（`set_visible(false)`）并返回 `Propagation::Stop`，不退出整个应用。
   - 若配置 `main_window.idle_destroy_enabled = true`（默认开启）：只在窗口里确实留着 WebView 时启动一次性定时器 `main_window.idle_destroy_secs`（默认 `600` 秒）。
   - 在定时器到期前若用户重新打开主窗口：立即取消定时器，秒开恢复原画面。
   - 若完整空闲满 10 分钟未再次打开：先把窗口焦点从 WebView 上移开，再把它从容器中撤下并释放最后一个引用，可见页回到状态页（释放 WebKitWebProcess / WebKitNetworkProcess），记录日志 `Main WebView destroyed after idle timeout`。下次打开主窗口时重新懒加载创建。移开焦点这一步不能省：窗口用强引用记着焦点控件，焦点控件被撤下时 GTK 还要等下一帧画完才把焦点挪走，而窗口关着的时候没有下一帧。状态页上写什么仍由连接桥最近的状态决定：桥已失败时还是错误页，「立即重试」留着（桥正等着它才会从头再来）；桥在重连时重试计数也照原样留在状态页上。
5. **内置快捷键与页面搜索**：`Ctrl+=` / `Ctrl+-` / `Ctrl+0` 缩放、`F5` / `Ctrl+R` 刷新、`Ctrl+F` 页内搜索栏（`Enter` 下一个、`Shift+Enter` 上一个、`Esc` 关闭并清理高亮）、`Ctrl+W` 隐藏主窗口。
6. **重试与错误页**：主窗口只接收连接桥的状态（`BridgeEvent::Status`），显示什么由它决定。
   - `Connecting { attempt }`：状态页在前面时显示「正在连接 dsh web…」（attempt 为 0）或「正在连接 dsh web · 第 k/5 次重试」；页面此刻露着时只在顶部盖一条细提示，绝不换页。此间绝不显示错误：错误页刚被桥的失败顶上来、用户点了「立即重试」，状态页就得换回连接中，错误文字和按钮不能留在屏幕上。
   - `Failed(reason)`：5 次重试都失败后才换成错误页「无法连接 dsh web」，说明原因并给出「立即重试」；此刻确实没连上，之后页面加载完也不能把这张错误页顶掉。
   - 页面自身起不来（会话 cookie 不可用、`load_failed`、页面进程意外退出）：撤下它，换成错误页「无法打开 DSH 页面」，同样给出「立即重试」，窗口开着时键盘焦点落在按钮上。加载失败之后 WebKit 紧接着还会报「加载完成」，那一次不算数（失败先记在页面上），等着的待打开会话也不丢。浏览器封锁的端口（9、21、6000…）连 `load_failed` 都不发：导航被悄悄拦下，页面停在空白页，却照样报「加载完成」。所以加载完成时还要看页面是否仍在空白页（`WebView::uri()` 为空或是 `about:blank`），是就同样按起不来处理。新页面挂上来时状态页回到连接中，上一次的错误不留着。
   - 等 WebKit 的操作都有 5 秒上限（往 cookie 存储写入、在页面里执行脚本）：网络进程或页面进程不回答，调用方不能连同它攥着的 WebView 一起挂住。
   - 「立即重试」发出 `Retry` 命令，连接桥从头再来；桥此刻显示已连接时也一样，等于重连（页面起不来时桥多半还连着）。
   - `Connected`：窗口可见且还没有 WebView 时挂载 WebView；页面还在加载时把错误页换成连接中，等它加载完自己露面；加载过的页面原样保留，还没露面的在状态页画完一帧、页面再画两帧后露面。独立连接页上连上后走同一条露面流程；欢迎向导页不自动跳走，等用户点完成。
   - `NeedsSetup(reason)`：未完成向导时留在向导页并更新其中的连接面板；已完成向导的用户直接进入独立连接页，不切错误页、不等待 5 次重试。
   - 主窗口可能晚于连接桥的事件才创建，创建后要把最近的状态补送一次。页面加载的回调只对当时挂着的那个 WebView 生效，来自已撤下页面的过期回调一律忽略。
7. **窗口是否被带到面前由合成器决定**：应用只调用 `window.present()`。实测 niri 不会因为 `present()` 就一定聚焦窗口（推测与用户近期是否有输入有关），窗口可能被放在工作区里当前视图之外的一列；此时合成器不发帧回调，GTK 也不出帧。这是合成器的行为，不通过 niri IPC 硬抢焦点。

### 4.6 DSH 设置插件（`plugins/bot-glance-dsh-plugin/`，M7a；历史全量配置面板，现仅保留 7 个外观字段 + `launch-url` 同步，见 §9）

落实 §2 规则 7：需要改 `bot-glance` 设置的图形界面做成 DSH 插件，装进 DSH 后在 WebUI 设置页出现「桌面伴侣」页。插件放到仓库根目录 `plugins/bot-glance-dsh-plugin/`，**纯 JavaScript、无构建步骤、无第三方依赖**：宿主入口 `lib/index.js` 是 ESM，浏览器入口 `lib/client.js` 是 `window.__ModuleLoader__.load` 经典脚本，另带一个同包分块 `lib/client.dsbot.js`（只做 DS Bot 适配，见本条第 4 项；格式与 DSH 版本差异见 `.agents/workfile/scout/dsh-plugin-api.md`，不进仓库）。宿主与设置页共用的多语言文案单源在 `lib/i18n.js` 与 `lib/i18n/{zh-CN,en}.json`（§4.9）；浏览器端不内嵌字典，经 `GET /api/bot-glance/i18n` 取得当前语言的完整消息表。

1. **通信与鉴权**：
   - 宿主插件 `inject: ['connection']`，`apply(ctx)` 共注册 5 个 effect：四条 `ctx.connection.fetch.register` 精确路由——`/api/bot-glance/config`（`methods: ['GET', 'POST']`、`requestBody: 'buffered'`，effect label `'bot-glance: config route'`）、同形状的 `/api/bot-glance/pet-assets`（`GET` 查进度/就绪，`POST` 启动后台下载，方法不匹配 405）、`/api/bot-glance/i18n`（仅 `GET`，非 GET 405 且响应头 `allow: GET`，见下）与 `/api/bot-glance/ds-bot/bots`（仅 `GET`，非 GET 405 且响应头 `allow: GET`；读取配置里的端点/token 后调用 DS Bot API `GET /v1/bots`，成功返回 `{ ok: true, bots: [{ id, name, role, busy, isMain }] }`，失败返回 `{ ok: false, code, error }`（`error` 按请求 locale 本地化；`code` 为 `endpoint_missing`/`endpoint_invalid`/`token_missing`/`http_status`/`network`/`invalid_response`/`fetch_unavailable`，不把 token 交给浏览器））——以及 `webserver/entry-url` 监听（见本条第 7 项）。
   - 浏览器用同源相对地址访问：`new URL('api/bot-glance/config', document.baseURI)`、`new URL('api/bot-glance/pet-assets', document.baseURI)`、`new URL('api/bot-glance/i18n', document.baseURI)` 与 `new URL('api/bot-glance/ds-bot/bots', document.baseURI)`，兼容反代挂在子路径下；
   - 响应都是 JSON：`GET /config` → `{ ok: true, path, config, schema, pets, hiddenPets, managedAssets, dsBot }`（`config` 为补齐默认值后的有效配置对象，含 `config.ui = { language: "zh-CN" | "en" | "auto" }`；`path` 为 `config.toml` 绝对路径；`pets` 为只读发现的桌面可见桌宠列表 `[{ id, name, display, source }]`，`hiddenPets` 为被 `display=web/none` 过滤掉的同形条目，`managedAssets` 表示用的是 bot-glance 下载管理的素材目录；素材缺失或读取失败时为空数组/`false`，不阻塞设置页；`schema` 为不含展示文案的字段元数据：每项含 `key`、`section`、`kind`、`labelKey` 与布尔 `hot`，按需带 `noteKey`、`placeholderKey`、`optionKeys`、`min`、`max`、`options`、`readOnly`，元数据 key 统一为 `schema.<section>.<name>.label|note|placeholder|option.<norm>`，其中 `norm` 为原始值小写并把非字母数字转 `_`（如 `zh-CN` → `zh_cn`；`ui.language` 的选项 key 为 `schema.ui.language.option.zh_cn`/`.en`/`.auto`，`widget.layer`/`pet.layer` 为 `schema.widget.layer.option.top` 等））；`POST /config` 请求体 `{ config: { ...完整配置对象 } }` → 成功 `{ ok: true, config }`（返回规范化后的值，含保存后的 `ui.language`），校验失败 `{ ok: false, errors: [{ field, message }] }`（HTTP 200，业务失败在体内）；非法 JSON 400，方法不匹配 405；所有校验与 400/405/500 错误消息按请求 locale 本地化（§4.9）。
   - 新增 `GET /api/bot-glance/i18n`：仅 GET；200 返回 `{ ok: true, locale, messages }`（`locale` 为 `"zh-CN"` 或 `"en"`，`messages` 为该语言完整扁平字典，覆盖宿主错误、校验、`toml.*`、`schema.*`、`ui.*`、`advanced.*` 全部 key）；非 GET 返回 405 `{ ok: false, errors: [{ field: '', message }] }` 并带响应头 `allow: GET`。请求语言按 §4.9 的顺序解析（读取原始配置的 `ui.language`，缺失/解析失败/非法值按 `zh-CN`）。
   - `GET /pet-assets` 返回 `{ ok: true, status, done, total, error, directory, ready }`，`error` 由内部结构化的 `LocalizedError` 按请求 locale 渲染（`snapshot(locale)`）；`POST /pet-assets` 启动后台下载（已在下载时返回进行中），素材源固定为 npm `dsh-pet@0.4.14` 经 jsDelivr 的文件列表与 CDN，只取 `/assets/` 目录，下载到 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets` 的临时目录、校验 `config.jsonc` 与待机动画后再原子 rename；失败保留旧素材并清理临时目录；路径只接受不含 `..` 的相对资产路径。
   - 配置路径规则与 §5 相同：非空绝对 `XDG_CONFIG_HOME` 或 `HOME/.config`，加 `/bot-glance/config.toml`；文件不存在时返回默认配置，不主动创建。
   - 宿主插件还监听 DSH 0.3.0 的 `webserver/entry-url` 事件，自动同步登录凭据：等同一轮事件的其他监听器把入口都追加完后，挑选与基址同源同路径、查询参数只有恰好一个非空 base64url `token` 的入口，按与 Rust `parse_launch_url` 相同的规则校验（无 userinfo/fragment），把 URL 原子写入 `${XDG_CONFIG_HOME:-~/.config}/bot-glance/launch-url`（同目录临时文件 `0600` + rename）。挑不出合法入口或配置目录不可解析时不写盘；日志只记错误码，不记 URL 或 token。0.2.2-rc.3 没有 `webserver/entry-url` 事件，该功能静默不生效，用户仍可手工写启动行。
2. **校验（宿主与 Rust 两侧都做）**：宿主在写盘前校验整个对象，不合法不写；Rust 在 `Config::load` 与热重载时再校验一次（越界返回错误，不默默接受）。字段、范围与热生效与否：
   - `dsh.url`（字符串，http/https、无 userinfo/fragment）、`dsh.home`（非空字符串；设置页侧拒绝纯空白）：**重启生效**。
   - `dsh.retry_max_attempts` / `dsh.retry_step_secs`：只读，固定 5 与 5。
   - `main_window.width`（320..=7680）、`height`（240..=4320）、`blur`、`inject_transparent_css`、`open_on_startup`、`idle_destroy_enabled`、`idle_destroy_secs`（1..=86400）：**重启生效**。
   - `main_window.opacity`（0.0..=1.0）、`main_window.blur_radius`（0..=128）：**立即生效**（`inject_transparent_css = true` 时保持窗口整体不透明度 `1.0`，热更新透明外壳样式表与外壳标记脚本中的背景不透明度；否则改窗口透明度并重装样式）。
   - `widget.layer`（`"top"` 或 `"overlay"`）：**重启生效**；旧配置里遗留的 `widget.enabled` 键已废弃并被忽略。
   - `widget.size`（8..=256）、`widget.opacity`（0.0..=1.0）、`widget.long_press_ms`（50..=2000）、`widget.icon_path`（字符串，可空，`~` 原样存储、加载时展开）、`widget.done_toast_secs`（0..=60）、`widget.pos_x` / `widget.pos_y`（-1..=32768）：**立即生效**（`Widget::apply_config`：重装样式、重设窗口尺寸与位置并钳制、重建图标、更新长按延迟与 toast 时长）。
   - `pet.enabled`（bool，桌面伴侣总开关：`false` 关闭整个桌面伴侣，`true` 时有可用桌宠素材显示桌宠、否则显示默认悬浮窗）、`pet.selected`（字符串，可空；为空显示全部 `display ∈ {desktop, both}` 的已配置桌宠；非空时必须是合法 pet id——非空、UTF-16 长度 ≤64、不含 `/ \ :` 与 `\x00..\x1f`、不是 `.`/`..`——只显示该 id 的桌宠；找不到该 id 时记警告并退回显示全部）、`pet.assets_dir`（字符串，可空；非空时必须绝对路径 `/` 或以 `~` / `~/` 开头，禁止相对路径，否则 `OutOfRange`；`~` 原样存储、加载时展开；非空但目录无效时直接失败并退回徽章，不继续自动搜索；留空时先查 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`，再回退 profile 素材；管理目录素材不叠加 dsh-pet 用户主配置）、`pet.layer`（`"overlay"` 或 `"top"`）：**重启生效**（M9.1/M9.2）。可选的 `[pet.positions.<id>] x/y`：键 `<id>` 必须是合法 pet id，`x/y` 为 body 左上角相对主输出的逻辑像素，范围 `-32768..=32768`，越界或非法 id 返回 `OutOfRange`；由拖拽落定/抛掷落定与「回到初始位置」写回或移除，保留未知子键与其它表，写盘走同目录 `0600` 临时文件 + rename；手动编辑后在下次启动或菜单「重载配置」生效（M9.3）。
   - `pet.default_cwd`（字符串，可空；非空时必须绝对路径 `/` 或以 `~` / `~/` 开头，禁止相对路径，规则同 `pet.assets_dir`；`~` 加载时展开）：**重启生效**。桌宠新会话的默认工作目录；快捷输入未附带文件时作为 `session/create` 的 `cwd`。
   - `pet.auto_new_session_secs`（int，`1..=86400`，默认 `3600`）：**重启生效**。绑定会话完成后超过该秒数再次输入则新建会话，否则以 `session/prompt` 插话到同一会话。
   - `pet.ds_bot_enabled`（bool，默认 `false`）、`pet.ds_bot_id`（字符串）、`pet.ds_bot_endpoint`（字符串，可空；非空时必须本机 http）、`pet.ds_bot_token`（字符串）：**立即生效**（配置热重载后主线程重新解析快捷输入路由并经 `BridgeCommand::UpdateRouting` 发给连接桥；DS-Bot 路由变化时清空旧的绑定会话）。启用且指定 bot 时，快捷输入改走 `POST /v1/bots/{id}/messages`，上下文全部交给插件管理；端点发现顺序为显式配置 → `DS_BOT_API_ENDPOINT` → 候选 DSH home（`dsh.home`、`DSH_HOME`、`~/.local/share/dsh`、`~/.dsh`、`~/.ds-bot`）的 `bot/api-endpoint.json`，token 取显式配置 → `DS_BOT_API_TOKEN` 环境变量。绑定开启但端点缺失/非法或 token 缺失时，快捷输入返回对应的本地化错误（`mw.dsbot.endpoint_missing` / `endpoint_invalid` / `token_missing`），**不静默回退到原生会话**。设置页只在当前 profile 装了 `ds-bot` 时显示绑定开关与 bot 下拉（`GET /config` 的 `dsBot.installed`，由服务端经 `ctx.get('pluginManager').listBundles({ names: ['ds-bot'] })` 判定，服务缺失或读取失败按未安装并记 warn 日志）：下拉选项来自 `GET /api/bot-glance/ds-bot/bots`，含“不绑定（原生会话）”项与当前值兜底项，选中即保存 bot id；旁边有刷新按钮，列表加载失败时在绑定项下方显示服务端本地化错误；`pet.ds_bot_endpoint` / `pet.ds_bot_token` 仍在装了 DS Bot 时的高级设置里可见。DS Bot API 服务默认关闭，需要先在 DS Bot 设置 → 连接 → API 启用并创建访问令牌。
   - `theme.palette`（枚举，`dsh`/`onedark`/`nord`/`solarized-dark`/`solarized-light`/`gruvbox-dark`/`gruvbox-light`/`github`/`default-dark`/`default-light`/`custom`，默认 `dsh`，即沿用 DSH 原配色）、`theme.variant`（枚举，`base24`/`base16`，默认 `base24`）、`theme.custom_colors`（字符串，可空；非空时必须是 16 或 24 个非空 CSS 颜色组成的 JSON 数组串，仅 `palette = "custom"` 时启用）：**即时生效**（DSH WebUI；装了 `ds-bot` 时 DS Bot 界面同步跟随，见本条第 4 项「DS Bot 主题接管」）。插件侧非法值报 `validation.theme_palette` / `validation.theme_variant` / `validation.theme_colors_invalid`；Rust 侧 `Config::validate` 拒绝非法值（`OutOfRange`，`field = "theme.*"`，仅日志诊断）。
   - `ui.language`（字符串，`"zh-CN"`、`"en"` 或 `"auto"`，默认 `"zh-CN"`；无配置或旧配置缺 `[ui]`/缺键时同样按 `"zh-CN"`）：**重启生效**（设置页保存后设置页自身即时刷新，§4.9）。插件侧非法值报 `validation.ui_language`（按请求 locale 逐字段显示）；Rust 侧 `Config::validate` 拒绝非法值（`OutOfRange`，`field = "ui.language"`，仅日志诊断）。
   - 用户可见的配置校验文案唯一单源在插件 `schema.js` 的 `validation.*`（按请求 locale 本地化）；Rust `ConfigError` 只进日志、保持英文诊断（§4.9）。
   - 未知键/未知表保留（值级；注释与排版不保留，与 `save_widget_position` 同）。写入走同目录临时文件（`wx`，0600）再 rename 覆盖。
3. **Rust 侧热重载**：
   - 启动后监视配置**目录**（`gio::FileMonitor`，200ms 内合并事件后重读；监视目录而不是文件，原子替换是 rename）：`config.toml` 变了就 `Config::load()`。读/解析/校验失败只记 `log::error!`、保留当前配置，不崩溃、不退回默认值。
   - 成功后替换内存里的 `Rc<Config>`，调 `MainWindow::apply_config(&config.main_window)`（已创建时）、`Widget::apply_config(&config.widget)`（桌宠形态同步 `done_toast_secs` 与 `long_press_ms`）。`dsh.*`、`widget.layer`、`main_window` 其余字段不重启连接桥或窗口，文档标「重启后生效」。
   - `save_widget_position` 同样改原子写；自己写位置触发的重载值相同，是无操作。
4. **浏览器设置页**：客户端 `window.__ModuleLoader__.load({ id: 'bot-glance-dsh-plugin', deps: ['./client.dsbot.js'], factory })`——模块 id 必须与包名一致，否则启动清单里的入口（`__DSH_BOOT__.entries` 按包名索引）永远不会应用这个模块（实测 0.2.2-rc.3）；`settings.section` 的 id 用 `'bot-glance'`。`factory(require)` 返回 `{ name, inject: ['slots', 'theme'], apply(ctx) }`，在 `apply` 里 `ctx.slots.inject('settings.section', function* () { yield ctx.slots.register({ name: 'settings.section', id: 'bot-glance', order: 40, label: navLabel, inject: () => ({}) }, SettingsSection) })`（`label` thunk 在字典未到达时兜底品牌名 `'bot-glance'`，到达后返回 `t('ui.nav.label')`；DSH 设置壳若缓存标签则在下次重渲染/导航生效）；`apply` 另外可选注入 `uiWorkspace`（`ctx.inject(['uiWorkspace'], scope => scope.effect(...))`，旧版 DSH 没有该服务时不触发），把 `window.__botGlanceOpenSession(id) => scope.uiWorkspace.openSession(id)` 暴露到页面并在插件卸载时清理（见 §4.5 第 3 项）。React 只从 `require('react')` 取 `createElement` 与 hooks（兼容本机 18.3.1 与上游 19），不打包 React；下拉框用的 `Menu` 与箭头图标取自 DSH 自带的 `@deepseek-ai/dsh-client-ui-primitives`（声明为 peerDependency，不自行打包）；样式用 `<style data-plugin-css="bot-glance">` 注入，**视觉对齐 DSH 自身设置页**：沿用 `--dsw-alias-settings-card-fill` / `--dsw-alias-settings-card-stroke` / `--dsw-radius-xl` / `--dsw-alias-brand-primary` 等主题 token、0.5px 细描边与大圆角卡片、13px 行标签与 12px 说明文字，不引入 DSH 之外的 CSS/组件库。设置页与宿主共用一份字典：`apply` 在浏览器环境下预取 `GET /api/bot-glance/i18n`（带 `X-Bot-Glance-Locale`），挂载时先取字典再 `load()` 拉 `/config`，字典未就绪只渲染无文字骨架与品牌名；首次 `/i18n` 失败进入 `i18n_error` 中性壳（仅品牌名 `bot-glance`、可选 HTTP 状态码 token 与无文字 SVG 重试图标，重试成功后重新加载，绝不显示 `ui.*` 原始 key）。字段标签、说明、占位符与枚举选项由字典 key 渲染（`entry.labelKey`、`entry.noteKey`、`entry.placeholderKey`、`entry.optionKeys[option]`），客户端不硬编码展示文案。所有设置字段统一为左侧文字（标签/生效标记/key/说明/错误）、右侧控件（开关、数字/文本输入框、DSH 自带的胶囊下拉）的两列布局；滑杆行保持左侧标题、右侧当前值在上且全宽滑轨在下；520px 以下回到上下堆叠。
   - **主页面只保留关键设置，顺序固定**：①「界面样式」分组：背景模糊开关 + 模糊程度滑杆（带实时磨砂预览图与快捷档位），其后是配色卡片——预设色卡网格（DSH 默认 + 内置方案 + 自定义，`role="radiogroup"`，每张卡片带 `data-glance-scheme`，是带 `tabindex` 的 `role="radio"` 容器，Enter / 空格选中）与色彩深度徽标（`data-glance-depth`，只在选中的卡片上、名字右侧出现：显示 `BASE24` / `BASE16` 与随深度增减层数的叠片图标，点一下在两种深度间切换，默认 Base24；方案本身只有 16 色——16 色预设或只填了 16 个色的自定义配色——时徽标变为只读的「16 色」，因为两种深度取色结果相同），选「自定义」时展开色块编辑器（`data-glance-theme-custom`，按「背景与文字」「强调色」两组列出槽位，Base16 只列 16 档；切入自定义时自动带上切换前配色的副本）；配色草稿一变即经 `applyTheme` 预览，离开设置页时还原为最近一次读到或保存成功的配色；② 桌面伴侣总开关（显示桌面伴侣）+ 桌宠选择卡片（来自 `GET` 的 `pets` 列表，可选择“全部桌宠”或某一只；没有可用桌宠时显示原因并通过 `/api/bot-glance/pet-assets` 的「下载桌宠素材」按钮下载，显示 `done/total` 进度，成功后重新拉取配置与列表；下方是「桌面伴侣详细设置」入口，点击展开并定位到高级设置里合并后的桌面伴侣分组）+ dsh-pet 署名；③ 轻量模式开关（主窗口关闭后销毁 WebView）+ 触发时间对数滑杆（带等待流程示意与常用分钟/小时快捷档位）。所有滑杆均有当前值读数、刻度与无障碍 `aria-label`/`aria-valuetext`。
   - **所有细节字段收在页面底部的「高级设置」折叠面板**（默认收起，按钮带 `aria-expanded`，按主窗口 / 桌面伴侣 / DSH 连接 / 界面四组）：主窗口尺寸/不透明度/透明页面样式/启动打开，桌面伴侣（悬浮窗与桌宠共用）层级/大小/不透明度/长按阈值/位置/自定义图标/完成提醒时长/素材目录，以及只在装了 DS-Bot 时出现的 `pet.ds_bot_endpoint` / `pet.ds_bot_token`（DS-Bot API 服务默认关闭，需在 DS Bot 设置 → 连接 → API 启用并创建访问令牌），DSH 连接地址/目录与只读重试字段，界面语言 `ui.language`（枚举选项字典 key `schema.ui.language.option.zh_cn`/`en`/`auto`；未装 DS-Bot 时主页面关键设置之外共 18 个细节字段）。每项保留「立即生效/重启后生效/只读」标签（`ui.language` 为重启后生效）、原始配置键名、说明与逐字段校验错误；枚举字段的控件是 DSH 自带的胶囊下拉（`require('@deepseek-ai/dsh-client-ui-primitives')` 取 `Menu` 与 `IconChevronDownOutlineRegular`，与原生设置行同款：按钮 `aria-haspopup="menu"`，浮层 portal 到 `<body>`、`minWidthFromAnchor`、当前项带对勾；选中即回调并收起，只读字段不展开），不再用原生 `<select>`。设置改动即自动保存，页面上没有保存 / 重新加载按钮，也不显示配置文件路径：开关、选择与配色卡片的改动立刻提交，滑杆、色块与文本输入等用户停手（400ms / 500ms）再提交，离开设置页时把还挂在定时器上的改动立刻写掉；同一时刻只放一个保存请求在途（两个请求并发写同一个文件，后发的可能先落盘），在途期间的新改动不被服务端结果盖掉、随后补发一次；标题旁只给出「保存中 / 已保存（片刻后隐去）/ 保存失败」回执。保存成功后采用服务端返回的配置（补齐默认值并合并后的值；`dsh.url` 读出与保存时都规范化为带尾斜杠的基址，与 Rust 运行时一致；`DSH_URL`/`DSH_HOME` 环境变量覆盖不在页面显示，以重启后实际生效为准）；保存成功后若服务端确认的 `ui.language` 与**上一次确认的值**不同（页面加载或重新挂载时取自 `GET /config`，之后每次保存成功更新），强制刷新 `/i18n` 字典并即时切换页面语言（刷新失败保留旧字典），与语言无关的保存不重取字典——基线不能取提交时页面上的值，那是用户刚选的新值，服务端原样回显时两边永远相等，显式切换语言就不会刷新。校验错误逐字段显示且不写盘，加载失败显示原因并保留「重试」。
   - **配色注入与外壳性能层**：走 DSH 官方主题扩展点。`lib/client.js` 的 `inject` 含 `theme`，`applyTheme(theme)` 调 `ctx.theme.overrideTokens('bot-glance', tokens)`（每个变量给 `{ light, dark }` 一对预计算的静态 hex/rgba 值，消除运行期 `color-mix()` 开销），由核心 presenter 写成内联变量并在明暗切换时自动换成对应的那一个；仅在 `window.__botGlanceShell` 存在时额外注册 `ctx.theme.overrideTokens('bot-glance:shell', ...)` 与宿主官方全屏设置页/动画节流样式，不影响普通浏览器；DS Bot 的设置全屏与搜索阶段背景保留由 `bot-glance-dsbot-plugin` 负责。本插件不写 `body.style`；壳层协调器用 `MutationObserver` 跟踪官方设置浮层。预设取自 tinted-theming 的 base16 / base24 方案源文件（`SCHEMES`，每项标注自身明暗），16 色方案按 base24 官方回退表补足 `base10..17`（`schemeColors`）。映射在写入任何覆盖之前读一次 DSH 调色板原值（`--dsw-static-*`，`readDswPalette`），`buildThemeOverrides` 把方案的每个槽位发布成 `--base00..--base17`，再按两条规则把灰阶与彩色系列直接混合为静态 hex/rgba；暗色界面下暗色方案的 base24 模式改用亮色强调变体（`BRIGHT_SLOTS`），带 `-aNN` 后缀的色阶预计算为 `rgba(...)`。`palette = "dsh"` 或自定义配色无效时撤掉整层。`apply()` 启动即 `GET /config` 套用一次已保存的配色；设置页的配色草稿变化、卸载还原各调用一次 `applyTheme`。factory 返回对象额外挂 `SCHEMES` / `schemeColors` / `mapPalette` / `buildThemeOverrides` / `applyTheme` 作为单测可见接口，DSH 只消费 `name`/`inject`/`apply`，不受影响。原生 GTK 界面（徽章/桌宠/主窗状态页）此刻不跟随这些颜色，三端不完全同色（见 CONFIGURATION）。
   - 装了 `ds-bot` 时它的界面由同包分块 `lib/client.dsbot.js` 并入同一套配色，规则与已知限制见 §8「DS Bot 主题接管」。
5. **打包与安装**：包名 `bot-glance-dsh-plugin`；`package.json` 必须有 `dsh.bundle.patch: "./cordis.patch.yml"`、`dsh.client.platform: "web"`、`exports["./client"]`、`files` 白名单（`lib`、`cordis.patch.yml`、`package.json`）、`engines.dsh: ">=0.2.2-rc.3"`（`^0.2.2-rc.3` 会把 0.3.0 挡在外面）、`peerDependencies` 含 `@deepseek-ai/cordis: ^4.1.0`；`cordis.patch.yml` 用 `- insert: [{ id: bot-glance, name: bot-glance-dsh-plugin }]`。`files` 的 `lib` 已递归覆盖 `lib/i18n.js` 与 `lib/i18n/{zh-CN,en}.json`，无需修改 `package.json`。安装：`dsh plugin --profile <profile> add file:<仓库绝对路径>/plugins/bot-glance-dsh-plugin`，卸载 `dsh plugin --profile <profile> remove bot-glance-dsh-plugin`。M8 的打包定义（现 `modules/monorepo/packages/bot-glance.scm`）把插件目录装进 `share/bot-glance/plugin/`，`install-bot-glance-dsh-plugin` 阶段须复制 `lib/i18n.js` 与 `lib/i18n/{zh-CN,en}.json`（或递归复制整个 `lib/`，§6.2），README 写安装命令。bot-glance 每次启动（`connect_activate` 后）在后台线程执行 `onboarding::refresh_installed_glance_plugin`：仅当 DSH web profile 已安装本插件（且没有损坏 bundle）时，比较已装副本与内置副本的 `package.json`、`cordis.patch.yml`、`lib/` 递归文件集与字节内容（不依赖版本号递增）；不一致时读当前 `dsh --version`，只在 semver 满足内置插件 `engines.dsh` 的 `>=下限`（含预发布排序）时调用现有 `dsh plugin --profile web add file:<内置目录>`。不满足、无法判定或未安装时均不调用；版本不满足时保留旧副本，绝不自动授予 exact-version 豁免。更新失败只记日志，不阻塞 UI。更新成功后若主窗口已经挂着页面，就在 GTK 主循环里重挂一次 WebView（`MainWindow::reload_after_plugin_update`）：DSH 的客户端模块系统只按页面加载时的清单取插件，不向已加载的页面推送新代码，页面会一直停在旧版插件上，新的配色映射与 DS Bot 接管都不会生效。插件安装子进程的 `PATH` 由 `prepend_dsh_directory` 组织：`dsh` 自己的目录在前，然后是系统与 Guix 层（`/run/current-system/profile/bin`、`/run/current-system/sw/bin`、`~/.guix-home/profile/bin`、`~/.guix-profile/bin`），最后才是继承的 `PATH` 并剔除 `.local/bin`——那里放的是 DSH Desktop 生成的私有 `pnpm` 包装脚本，它指的那份 `pnpm` 与 profile 用的不是同一个 store，带上它会让安装以 `ERR_PNPM_UNEXPECTED_STORE` 失败。
6. **验收**：
   - 在隔离 DSH profile 装插件并启动 `dsh web`：带会话 cookie 的 `GET /api/bot-glance/config` 返回 200 配置 JSON；不带 cookie 或带恶意 Origin 的请求返回 401/403（本机 0.2.2 上也必须如此）。
   - 设置页能读到全部字段并按关键设置顺序渲染；改 `widget.size` 后自动保存，运行中的 bot-glance 立刻改成新尺寸，`config.toml` 同步更新且手写其它键保留；改 `main_window.open_on_startup` 只写文件、下次启动生效；非法值（如 `size = 1`、`opacity = 2`）在页面里被拦下且 `config.toml` 未变；桌宠选择卡片来自 `GET` 的 `pets`，选择后提交 `pet.selected`；高级折叠默认收起并包含全部非关键字段。
   - 多语言：`GET /api/bot-glance/i18n` 返回当前语言的 `{ ok, locale, messages }`；`zh-CN`/`en` 字典的宿主机错误、校验与设置页文案按请求 locale 渲染，`auto` 按请求头或宿主环境解析；保存 `ui.language` 后设置页即时刷新，Rust 原生界面下次启动生效。
   - 插件纯逻辑（TOML 读写、校验、路径解析、dsh-pet 桌宠发现、多语言字典与 locale 矩阵）有 Node 测试（`node --test plugins/bot-glance-dsh-plugin/test`，含 `test/i18n.test.mjs`、覆盖 DS Bot 主题接管与设置壳样式同步的 `test/dsbot.test.mjs`、覆盖 bot 列表发现与路由的 `test/ds-bot-api.test.mjs`）；`just code-verify` 通过（含 `scripts/check-i18n.mjs`，§4.9）。

7. **DS Bot 界面适配插件（`plugins/bot-glance-dsbot-plugin/`）**：作为软件包附带的第二个 DSH 插件，专门承接 DS Bot 自己的界面与宿主行为差异，宿主核心与 `bot-glance-dsh-plugin` 不再写 `.bt-` 选择器。发布布局：Guix 包与 `packaging/stage.sh` 把它装到 `share/bot-glance/dsbot-plugin/`；profile 用 `dsh plugin --profile web add file:<仓库绝对路径>/plugins/bot-glance-dsbot-plugin` 安装并加入 `dsh.profile.bundles`（`package.json` 的 `dsh.bundle.patch` / `dsh.client.platform` 与主插件同契约）。客户端入口 `lib/client.js` 以包名 `bot-glance-dsbot-plugin` 注册，`apply(ctx)` 仅在 `window.__botGlanceShell` 存在时运行并在 `ctx.effect` 里释放观察器：
   - DS Bot 页面主画布沿用宿主框架的 `--dsw-alias-bg-base`（DS Bot 通过 `ctx.theme.overrideTokens('ds-bot', ...)` 写成自己的主题背景色），与 DSH 原生主界面同一层级；左侧栏 `.bt-leftcol` 在透明页面样式开启且 `window.__botGlanceShell.transparent === true` 时改用主题侧栏色（`--bt-leftcol-fill` / `--bt-sidebar`）的半透明层：第二层 alpha 与宿主 `webview.rs` 同式（亮/暗分别比主画布高 8% / 14%，默认 0.90 对应 59% / 32%），叠在框架主画布底色上，侧栏与主会话之间保持可见的对比度（合成后约 94% vs 86% 亮、70% vs 56% 暗）；根节点以 `data-bot-glance-dsbot-skin="1"` 标记，监听根 style 随 `window.__botGlanceShell.opacity` 重算，透明样式关闭或卸载时撤销并恢复 DS Bot 自带实心侧栏。
   - DS Bot 0.4.16 起的「设置意图」对话框（`.bt-intent`，带 `data-shortcut-modal="settings"`）在搜索阶段保持原样：不隐藏底层页面、不改遮罩与搜索条样式，窗口原有内容仍可见。
   - 点「全部设置」展开 `.bt-intent-sheet.bt-settings` 后进入全屏：只保留 `.bt-ui-dialog-mask` 所在的 body 顶层分支并隐藏其余页面；把 `.bt-liquid.bt-intent-pane` / `.bt-liquid-in` / sheet 强制铺满视口（`100vw × 100vh`，清掉 LiquidSurface 的居中偏移与圆角），透明页面样式开启时以 `main_window.opacity` 换算的主画布半透明底色（`--dsw-alias-bg-base`，亮/暗分别 clamp）覆盖，关闭后立即撤销属性。
   - 不能依赖 `data-shortcut-modal="settings"` 区分搜索与完整设置：两者都带它，搜索对话框类名是 `.bt-intent`、完整 sheet 是 `.bt-intent-sheet.bt-settings`，适配以 sheet 出现在 DOM 中为准。
   - 启动时的 `refresh_installed_glance_plugin` 在已装第二个插件时也按同一套字节比较与 `dsh plugin add file:<包内目录>` 刷新它（任一插件更新都会触发主窗重挂页面）；未安装时不自动补装。
   - Node 测试在 `plugins/bot-glance-dsbot-plugin/test/client.test.mjs`；`just test-plugin` 同时跑两个插件。

### 4.7 桌面通知栏图标（托盘，StatusNotifierItem）

- niri 本身没有托盘；桌面 shell（如本机的 quickshell/nosdshell `SystemTray`）通过会话总线上的 `org.kde.StatusNotifierWatcher` 收集 SNI 图标。`gtk4` 已移除状态图标，`src/tray.rs` 直接用已有的 `gio` D-Bus 绑定在会话总线上注册 `org.kde.StatusNotifierItem-<pid>-1` 服务，不引入新依赖。
- 对象 `/StatusNotifierItem` 实现 `org.kde.StatusNotifierItem`：`Category=ApplicationStatus`、`Id=Title="bot-glance"`、`Status=Active`、`WindowId=0`、`IconName=""`（刻意留空，避免没有主题图标时宿主不回退）、`IconPixmap` 提供 32×32 与 64×64 的网络字节序 ARGB32 徽章位图（编译期内嵌 `assets/tray-{32,64}.argb`，由 `assets/bot-glance.svg` 经 `scripts/render-icons.mjs` 栅格化）、`ToolTip` 为 `("", [], "bot-glance", "DSH 桌面伴侣")`、`Menu=/MenuBar`、`ItemIsMenu=false`；`Activate`/`SecondaryActivate` 打开主窗口，`ContextMenu`/`Scroll` 空实现。
- 对象 `/MenuBar` 实现 `com.canonical.dbusmenu`：Version 3，根节点 id 0 的子项顺序为「打开主窗口」「快捷输入」「立即重连」、separator、「退出 bot-glance」；`GetLayout`/`GetGroupProperties`/`GetProperty` 返回标准 `(ia{sv}av)` 布局与属性（`label`/`enabled`/`visible`/`type`），`Event("clicked")` 触发对应应用动作，`AboutToShow` 返回不需要更新。
- 启动时若无会话总线或没有 `StatusNotifierWatcher`，只记 debug 日志并跳过，不影响悬浮窗/桌宠/连接桥；注册成功记 `tray: icon active as …`。用私有 D-Bus + mock watcher 验证：`RegisterStatusNotifierItem` 收到本进程服务名，SNI 属性类型正确，菜单布局可见，`Event(2, clicked)` 展开快捷输入面板，`Event(5, clicked)` 正常退出进程。
- 已知范围：未订阅 `StatusNotifierWatcher` 的后起/重启；watcher 晚于 bot-glance 启动时需重启 bot-glance 才能看到图标。菜单是静态五项，不随连接状态动态变色。

### 4.8 首次打开引导与连接引导（`src/onboarding.rs`、`src/main_window/onboarding.rs`；历史“首次启动强制打开”，现仅在 DSH 主窗口打开且引导未完成时显示，见 §9）

首次启动且尚未完成引导时，主窗口即使 `main_window.open_on_startup = false` 也自动打开，`GtkStack` 进入欢迎向导页（`onboard`）；向导未走完前每次打开主窗口都先显示向导页。向导共五步（文案显示“第 N / 5 步”）：

1. **欢迎**：介绍 bot-glance 与接下来要做的三步，并说明插件页会装好 bot-glance 的两个插件、推荐一并安装 DS Bot。
2. **安装插件与素材**：带开关的清单，每一项写明作用与状态。
   - `bot-glance 设置插件`：在 DSH 设置页加入「桌面伴侣」面板，并在 `dsh web` 启动时自动同步启动行（§4.6）。安装命令 `dsh plugin --profile web add file:<插件目录>`；插件目录先从运行中二进制的安装前缀 `../share/bot-glance/plugin` 找，开发构建回退到仓库 `plugins/bot-glance-dsh-plugin/`；探测以 `$DSH_HOME/profiles/web/package.json` 的 `bundles` 含包名且 `node_modules/<包>/package.json` 存在为准。
   - `bot-glance DS Bot 适配插件`：`dsh plugin --profile web add file:<适配插件目录>`；目录先从安装前缀 `../share/bot-glance/dsbot-plugin` 找，开发构建回退到仓库 `plugins/bot-glance-dsbot-plugin/`；探测以 bundles 含 `bot-glance-dsbot-plugin` 且 `node_modules/bot-glance-dsbot-plugin/package.json` 存在为准。
   - `DS Bot（推荐）`：多 Bot 与 IM 接入，安装命令 `dsh plugin --profile web add ds-bot@0.4.16-alpha.11`（DS Bot 0.4.15 在 DSH 0.4 下缺少 Cordis 4.2 冒号服务名修复，0.4.16-alpha.11 是当前验证可用的版本）；探测以 bundles 含 `ds-bot` 且 `node_modules/ds-bot/package.json` 存在为准，已安装时锁定，找不到 `dsh` 时不可选。
   - `桌宠素材`：直接由 Rust 下载器从 npm（经 jsDelivr）下载 dsh-pet v0.4.14 的 `assets/` 到 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`，不安装 dsh-pet 插件（避免 DSH 网页里再出现一只宠物）；探测以管理目录通过素材校验（`config.jsonc` 的 idle 与对应 webm 存在）为准。下载时在后台线程拉取文件列表与资产、校验后原子替换目录，进度显示 `done/total`；成功后即时调用 `promote_to_native_pet_if_available`（目录监视另行兼容设置页发起的下载）。已安装/已下载项锁定；未安装/未下载项默认开关打开。设置页「桌面伴侣」分组仍提供同一 `/api/bot-glance/pet-assets` 下载入口，两处共享管理目录。
   - 同时检查 bundles 里 `link:`/`file:` 本地依赖的 `package.json` 是否存在：有损坏链接时隐藏「开始安装与下载」并显示「清理损坏插件」按钮，后台逐个执行 `dsh plugin --profile web remove <名称>`，完成后重新探测；避免 DSH 0.3.0-rc.1 的 plugin reconcile 遇到损坏 bundle 抛异常并留下依赖已写入但未加入 bundles 的半安装状态。
   - **执行**只处理开启且未完成的项：三个 DSH 插件项各自在后台线程执行 `dsh plugin add`（`DSH_HOME` 指向配置解析后的 `dsh.home`，300 秒超时，输出保留根因行与尾部摘要；后台任务携带 `PluginId`，每个插件的状态与失败项按各自包名记录）；`dsh` 可执行文件从 `PATH` 与常见用户目录（`~/.local/bin`、`~/.guix-profile/bin`、系统 profile）查找。找不到 `dsh` 时仍可单独下载桌宠素材，或跳过清单下一步手动粘贴启动行。任一插件安装成功均提示重启 `dsh web`。
3. **连接 DSH**：复用连接面板。检测到 bot-glance 插件已装时说明重启 `dsh web` 后会由插件自动同步启动行，并提供「重新检测」（重新探测并触发一次连接重试）。下方「无法安装插件？试试其他方法」展开手动输入框：粘贴整行 `dsh web: …` 或带 token 的 URL，经 `auth::save_launch_url` 校验并以 `0600` 写入 `launch-url`，错误就地按中文原因显示，成功后立即重连。此时还没连上也可以继续下一步。
4. **操作说明**：悬浮徽章/桌宠的点击与拖动、右键菜单、托盘菜单、主窗口关闭隐藏与空闲销毁、快捷键、设置入口。
5. **完成**：按当前连接状态显示「进入 DSH」或「完成」；写 `ui-state` 的 `onboarding_completed = true`。已连接则进入 WebView 流程，否则进入独立连接页等待凭据（`dsh web` 重启后插件写入 `launch-url`，目录监视会自动发起连接）。

已完成向导的用户遇到凭据缺失或会话失效（`BridgeSnapshot::NeedsSetup`）时，主窗口直接显示独立连接页（`connect`，与向导第 3 步共用同一面板），不进入 5 次退避；凭据文件出现和用户点「重新检测」都会重新连接。

**一次性状态**：`${XDG_CONFIG_HOME:-~/.config}/bot-glance/ui-state`（TOML：`onboarding_completed`、`widget_hint_shown`；文件缺失或损坏按未完成处理；不写进 `config.toml`，避免污染用户配置与设置插件 schema；同目录临时文件 + rename 保存）。

**操作提示气泡**：向导完成且第一次连上 dsh web 后（`Connected` 事件，或向导完成时已经连接），如果 `widget_hint_shown` 为假，在悬浮窗旁显示一次约 10 秒的操作提示（桌宠用说话气泡，徽章用自动淡出的提醒条，不绑定会话）；只有实际展示成功才写入 `widget_hint_shown = true`，不重复打扰。

### 4.9 多语言支持（i18n）

界面（Rust 原生窗口、状态页/错误页、欢迎向导、桌宠、托盘/悬浮窗、CLI 交互提示、终端形态 `--tui` 与 DSH 插件/设置页）支持简体中文 `zh-CN`（默认，逐字保留既有中文文案）与英文 `en`；语言资源与注册表可按同一格式扩展。`--status` 与 `describe()` 的机器诊断不本地化（第 5 条）。

1. **语言资源与机制**：
   - **Rust**：`src/i18n/{mod.rs,locale.rs,message.rs}` 与 `src/i18n/locales/{zh-CN,en}/{core,main_window,widget_tray,pet_a,pet_b,tui}.json`（每语言 6 个分组、共 12 个 JSON）。`mod.rs` 用 `include_str!` 编译期内嵌全部 JSON，首次解析后存于 `OnceLock`；运行期不读外部语言文件，不新增 crate（仅指 i18n 机制本身；TUI 终端绘制/输入 crate 见 §2、§4.10）。打包定义的 `(local-file %source-dir #:recursive? #t #:select? (git-predicate %source-dir))` 自动包含已跟踪的 locales JSON，无需新增安装步骤。
   - **插件**：`plugins/bot-glance-dsh-plugin/lib/i18n.js`（ESM，只用 Node 内置 `node:fs`）读取 `lib/i18n/{zh-CN,en}.json`，宿主错误、校验与设置页共用这份单源字典；`client.js` 保持经典脚本，不 import、不构建、不新增第三方依赖，经 `GET /api/bot-glance/i18n` 取得当前语言的完整 `messages`。`package.json` 的 `files` 白名单含 `lib`，已递归覆盖 `lib/i18n.js` 与 `lib/i18n/{zh-CN,en}.json`；打包定义的 `install-bot-glance-dsh-plugin` 阶段须复制这些文件（或递归复制整个 `lib/`，§6.2）。
   - **字典格式**：每语言/每分组一个扁平 JSON 对象，键与值均为非空字符串；键名 `^[a-z0-9_]+(\.[a-z0-9_]+)+$`，值中的占位符统一 `{name}`（`name` 仅 `[a-z0-9_]+`）；同一 key 的双语占位符集合一致；缺参保留 `{name}` 原样；缺 key 回退顺序 `请求语言 -> zh-CN -> key 本身`。Rust 分组 key 前缀：`core.json` 仅 `core.*`/`common.*`，其余为 `mw.*`（`main_window`）、`wt.*`（`widget_tray`）、`pa.*`（`pet_a`）、`pb.*`（`pet_b`）、`tui.*`（`tui`，仅 `src/tui/**` 使用）；插件 key 前缀为 `ui.*`、`advanced.*`、`schema.*`、`validation.*`、`toml.*`、`host.*`。

2. **Rust API 约定（`src/i18n/`，core 冻结）**：
   - `Locale { ZhCn, En }`：`Locale::SUPPORTED`、`Locale::DEFAULT = Locale::ZhCn`、`id() -> &'static str`（`"zh-CN"` / `"en"`）、`parse_tag(&str) -> Option<Locale>`（去空白、截 `.`/`@` 后缀、`_` 转 `-`、小写，首段 `zh`/`en` 匹配；`C`/`POSIX`/未知返回 `None`）。
   - `resolve_locale(configured: &str, env_lookup: &dyn Fn(&str) -> Option<String>) -> Locale`、`resolve_process_locale(env_lookup, config_path: &Path) -> Locale`（只读原始配置文件，不创建/改写文件）。
   - `active() -> Locale`、`set_active(locale)`（仅 `main()` 在创建 `gtk4::Application` 前调用）、`t(key) -> String`、`t_args(key, args: &[(&str, &str)]) -> String`、`t_in(locale, key) -> String`、`t_args_in(locale, key, args) -> String`、`has_key(locale, key) -> bool`。
   - `LocalizedMessage { pub key: &'static str, pub args: Vec<(&'static str, Argument)> }` 与 `Argument::{Text(String), Message(Box<LocalizedMessage>)}`；`LocalizedMessage::new(key)`、`.text(name, value)`、`.message(name, nested)`、`.render(locale) -> String`；`trait Localizable { fn localize(&self) -> LocalizedMessage }`。
   - **key 必须是字面量**（供静态扫描提取），**禁止动态 key**（不得 `t(variable)`；`PluginId` 等改为函数内 `match` 字面量构造 `LocalizedMessage` 再由调用方渲染）。
   - **启动顺序**：`main()` 在创建 `gtk4::Application` 前调用 `i18n::set_active(i18n::resolve_process_locale(&env_lookup, &config_path))`，使 `connect_command_line` 在 `activate` 前解析参数失败时也按正确语言渲染；`--tui` 分支同样在进入 `tui::run` 前以 `config_path` 解析并设置当前语言（`src/main.rs`），其 `src/tui/**` 用户可见字符串全部使用 `tui.` 分组的字面量 key；`parse_command_line` 返回 `Result<Vec<Command>, LocalizedMessage>`，调用方按 `i18n::active()` 渲染。
   - **展示与迁移**：UI/CLI 展示点使用 `t`/`t_args` 或 `.localize().render(active())`，不得读取领域错误的 `Display` 或 `format!("{error}")` 展示。`AuthError`、`ConnectError`（展示变体，`ProtocolDetail` 嵌套）与 `PageError`（`src/main_window/webview.rs` 定义 `pub enum PageError { Localized(LocalizedMessage), Glib(glib::Error) }`，实现 `Localizable` 并提供 `render(locale)`）实现 `Localizable`；`BridgeSnapshot::NeedsSetup/Failed` 携带 `LocalizedMessage` 并手写 `Debug`（输出 `NeedsSetup("<rendered>")`/`Failed("<rendered>")`，保持 `--status` 原有形状），`BridgeEvent::PromptFailed { error: LocalizedMessage }`。桌宠用户可见下载/素材/JSONC 链（`strip_jsonc`、`assets::parse_idle`、`assets::load_assets`、`download_blocking`/`download_async`）返回 `LocalizedMessage`；`pet/config.rs` 的 `parse_jsonc_text` 与配置合并/读取链保持 `Result<_, String>` 日志诊断边界（`parse_jsonc_text` 内将 `strip_jsonc` 错误按当前语言渲染）。
   - **不本地化**：`ConfigError`、`RetryFailure::Display`、`ConnectError::Diagnostic`、`blur::describe`、`pet/config.rs` 配置合并/读取日志、日志与 panic/expect 文案、`[object Object]` 兼容回退、`describe()`/`--status` 诊断模板（第 5 条）保持原有英文/技术诊断，不入字典。

3. **插件 API 约定与宿主消息本地化（`lib/i18n.js`）**：
   - 导出 `SUPPORTED_LOCALES`、`DEFAULT_LOCALE = 'zh-CN'`、`normalizeTag(tag)`、`t(locale, key, params)`、`messagesFor(locale)`、`LocalizedError`、`localizeError(locale, value)`、`requestLanguages(request)`、`resolveRequestLocale(env, request, configLanguage = DEFAULT_LOCALE)`。
   - `t` 做 `{name}` 插值，缺 key/缺参按 `请求语言 -> zh-CN -> key 本身`/原样保留；`params` 值可为 `LocalizedError` 或 `{ key, params }`，递归渲染后再插值。`LocalizedError` 保存 `{ key, params }`，`message` 默认按 `zh-CN` 渲染（兼容直接调用者），`format(locale)` 按指定语言渲染；HTTP 边界统一用 `localizeError(locale, error)` 输出字符串。
   - 宿主路由错误体 `{ ok: false, errors: [{ field, message }] }` 与 `/config`、`/pet-assets`、`/i18n` 的 400/405/500、校验错误、`pet-assets` 的 `error` 均按请求 locale 本地化；`schema.js` 的 `schemaEntries()` 只输出元数据 key（`labelKey`、可选 `noteKey`/`placeholderKey`/`optionKeys`），统一 `schema.<section>.<name>.label|note|placeholder|option.<norm>`（`norm` 为原始值小写、非字母数字转 `_`，如 `zh-CN` -> `zh_cn`）；`validateConfig`/`configFromDocument`/`mergeSubmittedConfig` 及 `config-file.js`、`pets.js`、`pet-download.js`、`toml.js` 的对应函数接受 `{ locale = 'zh-CN' }`，错误使用 `LocalizedError` 或 `{ key, message }`；`toml.js` 解析底层英文 detail 保持英文，外层包装按 locale 本地化，序列化/类型守卫文案改用 `toml.*` key。
   - 请求语言解析：`BOT_GLANCE_LANG`（非空；`auto` 走探测；无法识别忽略并继续）> `configLanguage`（`"zh-CN"`/`"en"` 直接生效，`"auto"` 走探测）> `zh-CN`；探测顺序为请求头 `X-Bot-Glance-Locale`（逗号分隔语言标签，缺失/空时降级 `Accept-Language`）> 宿主进程环境（`LC_ALL`、`LC_MESSAGES`、`LANG`，三者均未设置才看 `LANGUAGE` 的 `:` 列表）> `zh-CN`。缺失、解析失败或非法的配置语言按 `zh-CN`，不得当作 `auto`。
   - `client.js`：`apply` 在浏览器环境预取 `GET /api/bot-glance/i18n`（带 `X-Bot-Glance-Locale`）；字典未就绪只渲染无文字骨架与品牌名；首次失败进入无文字中性壳（品牌名、可选 HTTP 状态码、无文字 SVG 重试按钮），自动保存后语言变化时强制刷新字典（`ensureI18n({ force: true })`）即时切换设置页；所有 fetch 带 `X-Bot-Glance-Locale`；只 `require('react')` 与 DSH 自带的 `@deepseek-ai/dsh-client-ui-primitives`（胶囊下拉用的 `Menu` 与箭头图标），`inject` 为 `['slots', 'theme']`（后者只用于下发配色覆盖层），不依赖 DSH `ctx.locale`；`apply` 同时 `GET /config` 一次以套用已保存的配色（见「配色注入」）。

4. **语言选择优先级、默认与生效方式**：
   - 优先级：
     1. `BOT_GLANCE_LANG`（非空）：可识别 tag 直接生效；值为 `auto` 走系统探测；无法识别记一条警告并忽略，继续下一层。
     2. `config.toml` 的 `[ui].language`：`"zh-CN"`/`"en"` 直接生效；值为 `"auto"` 走系统探测。
     3. 系统/浏览器探测（仅当有效配置语言为 `"auto"`）：Rust 依次取首个非空 `LC_ALL`、`LC_MESSAGES`、`LANG`（该值无法识别为 `zh`/`en` 即回退 `zh-CN`），三者都未设置才读取 `LANGUAGE` 的 `:` 列表逐项匹配；插件宿主先看请求头 `X-Bot-Glance-Locale`（缺失降级 `Accept-Language`），再看宿主进程环境（同 Rust 顺序）。
     4. 回退 `zh-CN`。
   - 缺失/旧配置：无配置文件、旧配置缺 `[ui]` 或缺 `language` 键时，Rust `#[serde(default)]` 得到 `"zh-CN"`，插件默认配置同样为 `"zh-CN"`。解析失败或非法 `ui.language`：Rust `Config::load` 报错、`main` 回退 `Config::default()`（`zh-CN`）；插件的校验错误与 GET 错误消息均按 `zh-CN` 解析。**只有配置值精确为 `"auto"` 才探测系统/浏览器语言**，非法值不得当作 `auto`。
   - 生效方式：Rust 原生界面的 `ui.language` 为**重启生效**；配置热重载检测到 `ui.language` 变化只记日志 `ui.language changed; restart bot-glance to apply it`，不重建界面。插件宿主每次请求解析；设置页保存 `ui.language` 后强制刷新 `/i18n` 即时更新页面（DSH 设置壳若缓存导航标签，下次重渲染/导航生效，不承诺瞬时更新）。

5. **`--status` 与 `describe()` 不本地化**：
   - `MainWindow::describe()`、`Widget::describe()`、`PetInstance/PetWorld::describe()` 与 `main.rs::status_report()` 的英文诊断模板、字段名、顺序及 `-`/`"not created"` 等 token 保持英文、不入字典，不随界面语言变化；`BridgeSnapshot::NeedsSetup/Failed` 只把失败原因按当前语言渲染进 `Debug` 输出，`status_report()` 继续整体 `auth::redact_text` 脱敏。
   - 交互式 CLI 文本（参数解析错误、`--eval` 拒绝/失败、快捷输入错误、悬浮窗提示）本地化；`--status` 的诊断不翻译。

6. **防硬编码检查与测试入口**：
   - 防硬编码：`scripts/check-i18n.mjs`（Node 内置，无第三方依赖，支持 `--self-test` 夹具自检）与精确项放行清单 `scripts/i18n-allowlist.json`（条目 `{ file, item | literal, rule?, reason }`；禁止整文件放行与空 reason）。检查内容：Rust 12 个与插件 2 个字典的扁平/非空/无重复 key、双语 key 集合与占位符一致、key 命名规范；`RUST_GROUPS`/`RUST_GROUP_PREFIX` 登记 `tui` 分组（`tui.` 前缀），`rustOwnership` 将 `src/tui/**` 归属 `tui.`；`schemaEntries()` 的 `labelKey`/`noteKey`/`placeholderKey`/`optionKeys` 合规且存在于插件双语字典；Rust 与插件字面量 key 引用存在（Rust 禁止动态 key；插件动态 key 仅允许 schema 元数据引用）；Rust 生产代码与插件 `lib/**/*.js` 的硬编码中文及 UI 文案英文句形扫描（跳过注释、含 `test` 的 cfg、日志/panic/expect、CSS/URL/非文案属性与框架标识；纯符号字面量放行；`gio::Menu::append`/`Menu::append` 仅检查 label 参数，GAction id 豁免）。`just code-arch` 在 `scripts/check-module-boundaries.mjs`、`scripts/check-private-write-contract.mjs` 之后调用 `node scripts/check-i18n.mjs`，`just code-verify` 经 `just code-arch` 覆盖。
   - 测试入口：Rust 测试（`just code-test` / `just code-verify`）覆盖 locale 解析矩阵、CLI locale 初始化与 `parse_command_line` 双语、字典对齐/API、领域错误与 `BridgeSnapshot`/`status_report`、迁移侧调用点；插件测试 `node --test plugins/bot-glance-dsh-plugin/test`（含 `test/i18n.test.mjs` 的 locale 矩阵、`handler.test.mjs` 的 `/i18n`/405/locale 矩阵、`schema.test.mjs` 与 `config-contract.test.mjs` 的 `ui.language`/元数据、`client.test.mjs`/`ui.test.mjs`/`attribution.test.mjs` 的字典加载与双语断言、`dsbot.test.mjs` 的 DS Bot 主题接管）；`node scripts/check-i18n.mjs --self-test` 运行检查脚本自检夹具。

7. **范围外**：不增加 `zh-CN`/`en` 以外的翻译（含 TUI）；不翻译 DSH 上游 WebUI、dsh-pet 素材台词/`workStatusTexts`、外部命令 stdout、WebKit/reqwest/serde/TOML 解析底层错误（第 2、3 条明确不本地化的诊断除外）；不改造 Rust GTK 运行时语言热重建（原生界面与 `--tui` 重启生效）；设置页保存后的字典刷新即时生效，但不承诺 DSH 设置壳导航标签缓存期间瞬时更新；不改只读原型、不引入插件构建步骤或第三方依赖。

### 4.10 终端形态（TUI，`bot-glance --tui`；历史，已拆出为独立项目 `apps/agents/dsh-tui/`，见 §9）

**定位与入口**

- 终端形态是同一 `bot-glance` 二进制的显式前台交互模式，使用 Rust + `ratatui 0.30.2` + `crossterm 0.29` + `tui-input 0.15.6` 绘制，不引入 Node 运行时或依赖，不新增 C 系统库。默认进入**工作区模式**（连接本机 DSH 原生会话，以当前目录或 `--tui DIR` 为工作区，界面与键位以 opencode 为基准并支持鼠标；时间线默认折叠系统提示/上下文注入/思考/工具调用，代码编辑预览最多 5 行，点击展开）；可经 `Ctrl+T`、首页左下角“对话 / Bot”切换按钮或会话页/Bot 模式页脚模式 chip 切换到 **Bot 模式**（DS-Bot 本地 API，不依赖 DSH WebUI；保留左侧机器人侧栏）。两种模式共用终端与输入渲染层，但状态机/桥各自独立，任一模式失败都不会静默改写或回退到另一模式。它与常驻桌面守护进程互不替代：不初始化 GTK/WebKit、不创建 `gtk4::Application`、不注册 `org.botglance.App`、不经过 GApplication IPC、不依赖 `DISPLAY`/`WAYLAND_DISPLAY`，可与常驻 GUI 实例并存；也不初始化全局 logger（避免后台日志写入 stderr 污染 alternate screen）。
- `main()` 在读取原始参数后，仅当首个参数为 `--tui` 时在 `sanitize_guix_locpath`、`debug::init_from_env`、`logging::init` 与 `gtk4::Application::builder()` 之前设置当前语言并调用 `tui::run` 返回退出码；非 `--tui` 开头的调用完全保持既有 GUI/CLI 路径（`parse_command_line` 不变，`--tui` 不在其枚举中；`--open-session --tui` 仍把 `--tui` 当作 session id）。
- `tui::run` 接受 `--tui` 或 `--tui <目录>`：第二个参数为空或以 `-` 开头、存在第三参数或重复 `--tui` 时输出本地化用法错误到 stderr 并返回 `2`，不进入 raw mode；显式目录先展开 `~`，相对路径按当前目录拼接并规范化为绝对目录，不存在或不是目录时同样输出本地化错误并返回 `2`。无目录参数时取当前目录，`ask_workspace_on_load=false`；显式目录时 `ask_workspace_on_load=true`。随后要求 stdin 与 stdout 均为交互 TTY；否则输出本地化错误并返回 `1`，不进入 raw mode、不写 OSC。
- 退出码：`0` 正常退出（`Ctrl+Q` 在普通状态、无弹层/帮助且无活跃 run/工作区运行中时）；`1` 启动配置解析失败（全屏错误态下 `Ctrl+Q`）、非 TTY、终端初始化失败、渲染/终端 I/O 致命错误或终端恢复失败；`2` 参数用法或目录错误；`130` `Ctrl+C`（运行中首次取消当前生成，再按一次或空闲时退出）或 SIGINT；`143` SIGTERM；panic 由 Rust 默认退出码退出（尽量恢复终端）。退出不发送 OSC `state=clear`，不写配置文件。
- 终端生命周期（`tui/terminal.rs`）：进入前安装 SIGINT/SIGTERM 原子标志处理（SIGINT→130、SIGTERM→143）；进入时调用 `ratatui::try_init()`、请求 kitty 键盘协议消歧义（`PushKeyboardEnhancementFlags(DISAMBIGUATE_ESCAPE_CODES)`，不支持的终端忽略）、开启 bracketed paste 与鼠标捕获（`EnableMouseCapture`）并包装其内置 panic hook。统一恢复原语依次尝试 `disable_raw_mode`、`DisableBracketedPaste`、`DisableMouseCapture`、`PopKeyboardEnhancementFlags`、`LeaveAlternateScreen`、`Show` 光标与 flush（单项失败不跳过后续步骤），由 `RestoreOnce` 保证只执行一次；初始化失败路径同样先调用一次恢复再返回错误；Drop、显式退出、`catch_unwind` unwind、主线程 panic hook 都经由同一恢复原语。panic hook 仅在主线程 panic 时先执行包含 Show 的幂等恢复，再调用被包装的原 hook；后台 `tui-bridge` 线程/Tokio task panic 由 `catch_unwind` 转成桥事件，不触发恢复、不消耗 `RestoreOnce`、不向 stderr 输出，避免破坏仍在运行的主线程画面与 raw 状态。raw mode 下的 `Ctrl+C` 是按键事件：运行中第一次发送取消并停止当前生成，第二次（或空闲时）按 `130` 退出。退出清理先恢复终端，再发送 bridge `Shutdown`（不阻塞等待网络任务）。
- 启动错误分流：配置文件不可读/语法非法/无配置目录等 `UiError::Config` 是全局启动错误（此时 `native_start_error` 也记录同一错误）：默认工作区模式显示全屏错误页（可 `F5`/重试或切到 Bot 查看详情），Bot 模式显示配置错误页；不创建可用 bridge、不写配置、不发送 OSC 序列；修复配置后重新打开 TUI。DS-Bot 绑定失败（`UiError::Binding`）不再阻断整个启动：工作区模式照常连接 DSH 并进入首页，切到 Bot 模式时才显示 Bot 配置错误页，该页提供底部模式 chip 可点击回到工作区。Bot 配置错误页与工作区错误页都显示本地化标题、原因与解决指引，并保留 `Ctrl+C`（130）、`Ctrl+Q`（1，Bot 配置错误页要求进入错误态后）与 `Ctrl+T` 模式切换；`Ctrl+T` 在 `on_key` 全局生效。

**复用与配置（只读）**

- 复用 `src/ds_bot.rs`：端点发现顺序为显式 `pet.ds_bot_endpoint` → `DS_BOT_API_ENDPOINT` → 候选 DSH home 的 `bot/api-endpoint.json`（候选顺序 `dsh.home`、非空 `DSH_HOME`、`$HOME/.local/share/dsh`、`$HOME/.dsh`、`$HOME/.ds-bot`，去重）；token 取显式 `pet.ds_bot_token` → 对应 token 环境变量（`src/ds_bot.rs::TOKEN_ENV`）。端点必须是本机 http（`127.0.0.1`、`localhost`、`[::1]`），规范化去掉首尾空白与尾部 `/`。复用 `resolve_binding` / `candidate_homes` / `DsBotBindingError` 并映射为 `EndpointMissing` / `EndpointInvalid` / `TokenMissing`。
- 复用 `src/config.rs` 的 `Config::load_existing_from_path_with_env`（单次只读读取，不创建目录/不写默认配置；文件缺失返回 `ConfigError::Io(NotFound)` 后进入 fallback）与注入的 env 闭包，不读进程环境做配置解析；`pet.ds_bot_enabled` **不是** TUI 的硬门控（仅桌宠 GUI 绑定开关），只要端点与 token 最终可解析即可运行；`pet.ds_bot_id`（去空白）仅作首选 bot；不新增任何配置字段，不修改既有 GUI 行为（既有写入式加载行为保持不变）。
- 配置只读与缺失回退：配置路径为 `None`、空路径或非绝对路径 → `Config(NoDir)`；配置文件不存在 → 不创建目录/不写默认配置，按注入 env 推导 `dsh.home`（非空 `DSH_HOME` → `HOME` 为绝对路径时 `$HOME/.dsh` → 字面 `~/.dsh`）并继续用 `DS_BOT_API_ENDPOINT`/token 环境变量与候选 home 解析端点/token；成功时带 `config_missing=true` 运行，在会话区 overlay 与帮助层显示非阻塞本地化提示，`preferred_bot_id` 为空；解析失败仍按 `Binding` 报错。文件不可读（非 NotFound）→ `Config(Unreadable)`；无配置目录 → `Config(NoDir)`；语法/字段/URL/范围等非法 → `Config(Invalid)`，丢弃原始 `ConfigError` 文本与 TOML 源行；`ConfigError::OutOfRange { field: "pet.ds_bot_endpoint" }` 静态映射为 `Binding(EndpointInvalid)`，不展示原值或 message。DS-Bot 绑定解析失败不阻断整次启动：默认工作区模式照常运行，切到 Bot 模式时才显示 Bot 配置错误页，绝不从 Bot 模式静默回退到原生 DSH 会话。任何情况下都绝不输出 token 原文或原始配置源行。
- 复用 `src/i18n`：语言优先级仍为 `BOT_GLANCE_LANG` > `ui.language` > 系统探测 > `zh-CN`；`ui.language` 与整份配置在启动时读取，TUI 不做配置热重载（`ui.language` 重启生效）。`src/tui/**` 用户可见文案全部来自 `tui.json` 的 `tui.` 分组（zh-CN/en），无硬编码用户可见字符串；`tui` 分组与 `src/tui/**` 归属由 `scripts/check-i18n.mjs` 校验。
- `NO_COLOR` 非空时禁用彩色（所有语义色退化为默认色，保留加粗/反显）；`BOT_GLANCE_PROGRAM_STATUS` 控制 OSC 7501 门控（见下）。

**工作区模式（DSH 原生，默认）**

- 连接：`src/tui/native_bridge.rs` 的后台线程在启动时调用 `dsh_client::connect_for_tui(config.dsh_base)`；连接基址由已有 `auth::dsh_base` 决定（最近一次粘贴的 DSH launch URL 优先，其次配置 `dsh.url`），凭据复用 `src/auth.rs` 的 launch-url / session 文件发现流程，存在 launch URL 时完成登录交换并以轻量 RPC 校验会话；`persist_session=false`，不把交换得到的 cookie 写回磁盘。连接在后台线程 + 当前线程 Tokio runtime 中运行，从不阻塞终端事件循环；失败进入可重试错误态，`F5`/`Ctrl+R` 发送 `Retry` 重新连接与初始加载，连接断开后同样需要手动 `Retry`，不做自动计时重试，也不影响 Bot bridge。TUI 启动不写配置、不写凭据。
- 初始加载：连接成功后调用 `models/catalog` 与 `session/list`（`_request:{}`），并通过 `/api/remote.mux` 订阅 `$events`、`workspace/follow` 与当前 `session/follow`。`workspace/follow` 归约 baseline/replace/upsert/remove/order/archived/pinned；`session/follow` 归约 snapshot/records、event 与 assistant-stream 增量，维护当前时间线、运行态、游标与旧页（`session/page`）。时间线来自真实会话事件与 assistant 流，重复/乱序 seq 去重；失败/断开只追加错误条目，不伪造成功。
- 目录与工作区归类：启动时以当前目录（或 `--tui DIR`）作为 `active_dir`；显式目录若在已有工作区中无匹配且工作区列表已加载，弹窗询问是否添加到工作区：
  - 选择“是”/点击添加：调用 `workspace/create`（`request.path`），成功后激活新工作区并进入新会话首页；失败回到确认弹窗并显示错误，不伪造成已添加。
  - 选择“否”：不创建工作区，`active_workspace_id=None`，之后该目录下创建/显示的会话归入侧栏“未分类”；已有工作区列表中的会话仍按工作区/`cwd` 归属判定。
  - 无目录参数直接在当前目录进入首页（不弹确认，保持 opencode 首屏一致）；未注册目录的会话同样出现在“未分类”。`Ctrl+O` 或侧栏按钮打开目录模态：输入路径相对 `active_dir` 解析，必须为现存目录；命中已有工作区则直接切换，否则走同一添加确认流程。
- 会话与模型：首页提交提示词时若尚无当前会话，依次执行 `session/create`（已绑定工作区优先传 `workspaceId`，否则传 `cwd=active_dir`）→ 若已选模型则 `session/selectModel` → `session/prompt`（`requestId` 唯一、`mode=queue`、文本内容仅 `type:text`）；无模型选择时跳过 `selectModel`。`Ctrl+G` 或模型按钮打开模型选择器（来自 `models/catalog`，已有会话时立即 `session/selectModel`，首页时只更新待创建会话的模型；会话打开时按会话 `model` 解析到目录）。`Ctrl+N` 新建会话（清空当前时间线回到首页）；`Ctrl+S` 或侧栏会话行恢复先前会话（`session/follow` snapshot 重建时间线，侧栏只显示基础会话元信息如标题/目录/模型）。`Ctrl+X` 调用 `session/cancel` 请求取消当前运行；`Ctrl+L` 重新加载当前会话 follow；`Ctrl+R`/`F5` 空闲时刷新模型目录与会话列表，连接失败时重连。`PageUp`/`PageDown`/`Ctrl+End` 或滚轮浏览时间线；有更旧消息时请求 `session/page`。回到时间线底部（滚轮/方向键/PageDown/Ctrl+End 或 resize 夹紧后 `scroll_back=0`）恢复自动跟随，新内容会继续滚到最新一行。
- 斜杠命令：工作区输入以 `/` 开头的合法命令名时，`Enter` 先匹配本地命令（`/resume` 打开会话选择器并恢复会话、`/new` 新建会话、`/model` 打开模型选择器、`/open [目录]` 打开目录、`/help` 打开帮助、`/quit` 退出），再匹配当前会话的 DSH 命令描述符（进入会话后输入 `/` 时按需调用 `commands/list`，按 `Enter` 经 `commands/execute` 执行并展示结果）；无匹配时按普通消息发送，绝对路径继续作为提示词。输入中的 `/` 命令前缀在提示框上方固定状态行显示匹配命令与说明；`Ctrl+R`/F5 刷新时使命令缓存失效并重新加载。
- 审批与提问：`$events` waterfall 的 `approval/request` 打开审批模态，`user-questions/request` 打开提问模态；答案通过 `$events/result` 回复 `{clientId,eventId,outcome:{kind:"result",value:...}}`，审批 value 为 `allowed-once`/`rejected`，提问 value 为 `{answers:[{id,selected,custom}]}`。审批支持左/右/Tab/h/l 切换、`y`/`n`/`Esc`、Enter 确认及鼠标点选；提问支持上/下选单选项、追加自定义输入选项并 Enter 提交。多选提问与 `secret`/`browser_hold`/`view` 等非请求 waterfall 能力见限制。
- 折叠式时间线（工作区模式）：解析真实 DSH 会话事件时，`system/message` 生成默认折叠的 `SystemPrompt` 条目；`user/message` 的 `source.kind == "user"`（或缺失）生成普通用户消息块，其他 producer（如 `runtime-context`/`skill-catalog`/`time-context`）生成默认折叠的 `ContextInjection { label: source.kind }`，不再伪装成用户消息；`assistant/message` 按 content blocks 顺序把 `reasoning` 合入默认折叠的 `Thinking` 条目、把 `text` 合入正常展开的助手回复（`tool-call` block 跳过，由后续 `tool/call` 事件单独呈现）；流式 `assistant-stream` 分别处理 `text-delta` 与 `reasoning-delta`（后者懒创建流式 `Thinking`），结束时由 `assistant/message` 收敛。`tool/call` 按 `callId` 创建默认折叠的 `ToolCall { name, arguments, result }`，随后 `tool/result` 合并到同一条目（无匹配 call 时生成独立 `ToolResult`），失败加 error 标记；`tool/result.meta.diffs`（`write`/`edit`/`patch` 的 DSH 呈现载荷，`path/oldText/newText`）或 `write`/`edit` 参数回退合成为 `CodeEdit` 差异卡片。默认样式：折叠摘要行使用 `▸` + `text_muted` 标签 + `text_faint` 细节（更不起眼的字体，不抢视觉），连续折叠条目之间不留空行；展开显示 `▾` 与缩进 `text_muted` 正文。代码编辑默认展开显示差异卡片但头部之外最多预览 5 行代码（`NATIVE_COLLAPSED_EDIT_PREVIEW_LINES = 5`；`+N/-M` 统计以 success/error 着色，新增 `+` 用 success、删除 `-` 用 error、上下文 muted，按行 LCS 计算并在 >250 行时退化为全删全增），点击条目后展开全部差异（上限 4000 生成 / 2000 渲染行）；所有带 `NativeEntryMeta` 的条目（系统提示、上下文注入、思考、工具调用、工具结果、代码编辑）均注册 `ClickAction::NativeToggleEntry(EntryId)`，展开状态存于 `NativeState.expanded_entries`，点击切换并重渲染；滚动后的可视行区间映射为 `render.rs` 的命中矩形（不依赖固定坐标）。原生折叠条目不走 Bot 的 Markdown 渲染缓存，内容按纯文本安全清理与宽度换行。
- 界面：工作区模式无顶栏，底部保留 1 行留白；首页沿用 opencode 的布局基准（75 宽居中提示框、页脚（当前目录 + 提示）、末行留白），但 logo 使用 bot-glance 自有 6 行 ASCII Art 字标（宽 54、`accent` 粗体，替代 opencode 字标；宽度不足 58 列或高度不足 13 行时隐藏）。首页底部左侧（`x=2`、`y=height-2`）绘制“对话 / Bot”两段式模式切换按钮：活动段为 `accent` 粗体 + `surface_high`，非活动段为 `muted` + `surface_high`，两段间 1 列间隔；整块区域注册 `ClickAction::SwitchMode`；与同处 `y=height-2`、右距 2 列的右下版本号左右对称。首页页脚提示不再包含模式切换键（仅 `Ctrl+O 目录` 等提示）。会话视图按 opencode 会话布局绘制用户消息、助手 Markdown、模型与模式元信息、提示框/页脚。宽终端（宽 > 120）右侧停靠 42 列工作区侧栏，窄终端默认隐藏、`Ctrl+B` 打开右侧 42 列浮层与 scrim；侧栏按工作区列出会话及“未分类”，含新建会话、工作区切换、会话点击、底部连接与目录信息。提示框元信息行在会话页显示“当前目录 · 模型 Provider”，仅注册模型按钮的命区（不再注册模式切换）；会话页与 Bot 模式的底部页脚左侧显示可点击的当前模式 chip、连接/目录信息，右侧按键提示。Bot 模式的机器人侧栏恢复为**左侧停靠**：总宽 ≥48 列时按宽度响应式显示 16/20/24 列（48..59/60..71/≥72），`Ctrl+B` 显示/隐藏，顶部为选中 bot 名称/状态、分区标题「机器人」、两行 bot 条目，底部显示连接与端点；窄于 48 列隐藏，不再使用右侧 42 列 Bot 侧栏或 Bot 窄屏浮层。
- 键位（工作区模式）：`Enter` 发送，`Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J` 在输入中插入换行，`↑`/`↓` 优先跨视觉行移动光标、到首/末行回落滚动会话；`Ctrl+T` 切换工作区/Bot 模式；`Ctrl+N` 新会话；`Ctrl+S` 会话选择器；`Ctrl+G` 模型选择器；`Ctrl+O` 打开目录；`Ctrl+B` 侧栏显隐/浮层；`Ctrl+X` 取消运行；`Ctrl+C` 运行中首次停止当前生成、第二次退出；`Ctrl+V`/中键粘贴剪贴板文字或路径；`Ctrl+L` 重新加载当前会话；`Ctrl+R`/`F5` 刷新或重连；`Ctrl+Q` 退出（运行中/模态打开时保留并提示）；`F1` 帮助；`/` 开头在输入框上方显示命令提示；`Esc` 关闭侧栏/帮助/可取消模态。
- 鼠标：进入 TUI 开启鼠标捕获；滚轮滚动会话/侧栏/帮助/模型/会话列表；左键点击侧栏工作区/会话/新建会话、首页底部左下角“对话 / Bot”切换按钮、会话页/Bot 模式底部页脚模式 chip、折叠时间线条目（展开/收起系统提示、思考、工具调用与代码编辑）、提示框模型按钮与输入光标定位（含多行视觉行映射）、模态选项/确认/添加/审批/取消按钮、窄终端侧栏 scrim 与帮助/弹层遮罩关闭。点击命中区由 `render.rs` 注册到 `App::hit_regions`，按绘制后的真实矩形反查，坐标计算不使用硬编码行列；中键点击读取剪贴板并粘贴；不支持拖拽、双击、右键菜单与终端文件拖放。


**DS-Bot 本地 API 映射与错误处理（Bot 模式）**

| 能力 | DS-Bot 本地 API 请求 | scope | TUI 用法 |
| :--- | :--- | :--- | :--- |
| 健康检查 | `GET /v1/health` | 有效 Bearer token | 验证 API 可达与 token 有效；解析 `ok/apiVersion/pluginVersion/holdsLock/uptimeSec`，`tokenId` 等字段忽略不展示（当前 UI 仅用健康检查判断连接/鉴权可达） |
| bot 列表 | `GET /v1/bots` | `read` | 解析 `{ bots: [{ id, name, role, isMain, private, engine, model, activeTaskCount, sessionId }] }`；显示名取去空白 `name`，空则 `id` |
| 历史消息 | `GET /v1/bots/{id}/messages?limit=&cursor=` | `read` | 请求 `limit=200`（客户端夹在 `1..=200`；服务端每页先取最多 60 个 event 再按 `limit` 对展开后的 items 做 `slice(-cap)`，取最大 cap 避免多 text block 等展开条目被裁掉），`cursor` 是 `{part, beforeSeq?}` 的 JSON 字符串；返回 `{botId, items, cursor}` |
| 发送与流式回复 | `POST /v1/bots/{id}/messages`，body `{"text": "...", "stream": true}`，`Accept: text/event-stream` | `message` | 成功响应必须 `content-type: text/event-stream`，否则 `Protocol`；逐 chunk 喂 `SseDecoder` |
| 续流/订阅 run | `GET /v1/runs/{runId}/events`，可选 `Last-Event-ID` 头，`Accept: text/event-stream` | `read` | 断流后自动重试与手动 `Ctrl+R` 续流；content-type 同样校验 |
| 查询 run | `GET /v1/runs/{runId}` | `read` | 断流后查询终态/等待人工状态并合成对应事件 |
| 取消 run | `POST /v1/runs/{runId}/cancel` | `message` | `Ctrl+X` 取消；返回 `RunView`，流上通常随后收到 `run.stopped` |
| 应答待处理项 | `POST /v1/runs/{runId}/respond` | `message`（`card:respond`）；审批动作另需 high-risk `approval` | 审批 body `{actionId, choice: "allow" \| "reject"}`；提问 body `{actionId, answer: {"selected":["..."]}}` 或 `{actionId, answer: {"custom": "..."}}`；非 2xx 保留 400/403/409 的 code/message 供 UI 展示 |

- `src/ds_bot.rs` 的 `RespondAnswer` 同时定义 `Text(String)`（body `{"actionId": ..., "answer": "<文本>"}`）、`Selected(Vec<String>)`（`{"selected":[...]}`）、`Custom(String)`（`{"custom":"..."}`）与 `Approval(Allow|Reject)`；TUI v1 的提问选项提交用 `Selected`（单选标签数组）、自定义输入用 `Custom`、审批用 `Approval`。
- 鉴权与安全：所有 `/v1/*` 请求带 `Authorization: Bearer <token>`，token 不进 URL/query、不进日志、不进 OSC、不进 UI 文案；路径 id/runId 做百分号编码；`DsBotEndpoint`、`TuiRuntimeConfig`、`SecretRedactor` 的 Debug 输出对 token 打码；正常 JSON 请求在 `src/ds_bot.rs` 统一设置 15 秒超时，SSE 请求不设总超时（避免截断事件流），但非 2xx 响应的错误体读取有界超时（响应头后挂起的错误体不会永久占住流任务）。TUI 后台 `reqwest::Client` 配置 `redirect(Policy::none())`、`connect_timeout(5s)`、`no_proxy()`、`user_agent`，不设全局总超时。非 2xx 响应尝试解析 `{error:{code?, message?}}` 为 `DsBotApiError::Http { status, code, message }`，忽略 `details`，不携带 `Retry-After`。
- 连接与重试：`RefreshCatalog`（启动时自动一次，`Ctrl+R`/`F5` 可再次触发，最新请求中止旧任务）先 `fetch_health` 再 `fetch_bots`；发出 `Connecting { attempt: 0 }`，成功后 `Connected` + `CatalogLoaded`。网络错误、429 或 5xx 最多重试 3 次，间隔 1000、2000、4000 ms，每次发出 `Retrying { attempt, max: 3, delay_ms }` 并在重试前发 `Connecting { attempt }`；401/403/400/404/409、协议错误与配置错误不重试。彻底失败发 `Connection(Failed)` 与带空列表/错误的 `CatalogLoaded`。连接失败时页脚左侧与（宽/浮层）侧栏底部显示简短失败标题并用连接语义色标示，会话区显示本地化标题、脱敏细节与指引，输入禁用；`Ctrl+R` 重置重试。`GET /v1/bots/{id}` 不在 v1 轮询，因此其他 bot 只有 `busy/activeTaskCount` 推导的活动/空闲状态。
- 后台桥（`tui/bridge.rs`）：独立线程 `tui-bridge` 运行 current-thread Tokio runtime 与 reqwest 客户端，以无界 `async_channel` 与主线程双向传递 `BridgeCommand`/`BridgeEvent`；主线程每轮用 `try_recv` 排空事件并 `try_send` 命令。catalog 任务、单一活跃流任务、respond/cancel 独立后台任务；新的 `SendMessage`/`ResumeRun` 先 abort 旧流任务；`AbortStream` abort 流任务；`CancelRun` 在取消结果为终态/404 时 abort 流任务；`Shutdown` abort 全部任务并结束线程。`Connection` 事件携带 catalog `request_id`（启动/线程级致命错误为 `None`），`CatalogLoaded` 同；陈旧的 catalog 阶段/结果事件不会覆盖新请求状态。bridge 线程用 `catch_unwind` 包裹，panic 转换为 `Connection(Failed(Protocol("bridge-panicked")))`，不向主线程传播 panic。App 维护 `request_id` 与 `epoch`（切换 bot 或重载历史递增），只接受匹配当前请求与 epoch 的事件，陈旧/迟到事件忽略。
- SSE 解码（`src/ds_bot.rs::SseDecoder`）：按字节增量喂入；以 `:` 开头的注释行按字节忽略（不要求 UTF-8，坏字节 keepalive 不会报错）；其余完整行才做 UTF-8 解码，非法序列按 WHATWG SSE 规则替换为 U+FFFD（不因坏字节丢弃同批已解出的帧）；支持 LF/CRLF/CR、解析 `event`/`data`/`id`（未知字段忽略；`id` 仅作用于显式携带它的本帧，不跨帧继承，避免无 id 的 shutdown/控制/未知帧被按 seq 去重误丢）；多行 `data:` 以 `\n` 连接，缺省 event 为 `message`，只有至少一行 `data` 且遇到空行才提交一帧；`finish()` 在 EOF/错误时丢弃未提交的半帧与残留字节，不产生帧、不报错。
- Run 事件模型（`parse_run_event`）：已知事件 data 必须是 JSON 对象且含非空字符串 `runId`，否则 `Protocol`：`run.started { runId, sessionId?, partId?, taskId?, turn? }`、`delta { runId, sessionId?, text }`、`human.required { runId, pendingAction }`、`run.resumed { runId, status? }`、终态 `run.completed` / `run.failed` / `run.stopped`（`output { text, truncated, fullFileRef, messages, deliverables }` 与可选 `error { code?, message? }`）；服务端在会话/重启恢复时发送的 `run.needs_verification`（`toPublicView` 快照，带 `error.code = api/needs-verification`）解析为 `RunFailed` 终态（保留服务端 `output`/`error`）；未知事件尽量解析 data 为 JSON（失败存字符串）归 `Unknown`，不影响流；TUI 对 `Unknown` 静默忽略。
- 断流续流：流在终态前 EOF/读错误/解码/解析错误时先 `finish()` 丢弃半帧；解析失败不推进 `last_seq`/`Last-Event-ID`（仍指向上一成功帧，重放不会跳过该帧）。尚未取得 `runId` → `SendFailed`。已取得 `runId` → 每次自动重试/手动续流在订阅前都先 `GET /v1/runs/{runId}`：终态或 `needs_verification`（视为失败终态并保留服务端错误）则向 App 合成对应终态帧并发 `StreamFinished`（不进入悬挂的 SSE）；`waiting_human` 且带 `pending_action` 则合成 `human.required` 帧再继续尝试续流；401/403/404 → `StreamInterrupted { can_resume: false, .. }` 不重试；查询网络失败等继续尝试订阅。自动续流最多 3 次 `GET /v1/runs/{runId}/events`，间隔 300、800、1500 ms，带最近 `Last-Event-ID`；按帧 id 的 `seq`（`<runId>:<seq>`，`:final` 不参与 seq 去重）跳过 `seq <= last_seq` 的重放旧帧；收到终态 → `StreamFinished`；再次断流更新游标重试；401/403/404 直接停止；耗尽后发 `StreamInterrupted { can_resume: true, run_id, last_event_id, error }` 由 App 保留可续流状态。手动续流（`ResumeRun`）复用同一查询+续流逻辑。SSE 帧 id 同时用于 App 侧按 `request_id` 内的 `seq` 去重。
- 错误映射（`tui/error.rs`）：`UiError::from_api` 在构造时用 `SecretRedactor` 脱敏服务端 message/网络/协议错误；渲染按状态与 code 映射本地化标题与指引：401 → token 无效/过期/吊销；403 `api/token-paused` / `api/scope-required` / `api/target-forbidden` / `api/action-not-permitted` / 其他 403 → 对应指引；404 → 目标不存在；409（`run/stale-action`、`run/not-waiting` 等）→ 待处理项失效；400 `api/invalid` → 请求参数不被接受；429 → 稍后重试（不承诺秒数）；503 `bot/read-only` → 宿主只读；其他 5xx → 服务端错误；`Network`/`Protocol`/`Config(NoDir|Unreadable|Invalid)`/`Binding(EndpointMissing|EndpointInvalid|TokenMissing)` 同样有本地化标题与指引。`Config` 错误的 `render_detail` 恒为 `None`。`SecretRedactor` 组合 `auth::redact_text`、精确擦除已知 token、擦除 `dsb_live_`/`dsb_` token 形状与 `ds_bot_token` 赋值形状，再清理控制字符/bidi 控制符并截断至 500 字符/2048 字节（UTF-8 安全）；幂等且 Debug 不暴露内部 token。正常聊天文本只做展示清理，不做 token 正则替换。

**四项能力与交互**

1. **连接状态与 bot 列表**：连接状态（连接中/重试中/已连接/失败）与端点 `base_url`（不含 token）显示在页脚左侧和左侧机器人栏底部（已连接 muted，重试/失败用连接语义色）；选中 bot 显示名与本地状态显示在侧栏顶部（粗白标题 + 状态行）与提示框元信息行；连接失败时会话区展示脱敏错误与指引。Bot 模式保留旧版左侧机器人栏：≥48 列时左侧停靠 16/20/24 列侧栏（`Ctrl+B` 显示/隐藏），窄于 48 列隐藏；Bot 列表每项两行：显示名 + `isMain` 的本地化 `[主]` 标记，第二行 `状态 · id · role`；空列表显示加载中/空态与检查 DS-Bot 插件及 `read` scope 的提示。启动后按 `pet.ds_bot_id` 优先匹配：先按 `id` 精确匹配，再按 `name`（去空白）精确匹配；未找到且列表非空选择第一个并显示「首选 bot 未找到」notice；`pet.ds_bot_id` 为空直接选第一个不提示；列表为空不选中、输入不可发送。`Ctrl+R` 刷新若原选中 bot 仍存在则保留（不重置对话/OSC），消失时在无活跃 run 的情况下重新按首选规则选择并重置；若存在活跃 run 则期间保留旧 bot 行、选中项、对话与流（不切换选中 bot、不发历史请求），待该 run 终态/取消清理后再移除旧行、按首选规则切换并重置/加载新 bot 历史。切换选中 bot 时递增 epoch、清空对话/modal/round_outcome/滚动、按新 bot 的 OSC `switch_bot` 强制报告带新标题的 `idle`，随后发送首屏历史请求（`history_initial_loading`）；catalog 刷新后即使新旧 bot 落在同一列表下标，只要 bot id 变化也必须执行该重置。选中 bot 状态来源：存在 `active_run` 且有 pending 时按 `kind` 显示等待审批/等待回答/等待外部处理，无 pending 且（phase 非 Interrupted 或正在提交应答/请求取消）显示工作中，否则已中断；无活跃 run 时 `round_outcome` 或连接失败或历史错误显示错误，Completed 显示已完成，Interrupted 显示已中断，Stopped 显示空闲，未载入列表前连接中/重试中显示未知，其余空闲。未选中 bot 仅按 `BotSummary.busy || activeTaskCount > 0` 显示工作中，否则空闲，不伪造等待/错误。
2. **发送与流式回复、取消与续流**：发送条件为已选中 bot、连接已连接、首屏历史请求已结束（成功或失败均可）、无活跃 run、无弹层、输入去空白非空；否则 `Enter` 不发送并显示对应本地化提示（输入区也显示禁用原因）。发送时清空输入，追加带稳定 `EntryId` 的本地用户条目和助手流式占位条目，进入单活跃 run（`Starting`），自动滚动跟随，`begin_round()` 重置 OSC 轮次并发送 `SendMessage`。同一 TUI 同时只允许一个活跃 run；活跃期间禁止再次发送与 `Tab` 切换 bot（提示先 `Ctrl+X` 取消）。流事件：`StreamOpened`/`run.started` → 流式阶段并记录 `sessionId`；`delta` → 追加到当前助手条目（展示清理后）；`human.required` → 记录 pending 并打开对应 modal，保持流打开；`run.resumed` → 清除 pending/modal 与提交标志，回到流式；`run.completed` → 助手最终文本采用 `output.text`（当流式累积为空或为 `output.text` 前缀）否则保留流式累积，清活跃 run/modal，`round_outcome=Completed`；`run.failed` → 保留流式累积，追加本地化错误条目（服务端 `error.message` 经脱敏，空则用本地化 fallback），`round_outcome=Failed{msg}`；`run.stopped` → 追加系统条目（已取消/已停止本地化文案），`round_outcome=Stopped`；终态后清 pending/modal 并恢复输入。`SendFailed` 清理活跃 run/modal、追加错误条目、`round_outcome=Failed`，不保留半成品成功态。重复 `seq` 帧与陈旧 request/epoch 事件忽略；未知事件忽略。取消：`Ctrl+X` 在普通状态与任意 modal 打开（含提交中）均可用；存在活跃 run 且已知 `runId` 时发一次 `CancelRun` 并标记 `cancel_requested`，保持流与 pending 直到 `run.stopped`/终态响应；`CancelFinished` 终态按终态处理，非终态继续等流；404 清理活跃 run/modal 并按停止处理；其他错误显示错误并清除 `cancel_requested` 允许重试；`runId` 未知时发 `AbortStream` 本地中止、清活跃 run/modal、追加「尚未取得 runId」系统条目、`round_outcome=Stopped`、OSC 回到 idle。取消不重置输入草稿，不把失败当成功。续流：`StreamInterrupted` 在 `can_resume && run_id` 时保留活跃 run（phase `Interrupted`，保留 pending/部分文本），追加错误条目，`round_outcome=Interrupted`（OSC 在有 pending 时保持 blocked，否则报 idle）；否则清理活跃 run/modal，追加错误条目，`round_outcome=Interrupted`；`StreamFinished` 在未收到终态时按 `tui.error.stream_ended` 走同一中断处理（终态已处理后到达的 `StreamFinished` 被忽略）。普通模式下 `Ctrl+R`/`F5` 总是刷新 catalog，并在当前处于可续流中断态时发 `ResumeRun`（phase `Resuming`，保留 runId/pending/部分文本，`StreamOpened{resumed:true}` 后继续流）。
3. **历史会话**：选中 bot 时加载首屏 `GET /v1/bots/{id}/messages?limit=200`；`PageUp` 在会话顶部且存在 `cursor` 时加载更早一页（活跃流期间也允许，响应按稳定 `EntryId` 前置、保留既有条目与流式目标，滚动锚点按实际换行行数推进 `scroll_back`（非跟随时新内容到达也保持视口锚点不漂移），不破坏 `assistant_entry_id`）；加载中显示本地化加载提示，空历史显示空态，失败显示错误与 `Ctrl+L` 重试提示；首屏失败也将 `history_initial_done=true` 允许发送并保留错误。`Ctrl+L` 仅在无活跃 run 时重载首屏（递增 epoch，使在途的旧首屏/更早页响应全部失效），有活跃 run 时显示提示不请求。历史 `kind` 映射：`user`→用户；`bot`/`answer`→助手；`post`/`view`/`closed`→系统；其他未知 kind 有文本时→系统；`divider` 跳过；无文本且无附件的未知条目跳过；文本优先取非空 `item.text`，否则取顶层 `title`，`closed` 仍无文本时读取顶层 `extra["question"]` 对象里的 `question` 与 `detail`（换行拼接）；无文本的 `answer` 从 `extra.questions`/`extra.answers` 生成问题/回答（含 `selected` 与 `custom`），`post` 从 `extra.texts` 换行拼接，`event` 用本地化模板展示 `role`/`name`（缺失时仍保留可读占位）；带 `images`/`imageRefs`/`fileRefs` 时追加本地化附件计数提示（不下载），仅附件无文本条目仍显示该提示；所有展示文本经过 `sanitize_display_text`。历史身份键由 `{part 作用域, seq?, 角色, 清理后文本, time 字符串?, 页内同键序号}` 组成：同一 `seq` 的多 text block、不同 part/session 中重号 `seq` 不会被误去重，页内同键重复仍按页内序号去重；首屏/`Ctrl+L` 替换旧 `History` 条目、按 key 去重，并将已有 `LiveUser`/`LiveStream` 条目按角色+文本一对一匹配移除（未匹配的本地条目保留，`System` 条目按原顺序保留在末尾）；更早页只对 `History` 条目按 key 去重后前置，保留所有既有 `EntryId`。旧 epoch 或非当前 bot 的历史响应忽略。**语义边界**：DS-Bot 的“会话”是长生命周期 bot 对话历史，TUI 历史来自该 bot 的历史接口并与当前流式消息合并显示；TUI 不创建/恢复/映射 DSH 原生 session，也不伪造原生会话历史，更不会在 DS-Bot API 不可用时回退原生 DSH 会话。
4. **审批与提问交互**：`human.required` 的 `pendingAction` 解析 `kind`（`approval`/`question`/`view`/`secret`/`browser_hold`/未知）、`actionId`、`summary`、可选 `options`（字符串或 `{label, description}`）与 `canRespondViaApi`（缺失按 `false`，安全默认）；`is_api_answerable()` 仅对 `approval`/`question` 且 `canRespondViaApi == true` 为真。同一 `actionId` 重复到达时只原地更新 modal 的 action/options/可用性，不重置选择、不重开已用 `Esc` 关闭的弹层（`Ctrl+A` 才重开）；新的 `actionId` 替换 pending 时立即清除在途应答的 `respond_submitting`/`respond_request_id` 并打开新 modal（迟到的旧应答结果因请求不匹配被忽略）。审批 modal 显示脱敏 summary、本地化允许/拒绝选项（初始选中拒绝；`↑`/`←`/`k` 选允许，`↓`/`→`/`j` 选拒绝），`Enter` 发送 `{actionId, choice: "allow" | "reject"}`，提交中显示提交状态并忽略重复 `Enter`，不在服务端确认前关闭或假装成功；提问 modal 列出选项与「自定义回答…」行（`↑`/`↓`/`j`/`k` 移动），`Enter` 选选项发送 `{actionId, answer:{"selected":[label]}}`（v1 单选），选自定义行进入行内编辑，非空 `Enter` 发送 `{actionId, answer:{"custom": text}}`，空值本地提示不提交，`Esc` 从自定义输入返回选项列表；缺少 `runId` 时提示暂不能提交。`!canRespondViaApi`、`secret`、`browser_hold`、`view` 进入“需外部处理” modal：不显示提交能力、不发送 respond 请求、`Enter` 只提示到桌面/手机/网页（`view` 提示在 DS Bot 界面）处理，`Esc` 关闭后 pending 保留且可用 `Ctrl+A` 重开，OSC 保持 blocked；这些项服务端禁止 API 应答（如 403 `api/action-not-permitted`），TUI 绝不绕过或伪装成功。应答结果：`RespondFinished Ok(view)` 更新 `runId`，若为终态（含 `needs_verification` 按失败处理）按终态处理；若当前 phase 为可续流 `Interrupted`，仅更新 pending/modal/提交标志，不覆盖 `Interrupted`（`Ctrl+R` 仍可续流）；有新 `pendingAction` 则更新 pending/modal，无 pending 则清除 pending/modal 回到流式；`RespondFinished Err` 在 401/403/400/429/网络错误时保留 pending/modal 并显示本地化错误（`submitting=false`），409 或 `run/stale-action`/`run/not-waiting` 清除 pending/modal、回到流式并追加错误条目；`run.resumed` 先到同样清除 pending/modal，迟到结果因无匹配 pending 被忽略（但仍先清理匹配请求的提交标志）。Token scope：`read` 覆盖 bot 列表、历史、run 查询与续流；`message` 覆盖发送、取消与提问应答（并满足 `card:respond`）；审批动作还需 high-risk `approval` scope（服务端 403 `api/scope-required` 由 UI 指引到 DS Bot 设置 → 连接 → API）。

**界面、键位与文本安全**

- 渲染层：两种模式共用主题、Markdown/Mermaid、显示安全、鼠标命区与渲染缓存；工作区模式的开放首页/会话/侧栏见上文。以下为 **Bot 模式**终端布局（对齐 opencode Rust TUI 的会话主界面）：无顶栏；页面底色 `background.base`，会话主列左右按可用宽度留白（<20 列 0、<44 列 1、否则 2），主体从顶部至底部依次为会话流、提示框上方固定状态行（空间足够时为 1 行，显示生成中的模型/名称或 `/` 命令提示；无内容时不写入）、提示框（最小 5 行，随多行输入增长）与 1 行页脚。Bot 模式左侧停靠 16/20/24 列侧栏（`raised.base` 背景、`padding_x(2)` 或窄宽度 `padding_x(1)`、顶部留白 1 行；顶部为选中 bot 显示名（粗白）与状态行，随后是空行、分区标题「机器人」、沿用两行排版的 bot 列表（显示名 + `[主]`，第二行状态 · id · role），底部固定显示连接状态与端点；总宽 ≥48 列默认显示，`Ctrl+B` 隐藏/恢复；窄于 48 列隐藏）；Workspace 模式保持右侧 42 列侧栏（>120 列停靠）与窄终端右侧浮层 + `scrim`。提示框对齐 opencode `prompt::editor`：内容表面 `raised.high`，顶部留白 1 行，文本区 `1..max(H/3, 6)` 行，随后留白 1 行与元信息行（左侧 bot 显示名 accent + `· 状态` 亮白 + 两个空格 + `DS-Bot` muted），左侧边框列 `┃` 为 accent 色且背景为页面底色，底边行 `╹` + 重复 `▀`（`▀` 前景 `raised.high`、背景页面底色）；输入为空且聚焦时显示 muted placeholder，禁用时在文本区显示本地化禁用原因。页脚左侧显示连接状态与端点 `base_url`（不含 token；已连接 muted，其余用连接语义色，按可用列宽截断），右侧为 opencode 风格按键提示（键名亮白、动作 muted、组间两空格）。会话流：用户消息为整行 `raised.base` 块（左侧 heavy `┃` 边框 accent 色，上下各 1 行留白，左内边距 2、右内边距 2，内容列宽 = 会话宽 - 5；Markdown 经 `wrap_line_spans` 预换行后每行补满整行背景与边框）；助手消息无角色标签前缀，左缩进 3 列，Markdown 预换行后每行保持缩进，底部追加一行 `bot 显示名 · DS-Bot` 元信息（流式状态统一在提示框上方固定状态行以 warning 色显示“生成中…”，不再写入消息 meta）；系统条目左缩进 3 列、muted 色，错误条目左缩进 3 列、error 色；条目间空 1 行。正文 Markdown 仍经 `tui-markdown 0.3.15` + syntect 高亮（覆盖全部角色、历史与流式条目；`mermaid` fenced code block 仍由 `src/tui/mermaid/`（移植自 anomalyco/opencode，MIT）绘制 flowchart/sequence/state/timeline/gitGraph/gantt，宽度不超过会话区，非法语法回退代码块，流式不完整输入不 panic；表格按内容列宽排版）；滚动范围/帮助滚动范围/弹层高度使用 ratatui `Paragraph::line_count` 与真实换行一致，避免底部/模态末尾不可达；离开底部后显示“有新内容”提示（`Ctrl+End` 回到跟随）。模态/帮助仍用 `Clear` 覆盖层并夹在可视区域内；帮助层先整屏 `scrim`（`NO_COLOR` 退回终端默认背景）再画帮助框，底层内容不在框外残留；80×24、窄终端与小高度均不 panic。连接失败/历史错误块仍放在会话时间线末尾以在跟随底部时可见。主题色板逐项对齐 opencode `opencode` 主题的 dark/light 表面与语义色（页面 / `raised.base` / `raised.high` / `raised.max`、border、accent、warning、success、error；含亮色主文本字段），`NO_COLOR` 时所有前景/背景退化为 Reset；语义色均配文字状态，不单独依赖颜色；服务端字段仍按单行清理与脱敏。启动配置错误为全屏错误页（保留可点击模式 chip，可切到另一模式的错误页）。
- Bot 模式渲染缓存与重绘节流：会话条目按 `EntryId` 缓存已渲染的 `Line`，缓存键含条目文本、`streaming` 标志、元信息标签（选中 bot 显示名）、会话区宽度、明暗模式与 `NO_COLOR`；宽度/主题/`NO_COLOR` 变化整体失效，流式条目文本或 streaming 标志变化时只重渲染该条目，非流式条目直接命中。事件循环用脏标记只在 bridge 事件、按键、粘贴、鼠标或缩放之后重绘，`poll` 超时空闲时不重画；流式 run 期间 `poll` 间隔 16ms，空闲 100ms。
- Bot 模式键位（工作区模式键位见上文）：全局任意状态（含 modal/help/配置错误）`Ctrl+C`：空闲或配置错误态立即退出 130，运行中首次取消当前生成、再次按退出 130；`Ctrl+V`/中键粘贴剪贴板文字或路径；`Ctrl+T` 全局切换工作区/Bot 模式，不取消服务端 run；普通且无活跃 run 时 `Ctrl+Q` 退出 0，有活跃 run/帮助/弹层时显示提示不退出（启动配置错误态 `Ctrl+Q` 退出 1）；`Ctrl+X` 在普通状态与任意 modal（含提交中）取消当前 run；`Ctrl+B` 在工作区宽终端隐藏/恢复右侧停靠侧栏、窄终端开关右侧浮层；在 Bot 模式显示/隐藏左侧机器人栏；`Esc` 关闭弹层/帮助/侧栏浮层或从自定义输入返回，绝不退出程序、不取消流；输入框中的 `q` 与可打印字符/CJK 是普通输入，不触发退出；普通模式下 `Enter` 发送输入（弹层内确认选项），`Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J` 在聊天输入插入换行；`Tab`/`Shift+Tab` 仅无活跃 run 时循环切换 bot（活跃时提示先取消，侧栏浮层打开时仍可用），`Ctrl+R`/`F5` 刷新列表并在可续流中断时续流，`Ctrl+L` 重载历史首屏（仅无活跃 run），`Ctrl+A` 在 pending 存在且 modal 已关闭时重开对应 modal；`↑`/`↓` 在多行聊天输入内跨视觉行移动光标，位于首/末行或单行输入时回落到按行滚动会话，`PageUp`/`PageDown` 翻页（`PageUp` 在顶部且有更早游标时加载更早历史），`Ctrl+End` 回到底部并恢复跟随；`F1` 开关帮助，帮助中 `Esc`/`F1` 关闭、`↑`/`↓`/`j`/`k`/`PageUp`/`PageDown` 滚动；`Esc` 在普通状态且无侧栏浮层时无操作。弹层打开时 `Ctrl+Q` 提示先关闭/取消；modal 内 `↑`/`↓`/`j`/`k` 等按上文，帮助/弹层打开时输入区显示禁用提示。
- 输入区：聊天输入使用自实现的多行编辑器 `MultilineInput`（保存原始文本与字节光标，`wrapped_lines` 按显示列宽切片，`cursor_line` 定位视觉行），支持可打印字符（含中文/CJK 与 `q`）、`Backspace`/`Delete`/`←`/`→`/`Home`/`End`（视觉行首尾）与 `↑`/`↓` 跨视觉行移动；超长文本按当前可用列宽（扣除侧栏、页边距、边框与内边距）换行，提示框高度随视觉行数增长并滚动到光标所在行；`Tab`/`PageUp`/`PageDown`/`F1`/`Esc` 等不插入输入；工作区模式与 Bot 模式均支持鼠标：滚轮滚动、左键点击侧栏/提示框/模态按钮、点击折叠条目展开/收起、点击首页左下角“对话 / Bot”或页脚模式 chip 切换、点击输入框定位多行光标（工作区含模型按钮，见上文鼠标节）。弹层自定义回答仍用 `tui-input 0.15.6` 单行编辑（`InputState`）。启用 bracketed paste 并处理 `Event::Paste`：聊天输入保留换行（先经 `clipboard::normalize_pasted_text` 把 file URI、带引号或转义的已存在路径规整为本地路径，再经 `sanitize_display_text` 清理控制符/Tab 后插入，绝不把粘贴换行当 `Enter` 触发发送），弹层自定义输入仍把换行/控制符折叠为空格（提交中/其他 modal/帮助忽略）。`Ctrl+V` 或中键通过系统已有的 `wl-paste`（Wayland 优先）或 `xclip`（X11 回退）读取剪贴板：`text/uri-list` 转本地路径，图片（png/jpeg/webp/gif）写入 0600 临时文件并插入其路径，其余 UTF-8 文本直接插入；读取限时 750ms、最大 4 MiB，缺少工具或读取失败时忽略。全部 UI 字符串走 `tui` 分组 i18n，支持 zh-CN/en；帮助层显示 Ctrl+B、多行换行键、端点 `base_url`、OSC 开关状态与已知限制。弹层显示时（含帮助打开期间收到 `human.required`）键盘分发优先于帮助层，`Esc` 先关弹层。
- 展示安全：`sanitize_display_text` 统一 `\r\n`/`\r` 为 `\n`、保留换行、Tab 转 4 空格、移除 C0 控制字符（含 ESC）、DEL、C1 控制字符与 bidi 控制符（U+061C、U+200E/U+200F、U+202A..U+202E、U+2066..U+2069），限制 2000 行/200,000 字节，超出追加本地化截断提示；保留普通 Unicode（中文等）交给 ratatui 换行。服务端来源文本（错误细节、pending summary、modal 选项文本等）先经 `SecretRedactor::redact` 脱敏，再经 `sanitize_display_text` 清理后显示；bot 列表/页脚/侧栏/notice/帮助层的服务端或配置字段（display_name/id/role/preferred bot wanted/endpoint）同样经过单行清理与脱敏，端点展示前去掉 URL userinfo；标题与指引为固定本地化文案；token 永不进入 UI、OSC 或日志。

**Ghostty OSC 7501 Program Status 契约**

- 线格式（实现于 `tui/osc7501.rs`）：`ESC ] 7501 ; body ESC \`（ST 为 `ESC \`，不用 BEL），`body` 为 `:` 分隔的 `key=value`；每条报告整体替换记录，因此每条都必须带 `app=bot-glance`；规范字段顺序为 `state=<idle|working|blocked|done|error>:app=<app>[:kind=<permission|question|auth>][:progress=<0..100>][:title=<b64>][:msg=<b64>]`（满足 `state=...:app=bot-glance[:kind=...][:title=...][:msg=...]`；TUI 的 tracker 恒不发送 `progress`）。不做 capability 探测（不发 `state=?`），不实现也不发送 `state=clear`；正常退出、错误、信号退出都不发 clear，done/error 留给用户。
- 校验与上限：`app` 必须非空、≤32 字节且逐字节匹配 `[A-Za-z0-9_.+-]`；`kind` 仅 `blocked` 允许且仅 `permission`/`question`/`auth`（非 blocked 携带 kind 或非法 kind 值整条拒绝；blocked 可不带 kind 并省略字段）；`progress`（u8）仅 `working`/`blocked` 允许且 `0..=100`（`idle`/`done`/`error` 携带、或 >100 均整条拒绝）；`title` 文本经 sanitize 后按 UTF-8 字符边界截断到解码 192 字节、标准 base64 带 padding，编码后长度 >256 则整条拒绝；`msg` 解码上限 2048 字节、编码上限 2732 字节；空/全空白字段省略；整条序列 UTF-8 字节数 >4096 则整条拒绝；任何非法组合整条返回 `None`，调用方跳过整条写入，绝不截断或输出半条记录。
- `sanitize_program_text`：把这些字符替换为空格：`U+0000..=U+001F`、`U+007F..=U+009F`、bidi 控制符 `U+202A..=U+202E` 与 `U+2066..=U+2069`；随后把空白连续段折叠为一个 ASCII 空格并去除首尾空白（`split_whitespace().join(" ")`）。`truncate_utf8` 按字符边界累加 UTF-8 长度，不超过预算、不切多字节字符。
- 状态推导与 kind 映射（`OscTracker`）：`BlockedInfo.kind` 映射 `approval`→`permission`、`question`→`question`、`view`→`question`、`secret`/`browser_hold`→`auth`、未知 kind 按 `can_respond_via_api` 映射 `question`/`auth`；`BlockedInfo.summary` 与 `Failed.msg` 先经 `SecretRedactor` 脱敏后传入，空则省略 msg。优先级：有 `pending` → `blocked`（清旧终态，`msg=summary`）；否则 `busy` 或 live `Working` → `working`；否则按本轮 live 状态：`Completed`/`Failed` 在已观察到本轮 live `Working` 时分别给出 `done`/`error`（`done` 不带 msg，`error` 带脱敏消息），未观察到 live `Working` 的投影/历史状态给出 `idle`；`Stopped`/`Interrupted` 清 latch 与终态并给出 `idle`；无 live 轮次时保持已记录的终态（`done`/`error`）或 `idle`。latch 只在 live 轮次处于 `Working` 时置位（连接、catalog、历史加载等 `busy` 只给出 `working`，不置位）；`begin_round()` 在新发送时清 latch/终态/去重标记并递增轮次 epoch。
- 终态持久与去重：同一 epoch 内终态一旦写入即保持，重复的 `Completed`/`Failed` 或后续无 `live_round` 的 `sync_osc`（如 `StreamFinished`、其他 UI 变化）不会把 `done`/`error` 改回 `idle`；仅 `begin_round()`、`switch_bot()`、`blocked` 或 `Stopped`/`Interrupted` 清除终态。去重键为 `(round_epoch, 完整序列)`：同一 epoch 相同序列只写一次；编码失败不写入也不改变去重记录；`begin_round()`/`switch_bot()` 递增 epoch 并清去重记录，因此新一轮得到相同 done/error/idle 序列不会被吞掉。切换 bot 时 `switch_bot(bot_key, title)` 重置 latch/终态/去重并固定产出一条带新 `title` 的 `idle`（无选中 bot 时省略 title）。
- 标题与消息内容：`title` 取当前选中 bot 的显示名（去空白 `name`，空时用 `id`；无选中 bot 省略），`blocked` 的 `msg` 取脱敏后的 `pendingAction.summary`（空省略），`error` 的 `msg` 取脱敏后的失败消息/本地化 fallback，`working`/`idle`/`done` 不带 msg；TUI 不发送 `progress`。配置错误全屏态不产生任何 OSC 序列。
- 门控与写出：`supports_program_status(stdout_is_tty, env_lookup)` 仅在 stdout 是交互 TTY 且环境变量 `BOT_GLANCE_PROGRAM_STATUS` 未关闭时为真。环境变量语义对齐参考实现 `isEnvTruthy`（**不做 trim**）：未设置或精确空字符串 `""` → 开启；其他非空值转小写后**精确等于** `1`/`true`/`yes`/`on` → 开启；其余（含 `0`/`false`/`no`/`off` 及其大小写、带首尾空白的 `" yes "`、纯空白、未知拼写）→ 关闭。`StatusEmitter` 只在 stdout 为 TTY 且门控开启时写出：`write_sequence` 锁 stdout 执行 `write_all` 与 flush，写入失败忽略不 panic；只能在主事件循环线程、`terminal.draw(...)` 完成之后写出（`ratatui` 的 `draw` 已 flush backend，不得在之后再次调用 `Terminal::flush()`，否则空缓冲会擦屏）；多条序列按产生顺序写出。首次正常启动在进入事件循环首帧后先写出初始 `idle` 与随 catalog 请求的 `working`。OSC 序列写入不受 `NO_COLOR` 影响，不受失焦/重绘影响，退出不额外清理。

**模块边界与测试验证**

- `scripts/check-module-boundaries.mjs` 对 15 个领域模块文件（含 `src/ds_bot.rs` 与 `src/i18n/{mod,locale,message}.rs`）检查禁止依赖 GTK/WebKit/GLib/GIO/`gtk4_layer_shell`/widget/main_window/tray；同时递归扫描 `src/tui/**/*.rs`：禁止 `gtk4::`、`webkit6::`、`gtk4_layer_shell`、`gio::`、`glib::` 与 `crate::{main_window,tray,widget,pet,blur,style,onboarding,dsh_client,session_tracker,retry,file_watch,main}`，`crate::` 引用只允许 `crate::{ds_bot,config,i18n,auth,tui}`。`scripts/check-i18n.mjs` 增加 `tui` 字典组与 `src/tui/**` 归属校验。
- 单元测试（离线、不依赖真实 DS-Bot）：
  - `src/ds_bot.rs`：既有 `list_bots`/`send_message`/`resolve_binding` 测试保留；mock `TcpListener` HTTP 测试覆盖 `health`/`bots`、历史游标编码与 `limit` 夹取、错误体 `{error:{code,message}}` 与 401/403/429/500、SSE 增量解码（单字节/中文多字节跨 chunk、CRLF、注释、多行 data、缺省 event、id 持久、半帧 EOF 丢弃、非法 UTF-8）、run 事件解析（含各 `pendingAction`/`options`/缺失 `canRespondViaApi`/未知事件）、`send_message_stream` 的请求头/body/非 SSE content-type、`subscribe_run_events` 的 `Last-Event-ID`、`fetch_run`/`cancel_run`、`respond_run` 四种载荷形状与 403/409 错误保留 code、token 不进入 Debug/错误文本。
  - `src/tui/osc7501.rs` 与 `status.rs`：精确 OSC 字节序列、标准 base64、空字段省略、app/kind/progress 校验与整条拒绝、title/msg 解码/编码上限与 UTF-8 字符边界截断、sanitize（控制/bidi/空白折叠）、状态优先级、latch（未观察 live working 不报 done/error）、终态持久（重复 observe 不回到 idle）、`begin_round` 新轮次同结果不被去重吞掉、`switch_bot` 强制 idle 新 title、blocked→resumed→working 与去重、TTY 与 `BOT_GLANCE_PROGRAM_STATUS` 精确真值/不 trim 语义、`StatusEmitter` 禁用不写、启用写完整序列并 flush、写失败不 panic。
  - `src/tui/app.rs`：多行输入的 Shift/Ctrl/Alt+Enter 与 Ctrl+J 换行不触发发送、普通 Enter 仍发送保留换行的文本；`Ctrl+B` 在宽终端切换停靠隐藏、在窄终端开关浮层、Esc 关闭浮层；↑/↓ 优先在输入内跨行移动光标；连接/重试/失败映射；bot 首选 id/name/缺失回退/空列表/选中状态来源（未选中不伪造等待/错误）；切 bot 重置与 OSC idle+title；首屏历史完成前禁止发送、历史首屏替换/更早页前置/`Ctrl+L` 去掉已入历史的本地条目/活跃期间 `PageUp` 与 `Ctrl+L` 限制；ActiveRun 各阶段与 `StreamOpened`/`run.started`/`delta`/`human.required`/`run.resumed`/终态/`SendFailed`/`StreamInterrupted`/`StreamFinished`/`CancelFinished`/`RespondFinished` 转移（含请求/epoch 匹配、迟到事件忽略、重复 seq 忽略、无 live working 不报 done/error、`Modal` 各 kind/自定义/不可用/409 清理/403 不伪装成功、`Ctrl+X` 在 modal 中取消、无 runId 本地中止、输入框 `q` 不退出、`Ctrl+Q`/`Ctrl+C` 退出码、`Esc` 语义、OSC 顺序与脱敏）。
  - `src/tui/config.rs` / `error.rs`：配置路径规则、文件缺失回退且不写盘/不创建目录、候选 home 与 token 必需、`pet.ds_bot_enabled=false` 不阻断、端点优先级、非法端点映射且不泄漏原值、坏 TOML 映射 `Config(Invalid)` 且结果/渲染不含 token 源行；`UiError` 各状态/code 到本地化 key 与指引的矩阵、`Config` 无 detail、`SecretRedactor` 已知 token / `dsb_live_` 形状 / `ds_bot_token` 赋值 / 控制与 bidi 清理 / 截断 / 幂等。
  - `src/tui/bridge.rs`：事件 id 解析 `<runId>:<seq>`/`:final` 与重放 seq 去重；catalog 重试分类（仅 Network/429/5xx）；续流错误停止分类（401/403/404）；终态 `RunView` 到合成事件的映射。
  - `src/tui/native.rs` / `native_bridge.rs`：折叠事件分类与归约（`system/message`→SystemPrompt、非用户 source 的 `user/message`→ContextInjection、`assistant/message` reasoning→Thinking 与 text→助手回复、`tool/call`/`tool/result` 按 callId 合并及 `meta.diffs`/write-edit 回退生成 CodeEdit、`reasoning-delta` 流式思考、`entry_meta`/`expanded_entries`/`toggle_entry_expanded`）；ModelCatalog/WorkspaceRegistry/SessionInfo 解析与分组、`is_unclassified`/未分类判定、显式目录确认“是/否”与 `workspace/create`/未分类转移、模型与会话选择、session/follow snapshot/event/assistant-stream 归约与 seq 去重、审批/提问 waterfall 应答载荷与 clientId/eventId 绑定、连接错误脱敏映射与重试分类、命令→RPC 映射（session/create→selectModel→prompt 顺序、cancel、page、workspace/create、commands/list 与 commands/execute 及命令结果 notice）；不连真实 DSH。
  - `src/tui/render.rs`：截图式布局断言覆盖工作区首页 120×40 基准与自有 6 行 ASCII Art logo（`bot-glance` 字标、75 宽提示框、页脚、左下“对话 / Bot”两段式切换按钮与右下版本同处 `height-2` 行左右对称、末行留白）、工作区会话视图（用户块/助手 Markdown/模型与模式元信息）、宽终端工作区侧栏分组与未分类、窄终端 `Ctrl+B` 浮层/scrim、工作区各模态（模型/会话/目录/添加工作区/审批/提问）与鼠标命中区；以及 Bot 模式无顶栏的会话布局、170×45 左侧 24 列机器人侧栏停靠及 `Ctrl+B` 隐藏、80×24 左侧 24 列驻留与连接信息、Workspace 80×24 窄终端 `Ctrl+B` 浮层与 Esc 关闭/scrim、提示框左右边框与 `╹▀` 底边、多行输入使提示框从 5 行增长到 6 行并滚动显示文本与元信息行；用户消息预换行后每行保持整行 `raised.base` 背景与 `┃` 边框、宽度等于会话宽；助手消息预换行后每行保持 3 列缩进并带 `bot · DS-Bot` 元信息；生成中提示固定在提示框上方状态行单独断言；颜色断言覆盖侧栏/页面/`raised.high`/边框/底边/placeholder/禁用提示在 `NO_COLOR` 下全部 Reset；渲染缓存 500 条历史第二帧全部命中；流式条目文本变化或流式结束只重渲染该条；宽度、`NO_COLOR` 变化整体失效；表格行宽随会话区宽度变化并换行；单换行保留为独立行。
  - `src/tui/markdown.rs` / `mermaid/**`：标题/粗体/列表/链接/表格/行内代码/高亮代码块与四类角色的 Markdown 渲染；flowchart/sequence/state/timeline/gitGraph/gantt 至少各一例绘制为多行带色文本；非法语法回退代码块、不完整输入不 panic；移植自 opencode 的核心单测（敌意图表在时限内结束、状态折叠失败保留水平绘制、流式前缀/回退）随 `cargo test` 运行。
  - `src/tui/terminal.rs` / `input.rs` / `render.rs` / `mod.rs` / `src/main.rs`：恢复命令顺序含 `disable_raw_mode`/`DisableBracketedPaste`/`DisableMouseCapture`/`PopKeyboardEnhancementFlags`/`LeaveAlternateScreen`/`Show`/flush（含鼠标与键盘协议开启及日志条目数）；`RestoreOnce` 幂等；进入失败仍恢复一次；Drop/unwind/panic hook 恢复顺序；信号退出码映射；`tui-input` 单行（弹层）与 `MultilineInput` 多行键映射（含中文、`q`、换行键、跨视觉行上下移动、视觉行 Home/End、Backspace 跨行合并、非编辑键/Release 忽略）、`clipboard.rs` 的 file URI/引号路径规整与超时读取、`wrapped_lines` 按显示列宽硬换行与尾随空行、`wrap_line_spans` 拉丁词优先断行、CJK 宽度滚动与 UTF-8 安全光标；`ratatui::backend::TestBackend` 下 80×24 与窄/大尺寸绘制不 panic、各 i18n 文案/模态/帮助/配置错误/滚动渲染；`--tui`/`--tui <目录>` 参数与目录校验（非法目录/以 `-` 开头第二参数退出 2）、注入 env 运行配置解析、DS-Bot 绑定失败不阻断、`is_tui_invocation` 仅首参数识别 `--tui`。离线 mock DSH（RPC + `/api/remote.mux`）PTY 冒烟覆盖：120×40 首页布局与 opencode 基准一致、显式目录添加确认与“否”进入未分类、切到 Bot 配置错误页再经模式 chip 返回工作区、创建会话→prompt→回复、模型与会话列表渲染、鼠标点击侧栏/按钮/输入光标与滚轮。
- 验收命令（仓库根或经 `just project-task bot-glance`）：`just project-task bot-glance code-fmt`、`code-verify`、`ci`（含 `cargo test --all-targets`、`clippy --all-targets -D warnings`、模块边界与 i18n 检查、插件测试与 release 检查）以及根 `just check` 与 `just docs-check` 必须通过；`guix build --dry-run -L modules -e '(@@ (monorepo packages bot-glance) bot-glance)'` 可解析（新 crate 已进入 `Cargo.lock`；新增文件需在 Git 索引中才会被 `tracked-file-predicate` 收录）。隔离环境的 PTY 冒烟验证 `env -u DISPLAY -u WAYLAND_DISPLAY target/debug/bot-glance --tui`：进入/离开 alternate screen（`ESC[?1049h`/`l`）、恢复含 Show 光标（`ESC[?25h`）、出现 `ESC]7501;` 且带 `app=bot-glance` 且无 `state=clear`、无 token/`Bearer`/`Authorization` 输出；Ctrl-C 退出 130、Ctrl+Q 退出 0、SIGTERM 退出 143、非 TTY 退出 1 且无 ESC、参数错误退出 2；配置缺失但环境变量齐全时带 fallback 提示运行且不创建 `config.toml`；DS-Bot 绑定缺失时默认工作区仍可进入，切到 Bot 显示配置错误页。安全测试不向真实 bot/DSH 会话发送消息或应答 pendingAction。

**非目标与已知限制**

- Bot 模式不实现 DSH 原生会话创建/恢复/映射；工作区模式使用真实 DSH 原生 API，不在 DS-Bot 不可用时静默回退/伪造原生语义，Bot 模式也不回退到工作区；Bot 模式不做 `GET /v1/bots/{id}` 轮询（其他 bot 只有活动/空闲状态）。
- 不新增配置字段、不自动创建/改写 `config.toml`；不做配置/`ui.language` 热重载；不新增 C 系统库或 Node/JavaScript 运行时依赖；不改 GUI、插件与 web 插件行为；不修改 `references/` 或用户凭据。
- 工作区模式不支持附件/图片与文件上传/拖放、交互式命令补全与参数提示（支持本地斜杠命令与 DSH `commands/list`/`commands/execute` 执行；剪贴板图片只落为 0600 临时文件并插入路径，不直接上传）、自定义 agent/权限配置/会话重命名/删除/搜索、会话多选与编辑、右键菜单/双击/拖拽、opencode 会话/工作区之外的其他路由、Mermaid 六类之外的图形，以及自定义主题；模型选择为 `models/catalog` 提供的扁平/分组选择，不支持输入自定义模型 ID。
- Bot 模式不支持附件/图片上传（历史中的附件只显示计数提示；Markdown 图片语法也只显示文本回退）、历史搜索/编辑/删除、上述六类之外的 Mermaid 图、历史中本地条目与历史条目在服务端文本格式不一致时的强制去重（仅在角色+清理后文本精确匹配时合并）。两种模式共用鼠标能力，但仅限终端 SGR 鼠标事件，不支持终端外拖放或系统级惯性滚动。
- 工作区模式仅应答 `approval/request` 与 `user-questions/request` waterfall（`$events` 载荷带 `agentId` 不含 `sessionId`，按事件转发显示，不按当前会话过滤）；不处理 `secret`、`browser_hold`、`view`、隐私/本机审批等其他请求；`user-questions` 多选仅提供单选/自定义文本能力，自定义答案由服务端校验，失败如实显示；不把拒绝/失败伪装为成功或静默重试。
- Bot 模式不支持 `secret`、`browser_hold`、`view`、隐私/本机审批或 `canRespondViaApi == false` 的 API 应答；不绕过 DS-Bot 403 限制、不把拒绝/失败伪装为成功；`question` 的多选（`multiSelect` 不在 `pendingAction` 载荷中）v1 只发送单选项，自定义答案是否被接受由服务端校验（400 `api/invalid` 如实显示）；`view` 只提示到 DS Bot 界面处理。
- Bot 模式同一 TUI 同时只允许一个活跃 run；活跃期间禁止再次发送与 `Tab`/`Shift+Tab` 切换 bot；工作区模式允许按 DSH `mode=queue` 排队发送，`Ctrl+Q` 与 `Ctrl+N` 在运行中/活跃运行中按界面提示阻止。取消 run 需要 `message` scope；429 只提示稍后重试（`DsBotApiError` 不携带 `Retry-After`）；可续流中断由 `Ctrl+R` 手动续流，不可续流中断清理活跃 run；取消时若尚未收到 `runId` 只本地中止流，服务端 run 可能仍在运行（UI 系统条目说明）。
- OSC 7501 不做 capability 探测、不发送 `clear`、不发送 `progress`（tracker 恒 None）、不使用 `id` 分记录、不做 tmux/screen DCS 包装；仅 stdout 为 TTY 且门控开启时写出；`BOT_GLANCE_PROGRAM_STATUS` 不做 trim；不支持通过配置键控制 OSC；正常退出不 clear；无能力终端忽略未知 OSC。
- 不新增版本号或发布流程改动；`CHANGELOG.md` 仅记录 `[Unreleased]`。终端 panic 恢复为尽力而为（依赖 panic hook 与 Drop 的幂等恢复）；SIGKILL 无法恢复终端；不引入隐藏 panic 行为开关。工作区模式不写 DSH cookie/配置、不改动 GUI/插件；真实 DSH 会话消息与审批仍依赖用户已有登录凭据与本机 `dsh web`。


## 5. 配置文件规范（现新增 `[backends]` 配置，见 §9）

配置文件路径：`${XDG_CONFIG_HOME:-~/.config}/bot-glance/config.toml`（不进 git；常驻 GUI 首次启动若不存在则自动写入带注释的默认配置；`bot-glance --tui` 只读已有文件，缺失时不创建、不写盘，回退环境变量与候选 DSH home，见 §4.10）。环境变量 `DSH_URL` 与 `DSH_HOME` 优先级高于配置文件；`BOT_GLANCE_LANG` 覆盖界面语言（§4.9）；`DS_BOT_API_ENDPOINT`、DS-Bot token 环境变量、`BOT_GLANCE_PROGRAM_STATUS` 与 `NO_COLOR` 见 §4.10 及 `docs/bot-glance/CONFIGURATION.md`。DSH 数据根目录优先使用非空 `$DSH_HOME`，未设置时回退到 `~/.dsh`；该路径解析遵循 DSH 源码 `resolveDshHome()` 的规则。此目录不作为 launch token 的来源，也不得把 `.credentials.yaml` 当成 Web 鉴权凭据。各字段的合法范围与热生效规则见 §4.6；`Config::load` 对越界值返回错误（不默默接受）。

`dsh.url` 统一保存为带尾斜杠的基址（如 `http://127.0.0.1:3080/`）：默认配置、Rust 加载（`parse_base_url`）与设置页读出/写回三种路径都归一到这一形态，文件里手写不带斜杠的地址仍可加载。

`[ui].language` 是界面语言：合法值 `"zh-CN"`、`"en"` 或 `"auto"`，默认 `"zh-CN"`（无配置、旧配置缺 `[ui]` 或缺键时按 `"zh-CN"`）；非法值使 `Config::load` 报错、启动回退默认 `zh-CN`。Rust 原生界面**重启生效**（热重载仅记提示重启的日志）；插件宿主每次请求解析，设置页保存后即时刷新。语言优先级为 `BOT_GLANCE_LANG`（非空）> 配置 `ui.language` > 系统/浏览器语言（**仅配置值精确为 `"auto"` 才探测**：Rust 取首个非空 `LC_ALL`/`LC_MESSAGES`/`LANG`，均未设置才看 `LANGUAGE` 的冒号列表；插件宿主先看 `X-Bot-Glance-Locale` 请求头、缺失降级 `Accept-Language`，再看宿主环境）> `zh-CN`；`C`/`POSIX`/未知语言回退 `zh-CN`。完整机制、字典与两端 API 见 §4.9。

登录引导 URL 位于 `${XDG_CONFIG_HOME:-~/.config}/bot-glance/launch-url`（`0600`，可整行粘贴 `dsh web` 的启动行）；DSH 签发的会话 cookie 由应用保存在同目录的 `session`（`0600`）。两者都不写入 TOML，也不进 git。

```toml
[dsh]
url = "http://127.0.0.1:3080/"
home = "~/.dsh"                 # DSH_HOME unset 时使用此默认目录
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
layer = "top"                  # "top" 或 "overlay"
size = 52
opacity = 0.92
long_press_ms = 280
pos_x = -1                     # -1 表示首次启动自动对齐主屏右下角
pos_y = -1
icon_path = ""                 # 可选：自定义 .png / .svg 路径，留空使用默认徽章
done_toast_secs = 6

[pet]
enabled = true                 # 桌面伴侣总开关：有可用桌宠素材显示桌宠，否则显示默认悬浮窗；false 全部隐藏
selected = ""                  # 可选：只显示指定 pet id；留空显示全部桌面可见宠物
assets_dir = ""                # 可选：含 config.jsonc 与 webm/ 的目录；留空先查 bot-glance 下载目录，再按 DSH profile 查找
layer = "overlay"              # "overlay" 或 "top"；桌宠窗口 namespace 为 bot-glance-pet
default_cwd = ""               # 可选：桌宠新会话默认工作目录（支持 ~）
auto_new_session_secs = 3600   # 桌宠绑定会话完成多久后再输入就开新会话（1..=86400）
ds_bot_enabled = false         # 装了 DS-Bot 插件时让桌宠绑定到某个 bot（不是 TUI 的开关，见 §4.10）
ds_bot_id = ""                # 绑定的 bot id 或名字；留空走原生会话
ds_bot_endpoint = ""          # DS-Bot API 地址；留空自动发现
ds_bot_token = ""             # DS-Bot token；留空读环境变量

[theme]
palette = "dsh"                # dsh/onedark/nord/solarized-dark/…/custom；选中即保存，DSH 主界面即时生效
variant = "base24"             # "base24" 或 "base16"
custom_colors = ""             # palette=custom 时启用的 16 或 24 色 JSON 数组串，留空合法

[ui]
language = "zh-CN"             # "zh-CN"、"en" 或 "auto"（跟随系统/浏览器语言）；重启生效

# 可选：桌宠 body 画布左上角相对主输出的逻辑像素，由拖拽/抛掷落定自动写回
# [pet.positions.main]
# x = 100
# y = 200
```

## 6. 全栈 Guix 与 `justfile` 工程规范

### 6.1 `manifest.scm`（全栈开发环境）

包含以下全部包，确保 `guix shell -m manifest.scm` 内无需依赖宿主系统库即可编译运行：
- `rust`, `rust:cargo`（如 Guix 默认 `rust` 版本低于 crate MSRV，在 `manifest.scm` 中显式选用更高版本 `rust` 变体，先在 Phase 0 实测验证）
- `just`, `git`, `pkg-config`, `gcc-toolchain`
- `gtk+`, `webkitgtk`, `gtk4-layer-shell`, `wayland`, `wayland-protocols`, `xz`, `libtiff`

### 6.2 `modules/monorepo/packages/bot-glance.scm`（全栈可复现打包）

- 使用 `(guix build-system cargo)` 与 Guix 新 Rust 打包模型的 `(cargo-inputs-from-lockfile "Cargo.lock")`（**严禁使用已废弃的 `#:cargo-inputs`**）。
- 源码使用 `(local-file %source-dir #:recursive? #t #:select? (git-predicate %source-dir))`，确保 `target/` 与 `references/` 不会被卷入构建上下文。
- 在自定义 `install-extras` / `wrap` 构建阶段中：
  1. 安装 `assets/bot-glance.desktop` 到 `$out/share/applications/bot-glance.desktop`，并安装 `assets/bot-glance.svg` 与 `assets/bot-glance.png` 到 `$out/share/icons/hicolor/{scalable,512x512}/apps/`。
  2. `cargo-build-system` 不会自动执行 `glib-or-gtk-wrap`：显式加入 `glib-or-gtk-compile-schemas`、`glib-or-gtk-wrap` 阶段，并追加 `wrap-program` 封装 `$out/bin/bot-glance`。`XDG_DATA_DIRS`、`GTK_PATH`、`GIO_EXTRA_MODULES` 由 `glib-or-gtk-wrap` 收集；`wrap-program` 里把 `GUIX_LOCPATH` **覆盖**为 `glibc-utf8-locales/lib/locale`（真实目录，见 §2 规则 6），并补 `GUIX_GDK_PIXBUF_MODULE_FILES`（`gdk-pixbuf` 与 `librsvg` 的 `loaders.cache`，PNG 与 SVG 图标才读得出来）。使 `just pkg-build` 产出物可直接脱离 `guix shell` 独立运行。
  3. 打包的 `inputs` 至少有 `gtk`、`webkitgtk`、`gtk4-layer-shell`、`wayland`、`librsvg`、`glib-networking`、`gdk-pixbuf`、`bash-minimal`、`glibc-utf8-locales`；`native-inputs` 有 `pkg-config`、`wayland-protocols`；`#:tests? #f`（测试要真实显示与 dsh web）。
- 插件目录在 `install-bot-glance-dsh-plugin` 阶段装入 `$out/share/bot-glance/plugin/`：除 `cordis.patch.yml`、`package.json` 与既有 `lib/*.js` 外，必须包含 `lib/i18n.js` 与 `lib/i18n/{zh-CN,en}.json`（或改为 `copy-recursively` 整个 `lib/`；`package.json` 的 `files` 白名单已覆盖 `lib`，§4.9）。

### 6.3 `justfile`（Agent 与开发者统一入口）

`justfile` 需自动检测 `$GUIX_ENVIRONMENT`：若已在 Guix shell 中则直接执行命令，否则自动前缀 `guix shell -m manifest.scm --`。recipe 统一命名为 `<域>-<动作>`（小写 kebab-case，`just --list` 按域分组）：域为 `env`、`code`、`app`、`test`、`pkg`。必须提供以下 recipe：

| Recipe | 作用 |
| :--- | :--- |
| `just env-shell` | 进入 Guix 开发环境 |
| `just env-probe` | 查看工具链版本 |
| `just code-check` | 运行 `cargo check` |
| `just code-clean` | 清理构建产物 |
| `just code-fmt` / `just code-fmt-check` | 格式化 / 检查格式 |
| `just code-arch` | 运行模块边界、私有写入契约与多语言防硬编码检查（`scripts/check-module-boundaries.mjs`、`scripts/check-private-write-contract.mjs`、`scripts/check-i18n.mjs`） |
| `just code-lint` | 运行 `cargo clippy --all-targets -- -D warnings` |
| `just code-test` | 运行全部测试 |
| `just code-verify` | 提交前检查：格式 + 架构/多语言检查 + lint + 测试 + check（`code-fmt-check`、`code-arch`、`code-lint`、`code-test`、`code-check`） |
| `just app-build` | 编译 release 二进制 |
| `just app-run *ARGS` | 构建并运行 debug 版（构建在 Guix 环境里，二进制在普通环境执行；日志只输出 warning 及以上）；加 `--debug` 时停掉现有实例并以 `BOT_GLANCE_DEBUG=1 --open-main` 启动（完整日志、页面 console、崩溃报告），即 `just run --debug` |
| `just app-run-release *ARGS` | 构建并运行 release 版（同上） |
| `just app-debug *ARGS` | 调试模式运行 release（`BOT_GLANCE_DEBUG` 默认 `1`，`RUST_LOG` 默认 `debug`；普通终端执行） |
| `just test-blur` | 毛玻璃视觉验收（需要 `grim`） |
| `just test-live *FILTER` | 真机测试（编译后串行运行匹配 `FILTER`（默认 `live_`）的忽略测试；需要 `BOT_GLANCE_TEST_LAUNCH_URL_FILE`、niri 与可登录的 dsh web；普通终端执行） |
| `just pkg-build` | 构建 Guix 包 |
| `just pkg-install` | 安装 Guix 包到当前 profile |

## 7. 分阶段实现与原子 Commit 计划

**严格执行纪律**：按以下顺序逐个里程碑推进。每个里程碑完成后，**必须先跑通对应的验证命令与 `just code-verify`**，确认无编译警告、无测试失败后，立刻用规范的 Conventional Commit 消息执行一次 `git commit`，再进入下一里程碑。禁止把多个里程碑攒成一个大 commit。

### Milestone 0：环境初始化、Guix 清单、justfile 与 DSH 源码勘探
- **交付物**：初始化 git 仓库、`.gitignore`（含 `target/`、`references/`、`*.local.toml`）、`manifest.scm`、`justfile`、最小可编译 `Cargo.toml` + `src/main.rs`；以本机安装的 DSH 包源码为准（可选 clone 至 `./references/dsh/`）并产出 `./references/DSH_API_NOTES.md`（不进 git，记录真实接口与 `gtk4` 版本探测结果）。
- **验收**：`just env-probe` 输出完整版本清单；`just code-verify` 通过。
- **Commit**：`chore: bootstrap Guix manifest, justfile, and Rust project skeleton`

### Milestone 1：配置系统、DSH 登录引导与会话凭据、5 次线性退避状态机
- **交付物**：`src/config.rs`、`src/auth.rs`、`src/retry.rs` 及完整单元测试。
- **验收**：单元测试覆盖：`DSH_HOME` 环境变量覆盖配置、未设置时 DSH Home 回退到 `~/.dsh`、坐标回写保留其他字段、launch URL/token/会话 cookie 日志脱敏、launch URL 文件缺失或权限不安全时报错、`Set-Cookie` 解析与会话文件 `0600` 读写、5 次退避间隔严格等于 `[5, 10, 15, 20, 25]` 秒且每次重试回调触发重新读取凭据。`just code-verify` 通过。
- **Commit**：`feat(core): add TOML config, DSH launch URL reader, and 5-step linear retry`

### Milestone 2：原生 DSH HTTP 与事件流客户端
- **交付物**：`src/dsh_client.rs`（严格依据 `./references/DSH_API_NOTES.md` 实现），支持健康检查、携带本地路径新建会话、监听会话 `Working / NeedsInput / Error / Done` 状态。
- **验收**：单元测试覆盖提示词拼接与事件反序列化；在隔离的真实 `dsh web` 实例（或 mock server）上验证登录交换、鉴权、事件流与会话创建可用。`just code-verify` 通过。
- **Commit**：`feat(dsh-api): implement native DSH session and event stream client`

### Milestone 3：单实例 Application 与 CLI IPC 路由
- **交付物**：`src/main.rs` 接入 `gtk4::Application` 单实例、日志初始化（含 token 脱敏检查）、`--open-main` / `--open-session` / `--toggle-prompt` / `--quit` 指令分发。
- **验收**：重复启动 `bot-glance` 不会产生第二个进程，CLI 子命令能被主进程准确接收并打印日志。`just code-verify` 通过。
- **Commit**：`feat(app): add single-instance GtkApplication and CLI IPC routing`

### Milestone 4：自持毛玻璃模块（GTK 4.24 CSS / Wayland FFI 自适应）
- **交付物**：`build.rs` + `src/blur.rs` + `src/blur/wayland.rs`，根据 `gtk4` 版本自动走 GTK 4.24 原生 CSS `backdrop-filter` 或 `< 4.24` 的 `ext-background-effect-v1` 客户端绑定（经 `wayland-scanner` 生成的头文件与类型安全 C shim 调用；含独立 `wl_event_queue`、固定大区域、map 时登记、无协议时优雅降级）。
- **验收**：启动日志准确打印所用 blur 后端及合成器当前是否提供 blur；`just code-test` 在 Wayland 环境下验证窗口映射后登记成功、hide/show 后保持、销毁后释放；测试窗口的 layer namespace 不命中任何合成器 blur 规则（等效于关闭 niri 全局 blur，且不改动 niri 配置）时，`just test-blur` 用 `grim` 截图证明毛玻璃窗格的高频能量显著低于对照窗格。`just code-verify` 通过。
- **Commit**：`feat(blur): add self-contained background blur with GTK version detection`

### Milestone 5：延迟加载 WebKit6 主窗口与 10 分钟空闲销毁
- **交付物**：`src/main_window/{mod.rs,webview.rs,error_page.rs}`，实现主题化的双层透明、自持 blur、凭据自动登录、会话直达、重试中/5 次失败后错误页、快捷键、关闭隐藏 + 可配置 10 分钟空闲销毁 WebView；`src/debug.rs` 与 `--status` / `--eval` 调试手段；调试手册在 monorepo 仓库根的 `.agents/skills/debug-main-window/`；`just test-live` 覆盖的真机验收测试。
- **验收**：
  1. 仅启动悬浮窗模式时不产生 `WebKitWebProcess`。
  2. 打开主窗口后正常加载完整 DSH WebUI，背景透明 + 毛玻璃生效，亮色与暗色主题下文字都清晰（`live_light_theme` 在亮色主题下截图，截图落在 `target/live-shots/`）。
  3. 临时把 `idle_destroy_secs` 设为 `5` 测试：关窗 5 秒后 WebKit 进程消失，内存回落；再次打开主窗口能重新加载恢复。
  4. 停掉 `dsh web` 验证 5 次重试后才展示错误页，点击“立即重试”可恢复。
  5. `just code-verify` 通过；`just test-live` 的 `live_light_theme`、`live_main_window`、`live_page_crash`、`live_page_failure` 与 `live_retry_then_error_page` 在真实合成器上通过（各自使用隔离的配置目录，不读用户自己的凭据；每个测试结束时销毁主窗口，WebKit 的进程随之退出，不留给下一个测试；截图落在 `target/live-shots/`）。
- **Commit**：`feat(main-window): add lazy WebKit6 main window with blur, idle teardown and debug switches`

### Milestone 6：原生桌宠悬浮窗、左键长按自由拖动与自定义图标位
- **交付物**：`src/widget/{mod.rs,pill.rs,drag.rs}` 与共用的 `src/style.rs`，实现 `gtk4-layer-shell` 角落悬浮的透明徽章、6 种状态视觉、左键长按自由拖动任意位置 + 屏幕钳制 + 自动持久化坐标、右键菜单、自定义 PNG/SVG 图标加载。
- **验收**：悬浮窗常驻不抢焦点；左键长按在**每一种状态下**（包括没有动画的空闲、完成、出错）都能拖到屏幕任意位置，松手后位置写进配置、重启保留；配置自定义 PNG/SVG 可正常渲染；关掉主窗口后常驻内存保持在低位（无 WebKit 进程）；亮色与暗色主题下徽章的底色都对。`just test-live live_widget` 在真实合成器上通过（当前活动工作区里有窗口正好占满整个输出时测试会如实跳过，换到普通窗口所在的工作区再跑），并把变异验证做一遍——把描边画到窗口外、让窗口层不透明、去掉启动时的首次刷新、打乱汇总优先级、指针移动不请求重绘、把消费移动挂回 `update`，每一个都必须让测试失败。`just code-verify` 通过。
- **Commit**：`feat(widget): add native layer-shell ambient widget with long-press drag`

### Milestone 7：DSH 设置插件、快捷输入面板、文件拖放（路径直传）与会话状态提醒
- **交付物**：
  1. **DSH 设置插件**：`plugins/bot-glance-dsh-plugin/`（纯 JS 无构建），装进 DSH 后在 WebUI 设置里出现「桌面伴侣」页，图形化查看与修改 `config.toml` 的全部配置（DSH 连接、主窗口、悬浮窗）；契约、校验范围与热重载见 §4.6。它落实 §2 规则 7「与 DSH 通信首选做插件」。
  2. `src/widget/{prompt_panel.rs,toast.rs}`：左键短按（及 `--toggle-prompt`）展开/收起原生输入面板（`KeyboardMode::OnDemand`，收起恢复 `None`）、拖入文件自动提取绝对路径并作为标签附加、`Enter` 提交新建 DSH 会话（走连接桥现有的 `QuickPrompt`）、`Esc` 收起、右上角关闭按钮与点击面板外部失焦同样收起；监听 `NeedsInput / Error / Done` 弹出原生提醒条（`Done` 按 `widget.done_toast_secs` 自动淡出，`NeedsInput/Error` 留到点击或关闭），点击提醒条在主窗口直达对应会话。悬浮窗位置考虑 toast 的摆放，不超出屏幕。
- **验收**：
  1. 在隔离的 DSH 实例里装上插件：设置页读到全部字段；改一项立即生效的配置（如 `widget.size`）保存后，运行中的 bot-glance 立刻按新值变化；只影响启动的配置（如 `main_window.open_on_startup`）写进文件、下次启动生效；`config.toml` 同步更新且手写其它键保留；不合法的值在页面里就被拦下，不会把坏配置写进文件；无 cookie 或恶意 Origin 的请求被拒（401/403）。
  2. 左键短按悬浮窗弹出输入框并获得焦点，`Esc` 收起且交还焦点；`--toggle-prompt` 也能展开/收起。
  3. 从文件管理器拖入本地文件到悬浮窗，正确显示路径标签，输入提示词提交后 DSH 成功新建会话并开始工作。
  4. 会话触发提问/出错/完成时悬浮窗状态与提醒条准确响应，点击可直达主窗口对应会话；`Done` 提醒按 `done_toast_secs` 自动消失。
  5. 真机跑 `just test-live live_widget`：M6 的断言仍通过，并覆盖配置热应用（`apply_config` 改大小/位置）与面板显隐（`niri msg --json layers` 能看到面板 layer 出现/消失）。
  6. `just code-verify` 通过。
- **Commit**：先 `feat(settings): add DSH plugin with a graphical settings page`，再 `feat(widget): add quick-prompt panel, file drop, and session notifications`

### Milestone 8：全栈 Guix 打包、桌面入口与 README
- **交付物**：`guix.scm`（`cargo-inputs-from-lockfile` + `wrap-program`）、`assets/bot-glance.desktop`、`README.md`（安装、Guix 构建、配置说明、niri 快捷键绑定示例）。
- **验收**：`just code-verify` 通过；`just pkg-build` 构建成功且生成的二进制脱离 `guix shell` 可直接运行；`git status` 干净且无任何凭据或 `references/` 文件被跟踪。
- **Commit**：`build(guix): add full-stack guix.scm package, desktop entry, and README`

### Milestone 9：不依赖 Electron 的原生桌宠（dsh-pet 的功能由本项目自行实现）
- **目标**：[dsh-pet](https://github.com/PC2005-cloud/dsh-pet) 是 DSH 的桌宠插件，但它的桌面形态是 Electron 窗口，在 Wayland 上必须走 XWayland，置顶、定位、点击穿透在原生 Wayland 下都不可用。本项目把它提供的桌宠体验**全部用自己的原生栈重新实现**（GTK4 + `gtk4-layer-shell`，零 WebView、零 Electron），挂在 M6 的悬浮窗上。它排在打包（M8）之后：先让本体可用。
- **范围**（以动手时 dsh-pet 的功能清单为准；动手前把它的仓库 clone 到 `./references/dsh-pet/`，逐项核对）：透明动画素材的播放与状态驱动（待机与随机小动作、按 DSH 会话工作状态切换、点击回应、拖拽与抛掷的物理、睡觉、事件类动画）、气泡与碎碎念、多开、每只的大小与位置配置、自定义素材（pet pack）。语音、余额、天气、待办与笔记、聊天这些联网或依赖模型的能力，按 dsh-pet 的真实接口逐项评估后再决定是否纳入。动手时在本条目下拆成子里程碑，每个子里程碑一次提交。
- **已核实的事实**（dsh-pet v0.4.14，2026-12-12 发布）：
  - 素材：115 段 WebM，`640×360`、24fps、约 10 秒，VP9；透明通道按 WebM `AlphaMode=1` 放在逐帧的 BlockAdditional 里，不是双画面。清单是插件包里的 `assets/config.jsonc`（JSONC，带注释），没有独立的 manifest 文件，文件名就是动画名。
  - `工作状态-*` 六段动画分别对应思考、忙碌、出结果、等待、成功、出错，与 §4.4 的六种状态可以直接对上。
  - 动画选择、状态折叠、物理、多屏几何这些纯逻辑在它的 `src/shared/`，代码是 MIT，可以移植。
  - 它自己的进程间通道只有挂在 DSH Web 服务上的 HTTP（前缀 `/dsh-pet-7340`，状态靠 `GET /state` 长轮询，没有 SSE 或 WebSocket）；Cordis 服务只在 DSH 页面内可用，进程外拿不到。
  - 许可：**代码 MIT；素材按 CC BY-NC-SA 4.0**（署名、非商业、相同方式共享），并约定二创在公开渠道要附原作者仓库地址。
- **硬性约束**：
  - 不依赖 Electron、XWayland、WebView；不修改 DSH 本体。
  - **素材不进本仓库、不随本项目的包分发**：运行时只读用户本机文件——自动查找已安装的 dsh-pet 插件目录（`$DSH_HOME/profiles/web/node_modules/dsh-pet/assets` → `desktop` → 其余 `profiles/*` 按名排序取首个有效），或配置里指定的素材目录 `pet.assets_dir`（绝对路径或 `~` 开头；非空但无效时直接失败并退回徽章，不继续自动搜索）。用户数据根优先非空 `DSH_PET_DATA_DIR`，否则 `$DSH_HOME/dsh-pet`：主用户动画覆盖 `main-animation/webm/<动画名>.webm` 优先于包内 `webm/`；pet pack 配置在 `pet/<前缀>-config.json(c)`，专属动画根为平铺的 `pet/<前缀>-animation/<动画名>.webm`。找不到素材时桌面伴侣显示默认悬浮窗（徽章形态）；`pet.enabled = false` 时关闭整个桌面伴侣，并记一条说明。
  - 署名：桌宠形象与动画素材来自 dsh-pet v0.4.14（附仓库 `https://github.com/PC2005-cloud/dsh-pet`）；dsh-pet 的代码采用 MIT 许可，素材按 CC BY-NC-SA 4.0 授权（署名、非商业、相同方式共享）；本项目仅在运行时读取用户本机已安装的 dsh-pet 素材及用户通过设置页下载的素材，素材未随本程序分发。README、桌宠右键菜单「关于」与 DSH 设置页桌宠分组底部静态说明三处展示（设置页说明不是 schema 字段，不随保存覆盖）。
  - **pet pack 契约（与上游差异，D10）**：`$DSH_HOME/dsh-pet/pet/` 下仅扫描普通文件 `<前缀>-config.json(c)`（符号链接忽略），按文件名 UTF-16 码元序处理，同前缀后出现者覆盖前者，解析失败跳过并告警一次；前缀必须为合法 pet id（防路径逃逸）。非 main 条目严格隔离素材根：无论专属目录是否存在都只查 `pet/<前缀>-animation/` 平铺文件（无 `webm/`/`mov/` 子目录），缺失绝不回落主素材链；宠物 id 跨条目全局去重；`pets` 缺失/为空/全部被跳过时，main 条目沿用上游回退内置默认宠物，**非 main pack 条目整条跳过并告警，不克隆 `id="main"`**（不采用上游“专属目录不存在时回落主链”与“pack 全跳过时克隆 main”的行为）。
  - 解码后端已由探针确定（2026-12-15，GTK 4.22.1 + GStreamer 1.28.9；探针工程与数据在报告 `.agents/workfile/scout/m9-pet-playback.md`，不进仓库）：
    - 普通 `vp9dec` / `avdec_vp9` 会丢失 alpha（背景变不透明黑）。必须用 `gst-plugins-bad` 的 `vp9alphadecodebin`（`codecalpha` 插件），并在 `matroskademux` 之后加 caps 过滤器 `video/x-vp9,codec-alpha=true,alignment=super-frame`。
    - 管线：`filesrc ! matroskademux ! video/x-vp9,codec-alpha=true,alignment=super-frame ! vp9alphadecodebin ! videoconvert ! video/x-raw,format=RGBA ! appsink`（`sync=true, max-buffers=2, drop=true`）。解码出的 RGBA 做 `alpha < 8 → 0`（素材透明区残留 alpha=1/255，不修正时亮背景 57.6% 透明区像素暗 1 级），再经 `gdk::MemoryTexture` + `Picture` 画到 layer-shell 窗口，EOS 时 `seek_simple(FLUSH|KEY_UNIT, 0)` 循环。Rust 侧用 `gstreamer` / `gstreamer-app` / `gstreamer-video` 0.25.x（与 gtk4 0.11 匹配），程序化建管线（动画名含中文与标点，不要用 `parse_launch` 拼字符串）。
    - 备选 GTK 4.22 内置 `MediaFile` 能播且透明正确（不需要 `gtk4paintablesink`，Guix `gst-plugins-rs` 也不含它），但实测 `set_loop(true)` 不循环，不采用。
    - 资源实测（debug 构建、GSK 走 Vulkan 软件渲染 lavapipe）：appsink 路径播放中 RSS 105.6 MB、CPU 9–11.5% 单核（其中纯解码 5–6%）、暂停后 CPU 约 1%；MediaFile 路径 RSS 134.5 MB、CPU 10.5%。RSS 大头是 Mesa/Vulkan 软件渲染（约 40–50 MB）与 GTK/GL 依赖，GStreamer 自身 5.8–8.5 MB；发布构建与硬件加速下可能更低。§1「悬浮窗常驻 ~20–40MB」只适用于徽章/回退形态，桌宠模式按实测重定（待机循环动画 24fps 的 CPU 不是「可忽略」）。
    - 层：探针窗口（namespace `bot-glance-probe`）放 `Layer::Top` 时被同层全屏 background surface 遮挡，换 `Layer::Overlay` 才可见；而 M6 悬浮窗（`bot-glance-widget`，Top）真机可见。桌宠窗口的层在 M9.1 真机实测选定（默认 Overlay，可配置，并加 `niri` 层规则说明）。
    - `gtk4-layer-shell 0.9` 没有输入区域绑定：桌宠窗口整窗透明边会吃点击，需用 Wayland FFI 调 `wl_surface.set_input_region` 把输入区限制到角色包围盒（dsh-pet 的 `HIT_BOX` 240×285 画布像素，缩放后），或退化裁剪窗口。
    - 打包：`manifest.scm` 与 `guix.scm` 需加入 `gstreamer`、`gst-plugins-base`、`gst-plugins-good`、`gst-plugins-bad`（`codecalpha` 在其中）；Guix profile/shell 里 `GST_PLUGIN_SYSTEM_PATH` 自动指向合并插件目录，独立二进制要在 `wrap-program` 里设置它。
  - **子里程碑**（每个独立编译、测试、提交；提交消息格式同 M6）：
    1. `feat(pet): add VP9-alpha player, asset locator, and layer-shell window` —— 播放内核、窗口与层、输入区、素材定位与缺素材回退 M6 徽章。
    2. `feat(pet): port dsh-pet config and animation state machine` —— 只读兼容 `config.jsonc` / `main-config.jsonc` / `pet/*-config.json(c)`（JSONC）、`pets[]` 多开、随机动画链、点击回应、睡觉、自动走位。
    3. `feat(pet): add drag, throw physics, and pet interactions` —— 拖拽/抛掷/弹弓/碰撞物理、右键菜单、位置持久化。
    4. `feat(pet): add bubbles and DSH work-status animation driver` —— 气泡与六档工作状态（需在既有 mux 上增开 `session/observeEvent` 流；退路是现有四态映射）；碎碎念只做本地气泡与 `whisper` 动画，LLM 文本生成推迟。
    5. `feat(pet): add pet packs, attribution, and Guix packaging` —— pet pack、用户动画覆盖、署名、打包与 wrap 补 GStreamer 路径。
    不做：对话/聊天、语音 TTS/ASR、余额、天气、待办/笔记（推迟）、吃白饭小游戏、Electron/HTTP 通道。
- **验收**（M9.1–M9.5 已实现并通过 `just code-verify`），至少包括：真机截图证明桌宠带透明通道正确显示在 Wayland 桌面上（`live_pet_*` 截图落 `target/live-shots/`；`live_pet_pointer_coords` 断言整屏窗口原点 (0,0)、指针局部坐标即全局坐标、位置与镜像合并到同一个子变换，`live_pet_menu_position` 在空工作区断言菜单弹在点击附近）；动画跟随 DSH 会话状态切换（六档需 DSH 0.3.0+ 的 `session/observeEvent`，旧版自动回退四态映射并记录）；**资源口径**：徽章回退形态 20–40MB；桌宠待机记录实测——单只探针（debug、lavapipe 软件渲染）RSS 105.6MB、单核 CPU 9–11.5%，M9.2 实测 2 只 RSS ~174–204MB、单核 CPU ~19–20.5%（M9.5 回归实测约 227.5MB / 20.9%，测量存在波动，release 与硬件加速未复测）；改为覆盖主输出整屏的透明窗口后，在嵌套 niri + GSK Cairo 软件渲染下 `live_pet_multi` 基线为 2 只 RSS 234.4MB / 单核 CPU 38.5%（硬件加速未复测）；冻结/隐藏或无帧更新时单核 CPU <1%；没有素材时退回徽章且不影响其它功能；README、桌宠右键「关于」与设置页三处署名齐全；pet pack 按 D10 契约严格隔离；`just code-verify`、`node --test plugins/bot-glance-dsh-plugin/test` 通过。
- **Commit**：`feat(pet): add native desktop pet compatible with dsh-pet assets, no Electron`

### Milestone 10：终端形态（TUI，`bot-glance --tui`）与 Ghostty OSC 7501

- **目标**：在现有 `bot-glance` 中增加 Rust 编写的终端形态，与常驻桌面守护进程共用同一二进制，通过 DS-Bot 本地 API 完成对话、历史、审批/提问与取消/续流，并向支持 Ghostty OSC 7501 的终端上报程序状态；不改动既有 GUI、插件与 web 插件行为。完整契约见 §4.10。
- **交付物**：
  1. `src/tui/{mod.rs,app.rs,bridge.rs,config.rs,error.rs,input.rs,theme.rs,osc7501.rs,render.rs,status.rs,terminal.rs}`：入口校验/事件循环/后台桥、纯状态机与 ratatui 绘制、多行/单行输入、opencode 主题色板、只读配置与错误脱敏、Ghostty OSC 7501 编码/状态推导/门控及终端统一恢复。
  2. `src/main.rs` 的 `--tui` 提前分流（仅首个参数、在 GTK/WebKit 与日志初始化之前进入 `tui::run`，非 TUI 路径不变；`is_tui_invocation` 单测）；`src/ds_bot.rs` 追加 `DsBotApiError`、健康/bot/历史分页、`SseDecoder` 与 `RunEvent` 模型、`send_message_stream`/`subscribe_run_events`/`fetch_run`/`cancel_run`/`respond_run` 及测试（既有 `list_bots`/`send_message` 等语义保持不变，`BotSummary` 仅追加兼容字段，`DsBotEndpoint` 的 Debug 脱敏）。
  3. `src/i18n/locales/{zh-CN,en}/tui.json` 与 `src/i18n/mod.rs` 的 `tui` 分组注册；`scripts/check-i18n.mjs` 的 `tui` 分组/`src/tui/**` 归属；`scripts/check-module-boundaries.mjs` 的 `src/tui/**` 依赖约束（禁止 GTK/WebKit/UI 层，`crate::` 仅允许纯领域模块）。
  4. 依赖：`Cargo.toml`/`Cargo.lock` 增加 `ratatui = "0.30.2"`、`crossterm = "0.29"`、`tui-input = "0.15.6"`，`reqwest` 启用 `stream` 与 `query` feature（不引入 Node 依赖或 C 系统库）。
  5. 文档同步：SPEC/CONFIGURATION/GUIDE/ARCHITECTURE/README×2/CHANGELOG。
- **硬性契约**：`--tui` 单实例例外与退出码（0/1/2/130/143）；配置只读且缺失回退 env/候选 DSH home、不创建/写盘、`pet.ds_bot_enabled` 非门控；Bot 模式 DS-Bot 本地 API 映射与事件/续流/历史合并语义（历史来自 bot 对话历史，不恢复/伪造 DSH 原生 session；工作区模式契约见 §4.10 工作区模式节）；四项能力（连接与 bot 列表及状态来源、发送/流式/取消/续流、历史分页与合并、审批/提问与 `canRespondViaApi=false`/`secret`/`browser_hold`/`view` 边界）；token scope `read`/`message`/`approval` 与 401/403/409/400/429 错误映射；OSC 7501 线格式/limits/sanitize/状态推导/latch/去重/TTY 与 `BOT_GLANCE_PROGRAM_STATUS` 门控（不 trim、无 clear、无 capability 探测）；所有退出路径恢复 raw mode/alternate screen 与 Show 光标。
- **验收**：
  - 单元测试覆盖 `ds_bot.rs` 新增 API/SSE/事件/错误/请求形状、`tui/config.rs` 只读回退与不写盘、`tui/error.rs` 矩阵与脱敏、`tui/osc7501.rs`/`tui/status.rs` 精确序列/上限/状态推导/latch/去重/门控、`tui/bridge.rs` 重放去重与重试分类、`tui/app.rs` 全部状态转换与按键/OSC、`tui/terminal.rs` 恢复顺序与幂等/panic/信号、`tui/input.rs` CJK 宽度、`tui/render.rs` `TestBackend` 下 80×24 等尺寸、`main.rs`/`tui/mod.rs` 入口参数与注入 env；不依赖真实 DS-Bot。
  - `just project-task bot-glance code-fmt`、`just project-task bot-glance code-verify`、`just project-task bot-glance ci` 与仓库根 `just check` 通过；`guix build --dry-run -L modules -e '(@@ (monorepo packages bot-glance) bot-glance)'` 可解析（新文件在 Git 索引中以便 `tracked-file-predicate` 收录）。
  - 隔离环境 PTY 冒烟（`env -u DISPLAY -u WAYLAND_DISPLAY target/debug/bot-glance --tui`）：alt screen 进出、恢复含 Show 光标、OSC 带 `app=bot-glance` 且无 `state=clear`、无 token/鉴权头输出；Ctrl-C 130、Ctrl+Q 0、SIGTERM 143、非 TTY 1、用法错误 2；缺失 `config.toml` 时 env 回退并显示提示且不创建文件；不向真实 bot 发送消息或应答。
- **说明**：本里程碑仅记录契约与验收，不包含提交动作；实现过程不得执行 `git commit`/`git push`/`git switch`/`git reset`/`git clean` 或删除用户文件（按本轮任务约束）。

## 8. 当前工程基线（里程碑之后）

以下能力属于 M0–M10 全部落地之后新增并已实现的行为，不改写上面的历史里程碑与验收条款：

- DSH 0.3.0+ 的 `webserver/entry-url` 事件由设置插件自动同步到 `0600` 的 `launch-url`；0.2.2 仍使用手工启动行。
- DSH 设置插件自动更新：bot-glance 启动时后台比对已装插件副本与内置插件的 `package.json`、`cordis.patch.yml` 与 `lib/` 文件树；仅当已安装且当前 `dsh --version` 满足内置插件 `engines.dsh` 的 `>=下限` 时执行 `dsh plugin --profile web add file:<内置目录>`，不满足、范围非 `>=下限` 或存在损坏 bundle 时跳过并保留旧副本；未安装不自动补装。单测覆盖内容比较、预发布 semver 门槛与 fake dsh 调用参数。更新成功后若主窗口已挂着页面，在 GTK 主循环里重挂一次 WebView（`MainWindow::reload_after_plugin_update`）——DSH 客户端模块系统只按页面加载时的清单取插件，不向已加载页面推送新代码；插件安装子进程的 `PATH` 由 `prepend_dsh_directory` 组织：`dsh` 自己的目录、系统与 Guix 层（`/run/current-system/profile/bin`、`/run/current-system/sw/bin`、`~/.guix-home/profile/bin`、`~/.guix-profile/bin`），继承的 `PATH` 剔除 `.local/bin`（那里是 DSH Desktop 生成的私有 `pnpm` 包装脚本，其 store 与 profile 不一致，会以 `ERR_PNPM_UNEXPECTED_STORE` 失败）。
- 应用监视配置目录里的 `launch-url` 与 `session`：连接桥停在 5 次失败后的等待状态或等待凭据（`NeedsSetup`）状态时，凭据出现或更新会触发一次完整重连；正在重试或已经连接时不打断现有流程。
- 首次打开引导：首次运行自动打开主窗口显示五步欢迎向导（欢迎 → 带开关的清单安装 bot-glance 设置插件与 DS Bot 适配插件、推荐安装 DS Bot，并直接下载桌宠素材（不安装 dsh-pet 插件）→ 连接 DSH（自动同步提示 + 手动粘贴启动行）→ 操作说明 → 完成）；引导状态与悬浮窗操作气泡标记记在独立的 `ui-state` 文件里。管理目录 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets` 优先于旧 dsh-pet profile 素材且不叠加其用户主配置；下载完成后文件监视会即时把悬浮徽章换成原生桌宠。凭据缺失/会话失效不进入 5 次退避，直接进入 `NeedsSetup` 连接引导（§4.8）。
- 多语言支持（§4.9）：Rust 原生界面与 DSH 插件/设置页支持 `zh-CN`（默认）与 `en`；`config.toml` 的 `[ui].language` 合法值 `"zh-CN"`/`"en"`/`"auto"`，`BOT_GLANCE_LANG` 优先级最高；仅配置值精确为 `"auto"` 时探测系统/浏览器语言，缺失/旧配置/非法值按 `zh-CN` 处理；Rust 原生界面重启生效（热重载只记提示重启日志），插件宿主每次请求解析、设置页自动保存后语言变化时强制刷新 `GET /api/bot-glance/i18n` 即时切换；插件新增该字典路由，`GET /config` 的 `config.ui.language` 与 schema 元数据统一为 `schema.<section>.<name>.label|note|placeholder|option.<norm>`。宿主的字典不再在模块加载时固化：`dsh web` 是常驻进程，`lib/i18n.js` 每次取字典先比对两份 JSON 的修改时间，变了就重读，所以插件更新文案后不重启 `dsh web`、刷新页面即可拿到；重读失败（文件正被编辑、JSON 暂时不合法）沿用上一份有效字典并告警，首次读取失败照旧抛错。`--status` 与 `describe()` 的诊断模板、字段名保持英文不本地化（仅 `NeedsSetup`/`Failed` 失败原因按界面语言渲染并继续脱敏）。设置页显式切换语言后字典与页面立即跟随：保存后的刷新以上一次服务端确认的 `ui.language` 为基线，而不是提交时页面上的值（后者是用户刚选的新值，服务端原样回显时永远相等，会让切换语言后页面纹丝不动，直到重启）。
- 多语言检查与测试入口：`just code-arch` 在模块边界与私有写入契约检查之外调用 `scripts/check-i18n.mjs`（Node 内置、无第三方依赖，支持 `--self-test`；校验字典对齐、schema 元数据、key 引用与硬编码，精确项放行清单 `scripts/i18n-allowlist.json`，§4.9），经 `just code-verify` 覆盖；插件测试入口 `node --test plugins/bot-glance-dsh-plugin/test`（含 `test/i18n.test.mjs`），Rust 测试随 `just code-test`。
- DS Bot 主题接管（`plugins/bot-glance-dsh-plugin/lib/client.dsbot.js`，同包分块；§4.6 第 4 项只留指针）：装了 `ds-bot`（web profile 独立插件，自带一套主题系统）时把它的界面并入同一套配色，免得 DSH 主界面与 DS Bot 各用一套颜色。形态是「为插件做插件」：分块走 DSH 官方的同包分块机制（文件名 `client.<name>.js`、与入口同目录，自己 `window.__ModuleLoader__.load({ id: 'bot-glance-dsh-plugin', chunk: 'client.dsbot.js', factory })`；入口在 `deps` 里声明 `'./client.dsbot.js'` 后同步 `require`；路由为 `/plugins/bot-glance-dsh-plugin/client.dsbot.js?rev=<rev>`，请求时读盘，新增或修改分块不必重启 `dsh web`），只暴露窄接口 `{ setTheme, clearTheme, toDsBotTheme, accentInk, BUILT_IN_THEME_IDS, HIDE_CSS }`；展示文案一律由主入口传入，分块不调 `t()`。加载器给不出分块（旧版 DSH 不认这种分块）时按「DS Bot 不在场」降级并记一条告警，设置页与配色不受影响。
   - **接入点**：主题经 `ds-bot` 0.4.13+ 的公开注册口 `window.dshBot.registerTheme(id, theme)`（返回注销函数，保留主题的 `css` 字段）与它加载前的队列 `window.dshBotQueue`；设置壳的 `settings-theme` 样式表在 0.4.15 不随注册表更新，分块按同一份变量表同步它（见上「设置壳样式同步」）。DS Bot 不在场时永远是空操作。同一个主题注册到 5 个内置主题 id（`deepseek`/`mono`/`paper`/`moonlight`/`fei`），所以用户在 DS Bot 里选哪个内置主题，看到的都是本插件的配色。
  - **下发**：`applyTheme` 的每个分支都下发——有效方案、`palette = "dsh"`、自定义配色无效、配置读不到；字典重取成功后再下发一次，把主题名（`schema.theme.palette.option.<key>`，字典未到时先落方案 id）与指引文案换成新语言。
  - **映射**（`toDsBotTheme`）：主入口交给分块的是由暗到亮的灰阶坡道 `ramp`（`grayRamp` 各档的颜色）与浅、深两个强调色（取法同「配色注入」：深色界面下 base24 的暗色方案用亮色变体）。浅色界面：`bg = mix(ramp[top], ramp[top-1], 0.25)`、`sidebar = mix(ramp[top], ramp[top-1], 0.5)`、`bubble = ramp[top-1]`、`card = ramp[top]`、`text = user = ramp[0]`、`userText = ramp[top]`、`accent = accentLight`；深色界面：`bg = ramp[0]`、`sidebar = ramp[1]`、`bubble = ramp[2]`、`card = mix(ramp[1], ramp[2], 0.5)`、`text = user = ramp[top]`、`userText = ramp[0]`、`accent = accentDark`；坡道不足时下标两端夹紧。`palette = "dsh"` 原样回填 DS Bot 内置 DeepSeek 主题的值（`label: 'DeepSeek'`），等于不换肤。
  - **兜底**：DS Bot 里手选的强调色会盖过主题自带的，所以每个主题都带 `css` 字段，写入 `html body{--bt-accent;--bt-accent-ink}` 与 `html body[data-ds-dark-theme]{…}`；`--bt-accent-ink` 沿用 DS Bot 的判定（对白字的对比度 ≥ 4.2 用白字，否则按相对亮度在墨色 `#141414` 与白色之间取）。
  - **隐藏**：`<style data-plugin-css="bot-glance-dsbot">` 把 DS Bot 外观页的主题网格（`[data-tour="theme-grid"]`）、强调色行（`[data-setting="accent"]`）与「颜色」区块（`.bt-set-section:has([data-setting="color-accent"])`，不波及同样带颜色输入的「窗口背景」）设为 `display: none !important`；字体、字号、密度、窗口背景、消息布局、动效、自定义样式表与顶部预览卡保留，明暗仍由 DSH 的外观设置决定（DS Bot 的 web 设置本来就没有可见的明暗切换控件，`.bt-dsh-item[data-item="appearance"]` 在接管前后高度都为 0）。
  - **指引**：主题区块后面插一条 `[data-bot-glance-dsbot-note]`——`ui.dsbot.managed_note` 加按钮 `ui.dsbot.managed_go`，点击跳到本插件的导航项。DS Bot 的导航项没有稳定钩子，只能按文字匹配；那一行只在 DS Bot 自己渲染导航时取一次名字，本插件换了界面语言也不会重画，所以候选名是注册名 `'bot-glance'` 加上各次下发时的 `t('ui.nav.label')`，点击时读最新的候选名。字典未到时不插入；文案变了原位更新（不重建节点，保住按钮上的焦点）；弹窗已开着且没有 DOM 变化时由下发主动同步。观察方式是 `body` 级 `MutationObserver` 找 `.bt-settings`，出现后再观察它的子树。
   - **设置壳样式同步（ds-bot 0.4.15 兼容）**：DS Bot 0.4.15 的设置壳在 `shellSheets == 0` 时安装一份静态 `style[data-dsh-bot="settings-theme"]`（`botOwnCss(themeCss(...))`），它只在设置弹窗显示时按当时主题生成一次，不订阅主题注册表；主界面 `theme` 样式订阅注册表，所以切主题后主界面会变而设置弹窗停在旧主题（或弹窗在主题注册前打开时停在 DS Bot 内置主题）。分块按 DS Bot 0.4.15 同一份 `derivePaletteTokens`/`themeVars` 公式生成 `dsBotThemeCss`，在 `setTheme`/`applyPending` 时同步已存在的 `settings-theme`，用 head `MutationObserver` 在弹窗重开/样式重建时立即同步，`clearTheme` 时恢复默认 DeepSeek 主题并断开观察器；没有 `settings-theme` 时不凭空创建（主 shell 路径继续由 DS Bot 自己的注册表更新）。`factory` 额外导出 `dsBotThemeCss` 供单测校验变量表。
   - **清理**：停用本插件时 `clearTheme()` 注销全部主题、撤掉样式与指引、断开观察器；DS Bot 的内置主题原样回来。
   - **已知限制**：DS Bot 里自建并选中的 `my-*` 主题绕过接管；隐藏依赖 DS Bot 的 `data-setting`/`data-tour` 钩子，DS Bot 大改版后可能要调整；分块地址带的是只随入口 `client.js` 变化的版本号，只改分块不动入口时普通浏览器可能沿用缓存的旧分块（bot-glance 自己的窗口每次用临时网络会话，不受影响）。这套机制在 DSH 0.3.0-rc.4 与 ds-bot 0.4.13/0.4.15 上验证过；设置壳样式同步依赖 0.4.15 的 `themeVars` 变量表，升级 DS Bot 后需对照其 `themeCss` 变量表复核。
- DS-Bot 绑定接管会话管理（`pet.ds_bot_enabled` 打开且 `pet.ds_bot_id` 非空，`PetConfig::ds_bot_bound()`）：绑定后快捷输入全部发往 DS-Bot，原生会话的「新建对话」入口随之隐藏——快捷输入面板的 `wt.prompt.new_chat` 按钮（`PromptPanel::show_at` 每次展开按当前配置刷新可见性，热重载即生效）与桌宠右键菜单的 `new-chat` 项（`build_native_menu` 的 `ds_bot_bound` 参数）都不再出现；解绑后恢复。`Actions` 增加 `ds_bot_bound: Rc<dyn Fn() -> bool>` 由应用层现读 `CONFIG`，设置页热重载无需重建界面。绑定配置（开关、bot id、端点、token）**立即生效**：`reload_configuration` 解析出新的 `PromptRouting` 并发送 `BridgeCommand::UpdateRouting`，连接桥收到后更新路由（DS-Bot 路由变化时清空旧的绑定会话）；绑定配置不可用时桥返回明确的本地化错误（`mw.dsbot.endpoint_missing` / `endpoint_invalid` / `token_missing`），不静默回退到原生会话。设置页的 bot 选择是下拉框（来自 `GET /api/bot-glance/ds-bot/bots`，保存 bot id，带刷新与错误提示）；DS-Bot API 服务默认关闭，需要先在 DS Bot 设置 → 连接 → API 启用并创建访问令牌。
- 终端形态 `--tui`（§4.10）：`bot-glance --tui` 在前台终端中通过 DS-Bot 本地 API 提供 bot 列表与连接状态、流式对话、bot 历史分页、审批/提问交互、取消与续流；`main.rs` 在创建 GTK Application 之前按首个参数分流，不初始化 GTK/WebKit、不依赖图形会话、不经 IPC，可与常驻 GUI 并存，退出码 0/1/2/130/143，所有退出路径恢复 raw mode/alternate screen 并发送 Show 光标。配置只读（缺失时回退 env/候选 DSH home 并提示，不创建/改写 `config.toml`），`pet.ds_bot_enabled` 不是 TUI 门控，复用 `pet.ds_bot_id`/`pet.ds_bot_endpoint`/`pet.ds_bot_token`/`dsh.home` 与 `src/ds_bot.rs` 发现顺序。`src/ds_bot.rs` 追加 DS-Bot 本地 API 客户端（health/bots/history/SSE 增量解码与 run 事件/流式发送/续流/查询/respond/cancel），既有 `list_bots`/`send_message` 语义保留；`src/tui/` 以纯状态机 + 后台 Tokio bridge + ratatui 绘制实现，并发送 Ghostty OSC 7501 程序状态（仅 stdout TTY 且 `BOT_GLANCE_PROGRAM_STATUS` 未关闭；不做 capability 探测、退出不 `clear`；§4.10 有完整契约）。i18n 新增 `tui` 双语分组（每语言 6 组、共 12 个 JSON），`check-module-boundaries.mjs` 与 `check-i18n.mjs` 覆盖 `src/tui/**`。
- 工程治理基线见 `docs/bot-glance/engineering/`：架构地图、决策记录与任务池持续记录模块边界、重复实现和真机受限项。当前强制校验入口为 `just code-verify`（格式、模块边界与多语言检查、Clippy、测试、check）与 `node --test plugins/bot-glance-dsh-plugin/test`。

## 9. 当前工程基线（多后端、原生设置中心与拆包重构）

本节记录 2026-12 拆包重构后的实现现状；与 §3.1、§3.2、§4.5–§4.10、§5、§7 冲突处，以本节与代码为准（D25–D29）。

### 9.1 仓库与模块

- `apps/agents/bot-glance/` 是 Cargo Workspace：`crates/bot-glance-core`（零 GTK/WebKit/GStreamer/UI/TUI 依赖的库，含配置、凭据、DSH/DS-Bot 客户端、i18n、引导、桌宠领域与 `backend/` 多后端契约/实现）、`crates/bot-glance`（GTK4 + Layer-Shell + GStreamer 桌面二进制）、`plugins/`（`bot-glance-dsh-plugin`、`bot-glance-dsbot-plugin`、`bot-glance-alma-plugin`）。
- WebKit6 主窗口由 `dsh-webview` feature 隔离（`default = ["blur-fallback", "dsh-webview"]`）；`--no-default-features --features blur-fallback` 可在无 WebKit 下编译运行，主窗口走 `main_window_stub.rs`。
- 原 `--tui` 已拆为独立顶层项目 `apps/agents/dsh-tui/`（零 GTK/WebKit/GStreamer、零 `bot-glance` 依赖，自己的配置命名空间 `~/.config/dsh-tui`、`DSH_TUI_*`、OSC 7501 `app=dsh-tui`、`rust` CI profile 与 `dsh-tui-v*` 源码发布）；`bot-glance` 不再接受 `--tui`，无 TUI crate/依赖/i18n 分组。

### 9.2 原生 GTK4 设置中心

- `bot-glance --open-settings` 打开不依赖 WebKit 的四页设置中心（`crates/bot-glance/src/settings/`）：**后端与插件**、**宠物与形象**、**助手与交互**、**通用**。
- 后端与插件页：DSH 与 Alma 各一行探测摘要 + 热开关；开启时幂等执行“探测 → 安装/更新随包插件 → 连接校验”，关闭停止实时连接但保留配置；高级区含默认 Bot、端点（Alma 仅 loopback `http://` 并规范化尾斜杠；DSH home、手动粘贴 `launch-url`）、插件状态/重同步/显式卸载。
- 宠物与形象页：桌面宠物/徽章形态、已装桌宠形象、图层、重置位置、徽章尺寸/不透明度/图标，以及 Rust 原生素材下载（`dsh-pet` v0.4.14，npm/jsDelivr → `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`；不依赖 DSH 插件）。
- 助手与交互页：Quick Prompt 默认目录（仅 DSH 新会话）、自动新会话间隔、长按拖动阈值、完成 Toast 停留、DS-Bot 绑定（开关 + bot id）；修改即时保存生效。
- 通用页：语言 3 选项（简体中文 `zh-CN`、English `en`、跟随系统 `auto`，重启生效）、重新探测后端、配置/日志路径与 DSH 主窗口偏好（`open_on_startup`、空闲销毁）。
- 语言默认值现状：`UiConfig::default()` 的 `ui.language = "zh-CN"`（`DEFAULT_LANGUAGE`），合法值仅 `zh-CN`/`en`/`auto`；解析优先级 `BOT_GLANCE_LANG` > `[ui].language` > 系统 locale（仅 `auto`）> `zh-CN`。
- 配置写回由 `Config::save_full` 保留未知节与既有位置与格式；`[backends]`（`default_backend`、`default_bot_id`、`[backends.dsh]`、`[backends.alma]`）与既有 `[dsh]`、`[pet]`、`[ui]`、`[main_window]` 等共同存在于 `config.toml`。

### 9.3 多后端架构与插件

- `crates/bot-glance-core/src/backend/`：`mod.rs` 定义 `BackendId`、`BackendCapabilities`、`BackendDetection`、`PluginState`、`BotProfile`、`BotRunState`、`BotEvent`、`PendingAction`、`PetAction::{Emote{name}, Say{text}, Remind{text, after_secs}}`、`ActionResponse` 与 `BackendAdapter`/`BotClient`/`PluginInstaller`；`manager.rs` 提供 `BackendManager`；`dsh.rs` 的 `DshBackend` 桥接既有 DSH bridge 事件；`alma.rs` 的 `AlmaBackend` 实现 HTTP 控制（默认 `127.0.0.1:23001`）+ WS `/ws/threads` 实时事件 + `$XDG_RUNTIME_DIR/bot-glance-alma.sock`（0600）宠物桥。
- 桌面 `crates/bot-glance/src/backend_runtime.rs` 持有 `BackendManager`、后台 tokio 命令/事件泵、Quick Prompt 多 Bot 目标状态与 Alma 线程激活回调；没有启用任何后端时不建立连接，桌宠/徽章与托盘照常运行。
- 如实说明 Alma 限制：Alma 不提供 approvals/questions 协议（`BackendCapabilities.approvals` / `questions` 均为 `false`，`respond_action` 返回 `Unavailable`）；取消生成经 WS `/ws/threads` 发送 `stop_generation`；没有可靠的窗口聚焦 API，`activate_thread` 仅调用 `POST /api/threads/:id/activate` 并在 UI 提示用户切到 Alma，**不伪造桌面聚焦**。
- `plugins/bot-glance-alma-plugin`（`manifest.json` + `main.ts`）零第三方依赖（仅 Node/Bun 标准库），向 Alma Bot 暴露 `pet_notify` / `pet_express` 工具并映射到 core `PetAction::{Say, Emote, Remind}`（notify → Say；express → Emote + 可选 Say），经 Unix Socket 与 WS 事件桥接；由 `AlmaBackend::enable_backend()` 经 Alma API 安装/启用/刷新。
- `plugins/bot-glance-dsh-plugin` 已瘦身：只保留 7 个外观字段（`main_window.opacity`、`blur`、`blur_radius`、`inject_transparent_css`、`theme.palette`、`theme.variant`、`theme.custom_colors`）与 `launch-url` 自动同步（`0600`）、损坏 bundle 清理；设置页在 DSH WebUI 中以 `bot-glance` 命名出现。默认值与校验与 `config.rs` 对齐（`theme.palette` 默认 `dsh`，可选 `onedark`/`nord`/`solarized-{dark,light}`/`gruvbox-{dark,light}`/`github`/`default-{dark,light}`/`custom`；`theme.variant` 为 `base24`|`base16`；`custom_colors` 为 16 或 24 项 JSON 颜色数组）。`plugins/bot-glance-dsbot-plugin` 负责 DS Bot 设置面板样式适配。
- 三个插件随本体版本发布；版本声明为 `Cargo.toml` + 3 个插件清单 + `Cargo.lock` 两个包条目共 5 文件 / 6 处，由 `scripts/release.mjs` 与根 `tooling/release.py` 双方校验/同步。

### 9.4 CLI、主窗口与托盘条件

- 当前 CLI：无参数、`--open-settings`、`--open-main`、`--open-session <ID>`、`--toggle-prompt`、`--big-bang`、`--status`、`--quit`，以及仅调试模式 `BOT_GLANCE_DEBUG` 点名 `eval` 时的 `--eval <SCRIPT>`；`--tui` 已移除。
- DSH 主窗口可用条件：`dsh_main_available()` = 编译期 `dsh-webview` feature 且 `backends.dsh.enabled = true`。不满足时 `--open-main` / `--open-session` 改为打开设置中心的后端页；`--eval` 无活动 WebView 时返回错误。Alma 后端完全不需要 WebKit。
- 启动只按 `main_window.open_on_startup`（默认 `false`）决定是否打开主窗口；不再因旧 `onboarding_completed` 未完成而强制拉起主窗口。主窗口可用且引导未完成时仍显示 5 步向导（欢迎 → 安装插件/素材 → 连接 DSH → 操作说明 → 完成）；Alma 在设置中心配置，不使用向导。
- Quick Prompt 顶部有 Bot 切换芯片：默认「跟随最近活跃 Bot」，也可固定某个 `backend · bot`；后端停用后固定目标自动退回“跟随最近活跃”；无启用后端时显示空态并可打开后端设置页。DSH workspace 会话仍走原生会话创建/续流，Alma / DS-Bot 目标经 `BackendManager` 发送。
- 托盘菜单：设置中心、快捷输入、立即重连、退出；“打开主窗口”仅在 `dsh_main_available()` 时显示。桌宠/徽章右键菜单同样按条件显示“打开主窗口”，并包含设置中心、大爆炸、快捷输入、重连、动作/显示、重载配置、关于、退出（桌宠另有睡觉/起来与重置位置）；DS-Bot 绑定（`pet.ds_bot_enabled` 且 `pet.ds_bot_id` 非空）时隐藏“新建对话”。
- 超时/悬停等行为不变：主窗口关闭仅隐藏，`main_window.idle_destroy_secs`（默认 600 秒）后销毁 WebView；`UiConfig::default` 与 `main_window.open_on_startup` 等默认值以 `config.rs` 为准。

### 9.5 里程碑与文档状态

- Phase 0–3 已完成（实现与离线测试；详见 [engineering/BOT_GLANCE_ARCHITECTURE.md](engineering/BOT_GLANCE_ARCHITECTURE.md) §8 与 [engineering/DECISIONS.md](engineering/DECISIONS.md) D25–D29）：拆包与改名、统一多后端抽象、原生设置中心与插件瘦身、Alma 适配器/插件与 Quick Prompt 多 Bot。
- Phase 4：`dsh-tui` 已拆出并在根级注册 `rust` CI profile 与 `dsh-tui-v*` 源码发布；PTY 冒烟与 `ldd` 依赖树核验尚未在本轮执行。
- Phase 5（MiniMax Code ACP 准 Bot 代理）未开始，不对用户暴露开关。
- 已知未实机验证项：图形设置中心的键盘/IME/双模对比度/热区/截图验收、Alma 真实服务开关闭环与抓包证据、`dsh-tui` PTY 冒烟，留待虚拟桌面/真机验收。
