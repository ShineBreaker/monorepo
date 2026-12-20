# agenote 的宿主接入：各 agent 原生插件/安装通道调研

**状态**：调研（未落地）· 调研日 2026-12-03 · 核查对象为各宿主上游文档与本机 CLI，**不采信本仓内的二手说明**

本文回答两个问题，作为 `agenote setup` 与「claude/codex 支持」两项工作的设计依据：

1. 每个宿主**优先该走哪个原生安装通道**（而不是我们自己铺 symlink）；
2. 各宿主在「任务成功完成」这个时机上**到底提供了什么挂点**——这决定了完成信号能否严格做到「只在成功完成后提示」。

---

## 0. 结论先行

### 0.1 原生通道一览（能走原生一律走原生）

| 宿主 | 原生通道 | 安装命令 / 形态 | 插件内容模型 | 版本钉法 |
|---|---|---|---|---|
| **pi (omp)** | Pi Packages | `pi install git:github.com/<repo>@v<tag>` / `npm:<pkg>@<ver>` / `./local` | 一个 package 同时带 `extensions/` `skills/` `prompts/` `themes/`；`package.json` 的 `pi` 键声明 | git tag、npm 精确版本、commit 均钉死 |
| **claude** | Claude Code Plugins | `claude plugin marketplace add <src>` + `claude plugin install <plugin>@<marketplace>`；或 `claude plugin init` 写 `~/.claude/skills/<n>/`；或 `claude --plugin-dir <path>` | `plugin.json`（可选）+ `skills/` `agents/` `hooks/hooks.json` `.mcp.json`；marketplace 走 `.claude-plugin/marketplace.json` | marketplace 条目 `version`；`claude plugin update <plugin>` |
| **codex** | Codex Plugins | `codex plugin marketplace add <src>` + `codex plugin add <plugin>@<marketplace>`；`codex plugin marketplace upgrade` | 与 claude 同构：`.claude-plugin/marketplace.json` 市场 + 插件目录含 hooks/skills/mcp | 同上 |
| **zcode** | ZCode Plugins | `zcode plugins marketplace add <owner/repo>` + `zcode plugins install <plugin>@<marketplace>` | **直接兼容 Claude 插件格式**：`.claude-plugin/marketplace.json` + `.zcode-plugin/plugin.json`（可声明 `mcpServers` `commands` `skills`） | marketplace 条目 `version`；`zcode plugins upgrade` 一类命令 |
| **hermes** | Hermes Marketplace | `hermes plugins install <name>` | 插件包，声明 `provides_hooks` / `provides_commands` | 市场内版本 |
| **dsh** | Cordis bundle | `dsh plugin --profile <name> add <pkg>`（**shell CLI，转发给 profile 内的 pnpm**）；装完自动 `reconcile`：读包的 `dsh.bundle` 并追加进 `dsh.profile.bundles` | npm bundle（ESM），`package.json` 的 `dsh.bundle.patch` + `peerDependencies` 声明宿主兼容区间 | npm 版本 / `link:` 本地路径 / `file:` tarball |
| **cindy** | Ghost 插件 | 宿主工具 `ghost_forge_pack` + `ghost_forge_install`（**在 Cindy 内执行，非 shell**） | `.cindy` zip，`ghost.json` manifest + `main.js` 沙箱 + 可选 `node/` worker | `ghost.json` 的 `version` + `minCindyVersion` |

**关键结论**：zcode / codex / claude 三者共用**同一套插件格式**（`.claude-plugin/marketplace.json` 市场 + 插件目录），所以为 claude 写的插件，加一份 `plugin.json` 兼容层就能同时被 codex、zcode 装上。这大幅降低了「三个宿主」的实现成本。

### 0.2 「成功完成」时机的挂点（对应「只在成功完成后提示」）

| 宿主 | 可用挂点 | 能否区分「成功完成」与「用户手动打断 / API 错误」 |
|---|---|---|
| **claude** | `Stop` | **能，且是宿主保证的**：文档明写 *"Does not run if the stoppage occurred due to a user interrupt. API errors fire `StopFailure` instead."* 即 `Stop` 只在正常结束触发，打断走别的路径，API 错误走 `StopFailure`。输入含 `stop_hook_active`、`last_assistant_message`、`background_tasks`、`session_crons` |
| **codex** | `Stop` + `Interrupt` | **能，且更细**：`Stop` 是正常结束；`Interrupt` 是**专门**在主线程被打断时触发。`Stop` 的 `decision:"block"`+`reason` 会**自动生成一条新的 continuation prompt（作为新用户消息）**，是投递 review 提示的最干净方式；`Interrupt` 可用来记录/抑制打断轮 |
| **pi (omp)** | `agent_end` | **不能直接区分**：`agent_end` 只是轮次结束。需自己看 `agent_start` 是否紧跟（打断）、或本轮 `toolUses>0` 判「真干活」 |
| **dsh** | `agent/turn-stopping` | **不能直接区分**，但事件对象里可判 subagent（`origin==='subagent'`）；打断需另找信号 |
| **cindy** | `did-turn-end` | **有 `endReason` 字段**（main.js 已读取但未用于判定）——这是现成的区分打断的入口 |
| **zcode** | `UserPromptSubmit` / 可能的 `Stop` | 当前实现只在用户提交 prompt 时检测，**无轮次结束挂点**；社区资料显示 ZCode 有 `Stop` 事件但「续命请求会干扰正常会话结束」 |
| **hermes** | `pre_llm_call` | 只在用户消息进入时触发，**无轮次结束挂点** |

**结论**：claude 与 codex 的 `Stop` 是**天生满足**「只在成功完成提示」的挂点，这也是本次「新增 codex/claude 支持」的主要价值——它们比 pi/cindy/dsh 的近似判定更准确。对已有宿主，只能靠「turn 结束 + 本轮有工具调用 + 未见打断信号」逼近，做不到宿主级保证。

### 0.3 一个必须面对的事实：monorepo 子目录装不进 pi

`pi install git:` 的 source 只认**仓库根**（`git:github.com/owner/repo@ref`），**不支持 `#subdir` 子目录语法**（已核对 pi 1.7.0 文档全文）。`claude`/`codex`/`zcode` 的 marketplace 条目虽然可以 `"source": "./packages/xxx"` 指向子目录，但前提是**市场清单在仓库根**、且插件目录名不含前导点。

推论（影响设计，不只是安装脚本）：
- **pi 要真走原生通道**，`agenote-pi` 必须是一个「打包后根目录就是 package」的单元。已核对 pi 的发现规则：**`package.json` + 约定目录 `extensions/` `skills/` `prompts/`** 即可被发现，无需 `pi` 键。
- **结论**：现有 release 已按 `agenote-pi-v*` tag 产 tarball，只是产物顶层是 `agenote-pi/` 且没有 `package.json`。改为产出 **`agenote-pi-<ver>-package.tar.gz`（解包根 = package 根：`package.json` + `extensions/index.ts` + `skills/agenote-{base,review,curator}/`）**，`agenote setup` 下载校验后调 `pi install <解包目录>`。仍是 pi 原生安装（写 `~/.pi/agent/settings.json`、由 `pi update --extensions` 接管），只是绕开「git 子目录」限制。顺带把三个 skill 打进同一个 package，pi 用户装一个包就够了。
- **注意**：本地路径 source 是「原地加载、不复制」，所以解包目录必须是持久的（放 `~/.cache/agenote/packages/agenote-pi/<ver>/`），不能放 tmp。

---

## 1. 各宿主细节与证据

以下每条都标注了核查来源（官方文档 URL / CLI help / 本机实测），便于日后漂移时回查。

### 1.1 pi / omp

- **来源**：`pi --help`、`pi install --help`（本机 pi 1.7.0），docs `packages.md` `cli.md`。
- **安装**：`pi install <source> [-l|--local]`。source 四类：
  - `npm:@scope/pkg@1.2.3`（精确版本钉死，不检查更新）
  - `git:github.com/owner/repo@v1`（tag/commit 钉死；更新只 reconcile 检出、不移动配置的 ref）
  - `https://github.com/owner/repo`（等同 git）
  - `./local/path`（**原地加载、不复制**；相对路径按 settings 文件解析）
- **落点**：个人安装写 `~/.pi/agent/settings.json`；`-l` 写项目 `.pi/settings.json`（需项目信任）。
- **一个 package 的形态**：可直接用约定目录 `extensions/` `skills/` `prompts/` `themes/`，无需 manifest；需要过滤/异地时用 `package.json` 的 `pi: { extensions, skills, prompts, themes, image, changelogPath }`。**这意味着一份 package 可以同时携带插件代码和 agenote 的三个 skill。**
- **更新**：`pi update --extensions` 统一 reconcile；`pi list` 查看。
- **生命周期事件**：`session_start`、`context`（每 LLM 调用前，可重写 messages）、`agent_start`、`agent_end`。**没有独立的「打断」事件**。
- **失败降级**：配置的 package 拉取失败时 pi 警告并跳过该包的资源，下次启动/`/reload` 重试；`pi install` 失败会非零退出。
- **对 agenote 的意义**：现有 `agenote-pi/extensions/index.ts` 已补 `package.json`（带 `pi.extensions` 指向 `index.ts`、`pi.skills` 指向随包的三个 skill、`version`），即可成为真正的 pi package，安装/更新交给 pi 自己。

### 1.2 claude (Claude Code)

- **来源**：`claude plugin --help`（本机 2.1.333）、docs `plugins/create.md` `plugins/loading.md` `plugins/manifest-reference.md`、`hooks.md`。
- **三条原生安装路径**：
  1. **Marketplace**：`claude plugin marketplace add <owner/repo|url|path>` 写 `extraKnownMarketplaces`；`claude plugin install <plugin>@<marketplace> [-s user|project|local] [-y]`。
  2. **skills-dir 插件**：`~/.claude/skills/<name>/` 里放 `.claude-plugin/plugin.json` → 自动作为 `<name>@skills-dir` 加载，**无需安装步骤**；`claude plugin init <name>` 可脚手架。整机用户级、每次会话自动加载。
  3. **单会话**：`--plugin-dir <目录|.zip>`、`--plugin-url <zip>`、`CLAUDE_CODE_PLUGIN_DIRS` 环境变量。
- **插件目录布局**（`plugin.json` 之外全部在插件根）：`skills/<n>/SKILL.md`、`commands/*.md`、`agents/*.md`、`hooks/hooks.json`（顶层 `"hooks"` 键，形状同 settings 里的 `hooks`）、`.mcp.json`。变量 `"${CLAUDE_PLUGIN_ROOT}"` 指向插件根。
- **manifest 可选**：无 `plugin.json` 时按标准目录自动发现组件，名字取 marketplace 条目名或目录名。
- **hooks 合并**：`plugin.json` 的 `hooks` 可与 `hooks/hooks.json` 合并；`settings.json` 里的用户 hooks 与插件 hooks **追加合并，不互相替换**。
- **校验**：`claude plugin validate <path> [--strict]`，检查 manifest 与每个 skill/agent/command 的 frontmatter。
- **更新**：`claude plugin update <plugin>`（重启生效）；marketplace 刷新 `claude plugin marketplace update`。
- **Stop 语义**（见 §0.2）：唯一保证「成功完成才触发」的事件是 `Stop`。
- **对 agenote 的意义**：现有 `injectors/claude/*.sh` 是「手写 settings.json 挂接」的老路。走原生插件后，**注入脚本变成插件内的 hooks**，`${CLAUDE_PLUGIN_ROOT}` 解决脚本路径问题，无需再改用户 `settings.json`（这是最脏的一步，见 §1.5 本机现状）。

### 1.3 codex

- **来源**：`codex plugin --help`（本机 0.172.0）、官方 hooks 文档（learn.chatgpt.com/docs/hooks，经第三方镜像核对全文）。
- **插件**：`codex plugin marketplace add <local|git>` + `codex plugin add <plugin>@<marketplace> [--json]`；`codex plugin list`；`codex plugin marketplace upgrade`；`codex plugin remove`。市场格式与 claude 同构。
- **hooks.json 位置**：系统 `/etc/codex/hooks.json`；用户 `$CODEX_HOME/hooks.json`（未设则 `~/.codex/hooks.json`）；项目 `.codex/hooks.json`（仅受信项目层）。也可在 `config.toml` 的内联 `[hooks]` 表声明（两层同时声明会在启动时告警）。
- **信任机制**：非托管 hook 必须经 `/hooks` 复核并**按当前 hash 记录信任**；改动即需重新信任。CI 可用 `--dangerously-bypass-hook-trust`。
- **事件全集**（12）：`SessionStart` `SessionEnd` `SubagentStart` `SubagentStop` `PreToolUse` `PermissionRequest` `PostToolUse` `PreModelRequest` `PostModelRequest` `PreCompact` `PostCompact` `UserPromptSubmit` `Stop` `Interrupt`。
- **Stop**：`decision:"block"` + `reason` **不拒绝本轮**，而是**自动创建一条新的 continuation prompt 作为新用户 prompt**——这是投递 review 提示的天然通道。`continue:false` 优先级最高（多个 Stop hook 同时返回时以它为准）。
- **Interrupt**：主线程被打断时触发（idle 线程与 subagent 不触发），`matcher` 被忽略，输出只能带 `systemMessage`，**不能阻止打断或重启轮次**。正是「标记打断轮」的挂点。
- **输出字段**：通用 `continue` `stopReason` `systemMessage` `suppressOutput`；事件专属 `hookSpecificOutput.additionalContext`。`Stop` 退出 0 时**必须**输出 JSON（纯文本非法）。
- **预算**：每个 hook 输出默认约 2500 **tokens**，超限 spill 到 `<temp>/hook_outputs/...` 并给模型首尾预览。`additionalContextLimit` 按 handler 配置。
- **对 agenote 的意义**：codex 从「recipe 级模板」升级为**完整原生插件**完全可行，且 `Stop`+`Interrupt` 让完成信号判定比 pi/dsh 更准。`additionalContextLimit` 需与 agenote 的 codex 预算（2800 字符）配合。

### 1.4 zcode

- **来源**：社区插件仓（kingsword09/zcode-plugins）README 与 manifest 实测；zcode CLI 本机未安装，命令名以该仓 README 为准。
- **市场与安装**：`zcode plugins marketplace add <owner/repo|本地目录>`；`zcode plugins overview`；`zcode plugins install <plugin>@<marketplace>`。安装**复制**到 `~/.zcode/cli/plugins/cache/` 并默认启用。
- **格式**：仓库（现为 monorepo）根 `.claude-plugin/marketplace.json`（`{name, owner, plugins:[{name, source, version, description, category, keywords}]}`）；插件目录 `.zcode-plugin/plugin.json`（`{name, version, mcpServers, commands, skills, ...}`）。`${ZCODE_PLUGIN_ROOT}` 变量可用。
- **与 claude 的关系**：**同一套 marketplace + plugin 目录约定**。差异主要在 plugin.json 位于 `.zcode-plugin/` 而非 `.claude-plugin/`（待实测是否需要两处都放）。
- **对 agenote 的意义**：插件是「目录 + `.zcode-plugin/plugin.json` + `hooks/hooks.json`」形态；`agenote-hooks` 同时放三份 manifest，zcode 侧读 `.zcode-plugin/` 与 `hooks/hooks.json`。旧的 `agenote-zcode` 包已于 2026-12-03 删除（zcode 插件已全部并入 `agenote-hooks`）。

### 1.5 hermes

- **来源**：Hermes Marketplace（hermes-agent.nousresearch.com）、本机 `plugin.yaml`。
- **安装**：`hermes plugins install <name>`（市场内名字，如 `... by NousResearch`）。
- **插件模型**：Python 插件，`plugin.yaml` 声明 `provides_hooks`（如 `pre_llm_call`）与 `provides_commands`。
- **挂点**：`pre_llm_call`（每用户消息进入时）——**没有轮次结束/打断挂点**，完成信号只能在用户输入侧近似。
- **对 agenote 的意义**：现有 `agenote-hermes/__init__.py` + `plugin.yaml` 已符合形态；要「走原生」需把它发布进 hermes 市场，或至少让 setup 把插件目录放对位置后调用 hermes 的插件管理命令。

### 1.6 dsh

- **来源**：直接读桌面版随附 asar 内的 `@deepseek-ai/dsh/lib/bin.js`、`plugin-*.js`、`dsh-plugin-manager/lib/types/operations.js`（DSH 0.31.7，2026-12-03）。
- **安装**：`dsh plugin --profile <name> add <pkg>`——**是 shell CLI**，把剩余参数原样转发给 profile 目录里的 pnpm（`add <pkg>` / `remove <pkg>` / `why <pkg>` 等）。首次使用自动 `initProfile`，全程持有 `package.json` 文件锁（`waitMs` 120s）。`desktop` profile 要求先打开过一次桌面版并完全退出。
- **自动激活**：pnpm 跑完后 `reconcile(before, dir)` 读 profile `package.json` 的新增依赖，凡 `package.json` 带 `dsh.bundle` 的包就追加进 `dsh.profile.bundles`——**装包与激活是一条命令**，不需要会话内的 `plugin_manager install_bundle`。没带 `dsh.bundle` 的包会警告「installed as a plain dependency, not a profile layer」。
- **兼容性**：`peerDependencies["@deepseek-ai/dsh"]` 与 `dsh.engines.dsh` 不匹配时装不进去，并提示 `dsh plugin --profile <p> allow-version <pkg@ver> --dsh-version <ver> --accept-risk` 显式豁免。
- **形态**：npm bundle（ESM）。`file:` / `link:` 本地路径与 git 源都可以作为 pnpm spec；git 源会被 pnpm 的 `prepare` 脚本策略拦，需 `allowBuilds`。
- **挂点**：`agent/created` `agent/inbox/inserted` `agent/status` `agent/turn-stopping` `agent/disposed` `tools/result`。subagent 用 `origin==='subagent'` 判并豁免。
- **对 agenote 的意义**：`dsh-agenote` 已有 `dsh.bundle.patch`，所以 setup 只需一条 `dsh plugin --profile <p> add <npm 包或 tarball 路径>`，无需任何引导步骤。

### 1.7 cindy

- **来源**：本机 Cindy 宿主工具、`ghost.json`、本仓 `agenote-cindy/README.md`。
- **安装**：宿主工具 `ghost_forge_pack(dir)` + `ghost_forge_install(dir)`（**在 Cindy 内执行**）。`.cindy` 是 zip，`ghost.json`（`schemaVersion` `minCindyVersion` `id` `version` `entry` `launch` `subscribe` `tools` `node`）。
- **挂点**：资料节点 `will-compose-context`（2 秒裁决，只改 wire 消息）；旁听 `message` `tool-execution` `turn`（`did-turn-start` / `did-turn-end`，后者带 `endReason`）。
- **对 agenote 的意义**：cindy 的安装只能在 Cindy 内完成；shell 版 setup 应检测到 Cindy 后在输出里给出 `ghost_forge_install` 的引导，而不是自己往 Cindy 数据目录里塞文件。

---

## 2. 「只在成功完成后提示」的落地差异

需求原话：**严格限制只有在 agent 成功完成任务之后才提示，手动的打断等情况不提示。**

按宿主能力分三档：

| 档 | 宿主 | 做法 |
|---|---|---|
| **A. 宿主保证** | claude (`Stop`)、codex (`Stop`/`Interrupt`) | 直接在 `Stop` 上挂完成提示；`Interrupt`/`StopFailure` 路径天然不触发。codex 用 `decision:block`+`reason` 投递，claude 用 `hookSpecificOutput.additionalContext` 投递。**无需自己判打断。** |
| **B. 可判打断** | cindy（`endReason`） | 用 `did-turn-end.endReason` 区分正常结束 vs 打断；仅正常结束且本轮有工具调用才武装/触发。 |
| **C. 只能逼近** | pi、dsh、zcode、hermes | `agent_end` / `turn-stopping` / `pre_llm_call` 都没有打断标识。只能靠「本轮有工具调用 + 未见新一轮立即开始 + 完成信号或空闲到点」近似。**做不到宿主级保证，需在文档与豁免记录里写明。** |

对第 3 项（已有宿主迭代）的直接影响：

- **idle 270000 + 文案去时长**：纯 spec 改动，全宿主统一（已改 `spec/injection.toml`）。
- **「turn 结束 + 本轮有工具调用」才武装/触发**：pi/dsh/cindy 已有 `toolUses`/`toolActivity` 门槛，需统一为「仅此条件」；zcode/hermes 若无工具事件，只能保留显式完成信号、放弃空闲兜底（或标 N/A）。
- **zcode/hermes 的 F6 空闲兜底**：宿主无轮次结束挂点 → 维持 N/A；但若 zcode 确有可用 `Stop`，应补上并复用第 2 条逻辑。

---

## 3. 对 `agenote setup` 的设计含义（供下一步）

1. **探测**：二段探测——① `shutil.which(<bin>)` 证明二进制存在；② 按「env 优先、默认目录兜底」解析配置根（见 §4 的环境变量表）。**只看目录会漏装**（本机 claude 在 `~/.config/claude` 而非 `~/.claude`，codex 在 `CODEX_HOME`，dsh 在 `DSH_HOME`）。
2. **选择**：借鉴 `npx skills` 的交互流——探测到 0 个→列全部候选；1 个→直接装；多个→预勾选多选表单 + 摘要确认。非 TTY / `--yes` 时走非交互（装全部探测到的或 `--agent` 指定）。
3. **每宿主一个安装器**，优先原生命令：pi→`pi install`；claude→`claude plugin install`/`plugin init`；codex→`codex plugin add`；zcode→`zcode plugins install`；hermes→`hermes plugins install`；dsh→解包 + 提示会话内 `install_bundle`；cindy→解包 + 提示 `ghost_forge_install`。**只有原生通道不存在时**才退回「内容寻址缓存 + symlink」的手工铺设。
4. **skill 安装**：pi package 可自带 skills（随包）；其余宿主把 `agenote-skills` 铺到各自 skill 目录（claude `~/.claude/skills/`；zcode/hermes/dsh 走 `~/.agents/skills/` 共享）。
5. **更新**：优先调用各宿主自己的 update（`pi update --extensions`、`claude plugin update`、`codex plugin marketplace upgrade`、`zcode plugins upgrade`）；自铺的部分按 tag 比对 + sha256 重拉。

## 4. 探测用的环境变量表（env 优先，默认目录兜底）

截图来自用户 dotfiles：这些 agent 的配置根被 XDG 化了，默认目录探测会失败。

| 宿主 | 环境变量 | 默认目录 |
|---|---|---|
| claude | `CLAUDE_CONFIG_DIR` | `~/.claude`（本机实际 `~/.config/claude`） |
| codex | `CODEX_HOME` | `~/.codex`（本机实际 `~/.config/codex`） |
| dsh | `DSH_HOME` | `~/.dsh` / `~/.config/dsh`（本机实际 `~/.local/share/dsh`） |
| pi | `PI_CODING_AGENT_DIR`、`PI_CONFIG_DIR` | `~/.pi` / `~/.config/omp` |
| hermes | `HERMES_HOME` | `~/.hermes` |
| zcode | `ZCODE_PLUGIN_ROOT`（插件内）、`ZCODE_PLUGIN_DATA` | `~/.zcode` |
| cindy | — | `~/.config/Cindy`、`~/.cindy` |
| 通用 | `XDG_CONFIG_HOME` `XDG_DATA_HOME` `XDG_STATE_HOME` `XDG_CACHE_HOME` | — |

## 5. 待实测项（文档已查、但需本机验证）

- zcode CLI 实际子命令名（`zcode plugins` vs `zcode plugin`）与 `.zcode-plugin` 与 `.claude-plugin` 是否需同时存在。
- hermes `plugins install` 是否接受本地目录/本地包，还是仅市场名字。
- codex hooks 的首次信任在 CLI 与插件市场路径下是否有差异（插件 bundled hooks 是否自动受信）。
- claude marketplace 条目 `source: "./packages/xxx"` 在「市场清单位于仓库根」时的实际解析（相对谁）。
- pi 的 `pi install ./本地解包目录` 在 setup 调用后是否稳定写入 settings、以及被后续 `pi update` 正确接管。
- cindy `ghost_forge_install` 是否能被 `agenote setup` 通过某种 IPC 触发（当前判断：不能，只能引导）。
