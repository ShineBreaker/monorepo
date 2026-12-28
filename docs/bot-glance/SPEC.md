# `bot-glance` 工程规格说明书（SPEC）

> **实现现状（优先于历史章节）**：DSH WebKit6 前端已拆分为独立顶层项目 `apps/agents/dsh-glance/`（规格见 [`../dsh-glance/SPEC.md`](../dsh-glance/SPEC.md)），外观插件、`[main_window]`/`[theme]` 配置与 `~/.config/dsh-glance` 一并迁出。`bot-glance` 现在只保留桌宠/徽章、托盘、Quick Prompt、通知与多后端运行时，不再包含 WebKit6、`dsh-webview` feature 或主窗口代码；`--open-main` / `--open-session <id>` 与所有「打开 DSH 前端」入口统一生成 `dsh://open` / `dsh://session/<id>` 深链，交给 `[dsh].frontend` 配置的前端（目前仅适配 `dsh-glance`）。
>
> 此外，Cargo Workspace 拆包、原生四页设置中心、多后端（DSH + Alma）与 Alma 桌宠桥接已落地；旧 `--tui` 形态拆分为独立顶层项目 [`apps/agents/dsh-tui/`](../../apps/agents/dsh-tui/README.md)，规格见 [`../dsh-tui/SPEC.md`](../dsh-tui/SPEC.md)。

本文档保留原始 M0–M9 规格与后续实现基线。**§1–§8 的 WebKit 主窗口与 DSH 插件段落属于历史设计，不是当前 bot-glance 行为契约；当前行为以 §9 与代码为准。**持续演进中的多后端边界和门禁见 [BOT_GLANCE_ARCHITECTURE.md](engineering/BOT_GLANCE_ARCHITECTURE.md)，现状地图见 [ARCHITECTURE.md](engineering/ARCHITECTURE.md)，无需为历史规格补回已拆出的功能。

## 1. 项目定位与核心准则

- **项目与可执行文件名称**：`bot-glance`
- **工作目录**：当前目录（`.`），假设执行前已 `cd` 至项目根目录。
- **核心定位**：连接本机已安装并运行的 DeepSeek Harness（DSH）`dsh web` 服务的**极轻量原生桌面伴侣与 WebView 壳**。DSH Desktop 的 Host 只接受其壳进程经父子 IPC 下发的私有凭据，第三方进程没有原生接入方式，不在支持范围内。
- **核心设计准则**：
  1. **原生悬浮窗零 WebView（极致轻量）**：常驻桌面的悬浮挂件（桌宠形态）完全用原生 GTK4 + `gtk4-layer-shell` 实现，**绝不加载 WebKit**。仅运行悬浮窗时目标常驻内存 ~20–40MB（徽章回退形态；原生桌宠循环播放动画时按 M9 验收的实测口径）。
  2. **主窗口按需加载 + 空闲销毁**：完整 DSH WebUI（含插件生态）由主窗口内的 `webkit6::WebView` 承载，绝不重绘 DSH 界面。WebView 仅在主窗口首次打开时延迟创建；主窗口关闭后**不立即销毁**，而是隐藏并启动空闲计时器（默认 **10 分钟 / 600 秒**，可通过配置开关控制），超时后彻底销毁 WebView 释放 ~423MB WebKit 进程内存。
  3. **单进程单实例（桌面守护进程）**：常驻桌面守护进程与既有 CLI 指令（无参数、`--open-main`、`--open-session`、`--toggle-prompt`、`--status`、`--eval`、`--quit`）仍以单实例运行，命令行再次调用仅通过 GTK4 Application IPC 路由指令到已有实例，绝不起第二套 WebKit。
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

- 使用 `gtk4::Application`（`application_id = "org.botglance.App"`，`ApplicationFlags::HANDLES_COMMAND_LINE`）。上述单实例与 Application IPC 仅适用于常驻桌面守护进程与既有 CLI 指令。
- 支持的命令行参数：
  - `bot-glance`（无参数）：启动常驻进程，显示原生悬浮挂件；若配置 `main_window.open_on_startup = true` 则同时打开主窗口（默认 `false`，保持启动极轻）。
  - `bot-glance --open-main`：打开（或前置聚焦）主窗口。
  - `bot-glance --open-session <SESSION_ID>`：打开主窗口并导航至指定会话。
  - `bot-glance --toggle-prompt`：展开/收起桌面伴侣（悬浮窗或桌宠）的快捷提示词输入框（便于绑定 niri 全局快捷键）。
  - `bot-glance --status`：打印连接桥、主窗口与桌面伴侣此刻的状态（主窗口：`visible / page / webview / loaded / drawn / connected / frames / idle`；`drawn` 表示页面露面后确实又画过两帧，`frames` 是帧时钟自己的计数，窗口关着也可能走；桌面伴侣：`companion: pet; pet: ...`、`companion: badge; widget: ...` 或 `companion: not created`），用来排查「窗口怎么没出来」；输出保持英文机器诊断格式，字段名、模板与 `not created` 等 token 不随界面语言本地化（仅 `NeedsSetup`/`Failed` 的失败原因按界面语言渲染并已脱敏，见 §4.9）；不含任何凭据。
  - `bot-glance --eval <SCRIPT>`：在已加载的页面里执行一段脚本并回显 JSON 结果。它等于在本机已登录的 DSH 会话里执行任意脚本，只在调试模式点名 `eval` 时可用（见下）。
  - `bot-glance --quit`：优雅退出常驻进程。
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
4. **浏览器设置页**：客户端 `window.__ModuleLoader__.load({ id: 'bot-glance-dsh-plugin', deps: ['./client.dsbot.js'], factory })`——模块 id 必须与包名一致，否则启动清单里的入口（`__DSH_BOOT__.entries` 按包名索引）永远不会应用这个模块（实测 0.2.2-rc.3）；`settings.section` 的 id 用 `'bot-glance'`。`factory(require)` 返回 `{ name, inject: ['slots', 'theme'], apply(ctx) }`，在 `apply` 里 `ctx.slots.inject('settings.section', function* () { yield ctx.slots.register({ name: 'settings.section', id: 'bot-glance', order: 40, label: navLabel, inject: () => ({}) }, SettingsSection) })`（`label` thunk 在字典未到达时兜底品牌名 `'BOT Glance'`，到达后返回 `t('ui.nav.label')`；DSH 设置壳若缓存标签则在下次重渲染/导航生效）；`apply` 另外可选注入 `uiWorkspace`（`ctx.inject(['uiWorkspace'], scope => scope.effect(...))`，旧版 DSH 没有该服务时不触发），把 `window.__botGlanceOpenSession(id) => scope.uiWorkspace.openSession(id)` 暴露到页面并在插件卸载时清理（见 §4.5 第 3 项）。React 只从 `require('react')` 取 `createElement` 与 hooks（兼容本机 18.3.1 与上游 19），不打包 React；下拉框用的 `Menu` 与箭头图标取自 DSH 自带的 `@deepseek-ai/dsh-client-ui-primitives`（声明为 peerDependency，不自行打包）；样式用 `<style data-plugin-css="bot-glance">` 注入，**视觉对齐 DSH 自身设置页**：沿用 `--dsw-alias-settings-card-fill` / `--dsw-alias-settings-card-stroke` / `--dsw-radius-xl` / `--dsw-alias-brand-primary` 等主题 token、0.5px 细描边与大圆角卡片、13px 行标签与 12px 说明文字，不引入 DSH 之外的 CSS/组件库。设置页与宿主共用一份字典：`apply` 在浏览器环境下预取 `GET /api/bot-glance/i18n`（带 `X-Bot-Glance-Locale`），挂载时先取字典再 `load()` 拉 `/config`，字典未就绪只渲染无文字骨架与品牌名；首次 `/i18n` 失败进入 `i18n_error` 中性壳（仅品牌名 `BOT Glance`、可选 HTTP 状态码 token 与无文字 SVG 重试图标，重试成功后重新加载，绝不显示 `ui.*` 原始 key）。字段标签、说明、占位符与枚举选项由字典 key 渲染（`entry.labelKey`、`entry.noteKey`、`entry.placeholderKey`、`entry.optionKeys[option]`），客户端不硬编码展示文案。所有设置字段统一为左侧文字（标签/生效标记/key/说明/错误）、右侧控件（开关、数字/文本输入框、DSH 自带的胶囊下拉）的两列布局；滑杆行保持左侧标题、右侧当前值在上且全宽滑轨在下；520px 以下回到上下堆叠。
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
- 对象 `/StatusNotifierItem` 实现 `org.kde.StatusNotifierItem`：`Category=ApplicationStatus`、`Id="bot-glance"`、`Title="BOT Glance"`、`Status=Active`、`WindowId=0`、`IconName=""`（刻意留空，避免没有主题图标时宿主不回退）、`IconPixmap` 提供 32×32 与 64×64 的网络字节序 ARGB32 徽章位图（编译期内嵌 `assets/tray-{32,64}.argb`，由 `assets/bot-glance.svg` 经 `scripts/render-icons.mjs` 栅格化）、`ToolTip` 为 `("", [], "BOT Glance", "多后端 AI 桌面伴侣")`、`Menu=/MenuBar`、`ItemIsMenu=false`；`Activate`/`SecondaryActivate` 打开主窗口，`ContextMenu`/`Scroll` 空实现。
- 对象 `/MenuBar` 实现 `com.canonical.dbusmenu`：Version 3，根节点 id 0 的子项顺序为「打开主窗口」「快捷输入」「立即重连」、separator、「退出 BOT Glance」；`GetLayout`/`GetGroupProperties`/`GetProperty` 返回标准 `(ia{sv}av)` 布局与属性（`label`/`enabled`/`visible`/`type`），`Event("clicked")` 触发对应应用动作，`AboutToShow` 返回不需要更新。
- 启动时若无会话总线或没有 `StatusNotifierWatcher`，只记 debug 日志并跳过，不影响悬浮窗/桌宠/连接桥；注册成功记 `tray: icon active as …`。用私有 D-Bus + mock watcher 验证：`RegisterStatusNotifierItem` 收到本进程服务名，SNI 属性类型正确，菜单布局可见，`Event(2, clicked)` 展开快捷输入面板，`Event(5, clicked)` 正常退出进程。
- 已知范围：未订阅 `StatusNotifierWatcher` 的后起/重启；watcher 晚于 bot-glance 启动时需重启 bot-glance 才能看到图标。菜单是静态五项，不随连接状态动态变色。

### 4.8 首次打开引导与连接引导（`src/onboarding.rs`、`src/main_window/onboarding.rs`；历史“首次启动强制打开”，现仅在 DSH 主窗口打开且引导未完成时显示，见 §9）

首次启动且尚未完成引导时，主窗口即使 `main_window.open_on_startup = false` 也自动打开，`GtkStack` 进入欢迎向导页（`onboard`）；向导未走完前每次打开主窗口都先显示向导页。向导共五步（文案显示“第 N / 5 步”）：

1. **欢迎**：介绍 BOT Glance 与接下来要做的三步，并说明插件页会装好 BOT Glance 的两个插件、推荐一并安装 DS Bot。
2. **安装插件与素材**：带开关的清单，每一项写明作用与状态。
   - `BOT Glance 设置插件`：在 DSH 设置页加入「桌面伴侣」面板，并在 `dsh web` 启动时自动同步启动行（§4.6）。安装命令 `dsh plugin --profile web add file:<插件目录>`；插件目录先从运行中二进制的安装前缀 `../share/bot-glance/plugin` 找，开发构建回退到仓库 `plugins/bot-glance-dsh-plugin/`；探测以 `$DSH_HOME/profiles/web/package.json` 的 `bundles` 含包名且 `node_modules/<包>/package.json` 存在为准。
   - `BOT Glance DS Bot 适配插件`：`dsh plugin --profile web add file:<适配插件目录>`；目录先从安装前缀 `../share/bot-glance/dsbot-plugin` 找，开发构建回退到仓库 `plugins/bot-glance-dsbot-plugin/`；探测以 bundles 含 `bot-glance-dsbot-plugin` 且 `node_modules/bot-glance-dsbot-plugin/package.json` 存在为准。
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

界面（Rust 原生窗口、状态页/错误页、欢迎向导、桌宠、托盘/悬浮窗、CLI 交互提示与 DSH 插件/设置页）支持简体中文 `zh-CN`（默认，逐字保留既有中文文案）与英文 `en`；语言资源与注册表可按同一格式扩展。`--status` 与 `describe()` 的机器诊断不本地化（第 5 条）。

1. **语言资源与机制**：
   - **Rust**：`src/i18n/{mod.rs,locale.rs,message.rs}` 与 `src/i18n/locales/{zh-CN,en}/{core,main_window,widget_tray,pet_a,pet_b}.json`（每语言 5 个分组、共 10 个 JSON）。`mod.rs` 用 `include_str!` 编译期内嵌全部 JSON，首次解析后存于 `OnceLock`；运行期不读外部语言文件，不新增 crate（仅指 i18n 机制本身）。打包定义的 `(local-file %source-dir #:recursive? #t #:select? (git-predicate %source-dir))` 自动包含已跟踪的 locales JSON，无需新增安装步骤。
   - **插件**：`plugins/bot-glance-dsh-plugin/lib/i18n.js`（ESM，只用 Node 内置 `node:fs`）读取 `lib/i18n/{zh-CN,en}.json`，宿主错误、校验与设置页共用这份单源字典；`client.js` 保持经典脚本，不 import、不构建、不新增第三方依赖，经 `GET /api/bot-glance/i18n` 取得当前语言的完整 `messages`。`package.json` 的 `files` 白名单含 `lib`，已递归覆盖 `lib/i18n.js` 与 `lib/i18n/{zh-CN,en}.json`；打包定义的 `install-bot-glance-dsh-plugin` 阶段须复制这些文件（或递归复制整个 `lib/`，§6.2）。
   - **字典格式**：每语言/每分组一个扁平 JSON 对象，键与值均为非空字符串；键名 `^[a-z0-9_]+(\.[a-z0-9_]+)+$`，值中的占位符统一 `{name}`（`name` 仅 `[a-z0-9_]+`）；同一 key 的双语占位符集合一致；缺参保留 `{name}` 原样；缺 key 回退顺序 `请求语言 -> zh-CN -> key 本身`。Rust 分组 key 前缀：`core.json` 仅 `core.*`/`common.*`，其余为 `mw.*`（`main_window`）、`wt.*`（`widget_tray`）、`pa.*`（`pet_a`）、`pb.*`（`pet_b`）；插件 key 前缀为 `ui.*`、`advanced.*`、`schema.*`、`validation.*`、`toml.*`、`host.*`。

2. **Rust API 约定（`src/i18n/`，core 冻结）**：
   - `Locale { ZhCn, En }`：`Locale::SUPPORTED`、`Locale::DEFAULT = Locale::ZhCn`、`id() -> &'static str`（`"zh-CN"` / `"en"`）、`parse_tag(&str) -> Option<Locale>`（去空白、截 `.`/`@` 后缀、`_` 转 `-`、小写，首段 `zh`/`en` 匹配；`C`/`POSIX`/未知返回 `None`）。
   - `resolve_locale(configured: &str, env_lookup: &dyn Fn(&str) -> Option<String>) -> Locale`、`resolve_process_locale(env_lookup, config_path: &Path) -> Locale`（只读原始配置文件，不创建/改写文件）。
   - `active() -> Locale`、`set_active(locale)`（仅 `main()` 在创建 `gtk4::Application` 前调用）、`t(key) -> String`、`t_args(key, args: &[(&str, &str)]) -> String`、`t_in(locale, key) -> String`、`t_args_in(locale, key, args) -> String`、`has_key(locale, key) -> bool`。
   - `LocalizedMessage { pub key: &'static str, pub args: Vec<(&'static str, Argument)> }` 与 `Argument::{Text(String), Message(Box<LocalizedMessage>)}`；`LocalizedMessage::new(key)`、`.text(name, value)`、`.message(name, nested)`、`.render(locale) -> String`；`trait Localizable { fn localize(&self) -> LocalizedMessage }`。
   - **key 必须是字面量**（供静态扫描提取），**禁止动态 key**（不得 `t(variable)`；`PluginId` 等改为函数内 `match` 字面量构造 `LocalizedMessage` 再由调用方渲染）。
   - **启动顺序**：`main()` 在创建 `gtk4::Application` 前调用 `i18n::set_active(i18n::resolve_process_locale(&env_lookup, &config_path))`，使 `connect_command_line` 在 `activate` 前解析参数失败时也按正确语言渲染；`parse_command_line` 返回 `Result<Vec<Command>, LocalizedMessage>`，调用方按 `i18n::active()` 渲染。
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
   - 防硬编码：`scripts/check-i18n.mjs`（Node 内置，无第三方依赖，支持 `--self-test` 夹具自检）与精确项放行清单 `scripts/i18n-allowlist.json`（条目 `{ file, item | literal, rule?, reason }`；禁止整文件放行与空 reason）。检查内容：Rust 10 个与插件 2 个字典的扁平/非空/无重复 key、双语 key 集合与占位符一致、key 命名规范；`schemaEntries()` 的 `labelKey`/`noteKey`/`placeholderKey`/`optionKeys` 合规且存在于插件双语字典；Rust 与插件字面量 key 引用存在（Rust 禁止动态 key；插件动态 key 仅允许 schema 元数据引用）；Rust 生产代码与插件 `lib/**/*.js` 的硬编码中文及 UI 文案英文句形扫描（跳过注释、含 `test` 的 cfg、日志/panic/expect、CSS/URL/非文案属性与框架标识；纯符号字面量放行；`gio::Menu::append`/`Menu::append` 仅检查 label 参数，GAction id 豁免）。`just code-arch` 在 `scripts/check-module-boundaries.mjs`、`scripts/check-private-write-contract.mjs` 之后调用 `node scripts/check-i18n.mjs`，`just code-verify` 经 `just code-arch` 覆盖。
   - 测试入口：Rust 测试（`just code-test` / `just code-verify`）覆盖 locale 解析矩阵、CLI locale 初始化与 `parse_command_line` 双语、字典对齐/API、领域错误与 `BridgeSnapshot`/`status_report`、迁移侧调用点；插件测试 `node --test plugins/bot-glance-dsh-plugin/test`（含 `test/i18n.test.mjs` 的 locale 矩阵、`handler.test.mjs` 的 `/i18n`/405/locale 矩阵、`schema.test.mjs` 与 `config-contract.test.mjs` 的 `ui.language`/元数据、`client.test.mjs`/`ui.test.mjs`/`attribution.test.mjs` 的字典加载与双语断言、`dsbot.test.mjs` 的 DS Bot 主题接管）；`node scripts/check-i18n.mjs --self-test` 运行检查脚本自检夹具。

7. **范围外**：不增加 `zh-CN`/`en` 以外的翻译；不翻译 DSH 上游 WebUI、dsh-pet 素材台词/`workStatusTexts`、外部命令 stdout、WebKit/reqwest/serde/TOML 解析底层错误（第 2、3 条明确不本地化的诊断除外）；不改造 Rust GTK 运行时语言热重建（原生界面重启生效）；设置页保存后的字典刷新即时生效，但不承诺 DSH 设置壳导航标签缓存期间瞬时更新；不改只读原型、不引入插件构建步骤或第三方依赖。

## 5. 配置文件规范（现新增 `[backends]` 配置，见 §9）

配置文件路径：`${XDG_CONFIG_HOME:-~/.config}/bot-glance/config.toml`（不进 git；首次启动若不存在则自动写入带注释的默认配置）。环境变量 `DSH_URL` 与 `DSH_HOME` 优先级高于配置文件；`BOT_GLANCE_LANG` 覆盖界面语言（§4.9）；`DS_BOT_API_ENDPOINT`、DS-Bot token 环境变量见 `docs/bot-glance/CONFIGURATION.md`。DSH 数据根目录优先使用非空 `$DSH_HOME`，未设置时回退到 `~/.dsh`；该路径解析遵循 DSH 源码 `resolveDshHome()` 的规则。此目录不作为 launch token 的来源，也不得把 `.credentials.yaml` 当成 Web 鉴权凭据。各字段的合法范围与热生效规则见 §4.6；`Config::load` 对越界值返回错误（不默默接受）。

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
ds_bot_enabled = false         # 装了 DS-Bot 插件时让桌宠绑定到某个 bot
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

## 8. 迁移前工程基线（历史记录）

本节记录迁移前的实现，仅供追溯；当前行为以 §9 与对应项目代码为准。

以下能力属于 M0–M9 全部落地之后新增并已实现的行为，不改写上面的历史里程碑与验收条款：

- DSH 0.3.0+ 的 `webserver/entry-url` 事件由设置插件自动同步到 `0600` 的 `launch-url`；0.2.2 仍使用手工启动行。
- DSH 设置插件自动更新：bot-glance 启动时后台比对已装插件副本与内置插件的 `package.json`、`cordis.patch.yml` 与 `lib/` 文件树；仅当已安装且当前 `dsh --version` 满足内置插件 `engines.dsh` 的 `>=下限` 时执行 `dsh plugin --profile web add file:<内置目录>`，不满足、范围非 `>=下限` 或存在损坏 bundle 时跳过并保留旧副本；未安装不自动补装。单测覆盖内容比较、预发布 semver 门槛与 fake dsh 调用参数。更新成功后若主窗口已挂着页面，在 GTK 主循环里重挂一次 WebView（`MainWindow::reload_after_plugin_update`）——DSH 客户端模块系统只按页面加载时的清单取插件，不向已加载页面推送新代码；插件安装子进程的 `PATH` 由 `prepend_dsh_directory` 组织：`dsh` 自己的目录、系统与 Guix 层（`/run/current-system/profile/bin`、`/run/current-system/sw/bin`、`~/.guix-home/profile/bin`、`~/.guix-profile/bin`），继承的 `PATH` 剔除 `.local/bin`（那里是 DSH Desktop 生成的私有 `pnpm` 包装脚本，其 store 与 profile 不一致，会以 `ERR_PNPM_UNEXPECTED_STORE` 失败）。
- 应用监视配置目录里的 `launch-url` 与 `session`：连接桥停在 5 次失败后的等待状态或等待凭据（`NeedsSetup`）状态时，凭据出现或更新会触发一次完整重连；正在重试或已经连接时不打断现有流程。
- 首次打开引导：首次运行自动打开主窗口显示五步欢迎向导（欢迎 → 带开关的清单安装 BOT Glance 设置插件与 DS Bot 适配插件、推荐安装 DS Bot，并直接下载桌宠素材（不安装 dsh-pet 插件）→ 连接 DSH（自动同步提示 + 手动粘贴启动行）→ 操作说明 → 完成）；引导状态与悬浮窗操作气泡标记记在独立的 `ui-state` 文件里。管理目录 `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets` 优先于旧 dsh-pet profile 素材且不叠加其用户主配置；下载完成后文件监视会即时把悬浮徽章换成原生桌宠。凭据缺失/会话失效不进入 5 次退避，直接进入 `NeedsSetup` 连接引导（§4.8）。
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
- 工程治理基线见 `docs/bot-glance/engineering/`：架构地图、决策记录与任务池持续记录模块边界、重复实现和真机受限项。当前强制校验入口为 `just ci bot-glance`（格式、模块边界与多语言检查、Clippy、Rust 测试、Alma 插件测试与 release 检查）。

## 9. 当前工程基线（多后端、原生设置中心与拆包重构）

本节记录 2026-12 拆包重构后的实现现状；与 §3.1、§3.2、§4.5–§4.9、§5、§7 冲突处，以本节与代码为准（D25–D43）。

### 9.1 仓库与模块

- `apps/agents/bot-glance/` 是 Cargo Workspace：`bot-glance-backend-api` 唯一拥有后端领域契约与 adapter 配置 schema；`bot-glance-backend-testkit` 提供共享黑盒契约断言；`bot-glance-core` 持有 `BackendManager`、应用配置与共享服务；`bot-glance-dsh-adapter` / `bot-glance-alma-adapter` 各自隔离协议映射、彼此不依赖；`bot-glance` 是 GTK4 + Layer-Shell + GStreamer 桌面二进制；`plugins/` 仅含 `bot-glance-alma-plugin`。DSH bridge / DS-Bot 服务仍留在 core，现由 DSH adapter 复用，属于待继续收敛的服务边界。
- DSH WebKit 工作区已独立为 `apps/agents/dsh-glance/`；`bot-glance` 不包含 WebKit crate、主窗口实现或 `dsh-webview` feature，通过配置的 DSH 前端启动器派发 `dsh://` 深链。
- 原 `--tui` 已拆为独立顶层项目 `apps/agents/dsh-tui/`（零 GTK/WebKit/GStreamer、零 `bot-glance` 依赖，自己的配置命名空间 `~/.config/dsh-tui`、`DSH_TUI_*`、OSC 7501 `app=dsh-tui`、`rust` CI profile 与 `dsh-tui-v*` 源码发布）；`bot-glance` 不再接受 `--tui`，无 TUI crate/依赖/i18n 分组。

### 9.2 原生 GTK4 设置中心

- `bot-glance --open-settings` 打开不依赖 WebKit 的四页设置中心（`crates/bot-glance/src/settings/`）：**后端与插件**、**宠物与形象**、**助手与交互**、**通用**。
- 后端与插件页：当前生产注册 DSH、Alma，各有一行探测摘要 + 热开关；生命周期操作经统一 Port 分派，但是否安装随包插件由适配器决定（DSH 插件由独立 `dsh-glance` 管理，Alma adapter 可通过 Alma API 管理自己的插件）。`[backends.<id>]` 配置由 adapter-owned `BackendConfigSchema` 描述并经 API validator 校验；未知字段继续保留。扩展项目前可 round-trip，但尚无动态注册发现或通用扩展设置表单。
- 宠物与形象页：桌面宠物/徽章形态、已装桌宠形象、图层、重置位置、徽章尺寸/不透明度/图标，以及 Rust 原生素材下载（`dsh-pet` v0.4.14，npm/jsDelivr → `${XDG_DATA_HOME:-~/.local/share}/bot-glance/pet-assets`；不依赖 DSH 插件）。
- 助手与交互页：Quick Prompt 默认目录（仅 DSH 新会话）、自动新会话间隔、长按拖动阈值、完成 Toast 停留、DS-Bot 绑定（开关 + bot id）；修改即时保存生效。
- 通用页：语言 3 选项（简体中文 `zh-CN`、English `en`、跟随系统 `auto`，重启生效）、重新探测后端、配置/日志路径与 DSH 前端启动偏好（`dsh.open_on_startup`）。
- 语言默认值现状：`UiConfig::default()` 的 `ui.language = "zh-CN"`（`DEFAULT_LANGUAGE`），合法值仅 `zh-CN`/`en`/`auto`；解析优先级 `BOT_GLANCE_LANG` > `[ui].language` > 系统 locale（仅 `auto`）> `zh-CN`。
- 配置写回由 `Config::save_full` 保留未知节与既有位置与格式；`[backends]` 含默认目标、内置 DSH/Alma 子表及规范化扩展表 `[backends.<id>]`（通用 `enabled` + 适配器字段）。

### 9.3 多后端架构与插件

- `crates/bot-glance-backend-api/src/lib.rs`：唯一领域契约与 `BackendId`、对象安全 `BackendPort` / `BackendRegistration`、能力/错误/事件模型、配置 field/schema descriptor 及校验。`bot-glance-core/src/backend/manager.rs` 只依赖注册 Port，负责去重、能力查询、统一分派、按 id 订阅与 shutdown，不导入 adapter 类型或按内置 id 分支。
- `crates/bot-glance-dsh-adapter` 与 `bot-glance-alma-adapter` 是独立静态 crate：分别归一化 DSH/DS-Bot 与 Alma 协议并声明所属 `[backends.<id>]` schema；`bot-glance-backend-testkit` 只依赖共享 API，提供可被所有 adapter 复用的黑盒契约断言。扩展 id 为最多 32 字节、无连续分隔符的规范小写 ASCII kebab-case，`BackendsConfig.additional` 保留扩展配置。
- 后端声明多 Bot、流式、工作区等能力，并通过统一 shutdown 生命周期关闭事件流/监听；适配器负责工作区目标识别和缺少认证时是否可准备。共享 testkit 仅依赖 API、以黑盒断言覆盖 adapter 的 Bot 归属、输入错误、未声明审批/问题能力降级与 shutdown 后事件流关闭；重复注册和管理器订阅/关停由 core 的 BackendManager 单测覆盖，避免 testkit 依赖实现层。应用仍静态注册内置 adapter，没有动态插件 ABI。
- 桌面 `crates/bot-glance/src/backend_runtime.rs` 持有 `BackendManager`、后台 tokio 命令/事件泵和 Quick Prompt 目标状态；发送、Bot 汇总与事件流订阅经 Port。`window_router.rs` 定义无后端协议细节的 `BackendWindowTarget` / `BackendWindowRouter`；DSH / Alma launcher 仅处理各自深链，应用注册入口仍负责静态组合。部分 DSH bridge / 重连和设置控件仍带内置后端语义。无启用后端时不建立连接，桌宠/徽章与托盘照常运行。
- 如实说明 Alma 限制：Alma 不提供 approvals/questions 协议（`BackendCapabilities.approvals` / `questions` 均为 `false`，`respond_action` 返回 `Unavailable`）；取消生成经 WS `/ws/threads` 发送 `stop_generation`；打开 Alma 对应会话经已注册的 `alma://thread/<id>` 桌面链接唤起并置前 Alma 主窗口（Alma 桌面端 `menusDeliverLink` 先 `menusShowWindow` 再切到会话），没有线程 id 时用 `alma://thread` 只前置窗口，不伪造桌面聚焦。
- `plugins/bot-glance-alma-plugin`（`manifest.json` + `main.ts`）零第三方依赖（仅 Node/Bun 标准库），向 Alma Bot 暴露 `pet_notify` / `pet_express` 工具并映射到 core `PetAction::{Say, Emote, Remind}`，经 Unix Socket 与 WS 事件桥接；由 `AlmaBackend::enable_backend()` 经 Alma API 安装/启用/刷新。
- DSH 外观插件、DS-Bot UI 插件与 `[main_window]` / `[theme]` schema 都归独立 `apps/agents/dsh-glance/`；`bot-glance` 不再打包、查找或更新这些插件。bot-glance 版本同步由 `scripts/release.mjs` 管理 Cargo workspace、Alma 插件 manifest 与 `Cargo.lock` 中全部六个 workspace crate 条目。

### 9.4 CLI、主窗口与托盘条件

- 当前 CLI：无参数、`--open-settings`、`--open-main`、`--open-session <ID>`、`--toggle-prompt`、`--big-bang`、`--status`、`--quit`，以及仅调试模式 `BOT_GLANCE_DEBUG` 点名 `eval` 时的 `--eval <SCRIPT>`。
 DSH 前端可用条件：`dsh_main_available()` = `backends.dsh.enabled = true` 且 `[dsh].frontend` 受支持。不满足时 `--open-main` / `--open-session` 改为打开设置中心的后端页；`--eval` 因本进程不托管 WebView，返回本地化不可用结果。
 启动只按 `dsh.open_on_startup`（默认 `false`）决定是否启动配置的 DSH 前端；不会因旧引导状态强制启动。DSH 的 WebKit 主窗口、快捷键和首次连接向导归独立 `dsh-glance` 所有；Alma 在 `bot-glance` 设置中心配置。
 Quick Prompt 顶部有 Bot 切换芯片：默认「跟随最近活跃 Bot」，也可固定某个 `backend · bot`；后端停用后固定目标自动退回“跟随最近活跃”；无启用后端时显示空态并可打开后端设置页。工作区目标由适配器声明；内置 DSH workspace 仍经 DSH bridge，其他目标经 `BackendManager` 通用分派。芯片旁的「打开对应窗口」按钮支持 Alma 深链与 DSH 前端；未知扩展前端在没有 launcher 契约时不显示入口。
 托盘菜单：设置中心、快捷输入、立即重连、退出；“打开 DSH 前端”仅在 `dsh_main_available()` 时显示。桌宠/徽章右键菜单同样按条件显示该入口，并包含设置中心、大爆炸、快捷输入、重连、动作/显示、重载配置、关于、退出（桌宠另有睡觉/起来与重置位置）；DS-Bot 绑定（`pet.ds_bot_enabled` 且 `pet.ds_bot_id` 非空）时隐藏“新建对话”。
 DSH 前端窗口生命周期与 `dsh-glance` 的配置和实现一致；`bot-glance` 只保留 `dsh.open_on_startup` 启动偏好，默认值以 `config.rs` 为准。

### 9.5 里程碑与文档状态

- Phase 0–3 已完成（实现与离线测试；详见 [engineering/BOT_GLANCE_ARCHITECTURE.md](engineering/BOT_GLANCE_ARCHITECTURE.md) §8 与 [engineering/DECISIONS.md](engineering/DECISIONS.md) D25–D43）：拆包与改名、统一多后端抽象、原生设置中心与插件瘦身、Alma 适配器/插件与 Quick Prompt 多 Bot。
- Phase 4：`dsh-tui` 已拆出并在根级注册 `rust` CI profile 与 `dsh-tui-v*` 源码发布；PTY 冒烟与 `ldd` 依赖树核验尚未在本轮执行。
- Phase 5（MiniMax Code ACP 准 Bot 代理）未开始，不对用户暴露开关。
- 已知未实机验证项：图形设置中心的键盘/IME/双模对比度/热区/截图验收、Alma 真实服务开关闭环与抓包证据、`dsh-tui` PTY 冒烟，留待虚拟桌面/真机验收。
