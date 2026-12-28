# BOT Glance 统一驱动协议 v1

外部驱动方（随包的 Alma 插件、DSH 宿主插件，以及将来的脚本）都作为客户端连**同一个**本机 Unix
Socket 服务，用 NDJSON 请求/响应 + 事件广播驱动桌宠。协议里不出现后端名：事件元数据自带
`backend` / `bot_id` / `conversation_id`，由客户端自己声明是谁。

- 实现：`apps/agents/bot-glance/crates/bot-glance/src/driver/`
  （`protocol.rs` 帧与边界、`state.rs` 连接/锁/菜单状态、`server.rs` socket 传输、`gtk.rs` 桌面实现）
- 机器契约：[`driver.schema.json`](driver.schema.json)（JSON Schema 2020-12）
- 一次完整会话：[`driver-example.ndjson`](driver-example.ndjson)
- 统一客户端：`apps/agents/bot-glance/plugins/shared/bot-glance-driver-client.mjs`

## 1. 传输

| 项 | 值 |
| --- | --- |
| 路径 | `$BOT_GLANCE_SOCKET` → `$XDG_RUNTIME_DIR/bot-glance.sock` → 系统临时目录下的 `bot-glance.sock` |
| 权限 | `0600`，仅当前用户；目录由应用创建 |
| 单实例 | 已有实例在监听时新实例拒绝抢占同一路径；上次进程留下的死 socket 会被清理重建 |
| 帧格式 | 一行一个 JSON 对象，UTF-8，`\n` 结尾（NDJSON） |
| 单帧上限 | 8192 字节（含换行）。超限回 `frame_too_large` 并关闭该连接 |
| 连接上限 | 32 条；第 33 条收到 `too_many_clients` 后被关闭 |
| 顺序 | 同一连接上的帧严格按发出顺序到达（响应与事件共用一条有界出站队列） |
| 生命周期 | 应用启动时监听；`--quit` 或进程退出时停止并删除 socket 文件 |

连接建立后服务端立刻推两帧：`hello` 与一条当前 `state` 快照，客户端不必先发请求。事件队列满时
**事件**会被丢弃，**响应**不会被丢弃（响应走背压）。

## 2. 帧信封

```jsonc
// 客户端 → 服务端：请求（`id` 可选，≤64 字符，回显用）
{ "v": 1, "id": "r1", "type": "say", "text": "任务完成" }

// 服务端 → 客户端：响应（有 `id` 的请求恰好一条响应）
{ "v": 1, "type": "response", "id": "r1", "ok": true, "result": { "delivered": true, "pet": "main", "image": null } }
{ "v": 1, "type": "response", "id": "r1", "ok": false, "error": { "code": "locked", "message": "lock is held by alma" } }

// 服务端 → 客户端：事件（无 `id`）
{ "v": 1, "type": "lock_revoked", "owner": "alma", "label": "占用", "cause": "user" }
```

`v` 必须等于 `1`。入站帧不是 JSON 对象、缺 `v` / `type`、版本不符或字段越界都会回一条错误响应
（能解析出 `id` 就带同一个 `id`），连接保持可用；只有帧超长与连接超限会关闭连接。

### 事件

| `type` | 载荷 | 何时推送 |
| --- | --- | --- |
| `hello` | `protocol`、`socket`、`max_frame_bytes`、`max_clients`、`requests[]`、`events[]` | 连接建立 |
| `state` | `state`（见 §5） | 连接建立；工作态、睡眠、占用锁、菜单注册变化后 |
| `menu_click` | `owner`、`id`、`label`、`action` | 用户在原生右键菜单里点了某个第三方条目，只发给注册它的连接 |
| `lock_revoked` | `owner`、`label`、`cause`（`user` / `disconnect` / `expired`） | 占用锁被撤销时广播给所有连接 |

`notify`、`menu` 与 `express` 不改变桌宠“可见事实”，因此不触发 `state` 广播（`notify`/`menu` 的
结果在响应里）；`say` / `anim` / `sleep` / `wake` / `position` / `throw` / `work_status` /
`lock` / `lock_release` 都会广播一次 `state`。

## 3. 请求

所有字段长度按**字符数**（不是字节）计；超长、越界、类型不符一律回 `invalid_field`，不静默截断。
文本字段会把连续空白折叠成一个空格、把控制字符折成空格。

| `type` | 字段 | 说明 | `result` |
| --- | --- | --- | --- |
| `say` | `text`（必填，≤240）；`image`（可选本地表情包名）；`duration_ms`（500–60000）；`anim`（bool，默认 `false`：只弹气泡）；`lock`（可选占用锁标签） | 桌宠气泡；`image` 落到 `LocalSay.image` | `{ delivered, pet, image }` |
| `notify` | `title`（必填，≤80）；`text`（必填，≤240）；`level`（`info`/`success`/`warning`/`error`） | 走现有提醒条 Toast，**不是**系统通知 | `{ shown: true }` |
| `express` | `reaction`（必填：`happy`/`sleepy`/`curious`/`alert`/`celebrate`） | `sleepy` 走睡眠状态机，其余播一次对应动画 | `{ delivered, reaction, pet, sleeping }` |
| `anim` | `name`（必填，≤64）；`once`（bool，默认 `true`）；`lock` | 点播素材包里的动画名 | `{ delivered, name, once, pet }` |
| `sleep` | `lock` | 入睡（需要可用的睡觉动作套） | `{ sleeping: true, pet }` |
| `wake` | — | 唤醒 | `{ sleeping: false, pet }` |
| `position` | `x`、`y`（必填，有限数，±100000） | 移动桌宠；坐标按屏幕范围钳制 | `{ x, y, pet }`（落地后的实际坐标） |
| `throw` | `vx`、`vy`（必填，有限数，±10000） | 把桌宠抛出去 | `{ vx, vy, pet }` |
| `work_status` | `state`（必填：`thinking`/`working`/`result`/`waiting`/`success`/`error`，`null` 清空）；`task`（≤120）；`title`（≤80）；`backend`（默认 `driver`）；`bot_id`（默认 `driver`）；`conversation_id`（≤64）；`steps`（可选，≤40 项 `{ content ≤80, status: pending/in_progress/completed }`） | 外部写入工作态；`task` 直接进工作气泡，`steps` 是只读任务清单 | `{ state, cleared }` |
| `menu` | `owner`（必填，≤32，小写 kebab-case）；`items`（≤16 项，`{ id, label ≤48, action? }`） | 注册第三方右键菜单；`items: []` 注销 | `{ owner, items }` |
| `lock` | `label`（≤64）；`ttl_ms`（100–3600000，默认 30000） | 取得/续期占用锁 | `{ owner, label, ttl_ms, expires_in_ms }` |
| `lock_release` | — | 释放自己持有的锁 | `{ released }` |
| `state` | — | 读当前快照（与 `state` 事件同形） | 快照对象 |

素材名 `image` / `name` 支持中文与标点，最长 64 字符，不含扩展名，不接受路径分隔符、控制字符、`.` 或 `..`。`bot_id` / `items[].id` 只允许 ASCII 字母、数字与 `._-`。
同一 `owner` 的菜单项 `label` 必须唯一（点击按 `owner + label` 定位）。

### `work_status.steps`：只读任务清单

`steps` 是 **agent 自己写出来的清单**（DSH `todo/write`、Alma `TodoWrite` / `update_plan` 一类清单工具、
第三方后端自己的清单），不是从工具调用次数推算的进度；协议里没有个人待办、提醒或持久化语义。

- 每一项只有 `content`（必填，非空、≤80 字符）与 `status`（`pending` / `in_progress` / `completed`，
  缺省 `pending`）；多带字段、类型不符、超长或超过 40 项一律 `invalid_field`，不静默截断。
- `steps: []` 或 `steps: null` 等于清空；不传 `steps` 时保留原有清单。
- 清单按 **会话** 归属：换 `conversation_id`（或 `bot_id`）后旧清单不再显示，也不串到别的会话。
- 气泡按档位取舍：`thinking` / `working` / `result` 时工作气泡显示摘要「`2/5 · 当前项`」
  （全部完成时「`2/5 已完成`」），等待 / 出错 / 完成档位保持各自的文案与优先级；没有清单时回到
  普通工作台词或 `task`。
- 展开/收起在桌宠侧完成（见 §5 的 `work_bubble`）：气泡下的「清单」按钮展开当前会话的只读步骤列表，
  面板上的「收起」按钮回到摘要；气泡正文点击仍然直达原会话。

未列出的 `type` 一律回 `unsupported`。桌宠形态特有的动作在徽章形态下回 `no_pet`；素材包里没有
的动画名回 `unknown_animation`（不假装成功）；没有可用睡觉动作套时 `sleep` / 对应 `express` 回
`no_sleep_animations`。

## 4. 占用锁

同一时刻只有一把锁；锁属于**拿锁的那个连接**，不是某个标签。

- `lock` 被别的连接持有时回 `locked`。同一连接重复 `lock` 是续期（可改标签与 TTL）。
- 带 `lock: "<标签>"` 的 `say` / `anim` / `sleep` 在同一个请求里顺带拿锁（别的连接持有时整条请求
  回 `locked`）。
- 受锁门控的操作：`say`、`express`、`anim`、`sleep`、`wake`、`position`、`throw`。锁被别的连接
  持有时这些操作回 `locked`；`notify`、`work_status`、`menu`、`state`、`lock*` 不受门控。
- `lock_release` 只能释放自己持有的锁；被别人持有时回 `locked`；没锁时回 `{ released: false }`。
- 三种自动撤销，都会广播 `lock_revoked`：用户直接操作桌宠（点击/拖拽）`cause: "user"`；持有连接
  断开 `cause: "disconnect"`；TTL 到期 `cause: "expired"`（服务端每 250ms 检查一次，且每条请求
  前先清理过期锁）。

## 5. `state` 快照

```json
{
  "companion": "pet",
  "pets": [
    {
      "id": "main",
      "sleeping": false,
      "position": { "x": 12.5, "y": 34.0 },
      "animation": "idle1",
      "bubble": { "text": "在忙", "image": "cat-happy" },
      "work_bubble": "翻翻 README"
    }
  ],
  "work": {
    "state": "working",
    "task": "翻翻 README",
    "title": null,
    "backend": "alma",
    "bot_id": "helper",
    "conversation_id": "thread-1",
    "active_state": "working"
  },
  "lock": { "owner": "alma", "label": "占用", "remaining_ms": 12000, "ttl_ms": 30000 },
  "menu": [{ "owner": "alma", "items": [{ "id": "open", "label": "打开 Alma 线程", "action": "thread" }] }],
  "clients": 2
}
```

- `companion`：`pet` / `badge` / `none`。
- `pets[]`：每只桌宠此刻的真实可见事实——`sleeping`、`position`、当前动画、说话气泡（`bubble`）与
  工作气泡（`work_bubble`）。徽章形态下为空数组。`work_bubble` 是气泡**正在显示的文字**，可能有
  进度摘要（`2/5 · 当前项`）；原始步骤清单只留在桌宠侧，不进快照。
- `work.state` / `task` / `title` / `backend` / `bot_id` / `conversation_id`：最近一次由驱动写入
  的记录（没人写过时全为 `null`）；`work.active_state` 是桌宠**此刻真实**的工作档位，来自 GTK
  侧的工作状态机，不依赖谁写的。
- `lock` / `menu` / `clients`：协议侧状态。
- 快照只含桌宠自己的可见状态与协议元数据，**不含**待办、笔记、后端会话正文或线程标题等私人内容。

## 6. 与现有事件模型的关系

GTK 侧沿用既有的事件管线，不新增事件字段：

- `work_status` 折成既有的 `BotEvent::StatusChanged { backend, bot_id, state, summary, title, task, progress }`
  （可选的 `progress` 是上面 §3 的只读清单，按会话隔离）：
  `state` 映射到 `BotRunState`（`thinking`/`working`/`result` → `Working`，`waiting` →
  `NeedsInput`，`success` → `Done`，`error` → `Error`，`null` → `Idle` 并清空），`summary` 放状态
  记号让既有映射精确落到对应档位；协议里的可读 `task` 走 `title`（现有事件里唯一的人类可读标签），
  并在桌宠侧把**工作气泡直接钉到该任务文案**，不等台词轮换。`StatusChanged` 将来加 `task` 字段后，
  这一处映射可以直接换过去。
- `express` 复用既有的情绪 → 动作映射（`sleepy` 入睡，其余播一次动画）。
- 徽章形态支持 `say`（气泡）、`notify`（提醒条）与 `work_status`，桌宠独有的动作回 `no_pet`。

## 7. 客户端

`plugins/shared/bot-glance-driver-client.mjs` 是唯一的协议客户端实现（零第三方依赖，Node/Bun）：
按需连接 + 退避重连、请求/响应配对与超时、事件订阅、有界收帧，任何方法都不抛未捕获异常。

- 两个插件各持一份**逐字节相同**的副本（Alma 按目录安装、DSH 按包安装，无法跨包引用）：
  `plugins/bot-glance-alma-plugin/driver-client.mjs` 与
  `plugins/bot-glance-dsh-plugin/lib/driver-client.mjs`。
- `scripts/check-driver-client.mjs`（在 `just code-arch` 里）强制三份文件一致，并检查打包
  （`packaging/stage.sh`）与 Guix 包（`modules/monorepo/packages/bot-glance.scm`）都从
  `plugins/shared/` 的同一份源文件安装——两份副本不是手改的入口。
- Alma 插件：`pet_notify` → `say`，`pet_express` → `express`（带 `text` 时先 `say`），
  `pet_toast` → `notify`；聊天/工具/线程 hook 事件 → `work_status`（`threadId` 进 `bot_id` /
  `conversation_id`，脱敏白名单之外的字段一律不转发）。
- DSH 宿主插件（`plugins/bot-glance-dsh-plugin/lib/index.js`）：`apply(ctx)` 建立客户端并在
  cordis 卸载时释放，导出 `say` / `notify` / `express` / `workStatus` / `on` 供宿主侧代码调用；
  `workStatus({ steps })` 原样透传只读清单。
- Alma 插件的 `tool.didExecute` hook 只对清单类工具（`TodoWrite` / `update_plan`）取出 `steps`
  （`content` + `status`）：其它工具的参数、路径、命令与正文一律不读、不转发。

## 8. 示例会话

见 [`driver-example.ndjson`](driver-example.ndjson)（`>` 是客户端发的行，`<` 是服务端回的行；真实
传输不带这两个前缀，见文件内注释）。

## 9. 验证

- Rust：`crates/bot-glance/src/driver/` 的测试用真实 Unix Socket 跑往返（`say`/`notify`/
  `express`/`anim`/`sleep`/`wake`/`position`/`throw`/`work_status`/`menu`/`lock`/`state`、锁的三种
  撤销原因、菜单点击回投、超长帧与非法 JSON 的边界、关停删 socket 与同路径重启）。
- JS：`plugins/bot-glance-alma-plugin/test/plugin.test.mjs` 与
  `plugins/bot-glance-dsh-plugin/test/driver-host.test.mjs` 用真实 socket 跑两个插件的收发与离线
  降级。
- 门禁：`just ci bot-glance`（含 `scripts/check-driver-client.mjs`）。
