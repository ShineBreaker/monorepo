# dsh-atelier — 设计

## 定位

`dsh-atelier` 是 DSH 插件，负责 DSH 与外部终端运行时（herdr-core / nex）的**双向沟通**：

- **正向**：`peer_*` 工具 + `subagent_atelier` provider —— 后端无关的 `AgentBackend` 接口。
- **反向**：DSH 会话 → 后端终端（会话镜像，OSC 7501 + steer 输入）；以及可选的宿主级
  OSC 7501 上报器。

设计借鉴了社区实现（MIT）：`Hariketsu/dsh-herdr-bridge`（控制 socket + 每会话 proxy +
OSC 7501 映射 + 输入解析）、`btspoony/dsh-supervision`（root/child OSC 记录）、
`accoutmissing/dsh-herdr` / `4staying/dsh-herdr-workbench`（`hc connect` 行 JSON-RPC）、
`dsh-plugin-agent-teams`（detached 子进程 + 进程组回收）、`dsh-tmuxctl`（安全三原则）。

## 模块

```
src/index.js            apply(ctx)：注册后端、工具、systemPrompt 段、skill、subagent provider、
                        /atelier 命令、pre-execute 审批门、镜像与 OSC 上报；导出 Config（schemastery）
src/config.js           normalizeConfig + volatile 字段读取
src/options.js          GET /api/atelier.options：后端可用性、PATH 上的 agent、pi 模型
src/client.js           浏览器半侧：Plugins → dsh-atelier 的设置页（plugins.bundle.config 槽）
src/registry.js         BackendRegistry：register / preferred / resolve(peer) / list / start / call
src/tools.js            8 个 peer_* 工具（defineTool）
src/state.js            后端记录 → PeerInfo；状态词映射
src/errors.js           AtelierError（PEER_NOT_FOUND / PEER_BLOCKED / …）+ 后端错误映射
src/subagent.js         AtelierSubagentProvider（providerName = atelier）
src/render.js           Renderer（会话事件 → 终端文本）、OSC 7501、inputParser
src/backends/herdr.js   HcClient（hc connect 子进程，JSON-RPC 行协议）+ HerdrBackend
src/backends/nex.js     runRex（execFile 包装）+ NexBackend
src/reverse/osc.js      第 1 层：OSC 7501 上报器（宿主在终端里时）
src/reverse/mirror.js   第 2 层：控制 socket + 每会话 bridge
src/reverse/proxy.js    跑在后端终端里的 thin proxy
src/dshview.js          每个 herdr peer/subagent 终端的 DSH 侧栏终端（hc attach）
src/herdr-app.js        给 herdr-app 的 dsh-atelier 专用 space 命名（一次性）
```

## HerdrBackend：hc connect

- `spawn(hc, ['connect'])`，一行一条 JSON-RPC 2.0，复用同一个子进程；`hello` 校验
  `generation === 1` 与必需方法；子进程退出 → 所有 pending reject `unavailable`，下次调用重新启动。
- 方法映射：`terminal.run/list/get/read/send/wait/keys/interrupt/kill/rm/label/templates.list`。
- `terminal.send` 永远「粘贴+回车」（`submit:false` 不支持）；`blocked` 错误 kind → `PEER_BLOCKED`。
- `terminal.wait` 的 `timeout` 是 check-in 语义：`{ended:false, timedOut:true}` 不是错误。
- **不要**读 `hc` CLI 的文本输出；也**不要**发 `hc server stop/restart`（没有暴露）。
- 路径解析：配置 `hcPath` → `HC_BIN` → `HERDR_BIN_PATH` → `~/.local/bin` → `PATH`。

## NexBackend：rex CLI

- `whoami --json` 判可用（实测 Nex 0.4.0，`api_revision 37`）；`block ls -A --json` 列 block
  （`block_id` / `label` / `program` / `cwd`）。
- `run --json --focus=false [--label L] [-c DIR] [--env K=V] [--split D] -- <cmd…>` → `block_ids[0]`。
- `send [-b ID] [--submit] -- <text>`；`capture -b ID --trim --format text`；
  `wait --json --for Ns <block-id>`（内部轮询 `nex.block_status`）；
  `send-key -b ID <keys…>`；`interrupt` = `send-key escape`。
- `close`：rex CLI 没有 `block.close`，用 `ctrl+c`、`ctrl+d` 分**两次** `send-key` 调用（间隔
  200ms）——一次 input 里连发两键不会让 shell 退出。
- `rex` 只在 Nex pane 的 PATH 首位；插件按 显式 `rexPath` → `REX_BIN` → `PATH` →
  `~/.local/bin/rex` → nex 自己的垫片 `$XDG_DATA_HOME/nex/bin/rex`（`~/.local/share/nex/bin/rex`）查找。
- 限制：rex CLI 不暴露 activity 状态（`view_block` 无 activity，`nex.block_status` 只有
  running/exited/unknown）→ `peer_list` 的 nex 对端 `state: unknown`；`wait` 只等程序退出，
  因此 nex 上无法判断「一轮结束」——`subagent_atelier` 用 nex 时要让 agent 进程自行退出
  （或把 subagent 后端留在 herdr）。
- 每个调用一个子进程（`detached:true`，超时按进程组 kill——DSH 沙箱会在 shell 退出时回收直接子进程）。
- 镜像（第 2 层）在 nex 上可用：`rex run` 建 block 跑 proxy（`--env ATELIER_CONTROL=…`），
  `rex send --submit` 的输入经 control socket 变成 steer prompt（集成测试覆盖）。

## 状态映射（OSC 7501）

`agent/status=running` → `working`；`turn/end{completed|max-tokens}` → `done`；
`turn/end{aborted|interrupted}` → `idle`；`turn/end{error|blocked}` → `error`（msg=原因）；
审批/提问挂起 → `blocked`（kind=permission|question）。报错保持 `error` 到下一回合。

## 反向第 2 层：镜像协议（`$DSH_HOME/atelier/control.sock`）

每行一条 JSON：

| 方向 | 消息 | 含义 |
| --- | --- | --- |
| proxy→host | `{"t":"hello","v":1,"session":"<id>","term":"<可选>","cols":100}` | 绑定到会话 bridge |
| host→proxy | `{"t":"welcome","v":1,"session":"…","grace":30}` | 握手确认 |
| host→proxy | `{"t":"out","d":"…"}` | 终端文本（含 OSC 7501 / OSC 2） |
| proxy→host | `{"t":"in","d":"…"}` | 终端的原始输入字节 |
| host→proxy | `{"t":"bye","reason":"…"}` | 退出 |

- proxy 留在 cooked/raw：已是 TTY 时设 raw 模式，把按键原样转发给 host 的 `inputParser`
  （Enter 提交，Esc/Ctrl+C 取消，反引号粘贴标记剥离，host 负责回显）。
- host 在 `agent/status=running` 时 `launch()`：`backend.start({command:[node, proxy], env:{ATELIER_CONTROL,…},
  name:'dsh-<short>', labels:{atelier.session,atelier.title}})`；重载后重新扫描运行中的会话（3s 后）。
- 监听 `agent/status`、`session/event`、`agent/assistant-stream`、`agent/disposed`；跳过 subagent 会话。
- 输入 → `sessionController.prompt({requestId, sessionId, mode:'steer', content:[{type:'text',text}]})`；
  Esc → `sessionController.cancel({sessionId})`。
- 归档/关闭会话？当前只处理 `agent/disposed`；归档不关终端（后续可接 `domain/changed`）。

## 协作终端在 herdr-app 与 DSH 两侧可见

- **herdr-app**：herdr-app 只接管带 `herdr.space=<id>` 标签的活终端（自动
  `terminal.keep`），没有标签的 herdr-core 终端留在后台。`HerdrBackend.start`
  在 `showInApp: true` 时给 `terminal.run` 加 `herdr.space=dsh-atelier` 标签
  （已有值不覆盖），因此 `peer_start` / `subagent_atelier` 的终端会自动进
  herdr-app 的专用 space，每个终端一个 tab（不指定 `herdr.tab` 时 app 的
  adopt 逻辑为每个终端新建 tab）。首次接管后 app 会以首个终端目录命名该
  space，`herdr-app.js` 在收到 `onShown` 后尽力调用
  `herdr-app do space.rename` 一次性改名为 `dsh-atelier`（标记文件
  `$DSH_HOME/atelier/herdr-app-space-dsh-atelier.named`，失败下次再试）。
- **DSH**：DSH 右侧终端面板只显示 `terminalController` 管理的终端。每个
  herdr 终端启动后，`DshTerminalViews` 通过
  `terminalController.openForAgent(parentAgent, …)` 在调用方的顶层 Session
  （子代理调用时沿 `header.parentSession` 上溯）开一个 Agent 终端，等 shell
  出提示符后写入 `exec <hc> attach <id>`。终端 tab 由侧栏自动显示、可交互；
  `peer_close` 与 subagent `dispose` 时关闭该 terminal，若已 `user-control`
  则 `release()` 交还用户。打开失败（无 terminalController、超过
  `maxAgentTerminals` / `maxTerminals`、沙箱拒绝等）只记日志，不阻塞
  `peer_start` / `subagent_atelier`。
- 范围：只有 `peer_start` 与 `subagent_atelier` 传 `showInApp: true`；
  `reverse/mirror.js` 的 `dsh-*` 镜像终端不加标签、不开 DSH 侧栏终端；nex
  后端忽略 `showInApp`。

## 设置页与 volatile 配置

- 插件导出 schemastery `Config`，三个字段标 `.volatile()`：`defaultBackend`、
  `subagentAgent`、`subagentModel`（其余字段仍在 cordis patch 里改）。`apply` 用
  `readVolatile()` 读当前值；`registry.preferred` 与 `subagent` 每次使用都读 live 值。
- Host 在 `ctx.inject(['settings'])` 里 `settings.configure({ auto: false })`；浏览器侧
  `src/client.js` 用 `ctx.configForms.get('atelier')` + `SettingsFormModel` 绑这三个字段，
  注册 `plugins.bundle.config`（key = 包名 `dsh-atelier`，locale 命名空间 `atelierSettings`）。
  client bundle 是手写 lazy-CJS factory（`window.__ModuleLoader__.load`），依赖
  `@deepseek-ai/dsh-client-ui-primitives/client` 的 `SettingsForm(Model)` / `settingsTextField`。
- 选项路由 `GET /api/atelier.options`（owner-only，`connection.fetch.register`）返回
  `{ backends:[{id,available}], agents:[{id,available}], models:{ pi:['provider/model', …] } }`；
  模型用 `<input list>` + datalist，无候选时退化为普通文本框。
- `package.json` 声明 `dsh.client`（platform web + inject）与 `exports["./client"]`；
  `@deepseek-ai/schemastery` 写进 peerDependencies（loader 的 peer 解析靠它；否则 schema 处于 absent）。
- `subagent.command` / `subagent.template` 仍优先于 agent+model；agent+model 生成
  `[agent, '--model', model]`（model 为空则只传 agent）。

## 审批门

`tools/pre-execute` waterfall：`peer_start`、`peer_send(force)`、`peer_close(kill)` → 
`{kind:'ask', reason, displayReason}`，由 DSH 的 approval 管线按会话策略与应答者决定；
没有审批通道时 fail closed（`APPROVAL_UNAVAILABLE`）。插件不自设 `ask/allow/deny` 配置。

## 测试

- 单位：`node --test test/*.test.mjs`（fake `hc connect`、fake `rex`、tools、render、proxy、mirror、subagent）。
- 集成：`ATELIER_IT=1 node --test test/herdr-integration.test.mjs` —— 隔离 `HC_SESSION` + scratch XDG，
  真实 herdr-core；agent 用 `pi --model magpie/group/cheap-first`。不触碰用户的默认 herdr 会话。
