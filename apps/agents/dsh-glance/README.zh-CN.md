<div align="center">

<img src="assets/dsh-glance.svg" alt="dsh-glance icon" width="128" height="128" />

# dsh-glance

**专为本机 [DeepSeek Harness](https://github.com/deepseek-ai)（`dsh web`）打造的极轻量原生 Wayland 桌面伴侣与毛玻璃工作区。**

桌面常驻、随叫随到；闲置自动释放内存，拒绝常驻浏览器吞噬资源。

<p>
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md"><strong>简体中文</strong></a>
</p>

![Rust & GTK4](https://img.shields.io/badge/GTK4-Rust-orange?style=flat-square&logo=rust)
![Wayland Layer-Shell](https://img.shields.io/badge/Wayland-Layer--Shell-blue?style=flat-square)
![Built with Guix](https://img.shields.io/badge/Built%20with-GNU%20Guix-yellow?style=flat-square)
![双语界面](https://img.shields.io/badge/%E7%95%8C%E9%9D%A2-English%20%7C%20%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-teal?style=flat-square)
![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red?style=flat-square)

</div>

---

## 为什么选择 `dsh-glance`？

为了随时看一眼本机 `dsh web` 的任务进度，长期开着一个完整的浏览器窗口不仅占用数百 MB 内存，还会占满平铺窗口管理器的屏幕空间。

**`dsh-glance` 用完全原生的方式解决这件事：**

- **20–40 MB 极轻常驻** —— 以原生 GTK4 悬浮徽章（或原生动画桌宠）贴在桌面上，日常运行零 WebKit 开销。
- **随时随地一键派发任务** —— 短按伴侣或按下全局快捷键即可呼出快捷输入框，把文件直接拖上去就能带上路径新建会话。
- **主窗口按需加载、闲置自动释放** —— 需要完整 DSH 界面时才唤醒毛玻璃 WebKit6 窗口；关闭即隐藏，默认闲置 10 分钟后自动销毁 WebView 进程归还内存。

---

## 核心特性

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🪶 极轻量原生悬浮伴侣</h3>
      <p>
        基于 <strong>GTK4 + gtk4-layer-shell</strong> 原生构建。实时以柔和光效反映连接与会话状态（空闲、运行中、等待回复、出错、完成），并在需要人工确认或任务结束时弹出原生提醒条——点击直达对应会话。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🐾 原生动画桌宠</h3>
      <p>
        获取 <a href="https://github.com/PC2005-cloud/dsh-pet">dsh-pet</a> 素材后自动升级为 <strong>GStreamer VP9-alpha</strong> 原生桌宠：不依赖 Electron，支持拖拽与抛掷物理、睡觉模式、点击回应、多宠同屏与实时工作状态气泡。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>⚡ 快捷输入、一步（One Step）与大爆炸（Big Bang）</h3>
      <p>
        左键短按桌面伴侣（或绑定 <code>dsh-glance --toggle-prompt</code>）即刻展开原生输入面板并提供<strong>一步（One Step）</strong>上下文快捷指令；直接拖入文件、链接、图片或文本即可派发；中键或 <code>dsh-glance --big-bang</code> 可呼出<strong>大爆炸</strong>分词/分句面板，支持点选与类图库按住划选词块直发 DSH。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🪟 毛玻璃 WebKit 主窗口</h3>
      <p>
        延迟加载完整 <strong>WebKit6</strong> 工作区，支持 Wayland 原生背景模糊、系统明暗主题同步与透明化 DSH 外壳样式。关闭窗口仅隐藏到后台，超时闲置自动回收 WebKit 内存。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🧩 无缝融入 DSH 设置页</h3>
      <p>
        内置零构建依赖的 <strong>DSH 插件</strong>：主插件直接在 DSH WebUI 中提供「桌面伴侣」设置面板——支持实时磨砂预览、桌宠切换、一键下载素材、保存热重载，并在 DSH 0.3.0+ 上自动同步登录凭据；随包附带的 DS Bot 适配插件让设置搜索保留当前页面背景、完整设置面板铺满 dsh-glance 窗口。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 系统托盘与中英双语</h3>
      <p>
        提供标准 <code>StatusNotifierItem</code> 托盘图标与菜单；原生界面与 DSH 设置页均完整支持<strong>简体中文</strong>与 <strong>English</strong>，可在设置中随时切换或跟随系统。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>⌨️ 终端界面（<code>--tui</code>）</h3>
      <p>
        极简高速的 Rust <strong>ratatui</strong> 终端对话界面，提供 OpenCode 级完整交互：工作区模式直连原生 DSH 会话，内置 <code>Ctrl+P</code> 命令面板、<code>Ctrl+X</code> 前缀快捷键、<code>/</code> 斜杠与 <code>@</code> 文件交互补全、会话搜索/重命名/分支/归档/置顶、推理深度、多选提问与复制/导出/主题切换；随时切换 DS-Bot 模式。无需 GTK/WebKit，通过 <code>dsh-glance --tui [DIR]</code> 运行。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>📟 Ghostty OSC 7501 状态</h3>
      <p>
        stdout 为 TTY 时以 <code>app=dsh-glance</code> 上报终端程序状态（<code>idle</code> / <code>working</code> / <code>blocked</code> / <code>done</code> / <code>error</code>）；可用 <code>DSH_GLANCE_PROGRAM_STATUS=0</code> 关闭，不做能力探测，退出不发送 <code>state=clear</code>。
      </p>
    </td>
  </tr>
</table>

---

## 快速上手

### 1. 安装或构建

预编译发行产物（`.deb`、`.rpm`、`.AppImage`）与源码包发布在 [GitHub Releases](https://github.com/ShineBreaker/monorepo/releases)。安装前请先校验 `sha256sum -c SHA256SUMS`；支持的系统与产物说明见 [发布与版本规范](../../../docs/dsh-glance/RELEASE.md)。

也可以从源码构建：使用 [GNU Guix](https://guix.gnu.org/)，或使用现代 Linux 发行版的原生工具链（见 [开发与验证](../../../docs/dsh-glance/DEVELOPMENT.md)）：

```sh
just pkg-install        # 构建并安装到当前 Guix profile（~/.guix-profile）
# 或本地编译 release 版本：
just app-build          # 编译产物位于 target/release/dsh-glance
```

### 2. 启动并完成引导

运行 `dsh-glance`（或从桌面启动器打开）：

```sh
dsh-glance
```

首次启动会自动打开**五步欢迎向导**：
1. 勾选安装随包附带的 **dsh-glance 设置插件**与 **dsh-glance DS Bot 适配插件**（在 DSH 0.3.0+ 上自动同步登录凭据），并推荐一并安装兼容 DSH 0.4 的 DS Bot（`0.4.16-alpha.11` 构建）。
2. 按需一键下载 **桌宠素材**（`dsh-pet` v0.4.14），无需在网页里多装一只宠物。
3. 重启 `dsh web` 自动连接，或手动粘贴一次启动行即可开始使用。

### 3. 配置全局快捷键（可选，niri 示例）

```kdl
binds {
    Mod+Shift+P { spawn "dsh-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "dsh-glance" "--open-main"; }
}
```

---

## 常用命令行

```sh
dsh-glance                      # 启动常驻进程并显示桌面伴侣
dsh-glance --open-main          # 打开或前置主窗口
dsh-glance --open-session <ID>  # 打开主窗口并直达指定会话
dsh-glance --toggle-prompt      # 展开或收起快捷输入面板
dsh-glance --big-bang           # 从剪贴板打开大爆炸分词/分句面板
dsh-glance --status             # 查看连接、主窗口与伴侣状态
dsh-glance --quit               # 优雅退出常驻进程
dsh-glance --tui [DIR]          # 打开终端界面（默认工作区模式；Ctrl+T 切 Bot；需要交互式 TTY）
```

---

## 终端界面（`--tui`）

`dsh-glance --tui [DIR]` 以同一二进制启动前台终端界面：在 GTK/WebKit 初始化之前进入，不依赖 `DISPLAY`/`WAYLAND_DISPLAY`，不使用守护进程的单实例 IPC，可与桌面守护进程及其他终端界面会话并存。

- **工作区模式（默认）**：以当前目录（或 `DIR`）为工作区，通过原生 DSH 客户端连接本机 `dsh web`；首屏沿用 opencode 布局并提供 dsh-glance 自有 6 行 ASCII Art logo（75 列居中提示框、带目录与按键提示的页脚、底部留白），左下角有可点击的“对话 / Bot”两段式切换按钮并与右下角版本号左右对称，会话视图提供用户消息块、agent 回复、默认折叠且低反差的系统提示/上下文注入/思考/工具调用行（点击任意行展开），代码编辑卡片默认最多预览 5 行差异（点击展开全部），以及按工作区及「未分类」分组的侧栏和审批/提问。支持模型选择（`Ctrl+G`）、新建会话（`Ctrl+N`）、恢复先前会话（`Ctrl+S` 或侧栏点击，基于 `session/follow`）、打开目录（`Ctrl+O`），并在打开未注册目录时询问是否加入工作区（选择否即归入**未分类**）。DSH 凭据/launch URL 复用现有原生配置，不回写新 cookie。
- **Bot 模式**：对接 DS-Bot 本地 API（无需打开 DSH WebUI），可用 `Ctrl+T`、首页左下角“对话 / Bot”切换按钮或会话页/Bot 模式页脚的模式 chip 切换；默认显示左侧 24 列 bot 侧栏（≥48 列停靠，极窄终端退回浮层抽屉），在侧栏顶部与页脚均提供可点击的展开/收起按钮，并支持 `Ctrl+B`、`Ctrl+X b` 与 `/sidebar` 快捷键切换；保留 SSE 流式回复、bot 历史分页（DS-Bot 的长生命周期 bot 历史，不是 DSH 原生会话）、审批/提问、取消/续流与 DS-Bot token/scope 行为。

```sh
env -u DISPLAY -u WAYLAND_DISPLAY dsh-glance --tui                 # 当前目录，直接进入 opencode 首页
env -u DISPLAY -u WAYLAND_DISPLAY dsh-glance --tui ~/Projects/demo # 询问是否添加到工作区
```

两种模式对配置均为**只读**，不新增配置键：`config.toml` 缺失时不创建、不写盘，回退到环境变量与候选 DSH home 并显示非阻塞提示。工作区模式复用现有 `[dsh]` 连接与已保存的 DSH launch URL/会话凭据；Bot 模式使用 `pet.ds_bot_endpoint`/`pet.ds_bot_token`、`DS_BOT_API_ENDPOINT`/token 环境变量，或候选 DSH home（`dsh.home`、`DSH_HOME`、`~/.local/share/dsh`、`~/.dsh`、`~/.ds-bot`）下的 `bot/api-endpoint.json`，端点仅允许本机 `http://`（`127.0.0.1`、`localhost`、`[::1]`）。`pet.ds_bot_enabled` **不是**终端界面的前置开关；DS-Bot 绑定失败只影响 Bot 模式（显示解决指引与可点击的模式 chip 返回工作区），绝不静默回退到原生 DSH 会话。token 不显示在 UI、日志或 OSC 中。

- `--tui` 必须是首个参数，接受无参数或一个现存目录参数；多余/非法参数或无效目录退出 `2`，非 TTY 或终端初始化失败退出 `1`，正常 `Ctrl+Q` 退出 `0`；`Ctrl+C` 运行中首次停止当前生成，再按一次（或空闲时）退出 `130`；SIGINT `130`，SIGTERM `143`。stdin 与 stdout 必须都是交互式 TTY。所有退出路径恢复 raw mode、离开 alternate screen、关闭 bracketed paste 与鼠标捕获，并发送显示光标的 `Show` 序列（panic 恢复为尽力而为）。
- **键盘优先 + 鼠标**：`Enter` 发送；`Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J` 换行；`↑`/`↓` 优先跨视觉行移动光标（边界回翻输入历史）或滚动会话；支持按词编辑、`Ctrl+Z`/`Ctrl+Y`/`Ctrl+Shift+Z` 撤销重做与 `Ctrl+X e` 调起 `$EDITOR`；`PageUp`/`PageDown`/`Ctrl+End` 翻页；`Ctrl+P` 打开命令面板，`Ctrl+X` 进入前缀快捷键（`n`/`l`/`s`/`m`/`t`/`d`/`f`/`r`/`a`/`p`/`c`/`x`/`e`/`b`/`q`，取消生成用 `Esc Esc` 或 `Ctrl+X Ctrl+X`），`Ctrl+N` 新会话、`Ctrl+S` 可搜索会话选择器、`Ctrl+G` 可搜索模型选择器、`Ctrl+O` 打开目录、`Ctrl+B` 展开/收起侧栏（Bot 左侧 24 列侧栏 ≥48 列默认显示并带可点击展开/收起按钮，工作区右侧 42 列侧栏 >120 列停靠；更窄时退回浮层抽屉）、`Ctrl+L` 重载当前会话、`Ctrl+R`/`F5` 刷新或重连、`Ctrl+T` 切模式、`F1` 帮助、`Esc` 关闭浮层。TUI 请求 kitty 键盘协议消歧义，支持的终端（Ghostty/kitty）可区分 `Shift+Enter`/`Ctrl+Enter`；旧终端可用 `Ctrl+J`/`Alt+Enter` 换行。Bot 模式下 `Tab`/`Shift+Tab` 切换 bot，`Ctrl+A` 重开待处理弹层。鼠标支持滚轮滚动、点击侧栏/会话/新建会话、左下角“对话 / Bot”切换按钮（或页脚模式 chip）、折叠时间线行与代码编辑卡片展开/收起、提示框模型按钮、提示框光标定位与弹层选项/按钮；不支持拖拽、双击与右键菜单；`Ctrl+V` 或中键粘贴剪贴板文字、文件路径，或把剪贴板图片保存为临时文件并插入路径。输入 `/` 弹出交互式斜杠命令补全（内置 `/new`、`/clear`、`/sessions`、`/resume`、`/search`、`/rename`、`/fork`、`/archive`、`/pin`、`/model`、`/effort`、`/open`、`/details`、`/copy`、`/export`、`/theme`、`/editor`、`/help`、`/quit` 与 DSH `commands/list`/`commands/execute` 命令），输入 `@` 弹出工作区文件模糊引用补全；未知 `/...` 仍作为普通消息。
- **共用渲染**：聊天输入为多行编辑器（`MultilineInput`），弹层输入保持单行；bracketed paste 在聊天输入中保留换行且不触发发送（file URI 与带引号/转义的已存在路径会规整为本地路径）；提示框上方固定状态行显示生成中的模型/bot 或前缀快捷键提示；时间线回到底部后恢复自动跟随。Bot 消息与工作区可见的用户/agent 条目使用 `tui-markdown 0.3.15` + syntect 渲染 Markdown，配合 O(1) 修订号缓存与视口切片保持高帧率与零空闲 CPU；工作区折叠的系统/思考/工具/代码编辑行使用低反差纯文本与 LCS 差异预览。色板对齐 opencode 的 `opencode` 暗/亮主题（`DSH_GLANCE_THEME`、`COLORFGBG` 或 `/theme` 切换；`NO_COLOR` 使用终端默认色）。全部界面文案支持 zh-CN/en。
- **Ghostty OSC 7501**：仅在 stdout 为交互式 TTY 时以 `app=dsh-glance` 上报程序状态；状态 `idle`/`working`/`blocked`/`done`/`error`，blocked kind `permission`/`question`/`auth`，不做能力探测，不发送 `progress`，退出不发送 `state=clear`。`DSH_GLANCE_PROGRAM_STATUS` 大小写不敏感且不去首尾空白：未设置或精确空串开启；精确 `1`/`true`/`yes`/`on` 开启；其他值（含 `0`/`false`/`no`/`off` 与带空格）关闭。

依赖：Rust `ratatui 0.30.2`、`crossterm 0.29`、`tui-input 0.15.6`、`tui-markdown 0.3.15`（含 `syntect`；暗色 `Base16OceanDark`、亮色 `Base16OceanLight`）、启用 `stream`、`query` feature 的 `reqwest`，以及用于原生 DSH mux 的 `tokio-tungstenite 0.30`——不新增 C 系统库、不引入 Node/JavaScript 运行时、不新增配置键。

限制：工作区模式未覆盖 opencode 的全部路由/功能（不支持附件/图片上传或拖放（剪贴板图片仅把临时文件路径插入输入框，不直接上传）、自定义 agent、拖拽/双击/右键、亮暗切换以外的自定义主题与自定义模型 ID；仅应答 `approval/request` 与 `user-questions/request` waterfall）。Bot 模式同一时刻仅一个活跃 run（进行中不能发送或切换 bot，先取消）；提问为单选且自定义答案以服务端校验为准；其他 bot 只根据 `GET /v1/bots` 显示活动/空闲；不支持附件/图片上传、历史搜索/编辑/删除；429 只提示稍后重试且不显示延迟。不做配置热重载（`ui.language` 在重新打开时生效）。测试不发送真实 bot/DSH 流量；完整契约见 [SPEC §4.10](../../../docs/dsh-glance/SPEC.md)。

## 进阶文档

完整配置项、技术细节与开发指南已拆分至以下文档（英文）：

| 文档 | 内容说明 |
| :--- | :--- |
| [使用指南（User Guide）](../../../docs/dsh-glance/GUIDE.md) | 安装打包、首次引导、凭据机制、桌面伴侣操作、CLI 与 Wayland/niri 集成、已知限制 |
| [配置与插件参考（Configuration & Plugin）](../../../docs/dsh-glance/CONFIGURATION.md) | `config.toml` 全字段表、热重载规则、语言探测优先级、DSH 设置插件与路由 |
| [原生桌宠说明（Native Desktop Pet）](../../../docs/dsh-glance/DESKTOP_PET.md) | 素材查找顺序、pet pack、GStreamer 解码与输入区裁剪、物理交互、资源占用 |
| [开发与验证（Development & Verification）](../../../docs/dsh-glance/DEVELOPMENT.md) | Guix 开发环境、`justfile` 指令、代码门禁、i18n 检查与真机测试 |
| [当前架构地图（Architecture Map）](../../../docs/dsh-glance/engineering/ARCHITECTURE.md) | 运行时模块拓扑、状态所有权与边界约定 |

---

## 许可证与署名

- **程序代码**：采用 [MITNC-1.0](LICENSE) 许可。
- **桌宠素材署名**：桌宠形象与动画素材来自 [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14（代码采用 MIT 许可，素材按 **CC BY-NC-SA 4.0** 授权）。本仓库与安装包**不包含、不分发**任何桌宠素材，仅在运行时读取本机已安装的素材或用户在设置中主动下载到本地的数据目录。
