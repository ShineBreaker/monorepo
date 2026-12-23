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
      <h3>⚡ 快捷输入与文件拖放</h3>
      <p>
        左键短按桌面伴侣（或绑定快捷键 <code>dsh-glance --toggle-prompt</code>）即刻展开原生输入面板。将本地文件直接拖入徽章或桌宠，自动附带绝对路径并快速发起新会话。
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
        内置零构建依赖的 <strong>DSH 设置插件</strong>，直接在 DSH WebUI 中提供「桌面伴侣」设置面板——支持实时磨砂预览、桌宠切换、一键下载素材、保存热重载，并在 DSH 0.3.0+ 上自动同步登录凭据。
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
        轻量 Rust <strong>ratatui</strong> 终端对话界面，通过 DS-Bot 本地 API 对话，并对齐 opencode 会话主界面（右侧栏、多行提示框、raised 用户消息块、opencode 风格页脚按键提示）；支持 SSE 流式回复、翻阅 bot 历史、应答审批/提问与取消/续流 run——无需打开 WebUI，也不初始化 GTK/WebKit。通过 <code>dsh-glance --tui</code> 与桌面守护进程并存运行。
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
1. 勾选安装 **dsh-glance 设置插件**（在 DSH 0.3.0+ 上自动同步登录凭据）。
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
dsh-glance --status             # 查看连接、主窗口与伴侣状态
dsh-glance --quit               # 优雅退出常驻进程
dsh-glance --tui                # 打开终端界面（DS-Bot 本地 API，需要交互式 TTY）
```

---

## 终端界面（`--tui`）

`dsh-glance --tui` 以同一二进制启动前台终端界面：在 GTK/WebKit 初始化之前进入，不依赖 `DISPLAY`/`WAYLAND_DISPLAY`，不使用守护进程的单实例 IPC，可与桌面守护进程及其他终端界面会话并存。它直接对接 **DS-Bot 本地 API**，无需打开 DSH WebUI。

```sh
env -u DISPLAY -u WAYLAND_DISPLAY dsh-glance --tui
```

前置条件与启动：

- DS-Bot 本地 API 默认关闭：在 DS Bot **设置 → 连接 → API** 中启用并创建访问令牌。scope：`read`（bot 列表、历史、run 查询与续流）、`message`（发送、取消与提问应答），审批动作另需 high-risk `approval`。
- 端点与 token 复用现有配置/环境变量：`pet.ds_bot_endpoint` / `pet.ds_bot_token`、`DS_BOT_API_ENDPOINT` / token 环境变量，或候选 DSH home（`dsh.home`、`DSH_HOME`、`~/.local/share/dsh`、`~/.dsh`、`~/.ds-bot`）下的 `bot/api-endpoint.json`。端点仅允许本机 `http://`（`127.0.0.1`、`localhost`、`[::1]`）。`pet.ds_bot_enabled` **不是**终端界面的前置开关（它只绑定桌宠快捷输入）；`pet.ds_bot_id` 作为首选 bot。
- 终端界面对配置**只读**：`config.toml` 缺失时不创建、不写盘，回退到环境变量与候选 DSH home 并显示非阻塞提示；配置非法、端点缺失/无效或 token 缺失时显示本地化全屏错误与解决指引，绝不回退到原生 DSH 会话。token 不显示在 UI、日志或 OSC 中。
- stdin 与 stdout 必须都是交互式 TTY；`--tui` 必须是首个且唯一参数（带额外参数退出 `2`，非 TTY 退出 `1`；正常退出 `0`，启动/终端错误 `1`，Ctrl-C/SIGINT `130`，SIGTERM `143`；所有退出路径恢复终端并发送显示光标的 `Show` 序列，panic 恢复为尽力而为）。

支持的能力：

- 对齐 opencode 会话主界面的轻量 ratatui 层：终端宽度大于 120 列时右侧停靠 42 列侧栏（raised 表面、选中 bot 名称/状态、两行 bot 列表、底部连接状态/端点），`Ctrl+B` 可隐藏/恢复；窄终端默认隐藏，`Ctrl+B` 以右侧浮层打开并用 scrim 压暗主区。会话主列左右留白 2 列：用户消息为整行 raised 块 + `┃` 边框，助手 Markdown 左缩进 3 列并在底部显示 `bot · DS-Bot` 元信息行，提示框带左边框/底边且多行文本区最多 `max(H/3, 6)` 行，页脚左侧显示连接信息、右侧按 opencode 风格排版按键提示。连接状态与 bot 列表（首选 bot 按 id/name 匹配，找不到则选第一个并提示）；选中 bot 显示本地状态，其他 bot 显示活动/空闲。
- SSE 流式回复（`delta`、`human.required`、`run.resumed` 与终态事件）；`Ctrl+X` 取消当前 run，`Ctrl+R` 续流（含自动 `Last-Event-ID` 重试）。
- bot 历史分页（在顶部按 `PageUp` 加载更早消息），通过稳定条目 ID 与当前流式消息合并。历史是 DS-Bot 的长生命周期 bot 对话历史，**不是** DSH 原生会话。
- 审批与提问弹层（`Enter` 提交、`Esc` 关闭、`Ctrl+A` 重开）；`secret`、`browser_hold`、`view`、隐私/本机审批及 `canRespondViaApi: false` 必须在桌面、手机或网页界面处理，终端界面不会通过 API 应答或伪装成功。
- 按键：`Enter` 发送，`Shift+Enter`/`Ctrl+Enter`/`Alt+Enter`/`Ctrl+J` 在多行输入中换行，`↑`/`↓` 优先在输入内跨视觉行移动光标（否则滚动会话），`Tab`/`Shift+Tab` 切换 bot（无活跃 run 时），`Ctrl+B` 切换侧栏（宽终端停靠显隐/窄终端浮层），`F1` 帮助，`Ctrl+Q` 正常退出，`Ctrl+C` 立即退出；`q` 是普通输入字符，`Esc` 关闭弹层/帮助/侧栏浮层且不会退出或取消流；bracketed paste 在聊天输入保留换行（不触发发送），弹层单行自定义回答把换行折成空格；全部界面文案支持 zh-CN/en，`NO_COLOR` 可禁用彩色。
- 全部消息（用户、助手、系统、错误，含历史与流式）使用 `tui-markdown 0.3.15` 做 Markdown 渲染，并默认启用 `highlight-code`（syntect）语法高亮：标题、粗体/斜体、列表、链接、行内代码、表格与 fenced 代码块。`mermaid` 代码块由独立模块绘制为图表（flowchart、sequence、state、timeline、gitGraph、gantt），该模块移植自 `anomalyco/opencode` 的 `packages/cli-rs/crates/mermaid`（MIT）；非法语法回退为代码块，流式中不完整输入不会 panic。样式跟随与 opencode `opencode` 主题逐项对齐的 TUI 暗/亮语义色板（`DSH_GLANCE_THEME`、`COLORFGBG`；`NO_COLOR` 时使用终端默认色）。

依赖：Rust `ratatui 0.30.2`、`crossterm 0.29`、`tui-input 0.15.6`、`tui-markdown 0.3.15`（含 `syntect`；暗色用代码主题 `Base16OceanDark`，亮色用 `Base16OceanLight`）、`indexmap`、`regex`、`unicode-segmentation` 与启用 `stream` feature 的 `reqwest`——不新增 C 系统库、不引入 Node/JavaScript 运行时、不新增配置键。

Ghostty OSC 7501 程序状态：

- 仅在 stdout 为交互式 TTY 时上报 `idle` / `working` / `blocked` / `done` / `error`，带 `app=dsh-glance`（blocked 的 kind 为 `permission` / `question` / `auth`；不发送 `progress`）。不做 capability 探测，退出不发送 `state=clear`，将 `done`/`error` 留给用户；切换 bot 会发出带新标题的新 `idle`。
- 默认开启；`DSH_GLANCE_PROGRAM_STATUS` 大小写不敏感且**不去首尾空白**：未设置或精确空串为开启，精确等于 `1`/`true`/`yes`/`on` 为开启，其他值（含 `0`/`false`/`no`/`off` 及带空格的值）为关闭。例如：`DSH_GLANCE_PROGRAM_STATUS=0 dsh-glance --tui`。

限制：同一时刻仅一个活跃 run（进行中不能发送或切换 bot，先 `Ctrl+X` 取消）；不支持附件/图片上传、历史搜索/编辑/删除、鼠标；提问为单选，自定义答案以服务端校验为准；其他 bot 只根据 `GET /v1/bots` 显示活动/空闲；不做配置热重载（`ui.language` 在重新打开时生效）；429 只提示稍后重试且不显示 `Retry-After`；在收到 `runId` 前取消只会本机中止流。详见[使用指南](../../../docs/dsh-glance/GUIDE.md)、[配置参考](../../../docs/dsh-glance/CONFIGURATION.md)与 [SPEC](../../../docs/dsh-glance/SPEC.md)。

---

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
