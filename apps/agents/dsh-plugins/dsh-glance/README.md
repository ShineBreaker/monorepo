# dsh-glance

本机 DeepSeek Harness（DSH）`dsh web` 的原生桌面伴侣：一个极轻量的 GTK4 常驻悬浮徽章，加上按需加载、空闲自动销毁的 WebKit 主窗口，以及一个装进 DSH 设置页的图形化设置插件。全部用 Guix 构建。

- **桌面伴侣**：`gtk4-layer-shell` 透明常驻组件；默认形态是极简圆形悬浮徽章（按连接桥与会话状态变色），有可用 dsh-pet 素材时自动升级为原生桌宠。两种形态共用同一套交互：左键短按打开快捷提示词面板，把本地文件拖入同样打开面板并附加路径，左键长按拖动，右键弹出菜单；桌宠形态另有点击回应、睡觉、拖拽/抛掷物理、多开、气泡与 DSH 工作状态驱动；会话等回答/出错/完成时弹原生提醒条。
- **主窗口**：延迟创建 `WebKitWebView` 展示完整 DSH WebUI；关闭只是隐藏，空闲 10 分钟（可配）后销毁 WebView 释放内存；自带亮/暗主题状态页与错误页；凭证来自浏览器会话 cookie。
- **通知栏图标**：常驻后在桌面 shell 的系统托盘里显示 dsh-glance 徽章图标（StatusNotifierItem + DBusMenu，无需额外依赖）；左键打开主窗口，右键菜单提供打开主窗口、快捷输入、立即重连、退出。
- **原生桌宠（M9 起）**：读取本机 dsh-pet 的素材（VP9-alpha WebM，通过 GStreamer `vp9alphadecodebin` 解码），用独立 layer-shell 透明窗口播放（窗口覆盖主输出整屏，输入区只覆盖角色命中框）；是桌面伴侣的增强形态，素材缺失时自动退回默认悬浮徽章；`pet.enabled = false` 时关闭整个桌面伴侣。支持多开、随机小动作、点击回应、睡觉、拖拽/抛掷物理、右键菜单、位置持久化、pet pack、气泡与 DSH 工作状态驱动。
- **DSH 设置插件**：`dsh-glance-plugin/`，在 DSH WebUI 的设置里出现「桌面伴侣」页，读写 `config.toml`，保存后热重载运行中的 dsh-glance；主页面只放最关键的设置（模糊、桌面伴侣、轻量模式），其余细节收在「高级设置」折叠里。在 DSH 0.3.0+ 上还会监听启动时的 `webserver/entry-url`，自动把启动行写入 dsh-glance 的 `launch-url`，免去手工复制。设置页与插件返回的消息支持简体中文与英文（界面语言见「界面语言」）。

工程规格（唯一权威）见 [`docs/SPEC.md`](docs/SPEC.md)，排查手册见 [`.agents/skills/debug-main-window/SKILL.md`](.agents/skills/debug-main-window/SKILL.md)。

## 依赖与安装（Guix）

需要 Guix（含 `cargo-inputs-from-lockfile` 的新版）、能跑 Wayland 合成器（开发与验证用 niri）、本机已安装的 DSH。

```sh
just app-build          # 开发用：编译 release 到 target/release/dsh-glance
just pkg-build          # guix build -f guix.scm，打印 $out
just pkg-install        # guix package -f guix.scm，装进当前 profile（~/.guix-profile）
```

`guix.scm` 会构建 Rust 二进制，并安装：

- `$out/bin/dsh-glance`（已用 `wrap-program` 加好 GTK/WebKit/locale/gdk-pixbuf 环境）
- `$out/share/applications/dsh-glance.desktop`（`Exec` 指向 `--open-main`）
- `$out/share/dsh-glance/plugin/`（DSH 设置插件，纯 JS）

打包后的二进制可直接在普通环境运行（不需要 `guix shell`）；`guix shell -m manifest.scm` 只用于开发编译。若桌面条目没有图标，可自行添加 `share/icons/hicolor/...` 并在 desktop 文件里写 `Icon=`。

## 首次打开引导

第一次启动且还没走过向导时，dsh-glance 会自动打开主窗口显示五步欢迎向导（`main_window.open_on_startup = false` 也照常打开）：

1. **欢迎**：说明 dsh-glance 是什么、接下来做什么。
2. **安装插件与素材**：带开关的清单，自动探测状态——
   - `dsh-glance 设置插件`：DSH 设置页面板 + 启动时自动同步启动行。
   - `桌宠素材`：直接从 npm（经 jsDelivr）下载 dsh-pet v0.4.14 素材到 `${XDG_DATA_HOME:-~/.local/share}/dsh-glance/pet-assets`；不安装 dsh-pet 插件，避免 DSH 网页里再出现一只宠物。
   勾选后点「开始安装与下载」：插件安装后台执行 `dsh plugin --profile web add …`（先用 PATH 与常见目录找 `dsh`；找不到会给出提示，可以跳过），素材在后台下载并校验后原子替换；装完提示重启 `dsh web`，素材下载好后原生桌宠会立即启用。之后也可以在 DSH 的「设置 → 桌面伴侣」里重新下载。
3. **连接 DSH**：已装设置插件时提示重启 `dsh web` 后自动同步启动行，可点「重新检测」；下方「无法安装插件？试试其他方法」展开手动输入框，粘贴整行 `dsh web: http://…/?token=…` 或带 token 的 URL，校验通过后就地重连。
4. **操作说明**：悬浮窗、托盘、主窗口和设置入口的用法。
5. **完成**：连上就直接进入 WebUI；没连上则留在连接页，等重启 `dsh web`（插件自动同步）或手动粘贴启动行。

引导完成标记与「悬浮窗操作气泡已弹过」标记保存在独立的 `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/ui-state`，不污染 `config.toml`。

之后如果凭据或会话不可用，主窗口会直接进入连接页（不再空等 5 次重试）；凭据文件一出现会自动重连。

## 首次登录

DSH 的浏览器登录靠 `dsh web` 启动时打印的启动行；dsh-glance 把自己当成又一个浏览器：

1. 优先在首次打开的向导里勾选安装 DSH 设置插件（见下文）并重启 `dsh web`；DSH 0.3.0+ 启动时插件会自动把带 token 的入口写入
   `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/launch-url`（`0600`），不需要手工复制启动行。
   没装插件或使用 0.2.2 时，在向导的连接步骤展开「无法安装插件？试试其他方法」粘贴启动行，或手工把启动行（形如 `dsh web: http://127.0.0.1:3080/?token=…`）整行保存到该文件即可。
2. 启动 dsh-glance（悬浮窗常驻，或 `dsh-glance --open-main` 打开主窗口）。它用该 URL 做一次登录交换，把 DSH 签发的会话 cookie 以 `0600` 保存到同目录的 `session`。
3. 之后 DSH 重启，cookie 依然有效；cookie 过期或被吊销时，插件（或手工重新粘贴启动行）更新 `launch-url` 即可。运行中的 dsh-glance 发现凭据文件出现或更新、且连接桥已停在失败等待状态或等待凭据状态时，会自动重新连接。

dsh-glance 不读取 `.credentials.yaml`，不抓 `dsh web` 的 stdout/日志，也不在日志里打印 token 原文。`DSH_URL` 环境变量覆盖配置里的 `dsh.url`；`DSH_HOME` 覆盖 `dsh.home`（未设置时回退 `~/.dsh`）。

## 命令行与桌面伴侣操作

```sh
dsh-glance                      # 启动常驻进程，显示悬浮徽章
dsh-glance --open-main          # 打开/前置主窗口
dsh-glance --open-session <ID>  # 打开主窗口并直达某个会话
dsh-glance --toggle-prompt      # 展开/收起快捷提示词面板（适合绑定快捷键）
dsh-glance --status             # 打印连接桥、主窗口、桌面伴侣状态（不含凭据）
dsh-glance --quit               # 优雅退出
```

同一 application id（`org.dsh.Glance`）只允许一个实例，上面的命令经 GApplication IPC 转给常驻进程。

桌面伴侣操作（悬浮窗与桌宠共用）：

- **左键短按**：展开/收起快捷提示词面板；桌宠形态同时保留点击回应与睡眠唤醒。`Enter` 发送、`Shift+Enter` 换行、`Esc` 收起；发送期间输入留在面板里，失败时保留文本并显示原因，成功才清空并收起。
- **左键长按**（`widget.long_press_ms`，默认 280ms，悬浮窗与桌宠共用同一阈值）：过了长按阈值后再移动才进入拖动；悬浮窗松手把位置写回 `widget.pos_x/pos_y`，桌宠按物理抛出/落下并写回 `[pet.positions.<id>]`。
- **右键**：菜单（打开主窗口、快捷输入、立即重连、退出；桌宠另含动作、睡觉/起来、回到初始位置、重载配置、关于）。
- **拖入文件**：把文件从文件管理器拖到徽章或面板上，绝对路径加入标签条，自动展开面板，补一句提示词回车即新建会话（路径作为文本附在提示词中，不上传文件）。
- **提醒条**：会话等待回答/出错时粘滞显示，完成后按 `widget.done_toast_secs` 自动消失；点提醒条打开主窗口直达该会话。

调试开关 `DSH_GLANCE_DEBUG`（逗号分隔）：`1`/`true` 等价 `log,console,heartbeat`；另有 `wayland`、`gdk`、`eval`（放开 `--eval <SCRIPT>`）。`--eval` 等于在本机已登录的 DSH 页面里执行任意脚本，必须点名才启用。

## 配置

配置文件：`${XDG_CONFIG_HOME:-~/.config}/dsh-glance/config.toml`（首次启动自动生成带注释的默认值）。字段与合法范围见 `docs/SPEC.md` §4.6/§5。要点：

| 分组 | 字段 | 说明 |
| --- | --- | --- |
| `[dsh]` | `url`、`home`、`retry_max_attempts`、`retry_step_secs` | DSH 基址、数据目录；网络类重试固定 5 次、步进 5 秒（只读；凭据缺失/会话失效不重试，直接进连接引导） |
| `[main_window]` | `width`、`height`、`opacity`、`blur`、`blur_radius`、`inject_transparent_css`、`open_on_startup`、`idle_destroy_enabled`、`idle_destroy_secs` | 主窗口外观与空闲销毁 |
| `[widget]` | `layer`（`top`/`overlay`）、`size`、`opacity`、`long_press_ms`、`pos_x`、`pos_y`、`icon_path`、`done_toast_secs` | 默认形态（悬浮窗）的大小/位置/图标/长按阈值/提醒时长；`pos_x/pos_y = -1` 表示首次对齐右下角；旧配置里的 `widget.enabled` 已废弃并被忽略 |
| `[pet]` | `enabled`、`selected`、`assets_dir`、`layer`（`overlay`/`top`） | 桌面伴侣总开关与桌宠增强形态：`enabled = false` 关闭整个桌面伴侣；开启时有可用桌宠素材显示桌宠，否则显示默认悬浮窗；`selected` 留空显示全部桌面可见桌宠，填 pet id 只显示该宠物（找不到时告警并退回全部）；`assets_dir` 留空时按 `${XDG_DATA_HOME:-~/.local/share}/dsh-glance/pet-assets → $DSH_HOME/profiles/web → desktop → profiles/*` 查找；四个字段重启生效 |
| `[ui]` | `language`（`zh-CN`/`en`/`auto`） | 界面语言：默认 `zh-CN`（无配置、旧配置缺 `[ui]` 或缺 `language` 键均按中文）；`auto` 跟随系统/浏览器语言；仅影响界面文案，重启生效；插件设置页保存后即时刷新（见「界面语言」） |
| `[pet.positions.<id>]` | `x`、`y` | 可选：桌宠 body 画布左上角相对主输出的逻辑像素（`-32768..=32768`）；由拖拽落定/抛掷落定与「回到初始位置」自动写回或移除，未知键保留；重启或菜单「重载配置」生效 |

配置改动会被运行中的进程监视并热重载（日志 `configuration reloaded`）；读入非法值时只报错并保留当前设置。**立即生效**：`main_window.opacity`、`main_window.blur_radius`，以及 `widget.size/opacity/long_press_ms/icon_path/done_toast_secs/pos_x/pos_y`（`widget.long_press_ms` 同时热更新桌宠的长按阈值）；其余字段（`dsh.*`、`main_window` 其余项、`widget.layer`、`pet.*`、`ui.language`）保存后需重启 dsh-glance（桌宠可用右键菜单「重载配置」显式重建实例）。`widget.icon_path` 支持 PNG/SVG 与 `~` 展开。

## 界面语言

界面支持简体中文（`zh-CN`，默认）与英文（`en`）。在 `${XDG_CONFIG_HOME:-~/.config}/dsh-glance/config.toml` 中加入：

```toml
[ui]
language = "zh-CN"   # "zh-CN"、"en" 或 "auto"（跟随系统/浏览器语言）
```

- **默认行为**：没有配置文件、旧配置缺少 `[ui]` 或缺少 `language` 键时都按 `zh-CN` 处理（保留原有中文界面）。合法值只有 `"zh-CN"`、`"en"` 与 `"auto"`；非法值会被 Rust 加载拒绝并回退默认 `zh-CN`，设置页校验也会报错。
- **`auto` 跟随系统/浏览器**：Rust 原生界面依次读 `LC_ALL` → `LC_MESSAGES` → `LANG`（三者都未设置时才看 `LANGUAGE` 的冒号分隔列表）；插件宿主与设置页先读浏览器发来的 `X-DSH-Glance-Locale` 请求头（由 `navigator.languages` 生成，缺失时用 `navigator.language`，缺失或为空时降级 `Accept-Language`），再读宿主进程环境（顺序同 Rust）。只有配置值精确为 `"auto"` 才探测；`C`/`POSIX`/未知语言回退 `zh-CN`。
- **`DSH_GLANCE_LANG` 环境变量**：优先级最高，可直接写 `zh-CN`、`en` 或 `auto`；无法识别的值会被忽略并继续下一层（Rust 记一条警告）。优先级为 `DSH_GLANCE_LANG` > `config.toml` 的 `ui.language` > 系统/浏览器语言 > `zh-CN`。
- **生效方式**：Rust 原生界面（主窗口、状态页/错误页、欢迎向导、悬浮窗/桌宠、托盘与交互式命令行提示）**重启 dsh-glance 生效**；配置热重载发现 `ui.language` 变化时只记一条提示重启的日志。DSH 设置插件的宿主路由与设置页每次请求按当前配置解析语言；在设置页「高级设置 → 界面 → 界面语言」保存后，页面会立即重新拉取 `/api/dsh-glance/i18n` 字典并切换语言，无需重启 dsh-glance（DSH 设置壳若缓存导航标签，下次重渲染/导航生效）。
- **插件文件与 guix 打包**：插件字典单源在 `dsh-glance-plugin/lib/i18n/zh-CN.json` 与 `en.json`，宿主读取逻辑在 `dsh-glance-plugin/lib/i18n.js`；`package.json` 的 `files` 白名单含 `lib`，已包含这些文件。从仓库目录安装（`dsh plugin … add file:<仓库>/dsh-glance-plugin`）会直接使用这些文件；Guix 包把插件装到 `$out/share/dsh-glance/plugin/`，其插件安装阶段须复制 `lib/i18n.js` 与 `lib/i18n/{zh-CN,en}.json`（或递归复制整个 `lib/`）。
- **不本地化的输出**：`dsh-glance --status` 与调试心跳里的状态描述（`describe()`）保持英文机器诊断格式，不随界面语言变化；其中的失败原因可随界面语言渲染并照常脱敏。日志与内部诊断也保持原文。

## 原生桌宠（M9）

### 素材来源（只读、不分发）

桌宠形象与动画素材来自 [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14，本仓库与 Guix 包**不包含也不分发任何素材**；素材由用户在 DSH 设置页主动下载到本机，或在运行时只读用户已安装的 dsh-pet 目录：

- **素材目录搜索顺序**：`pet.assets_dir` 非空时只读该目录（必须是绝对路径或 `~` 开头；无效时直接失败并退回悬浮徽章，不继续自动搜索）；留空时先看 dsh-glance 自己下载管理的 `${XDG_DATA_HOME:-~/.local/share}/dsh-glance/pet-assets`，再依次查找 `$DSH_HOME/profiles/web/node_modules/dsh-pet/assets` → `desktop/...` → `$DSH_HOME/profiles/*/node_modules/dsh-pet/assets`（按 profile 目录名排序取首个含有效 `config.jsonc` 与 `webm/` 的目录）。下载管理的素材只读包内 `config.jsonc` 与 `webm/`，**不叠加 dsh-pet 插件的用户主配置**（旧插件里 `display=web` 等设置不会隐藏它）。
- **用户数据根**：优先非空环境变量 `DSH_PET_DATA_DIR`，否则 `$DSH_HOME/dsh-pet`。主素材用户动画覆盖放在 `$DSH_HOME/dsh-pet/main-animation/webm/<动画名>.webm`，优先于素材包内的 `webm/`。
- **pet pack**：`$DSH_HOME/dsh-pet/pet/<前缀>-config.json(c)`（仅普通文件、按文件名排序、同前缀后出现的覆盖前者、解析失败跳过并告警一次；前缀必须为合法 pet id，防路径逃逸）。每个 pack 的专属动画根是 `$DSH_HOME/dsh-pet/pet/<前缀>-animation/<动画名>.webm`（**平铺目录，无 `webm/` 子目录，缺失不回落主素材链**，避免串播成主宠物）。`pets` 中的 id 全局去重；`pets` 缺失/为空/全部被跳过时，主条目沿用上游回退内置默认宠物，非主 pack 条目整条跳过并告警（不克隆 `id="main"`）。这是与上游 dsh-pet 的明确契约差异（上游在专属目录不存在时会回落主素材链）。
- 找不到可用素材时显示默认悬浮窗（桌面伴侣的默认形态）；`pet.enabled = false` 时关闭整个桌面伴侣。

不再引导安装 `dsh-pet` 插件（它会在 DSH 网页里再渲染一只宠物，导致桌面出现两只）。首次向导的「桌宠素材」项会直接由 Rust 下载器从 npm（经 jsDelivr）把 dsh-pet v0.4.14 的素材下载到 `${XDG_DATA_HOME:-~/.local/share}/dsh-glance/pet-assets`；连接 DSH 后，DSH 的「设置 → 桌面伴侣」里也可以再次下载（插件宿主完成）。完成后目录监视会立即从悬浮徽章切成原生桌宠，无需重启。下载得到的素材只读包内默认配置，不受旧 dsh-pet 用户配置里的 `display=web`/`none` 影响。

### 与已装 dsh-pet 插件共存

若之前已经安装过 dsh-pet 插件，原生桌宠仍可兼容读取 profile 里的素材（按桌面端语义只实例化 `display ∈ {desktop, both}` 的宠物）；如果存在 `display = "web"` 或 `none` 覆盖导致选择器为空，下载一份 dsh-glance 管理的素材即可。因为 dsh-pet 插件会在 DSH 网页里再渲染宠物，推荐卸载该插件，只用 dsh-glance 的下载素材与原生桌宠。

### 交互与状态

- **左键短按**：打开/收起快捷提示词面板，同时保留点击回应（播放 `clicks` 动画与挤压；睡着时先叫醒/挤压再打开面板）。
- **左键长按拖动/抛掷**：按住超过 `widget.long_press_ms`（默认 280ms，与悬浮窗同一阈值）后再移动才进入拖拽，跟手移动、松手按甩抛/弹弓/原地落下结算，带碰撞、挤压与位置持久化。
- **右键菜单**：打开主窗口、快捷输入、立即重连、动作、睡觉/起来、回到初始位置、重载配置、关于、退出。
- **快捷输入面板入口**：与悬浮窗统一——左键短按、把本地文件拖入角色/徽章命中区、右键菜单「快捷输入」或命令行 `dsh-glance --toggle-prompt` 都会打开同一个面板（拖入文件时附加路径），面板右上角有关闭按钮，点击面板外部区域（失焦）也会收起面板。面板与提醒条在两种形态下外观一致。会话提醒条在 pet 模式下继续显示。
- **工作状态与气泡**：六档状态（思考/忙碌/出结果/等待/成功/出错）依赖 DSH 0.3.0+ 的 `session/observeEvent`；旧版 DSH 自动退回四态映射（Working/NeedsInput/Error/Done）。气泡显示工作文案或本地/服务器推送的 `say`/`whisper` 文本，点击工作气泡跳转到对应会话。
- **层与 niri**：窗口 namespace 为 `dsh-glance-pet`，默认 `pet.layer = "overlay"`（会盖在全屏视频/游戏上），可改为 `"top"`。niri 可用按 namespace 的层规则调整，例如：

```kdl
layer-rule {
  match namespace="^dsh-glance-pet$"
  place-within-backdrop true
}
```

- **资源量级**（debug 构建、GSK 走 Vulkan 软件渲染 lavapipe，测量存在波动；release 与硬件加速未复测）：
  - 徽章回退形态常驻内存 ~20–40MB。
  - 单只探针（appsink 播放待机循环）：RSS 105.6MB、单核 CPU 9–11.5%（纯解码约 5–6%）；暂停后 CPU 约 1%。
  - M9.2 实测 2 只实例：RSS ~174–204MB、单核 CPU ~19–20.5%；M9.5 回归实测约 227.5MB、单核 20.9%（环境与运行波动）。
  - 冻结/隐藏且无帧更新时按验收口径要求单核 CPU < 1%。
- **M9 已做**：VP9-alpha 播放、配置兼容（`config.jsonc` / 用户 `main-config.jsonc` / pet pack）、多实例与 `display` 过滤、`pet.selected` 桌宠选择、随机动画链、点击回应、睡觉、自动走位、拖拽/抛掷/弹弓/碰撞物理、右键菜单、`[pet.positions]` 持久化、气泡与六档工作状态（旧版四态回退）、本地 `say`/`whisper` 动画与气泡、pet pack 与主用户动画覆盖、署名、Guix 打包。
- **M9 未做/推迟**：名字提示（`nameTooltipEnabled`）、点击音效（`clickSoundEnabled`）、LLM 生成碎碎念、语音 TTS/ASR、余额/天气、待办/笔记 UI、吃白饭小游戏、memes 配图 UI、Electron/HTTP 通道、多显示器与跨输出拖拽（只按主输出）；`eventsRefreshSec` 仅兼容解析，暂不触发周期任务。

## DSH 设置插件

插件在 `dsh-glance-plugin/`（纯 JS，无构建步骤、无第三方依赖）。装进某个 DSH profile：

```sh
# 直接指仓库目录，或指 Guix 包里的副本：
dsh plugin --profile <profile> add file:<仓库绝对路径>/dsh-glance-plugin
dsh plugin --profile <profile> add file:$(guix build -f guix.scm)/share/dsh-glance/plugin
# 已安装到 profile 后：
dsh plugin --profile <profile> add file:$HOME/.guix-profile/share/dsh-glance/plugin
```

装完要**重启 `dsh web`**，然后 DSH WebUI 的 账号菜单 → 设置 里会多出「桌面伴侣」页。在 DSH 0.3.0+ 上，插件还会在启动时自动同步 `launch-url` 凭据（见「首次登录」）；设置页沿用 DSH 自身的卡片、圆角与明暗主题 token，主页面只保留三组关键设置（按顺序）：背景模糊开关与模糊程度滑杆（带实时磨砂预览）、桌面伴侣开关/桌宠选择卡片与下载/详细设置入口、轻量模式开关与触发时间滑杆（关闭主窗口后释放 WebView）；其余 20 个细节字段全部收在页面底部的「高级设置」折叠里（按主窗口、桌面伴侣、DSH 连接、界面四组），其中「界面」分组可切换界面语言（`ui.language`，简体中文 / English / 跟随系统）；每项标「立即生效/重启后生效/只读」并显示逐字段校验错误。设置页文案、字段说明与校验消息按当前界面语言显示：字典经精确路由 `/api/dsh-glance/i18n`（仅 GET）随请求下发，所有请求带 `X-DSH-Glance-Locale` 头（仅 `auto` 时用于探测），保存后 `ui.language` 变化时页面即时刷新语言，无需重启 dsh-glance。保存经 DSH 的 `/api/dsh-glance/config`（`connection.fetch.register` 精确路由，受 Host/Origin 栅栏与会话 cookie 鉴权，只放行 owner），校验在插件侧与 Rust 侧各做一次，写盘走同目录临时文件 + rename，未知键保留（注释与排版不保留）。桌宠选择卡片来自接口只读发现的本机 dsh-pet 配置或已下载的素材；「下载桌宠素材」按钮经精确路由 `/api/dsh-glance/pet-assets`（GET 查询进度，POST 启动后台下载）完成下载。`pet.selected` 在启动 dsh-glance 时生效，桌宠右键菜单「重载配置」也会重新读取 `config.toml` 并按新选择重建实例。设置字段统一为左侧文字、右侧控件（开关、数字/文本输入框、下拉框）的两列布局（滑杆行保留左标题右数值与下方全宽滑轨；窄屏回到上下堆叠）。插件安装是 pnpm 复制；dsh-glance 每次启动时会在后台把已安装副本与内置插件逐文件比对（`package.json`、`cordis.patch.yml`、`lib/`），内容不同且当前 `dsh --version` 满足插件 `engines.dsh` 下限时自动执行 `dsh plugin --profile web add file:<内置插件目录>`；未安装（或已卸载）时不自动补装，DSH 版本不满足或范围无法按 `>=下限` 判断时跳过更新并保留旧副本，不绕过 DSH 的兼容性门槛/豁免。改完插件代码后重启 dsh-glance 即可触发自动更新，也可手动重新 `add`；更新的是 profile 副本，DSH WebUI 是否即时加载新插件按 DSH 自身机制（必要时重启 `dsh web`）。卸载：`dsh plugin --profile <profile> remove dsh-glance-plugin`。

## niri 快捷键示例

在 niri 配置（`~/.config/niri/config.kdl`）里加：

```kdl
binds {
    Mod+Shift+P { spawn "dsh-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "dsh-glance" "--open-main"; }
}
```

dsh-glance 不修改 niri 配置，也不依赖任何 niri 全局规则。

## 开发与验证

```sh
direnv allow                  # 或 just env-shell：进入 manifest.scm 的 Guix 环境
just code-verify              # 提交前检查：格式 + 架构/多语言防硬编码检查 + lint + 测试 + check
just code-arch                # 模块边界、私有写入契约与多语言防硬编码检查（scripts/check-i18n.mjs）
just code-test                # 运行全部测试
just test-live                # 真机测试（在 Guix 环境外运行；需要 niri、grim、可登录的 dsh web）
```

`just code-verify` 的第二步 `just code-arch` 除模块边界与私有写入契约检查外，还会运行 `scripts/check-i18n.mjs`：校验 Rust 与插件双语字典对齐、`schema` 元数据 key 规范与存在性、源码中的 key 引用及硬编码中文/UI 文案（精确放行项在 `scripts/i18n-allowlist.json`）。可单独运行 `node scripts/check-i18n.mjs --self-test` 执行检查脚本的自检夹具。

代码门禁除 `just code-verify` 外，还在 `Cargo.toml` 的 `[lints.clippy]` 里固化了 ohmyrust 基线：`unsafe` 必须带 `// SAFETY:`、`#[allow]` 必须写 `reason`、禁止 `dbg!`/`todo!` 与跨 `await` 持锁、函数不堆布尔参数（`clippy.toml` 允许测试代码使用 `unwrap`/`expect`/`println`）。新增 unsafe 或 FFI 时请按 `ohmyrust` 的边界审计清单核对不变量，并运行 `just code-verify` 与 `node --test dsh-glance-plugin/test`。

`just test-live` 的其余要求：把可用的 DSH 启动行放在一个 0600 文件里，导出 `DSH_GLANCE_TEST_LAUNCH_URL_FILE=<该文件>`；测试使用隔离的 `XDG_CONFIG_HOME`，不读用户真实配置。`live_widget` 不需要登录；**当前活动工作区**有窗口正好占满输出时它会如实打印 `skipped`（换到有普通窗口的工作区再跑）。`just test-live live_widget`、`just app-debug` 要脱离 `guix shell`（WebKit 的 bwrap 沙箱在 Guix profile 里会因 `GUIX_LOCPATH` 符号链接起不来，打包后的二进制已由 wrapper 修好；`just app-run` / `just app-run-release` 只在 Guix 环境里构建，随后直接运行二进制；应用启动时会把 `GUIX_LOCPATH` 里的符号链接解析成真实目录，因此开发运行挂载 WebView 不会触发 bwrap 挂载失败）。

测试进程不经过应用的启动 normalization；如果运行环境的 `GUIX_LOCPATH` 被工具进程注入了 `…-profile/lib/locale` 符号链接，先给本次测试进程设 `GUIX_LOCPATH=$HOME/.guix-home/profile/lib/locale`，否则 bwrap 会在该挂载点失败，测试进程收到 signal 5。`live_pet_*` 还需导出 `DSH_GLANCE_TEST_PET_ASSETS` 指向带 `config.jsonc` 与 `webm/` 的素材目录；没有素材时这些测试打印 `skipped`，其余 M5/M6 真机测试照常运行。

插件测试：`node --test dsh-glance-plugin/test`（含 `test/i18n.test.mjs` 的字典对齐、locale 矩阵与嵌套错误测试）。

## 已知限制

- 悬浮窗坐标按启动时显示器列表的第一个输出计算；多显示器与跨输出拖动尚未支持。
- 当前活动工作区有窗口正好占满整个输出时，niri 走直接扫描出，Top 层悬浮窗会被盖住（合成器行为）；这时真机测试会跳过。
- 快捷输入面板的键盘焦点由合成器按 `KeyboardMode::OnDemand` 分配；真机测试覆盖了面板的映射、键盘模式、提交失败保留输入等状态机，真实键盘输入（含输入法组词）需人工使用确认。
- 二进制名与 desktop 文件没有配套图标资源，启动器显示默认图标。
- 环境变量 `DSH_URL`/`DSH_HOME` 的覆盖不在设置页显示，以重启后实际生效为准。
- 通知栏图标依赖会话总线上的 `org.kde.StatusNotifierWatcher`（本机 nosdshell/quickshell 提供）；如果 watcher 晚于 dsh-glance 启动或中途重启，需要重启 dsh-glance 才能重新注册图标；菜单项固定，不随连接状态变化。

## 许可证与署名

本项目代码采用 [MIT](LICENSE) 许可。

原生桌宠的角色形象与动画素材来自 [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14：dsh-pet 代码为 MIT 许可，**素材按 CC BY-NC-SA 4.0（署名、非商业、相同方式共享）授权对待**。本仓库与 Guix 包不包含、不分发任何 dsh-pet 素材：仅在运行时读取用户本机已安装的 dsh-pet 目录中的素材、用户主动在设置页下载到 dsh-glance 数据目录的素材，或用户在 `pet.assets_dir` 指定的自定义素材目录中的素材；上游 README 对素材许可的表述存在张力（另有“允许开源使用”的说法），本项目按最严格口径执行，如需公开分发衍生素材请先向原作者确认。桌宠形象署名同时展示在桌宠右键菜单「关于」与 DSH 设置页的「桌面伴侣」分组。
