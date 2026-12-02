# setup + 宿主迭代：实施清单

**状态**：进行中 · 2026-12-03 · 依据 [`SETUP_AND_PLUGIN_CHANNELS.md`](SETUP_AND_PLUGIN_CHANNELS.md) 的调研结论

四条需求 → 拆成下面这些工作包。每个 WP 写清楚「改哪里、验收是什么」，完成后在表里打勾。

## 需求 ↔ 工作包

| 需求 | 工作包 |
| --- | --- |
| ① idle 5 分钟 → 4.5 分钟，文案不写时长 | WP-0 |
| ② 严格只在 agent 成功完成后提示，打断不提示 | WP-1（已有宿主）、WP-2（claude/codex 原生挂点） |
| ③ 新增 codex / claude code 支持 | WP-3（共用插件格式）、WP-4（打包与市场） |
| setup：自动探测 + 安装/更新插件与 skill | WP-5（产物）、WP-6（CLI 子命令） |

---

## WP-0 时序与文案（全宿主）

- [x] `spec/injection.toml` `idle_ms = 270000`，注释写明 prompt cache TTL 理由
- [x] 重新生成三处 `timing.idle` 生成块（pi / dsh / cindy）
- [x] **文案去时长**：pi `index.ts`、dsh `hooks.js` 的「会话已空闲 5 分钟且未检测到显式完成信号——…」→ 统一为「会话已空闲一段时间且未检测到显式完成信号——可能是一段工作已结束」（cindy 已是不带时长的版本，对齐它的措辞）
- [x] 散文同步：`agenote-review/references/triggers.md` 第 3/4 条、`agenote-pi/docs/usage.md`、`agenote-pi/README{,.zh}.md`、`agenote-zcode/README_CN.md`、`docs/PLUGIN_CAPABILITIES.md` F6 判据——**全部去掉具体分钟数**，改为引用 `spec/injection.toml [timing]`
- [x] `triggers.md` 的两节信号清单由 `check.py` 校验，改文案不碰清单本身

## WP-1 已有宿主：触发条件统一为「本轮有工作 + 非提问收尾」

当前缺陷（`20261203-002431` 取证）：cindy 的**信号路径**不看 `toolUses`，用户在描述需求时说出「完成」就会触发；防重是 per-session，subagent 会话各投一次。

统一规则（所有宿主）：

1. **两条路径门槛一致**：显式完成信号与空闲兜底都要求**本轮至少一次工具调用**（宿主提供工具事件时）。没有工具事件的宿主（zcode / hermes）退回「只保留显式信号、空闲兜底 N/A」，并在 `PLUGIN_CAPABILITIES.md` 豁免记录里写明。
2. **agent 以提问收尾不触发**：最后一轮 assistant 文本若以问号 / 「要不要」「请确认」「等你」类请求确认句式结尾，视为「等用户决策」，既不触发信号路径、也不武装 idle。检测函数放 CLI（`agenote.inject` 或新 `agenote hooks`）作为**单一实现**，各插件只调用——与三件套下沉的理由相同（ADR 0005）。
3. **打断不触发**：有打断标识的宿主直接用（cindy `did-turn-end.endReason`、codex `Interrupt`、claude `Stop` 天然不含打断）；没有的宿主在文档里如实标「逼近」。
4. **去重升到任务级**：cindy 按「信号文本前缀 + 分钟桶」只投一次；pi 的 `isSubagentProcess()` 守卫已有；dsh 已有 `isSubagent`；hermes 已有 `_SKIP_PLATFORMS`。
5. **（落地时新发现）pi 有 `agent_settled` 事件**：带 `event.aborted`（Escape 打断为 true）且 `ctx.isIdle()` 为真——比 `agent_end` 更适合做锚点，pi 也从「只能逼近」升到「能判打断」。
6. **（落地时新发现）`UserPromptSubmit` 快路径需要「上一轮」的证据**：用户说「搞定」时本轮工作还没发生，所以 Stop **不能清零**工具计数，要等下一条用户消息到达时 `prompt-inject` 才清；Stop 还要把「agent 是否以提问收尾」写进状态，快路径据此拒绝「对提问的回答」。
7. **（落地时新发现）Codex 的 manifest 在 `.codex-plugin/plugin.json`**，且它同时设置 `CLAUDE_PLUGIN_ROOT` 兼容；Claude Code 文档明写插件 hooks 在 subagent 内也触发，`Stop` 的 F9 守卫待实测后补（已记豁免）。

逐宿主改动：

- [x] **cindy** `main.js`：`mayTrigger = hasSignal && workedThisTurn && !endsWithQuestion && debounce`；`onTurnEnd` 读 `endReason`，非 `completed` 直接返回；跨会话去重
- [x] **pi** `index.ts`：`agent_end` 记录本轮工具调用数（`tool_execution` 或 `tool_result` 事件），信号路径加 `workedThisTurn`；加「提问收尾」判定；idle 文案改
- [x] **dsh** `hooks.js`：信号路径加 `workedThisTurn`（`toolActivity` 已有，只用于 idle）；加「提问收尾」判定；idle 文案改
- [x] **zcode** `prompt-submit.mjs`：无工具事件，本轮门槛做不到 → 维持显式信号，但加「提问收尾」判定（用户消息本身是疑问句时不触发）；文档记豁免
- [x] **hermes** `__init__.py`：同 zcode
- [x] `selftest.sh` / `selftest.mjs`：每个宿主补三条断言——零工具轮不触发、提问收尾不触发、打断轮（cindy）不触发
- [x] `docs/PLUGIN_CAPABILITIES.md`：F5/F6 判据补「本轮有工作」与「非提问收尾」；豁免记录更新

## WP-2 claude / codex：以 `Stop` 为锚的完成检测

两宿主的 `Stop` 都是宿主保证「正常结束才触发」（claude 原文：*Does not run if the stoppage occurred due to a user interrupt. API errors fire StopFailure instead*）。

- [x] `hooks/stop.sh`（共用，`--host claude|codex` 由调用方传）：读 stdin，`stop_hook_active=true` 直接退出（防反馈环）；用 `agenote hooks turn-end --last-assistant <…>` 判「本轮有工作 + 非提问收尾」；命中则输出 review 提示
  - claude 输出形态：`{"hookSpecificOutput":{"hookEventName":"Stop","additionalContext":"<review 提示>"}}`（以 feedback 形式呈现、不报错）
  - codex 输出形态：`{"decision":"block","reason":"<review 提示>"}`（自动生成 continuation prompt）；或同 claude 的 `additionalContext`——**待实测哪种不打断 UI 流**，先实现可配置
- [x] `hooks/session-start.sh` / `user-prompt-submit.sh`：从 `injectors/{claude,codex}/` 迁入插件目录，路径用 `${CLAUDE_PLUGIN_ROOT}`；codex 预算 2800 与 `additionalContextLimit` 配合
- [x] 显式完成信号：`UserPromptSubmit` 里匹配 `COMPLETION_SIGNALS`（生成块）+ 「非提问收尾」判定，命中则直接给 review 提示（不等 Stop）——这是用户主动说「搞定」的快路径
- [ ] `injectors/claude/README.md`、`injectors/codex/README.md`：从「手写 settings.json 挂接」改为「插件安装」，旧脚本保留作无插件时的兜底并标注

## WP-3 共用插件格式（claude / codex / zcode）

三宿主共用 `.claude-plugin/marketplace.json` + 插件目录。做法：

- [x] 新建 `packages/agenote-hooks/`（定名：三宿主共用）（名字待定，见 WP-4）：
  - `.claude-plugin/plugin.json`（`name` `version` `description` `hooks: "./hooks/hooks.json"`）
  - `.zcode-plugin/plugin.json`（同一份内容的 zcode 变体：`hooks` 字段名/形状按 zcode 社区插件核对）
  - `hooks/hooks.json`（`SessionStart` + `UserPromptSubmit` + `Stop`）
  - `hooks/*.sh`（从 injectors 迁入，lib.sh 一并带走）
  - `commands/{summarize,curate,health}.md`（三件套，对齐 zcode）
  - `skills/`（**不打包**，三个 skill 仍由 `agenote-skills` 统一提供，避免第二处真相源；claude 的 skill 目录是 `~/.claude/skills/`，由 setup 铺）
- [x] 完成信号生成块登记进 `tools/codegen/generate.py` 的 `TARGETS`（`hooks/stop.sh` 用 Python 列表形态或 bash 数组——需要新渲染器 `render_signals_bash`）
- [x] `check.py` 的 `check_no_rogue_copies` 会扫到 bash 文件里的 `COMPLETION_SIGNALS=`，登记后即通过
- [x] `selftest.sh` 加 claude/codex 插件 section：Stop 正常结束触发、`stop_hook_active` 不触发、Interrupt 不触发（codex）、UserPromptSubmit 快路径

## WP-4 打包与市场清单

- [x] `tools/release/build.py`：
  - `agenote-pi` 新增 `build_pi_package`：产出 `agenote-pi-<ver>-package.tar.gz`，解包根 = `package.json` + `extensions/index.ts` + `skills/agenote-{base,review,curator}/`（从 `packages/agenote-skills` 取，**版本随 pi 包一起走**，CHANGELOG 注明）。原 `agenote-pi-<ver>.tar.gz` 保留（dotfiles 的 sync 脚本还在用）
  - 新组件 `agenote-claude`：`build_tarball`（顶层 = 插件根）
- [x] 仓库根 `.claude-plugin/marketplace.json`：`{name:"agenote", owner, plugins:[{name:"agenote", source:"./packages/agenote-claude", version, ...}]}`。**版本字段与 `plugin.json` 一致**——`build.py --check` 加一条校验防漂移（真相源是 `plugin.json`，marketplace 条目由脚本生成或校验）
  - 这样 `claude plugin marketplace add ShineBreaker/agenote` 一条命令就能装，无需独立市场仓
- [x] `release.yml` 加 `agenote-hooks-v*` tag 前缀
- [x] `CODING_STANDARDS.md §发版` 表格补两行
- [x] `agenote-cindy`：产物已满足 `ghost_forge_install`，无需改 build；在 README「装」一节补「setup 会下载到此路径，然后在 Cindy 里对该目录跑 `ghost_forge_install`」

## WP-5 setup 的产物契约

所有安装器都从 Release 产物出发（sha256 校验 → 内容寻址缓存 `~/.cache/agenote/packages/<pkg>/<ver>/`）：

| 宿主 | 产物 | 安装器动作 |
| --- | --- | --- |
| pi | `agenote-pi-<ver>-package.tar.gz` | 解包到缓存 → `pi install <缓存目录>` |
| claude | marketplace（git） | `claude plugin marketplace add ShineBreaker/agenote` → `claude plugin install agenote@agenote` |
| codex | 同上 | `codex plugin marketplace add ShineBreaker/agenote` → `codex plugin add agenote@agenote` |
| zcode | 同上 | `zcode plugins marketplace add ShineBreaker/agenote` → `zcode plugins install agenote@agenote` |
| dsh | `dsh-agenote-<ver>.tgz` | `dsh plugin --profile <p> add <tgz 路径>`（自动激活） |
| hermes | `agenote-hermes-<ver>.tar.gz` | 解包 → `hermes plugins install <目录>`（**待实测**是否接受本地路径；不行则解到 `~/.local/share/hermes/plugins/agenote`，与 dotfiles 现状一致） |
| cindy | `agenote-<ver>.cindy` | 下载到缓存 → 输出「在 Cindy 里对该文件跑 `ghost_forge_install`」 |
| skills（claude / 其他不走 pi 的宿主） | `agenote-skills-<ver>.tar.gz` | 逐文件 symlink 到 `~/.agents/skills/`（共享）或 `~/.claude/skills/` |

## WP-6 `agenote setup` 子命令

**探测**（`setup.py`，纯函数、可测）：

- 宿主表 `HOSTS`：`{name, bins[], env_root, default_roots[], skills_dir, plugin_channel}`
- `detect()`：二段——`shutil.which(bin)` 任一命中 **或** 配置根（env 优先、默认兜底）存在 → installed；返回 `{"installed": true, "bin": path|None, "root": path, "version": ...}`
- 永远尊重 `XDG_*`；表里的 env 见调研文档 §4

**交互**（借 `npx skills`）：

- `agenote setup`：探测 → 0 个：列全部候选让选；1 个：直接装；多个：**预勾选多选表单**（↑↓ 移动、空格切换、回车确认、Esc 取消、支持输入过滤）→ 摘要 → 确认 → 逐宿主安装 → 结果报告（成功/失败/需手工）
- `--agent a,b` 指定；`--yes` 非交互（装全部探测到的）；`--dry-run` 只打印计划；`--json` 给 agent 消费
- 非 TTY 且无 `--yes`/`--agent`：不弹表单，打印探测结果 + 建议命令

**更新**：

- `agenote setup --update`：对每个已装宿主，比对本地版本（`pi list` / `claude plugin list` / `codex plugin list` / 插件目录 `plugin.json` / 缓存里的 VERSION）与远端最新 `<pkg>-v*` tag（`git ls-remote --tags` 或 GitHub API），有新版则走各自安装器重装
- `agenote doctor`：新增「已装组件有新版」warn 项（复用同一比对函数，节流 24h 缓存到 `~/.cache/agenote/setup/`）

**收尾**：

- `print_help()` 补 `setup` 段；`completions.py` 补子命令
- `cli.py` 的 `commands` dict 登记；setup 不碰 KB → 不进 `_KB_MUTATING_COMMANDS`，免锁
- 测试 `tests/test_setup.py`：探测（env 优先 / 默认兜底 / 二进制有目录无）、表单的逻辑分支（用注入的 keystroke 序列）、安装器分派（mock subprocess）
- `docs/PLUGIN_CAPABILITIES.md` 加「安装通道」一列；`README.md` 安装节改「`agenote setup`」

---

## 进度（2026-12-03）

WP-0 ~ WP-4 全部完成并验证：codegen ✓、selftest.sh 68/68、cindy selftest ✓、pytest 580 ✓、`claude plugin validate --strict` ✓、`claude plugin install` 与 `codex plugin add` 从仓库根市场端到端装上 ✓。WP-5 / WP-6 完成于 dac3095：`agenote setup` 7 宿主探测 + 原生通道分派 + 多选表单 + `--update/--apply` + doctor 提示；16 条单测，实测 cindy 下载校验通过、skills 铺设识别 dotfiles 管理形态并让路。**未实测**：claude marketplace 走远端 git（需先推 `.claude-plugin/marketplace.json` 到 main）；dsh（本机运行时损坏）；hermes / zcode（本机无 CLI）。

## 顺序

1. WP-0 → WP-1：先把已有宿主的触发条件改对，这是用户可感知的 bug
2. WP-3 + WP-4 + WP-5：把 claude/codex 插件与产物做出来
3. WP-2：在插件基础上接 Stop 挂点
4. WP-6：setup 子命令
5. 文档、CHANGELOG、发版

## 待实测（做 WP-4/5 时逐条销）

- [x] zcode 是否同时需要 `.claude-plugin/plugin.json` 与 `.zcode-plugin/plugin.json`
- [ ] `hermes plugins install` 是否接受本地目录
- [ ] codex 插件 bundled hooks 是否免首次信任
- [ ] claude marketplace 条目 `source: "./packages/…"` 相对仓根解析
- [ ] codex `Stop` 用 `decision:block` 还是 `additionalContext` 投递 review 提示
