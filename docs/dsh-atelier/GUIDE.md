# dsh-atelier — 使用指南

`dsh-atelier` 是 DeepSeek Harness（DSH）的一个插件：把 DSH 里的 agent 与
**herdr-core**（`hc`）和 **nex**（`rex`）里的终端、coding agent 放进同一个房间。

## 正向：DSH → 对端（peer）

八个后端中立的工具（`peer_*`）驱动外部终端。对端引用写成 `backend:id`：
`herdr:t7`、`herdr:box/t7`、`nex:block:<uuid>`；也可以只写 id 或终端名，只要它能唯一匹配。

| 工具 | 作用 |
| --- | --- |
| `peer_list` | 列出对端（`backend` 可选过滤；`all` 含已结束的） |
| `peer_start` | 在某个后端新开终端并启动程序（`command` argv / `line` shell 行 / herdr `template`+`task`），立即返回 `peer` |
| `peer_send` | 粘贴文本并回车（`submit` 默认 true）；`wait:true` 等这次 send 开启的轮次；被 blocked 的对端拒绝，除非 `force` |
| `peer_read` | 读对端屏幕 / 历史（`lines`） |
| `peer_wait` | 等对端不再 working / 退出 / 输出匹配；**超时是 check-in 不是失败** |
| `peer_keys` | 按命名键（enter / esc / ctrl+c / …） |
| `peer_interrupt` | 停当前轮（herdr：esc 或 ctrl+c；nex：escape） |
| `peer_close` | `mode: kill`（默认，结束程序并移除终端）或 `interrupt` |

短命、有界的命令仍然用 bash 工具；需要一个存活、可观察、可被 steer 的终端时才用 peer。

**审批**：`peer_start`、`peer_close(kill)`、`peer_send(force)` 会经 `tools/pre-execute`
返回 `ask`，交给 DSH 当前会话的权限机制（会话的 approval 策略与 UI 应答者；没有应答者时 fail closed）。
普通 `peer_send` 不打扰用户。

**子代理**：`subagent_atelier`（`@deepseek-ai/dsh-tool-subagent` 绑定 provider `atelier`）
把一段自包含任务交给外部 coding agent（`subagent.command`，如
`['pi', '--model', 'magpie/group/cheap-first']`，或 herdr `subagent.template`），
它只执行一次并返回最终文本。

### 两端都能看到协作终端（herdr）

`peer_start` 与 `subagent_atelier` 在 herdr 上创建的终端同时出现在两边：

- **herdr-app**：终端带 `herdr.space=dsh-atelier` 标签，app 自动接管（开
  keep）并放进专用 space `dsh-atelier`，每个终端一个 tab；该 space 由
  app 首次接管时创建，插件随后尽力把它命名为 `dsh-atelier`（一次性）。
- **DSH**：调用方 Session 的右侧终端面板自动出现一个终端 tab，运行
  `hc attach <id>`，可交互；peer/subagent 结束时关闭该 tab，若已被用户
  接管则交还用户（release）而不关闭。

范围只含 `peer_start` 与 `subagent_atelier`，DSH 会话镜像（`dsh-*`）不
参与。nex 后端不受影响。DSH 侧受终端面板的 `maxAgentTerminals` /
`maxTerminals` 限制，取不到时只记日志，不影响 herdr 协作本身。

## 反向：让后端看见 / 跟 DSH 说话

### 第 1 层：OSC 7501 上报器（可选，默认关）

`expose: osc` 时，若 `dsh web` 跑在 herdr 终端（`HC_TERMINAL_ID`）或 nex block
（`REX_BLOCK` + `NEX=1`）里，插件把当前活跃会话的状态写成 OSC 7501
（`working` / `idle` / `done` / `blocked` / `error`），其它会话作为 `id=` 子记录。
`stdio` 不是终端时退 `/dev/tty`；写失败全部隔离，不影响宿主。
不要与其它也写根记录的插件（dsh-supervision / dsh-herdr 等）同时开。

### 第 2 层：会话镜像（默认开，`mirror.auto`）

每个开始运行的 DSH 会话自动在后端开一个终端（herdr 名 `dsh-<短 id>`，带
`atelier.session` / `atelier.title` 标签）运行 `src/reverse/proxy.js`：

- 终端里显示会话的对话文本（`❯ 用户`、`⏺ 回复`、工具调用、`✻ done` 等），
  并写 OSC 7501 状态；终端标题用 OSC 2。
- 在这个终端里输入的一行文字（例如从别的终端 `hc send dsh-xxxx "…"` 或
  `rex send -b <block> …`）会以 **steer** 模式进入该 DSH 会话；Esc / Ctrl+C 取消当前轮。
- `/atelier` 命令可手动把当前会话镜像出去并打印对端引用。

控制通道：`$DSH_HOME/atelier/control.sock`（Unix socket，每行一条 JSON），
协议见 `DESIGN.md`。

## 设置页（Plugins → dsh-atelier）

插件自带设置页（`src/client.js`，注册在 `plugins.bundle.config` 槽），编辑三个
volatile 字段，保存即写入 profile 的 cordis patch 并即时生效：

- **默认后端**：`herdr` / `nex` —— 也是 `peer_*`、镜像和 `subagent_atelier` 的默认后端
  （调用里显式传的 `backend` 仍优先）。
- **Agent**：`subagent_atelier` 运行的命令（`pi`、`claude`、`codex`、…；PATH 里能找到的
  会在选项里标为可用）。
- **模型**：作为 `--model` 传给该 agent；agent 为 `pi` 时候选来自 pi 的
  `models.json`（`provider/model-id`）。

选项来自 owner-only 路由 `GET /api/atelier.options`（`src/options.js`）：后端及可用性、
PATH 上的 agent、pi 模型。`subagent.command`（argv）与 `subagent.template` 仍然覆盖
agent+model。

## 配置

见 `apps/agents/dsh-atelier/README.md` 的配置示例；插件在
`~/.dsh`（或 `DSH_HOME`）下使用 `atelier/control.sock`。

## 兼容性

- DSH 0.4.x（社区实测 0.4.0-rc.1；本插件在 0.4.0-rc.1/rc.2 的接口上编写）。
- herdr-core `hc` ≥ 0.1.23（`hello` generation 1）。
- nex 0.4.0（`api_revision 37`，实测）：`rex` 只在 Nex pane 的 PATH 首位，插件依次找
  `REX_BIN` → PATH → `~/.local/bin/rex` → nex 自己的垫片 `~/.local/share/nex/bin/rex`。
- nex 限制：rex CLI 不暴露 activity（`peer_list` 里 nex 对端 `state: unknown`）；
  `peer_wait` / `subagent_atelier` 的等待以「程序退出」为准（无 turn 完成信号）；
  `peer_close` 用 ctrl+c、ctrl+d 分两次发送。
