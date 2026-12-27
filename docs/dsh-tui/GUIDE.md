# `dsh-tui` 用户指南

本文档说明安装、启动、工作区/Bot 双模式、配置与凭据、快捷键、OSC 7501 与退出码。完整契约见 [`SPEC.md`](SPEC.md)；开发与测试见 [`DEVELOPMENT.md`](DEVELOPMENT.md)。

## 安装与构建

`dsh-tui` 是一个无 GUI 依赖的 Rust 二进制，需要 Rust 1.96+，或使用仓库的 GNU Guix `manifest.scm`：

```sh
just build          # 构建 target/release/dsh-tui
just app-run        # 构建 debug 并运行
just pkg-build      # 通过 modules/monorepo/packages/dsh-tui.scm 构建 Guix 包
just pkg-install    # 安装到当前 Guix profile
```

也可以直接 `cargo build --release --locked`。二进制不链接 GTK/WebKit/GStreamer/Wayland，不要求 `DISPLAY` 或 `WAYLAND_DISPLAY`。

## 启动

```sh
dsh-tui                  # 以当前目录进入工作区模式
dsh-tui ~/Projects/demo  # 以指定目录进入工作区模式
dsh-tui --help           # 帮助
dsh-tui --version        # 版本
```

- `dsh-tui [DIR]` 只接受零个或一个目录参数；未知选项、多余参数、空/以 `-` 开头或不存在/非目录的 `DIR` 会在进入终端界面之前报错并退出 `2`。
- stdin 与 stdout 必须都是交互式 TTY，否则报错并退出 `1`（不写 OSC 序列、不进入 raw mode）。
- 旧入口 `dsh-glance --tui` 不属于本应用；`dsh-tui` 不需要 `--tui`。

## 工作区模式（默认）

工作区模式通过原生 DSH 客户端连接本机 `dsh web`：

1. 确认本机 `dsh web` 正在运行（本机由 Guix Shepherd 服务 `dsh-web` 管理，可用 `herd status dsh-web` 查看）。
2. 准备 DSH 凭据：`dsh web` 的启动行（`dsh web: http://127.0.0.1:3080/?token=…`）或登录会话文件。`dsh-tui` 优先读取 `${XDG_CONFIG_HOME:-~/.config}/dsh-tui/` 下的 `launch-url` 与 `session`；缺失时**只读**探测 `${XDG_CONFIG_HOME:-~/.config}/bot-glance/` 下的同名文件。文件必须仅当前用户可读写（推荐 `0600`）。
3. 启动 `dsh-tui [DIR]`。若 `DIR` 不是已登记的 DSH 工作区，会询问是否通过 `workspace/create` 加入；拒绝后会话归入 **Unclassified**。不带 `DIR` 时直接进入主页，不弹询问。

`dsh-tui` 只读配置与凭据：登录交换得到的新 cookie 只保留在内存中，绝不写回磁盘；`config.toml`、`launch-url`、`session` 都不会被创建或改写。

### 界面

- **主页**：五分行 `dsh-tui` ASCII Logo、居中 75 列输入框、底栏显示当前目录与快捷键提示；左下角是 `Chat / Bot` 两段模式切换，右下角显示 `dsh-tui <version>`。
- **对话视图**：opencode 风格会话布局；系统提示、注入上下文、思考与工具调用默认折叠为低对比单行，点击可展开/收起；代码编辑卡片预览最多 5 行 diff。输入框上方固定状态行显示当前模型/bot、生成状态或 `/` 命令提示；新内容在滚动到底部时自动跟随。
- **侧栏**：宽于 120 列时停靠 42 列右侧栏；窄终端默认隐藏，`Ctrl+B` 以带压暗遮罩的浮层打开。包含新建会话、工作区分组及会话、Unclassified 分组与底部连接/目录信息。
- **命令**：`/resume`（会话选择器）、`/new`、`/model`、`/open [DIR]`、`/help`、`/quit` 为本地命令；已进入会话后输入 `/` 会懒加载 DSH `commands/list` 并在 `commands/execute` 执行未知/服务端命令。
- **审批与提问**：`$events` waterfall 中的 `approval/request` 与 `user-questions/request` 弹出模态框；应答经 `$events/result` 以捕获的 `clientId`/`eventId` 回传。非这两类 waterfall 不在工作区模式支持范围内。

### 快捷键

| 场景 | 按键 | 动作 |
| :--- | :--- | :--- |
| 工作区/Bot 切换 | `Ctrl+T`，或点击主页左下角 `Chat / Bot` 切换 | 在原生 DSH 与 DS-Bot API 之间切换 |
| 输入框 | `Enter` | 发送（主页会创建会话） |
| 输入框 | `Shift+Enter`、`Ctrl+Enter`、`Alt+Enter`、`Ctrl+J` | 插入换行而不发送 |
| 输入/对话 | `↑` / `↓` | 在可视行间移动光标；走到首/末行时转为滚动对话 |
| 对话 | `PageUp`、`PageDown`、`Ctrl+End` | 翻页/加载更早历史；跳到底部并恢复跟随 |
| 工作区 | `Ctrl+N` / `Ctrl+S` / `Ctrl+G` | 新建会话 / 会话选择器 / 模型选择 |
| 工作区 | `Ctrl+O` 或侧栏按钮 | 打开目录弹层 |
| 工作区 | `Ctrl+B` | 展开/收起右侧栏（窄终端为浮层） |
| 工作区 | `Ctrl+X` / `Ctrl+L` / `Ctrl+R` 或 `F5` | 取消当前运行 / 重载会话 follow / 刷新目录与会话或重试连接 |
| 任意状态 | `F1`、`Esc` | 打开/关闭帮助；关闭浮层/帮助/可取消弹层 |
| 任意状态 | `Ctrl+P` | 打开命令面板，实时模糊过滤全部命令 |
| 任意状态 | `Ctrl+C` | 有活跃生成时第一次按下请求停止；再次按下（或空闲时）退出 `130` |
| 任意状态 | `Ctrl+V` 或鼠标中键 | 粘贴剪贴板文本/文件路径（剪贴板图片保存为临时文件并插入路径） |
| 任意状态 | `Ctrl+Q` | 普通状态且无弹层、帮助、活跃 run 时退出 `0`；否则显示提示不退出（启动配置错误页按 `Ctrl+Q` 退出 `1`） |

进入时请求 kitty 键盘协议消歧义，支持 `Shift+Enter`/`Ctrl+Enter`/`Ctrl+T`/`Ctrl+M`；忽略该协议的终端可用 `Ctrl+J`/`Alt+Enter` 换行、`Ctrl+T` 切换模式。鼠标捕获在进入时开启：滚轮滚动对话/侧栏/帮助/选择器；左键点击侧栏工作区与会话、新建会话、主页 `Chat / Bot` 切换、底栏模式芯片、折叠条目与代码编辑卡片、模型按钮、输入框光标定位、模态框选项/按钮、遮罩及帮助背景；不支持拖拽、双击、右键菜单与终端文件拖放。

## Bot 模式（DS-Bot 本地 API）

Bot 模式不依赖 DSH WebUI：它连接 DS-Bot 本地 API。

准备：

1. 在 DS Bot 的 **Settings → Connection → API** 启用本地 API，创建带 `read`、`message` 及（处理审批时）`approval` 权限的令牌。
2. 提供端点与令牌（优先级从高到低）：`config.toml` 的 `pet.ds_bot_endpoint` / `pet.ds_bot_token` → `DS_BOT_API_ENDPOINT` / `DS_BOT_API_TOKEN` → 候选 DSH home 的 `bot/api-endpoint.json`（`dsh.home`、`$DSH_HOME`、`~/.local/share/dsh`、`~/.dsh`、`~/.ds-bot`）。
3. 在 TUI 中按 `Ctrl+T` 或点击 `Chat / Bot` 切到 Bot 模式。DS-Bot 绑定缺失或无效不会阻止工作区模式启动；Bot 模式会显示本地化配置错误页，可点模式芯片返回工作区。

Bot 模式细节：

- 启动时检查 `GET /v1/health` 与 `GET /v1/bots`；瞬时网络/429/5xx 错误最多重试 3 次（1/2/4 秒），401/403/400/404/409 立即失败。选中 bot 后加载 `GET /v1/bots/{id}/messages?limit=200` 的长期对话历史（不是原生 DSH 会话）。
- ≥48 列时左侧停靠 bot 侧栏（宽度 16/20/24 列），更窄终端隐藏；`Ctrl+B` 切换。侧栏行与底栏模式芯片可点击。
- `Tab`/`Shift+Tab` 切换 bot；`Ctrl+X` 取消当前运行（含提交中）；`Ctrl+R`/`F5` 刷新并续流可恢复的中断运行；`Ctrl+L` 重载历史；`Ctrl+A` 重新打开已关闭但等待处理的动作模态框；`F1` 帮助。
- 运行活跃期间禁止切换 bot 与发送新消息；取消需要 `message` 权限。错误按 400/401/403/404/409/429/5xx 映射为本地化标题、脱敏详情与操作引导。
- `secret`、`browser_hold`、`view`、隐私/本地审批与 `canRespondViaApi: false` 的动作不能经 API 应答，需在其它 DS Bot 客户端处理。

## 配置

配置目录为 `${XDG_CONFIG_HOME:-~/.config}/dsh-tui`，只读取已有 `config.toml`，永不创建或改写。缺失时回退到环境变量、候选 DSH home 与系统 locale。

```toml
[dsh]
url = "http://127.0.0.1:3080/"
home = "~/.dsh"
retry_max_attempts = 5
retry_step_secs = 5

[pet]
ds_bot_enabled = false
ds_bot_id = ""
ds_bot_endpoint = ""
ds_bot_token = ""

[ui]
language = "zh-CN"   # "zh-CN"、"en" 或 "auto"
```

- `[dsh].url`：DSH Web 基址，必须是 HTTP(S) 且不得在 URL 中包含用户名/密码或 fragment；加载后保证以 `/` 结尾。`DSH_URL` 环境变量可在文件 URL 写坏时覆盖它。
- `[dsh].home`：默认 DSH home，用于寻找 `bot/api-endpoint.json`；`DSH_HOME` 覆盖。空值报错。
- `[dsh].retry_*`：固定为 5 与 5，其它值报错。
- `[pet]` 的 DS-Bot 字段：`ds_bot_endpoint` 为空或指向本机回环 `http://127.0.0.1` / `localhost` / `[::1]`；`ds_bot_id` 作为 Bot 模式默认选中的 bot；`ds_bot_token` 为空时使用 `DS_BOT_API_TOKEN`。
- `[ui].language`：`zh-CN` / `en` / `auto`，非法值报错。
- 其它旧桌面字段（`main_window`、`widget`、桌宠图形字段、`theme` 等）未知但会被忽略，不影响启动。

## 环境变量

| 变量 | 作用 |
| :--- | :--- |
| `DSH_TUI_LANG` | 界面语言：`zh-CN`、`en` 或 `auto`；优先于 `[ui].language` |
| `DSH_TUI_THEME` | 明暗主题：`dark` 或 `light`；覆盖 `COLORFGBG` 检测 |
| `NO_COLOR` | 非空时所有前景/背景退回终端默认色 |
| `DSH_TUI_PROGRAM_STATUS` | OSC 7501 门控；见下文 |
| `DSH_URL` / `DSH_HOME` | 覆盖 `[dsh].url` / `[dsh].home` |
| `DS_BOT_API_ENDPOINT` / `DS_BOT_API_TOKEN` | DS-Bot 端点/令牌覆盖配置与自动发现 |
| `COLORFGBG` | 未设 `DSH_TUI_THEME` 时按背景色号推断明暗 |

语言解析优先级：`DSH_TUI_LANG` → 配置 `[ui].language` → 系统 locale（`LC_ALL`/`LC_MESSAGES`/`LANG`）→ `zh-CN`。

## Ghostty OSC 7501 程序状态

`dsh-tui` 以 `app=dsh-tui` 上报 Ghostty OSC 7501 程序状态：`idle`、`working`、`blocked`（携带 `permission`/`question`/`auth`）、`done`、`error`。标题为当前/选中 bot 或会话名称，阻塞消息为脱敏摘要，错误消息为脱敏失败文本，`done` 不带消息。不做能力探测，不发送 `progress` 或 `state=clear`；正常退出、错误或信号退出后 `done`/`error` 保留供终端消费。只有本轮实时观测到 working 后才可能上报 `done`/`error`；历史或投影状态不会上报；被停止/中断的实时轮次报告 `idle`。

仅在 stdout 是交互式 TTY 且 `DSH_TUI_PROGRAM_STATUS` 未关闭时写出（按字面读取，不 trim）：未设置或空 → 启用；大小写不敏感 `1`/`true`/`yes`/`on` → 启用；其它值（含 `0`、`false`、`no`、`off` 或带多余空格）→ 禁用。

```sh
DSH_TUI_PROGRAM_STATUS=0 dsh-tui   # 关闭 OSC 7501 上报
```

## 退出码与终端清理

| 退出码 | 含义 |
| :--- | :--- |
| `0` | 正常空闲状态且无弹层/帮助/活跃 run 时按 `Ctrl+Q` |
| `1` | 非 TTY、终端初始化/渲染失败，或启动配置错误页 `Ctrl+Q` 退出（`StartupError`） |
| `2` | 命令行用法或目录错误 |
| `130` | `Ctrl+C` 或 SIGINT |
| `143` | SIGTERM |
| Rust panic 默认 | panic；尽力恢复终端（panic hook / Drop） |

每条退出路径都会恢复 raw mode、关闭 bracketed paste 与鼠标捕获、弹出键盘协议增强标志、重置背景色、离开备用屏并显示光标（包含初始化失败与 panic 回退）。终端先于后台桥恢复，`config.toml` 与 DSH 凭据始终不会被修改。

## 已知范围与限制

- 工作区模式遵循 opencode 的主页/对话壳，不覆盖其全部路由：不支持附件/图片上传或拖放（剪贴板图片与文件路径仅以文本路径插入）、交互式命令补全/参数提示、自定义 agent/权限配置、会话重命名/删除/搜索、多选提问、右键/双击/拖拽、终端文件拖放或自定义主题。审批/提问仅覆盖 `approval/request` 与 `user-questions/request`，不支持手工输入自定义模型 ID。
- Bot 模式不支持原生 DSH 会话创建/恢复；不支持附件/图片上传、历史搜索/编辑/删除。多选提问仅支持单选（自定义答案由服务端校验）；`secret`、`browser_hold`、`view`、隐私/本地审批与 `canRespondViaApi: false` 需在其它客户端处理。429 只显示稍后重试提示，不自动等待；无 `runId` 的取消只在本地中断流；不可续流的中断会清除活跃运行，可续流的中断保留供 `Ctrl+R` 续流。
- 无配置热重载：配置与 `[ui].language` 在打开 TUI 时读取一次；修改后重新打开。鼠标仅支持终端 SGR 事件（无系统拖拽/惯性）。
- fenced `mermaid` 代码块按普通语法高亮代码渲染，不绘制 Mermaid 图形。
