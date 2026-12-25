# agenote-hooks：Claude Code / Codex / ZCode 共用的 agenote 插件

把 [agenote](https://github.com/ShineBreaker/monorepo/tree/main/apps/agents/agenote) 跨 agent 经验库接进三个共用同一套插件协议的宿主：**Claude Code**、**Codex**、**ZCode**。一个目录放三份 manifest，hooks 脚本本体完全共用，装一次三边都能用。

## 它做什么

| 事件 | 行为 |
|---|---|
| `SessionStart`（startup / resume / clear / compact / fork） | 注入 agenote 使用规则（含 `AGENOTE_AGENT=<host>` 归因要求）、健康度摘要与会话记忆简报 |
| `UserPromptSubmit`（matcher 命中完成词） | 快路径：用户主动说「搞定」「做完了」→ 注入 agenote-review 评估提示 |
| `UserPromptSubmit`（每轮） | 经 `agenote inject --event prompt` 做按需记忆召回 |
| `PreToolUse`（Bash） | `agenote` 命令缺 `AGENOTE_AGENT` 前缀时提醒 |
| `PostToolUse` | 给本轮「有工作」计数器 +1（Stop 的门槛证据） |
| `Stop`（claude / codex） | 会话安静、本轮有工具调用、agent 不是以提问收尾 → 提醒 agent 做经验留痕 |
| `Interrupt`（codex） | 用户打断时清掉本轮证据，被打断的轮次不算「成功完成」 |
| `/agenote:summarize` `/agenote:curate` `/agenote:health` | 斜杠命令快捷入口 |

行为规范（写入流程、卡片格式、策展策略）由 `agenote-skills` 定义，知识库逻辑由 `agenote` CLI 实现——插件只做事件触发与注入通道，两边都不重复。

## 「只在任务真的做完时提醒」是怎么保证的

Stop 是三个宿主里最可靠的锚点，因为**宿主自己保证了它只在正常结束时触发**：

- Claude Code 文档原文：`Stop` *"Does not run if the stoppage occurred due to a user interrupt. API errors fire `StopFailure` instead."*
- Codex 另有 `Interrupt` 事件专管用户打断。

在此之上插件再加三道门槛，任一不成立就静默：

1. **本轮至少一次工具调用**——纯问答轮没有可留痕的「工作」；
2. **agent 不是以提问 / 请求确认收尾**——它在等用户拍板，工作没完成；
3. **`stop_hook_active` 为 false**——已被 Stop 续命过的轮次不再提示，断反馈环。

用户主动说「搞定」走 `UserPromptSubmit` 快路径，同样要求**上一轮有工具调用**且**上一轮 agent 不是以提问收尾**——后者是实测过的误报：agent 问「要不要…」，用户回答里带「完成」二字。

## 装三个宿主

三宿主共用一个 marketplace（monorepo 仓库根的 `.claude-plugin/marketplace.json`）；条目 `source` 指向 npm 包 `@shinebreaker/agenote-hooks`（Claude Code 与 Codex 均支持 npm 插件源）：

```bash
# Claude Code
claude plugin marketplace add ShineBreaker/monorepo
claude plugin install agenote@agenote

# Codex
codex plugin marketplace add ShineBreaker/monorepo
codex plugin add agenote@agenote

# ZCode
zcode plugins marketplace add ShineBreaker/monorepo
zcode plugins install agenote@agenote
```

或者直接 `agenote setup`，它会探测本机装了哪些宿主，逐个调上面的命令。

前置：`agenote` CLI 在 `PATH` 里（≥ 0.2.4，带 `inject` 子命令），`node` ≥ 18。skills（`agenote-base` / `agenote-review` / `agenote-curator`）不随本插件打包，由 `agenote setup` 铺到宿主的 skills 目录，避免行为规范出现第二处真相源。

Codex 首次会在 `/hooks` 里要求复核并信任本插件的 hooks；插件更新若改了脚本，需要重新信任一次——这是 Codex 的安全机制，不要绕过。

## 三份 manifest 的分工

| 文件 | 宿主 | 关键差异 |
|---|---|---|
| `.claude-plugin/plugin.json` | Claude Code | `hooks` 指向 `hooks/hooks.claude.json`，命令用 `${CLAUDE_PLUGIN_ROOT}` |
| `.codex-plugin/plugin.json` | Codex | `hooks` 指向 `hooks/hooks.codex.json`（多一个 `Interrupt`），Codex 也设置 `CLAUDE_PLUGIN_ROOT` 兼容 |
| `.zcode-plugin/plugin.json` | ZCode | hooks 走默认位置 `hooks/hooks.json`，命令用 `${ZCODE_PLUGIN_ROOT}` |

宿主名通过 `AGENOTE_HOST` 环境变量传给脚本（在各 hooks.json 的 `command` 里设置），脚本据此决定 `--host`（预算、语义开关）与 `AGENOTE_AGENT`（归因）。**版本号三份必须一致**，`tools/release/build.py` 发版时校验。

## 维护说明

- 完成信号、预算、时序的真相源是 monorepo 根的 `spec/injection.toml`；`hooks/*.mjs` 里的对应常量是**生成块**（`tools/codegen/generate.py` 产出，提交进仓）。三份 hooks.json 的 matcher 正则由 `tools/codegen/check.py` 校验覆盖度。
- 防抖时间戳与本轮工具计数存在宿主给的插件数据目录（`CLAUDE_PLUGIN_DATA` / `ZCODE_PLUGIN_DATA` / `PLUGIN_DATA`），缺失时退到 `~/.local/state/agenote-hooks/`。整目录可清理，无副作用。
- 注入状态机（指纹、query 去重、累计预算）只在 CLI 的 `agenote inject` 里，本插件不复制——见 ADR 0005。

## 自检

```bash
bash packages/agenote/injectors/selftest.sh   # 含 agenote-hooks section：Stop 的六道门槛 + 快路径三条
claude plugin validate packages/agenote-hooks --strict
```

## 许可

MITNC-1.0，见 [LICENSE](LICENSE)。
