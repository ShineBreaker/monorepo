# AGENTS.md — dsh-agenote

DeepSeek Harness（DSH）的 agenote 集成插件：Cordis bundle，纯 ESM、无构建步骤。职责限于事件触发、命令快捷入口与宿主侧写入工具；行为规范归 `agenote-skills`，知识库操作归 `agenote` CLI，二者不在本仓库重复实现。

界面与交互设计遵循 [全局设计准则](../../../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

动事件投递或信号检测逻辑前，先读 `README.md` 的「设计要点」——每条规则的完整取舍分析都在那里。

## 改码规则

- CLI 调用一律收敛在 `lib.js`：只读/毫秒级调用走 `runKb`（`spawnSync`），工具执行走 `runKbAsync`（`spawn` + Promise，不阻塞宿主事件循环）。两者同契约：数组传参（无 shell 注入面）、`AGENOTE_AGENT=dsh` 归因、统一超时与错误降级。
- **记忆注入走 `systemPrompt.context`（重写型），不走 `agent.inject()` 或 followup**：动态上下文每次请求重新物化，简报与召回同快照、无累积风险；`agent.inject()` 是追加型通道，会留在历史里，只适合一次性通知。注入预算（`BRIEF_BUDGET` / `RECALL_BUDGET` / `CLI_TIMEOUT_MS`）是 `lib.js` 里的生成块，改 spec 后重跑 codegen。召回 query 从 durable log 取最近用户消息，缓存按「指纹 + query」；不要改成内存里的 `lastUserText`——它在完成信号触发后会被清空。
- 功能清单与各宿主对照见 `docs/agenote/PLUGIN_CAPABILITIES.md`；新增能力先对照该表，改完同步矩阵。
- **宿主侧工具（`tools.js`）是沙箱边界的补丁，不是通用逃逸口**：DSH 文件沙箱只放行会话 cwd + `/tmp`，知识库在 `~/Documents/Org/agenote`，所以写入必须由宿主进程 spawn。可执行命令钉死在 agenote 写命令白名单上——不接受任意 `argv[0]`、不导入 shell；`viz`（会开宿主窗口）与只读命令不入表。
- **写入引导只在插件侧做，不改 `agenote-skills`**：skill 是 pi/zcode/hermes/DSH 共用的真相源，DSH 的沙箱差异不进 skill。引导落在两处——工具描述（事前）与 `tools/post-execute` 纠偏（事后：bash 写命令 + 沙箱拒绝形态 → 注入提示指向 `agenote_write`）。纠偏只在失败时触发、不改写结果、异常回落原结果。
- 投递二分：背景知识（健康度摘要）走 `ctx.systemPrompt.section()`——随请求进 system prompt，不产生 turn；任务提示（review/curate）走 `agent.followup()`——排独立 turn 并唤醒 driver。
- subagent 一律豁免（判据 `session.header.origin === 'subagent'`），其事件不进信号检测、不武装 idle 计时器。
- 状态二分：瞬态（timer、最近用户文本）放 per-session `Map`；跨 resume/重启必须存活的（防抖、「已触发」）从 durable log 推导（`deliveredByUs()`）。模块级可变状态两头都不沾——多会话串台、resume 即重置——不许存在。
- 内置 `signals` 的真相源是 monorepo 根的 `spec/injection.toml`（`[signals.completion]`）；`hooks.js` 里的 `COMPLETION_SIGNALS` 是**生成块**，改 spec 后跑 `tools/codegen/generate.py`，不要手改本文件。
- 唯一硬禁令：不 import `@deepseek-ai/*`。`link:` 部署下模块 realpath 落在本仓库源码目录，Node 解析不到 `$DSH_HOME/profiles/node_modules` 共享 fallback；需要上游纯函数就在 `lib.js` 复刻并注明出处。
- 配置默认值与合法范围的单一真相源是 `Config` schema：`index.js` 组合、`hooks.js`/`commands.js` 各声明半边字段，`lib.js` 的 `schema.*` 是 Standard Schema v1 手搓子集（复刻 schemastery 语义，因 link: 部署不能 import）。`apply()` 收到的就是已校验、已填默认值的 config——禁止在 apply 里另写默认值或静默降级；新增可调项必须加 schema 字段。
- 源码风格：2 空格缩进、中文注释、内置模块带 `node:` 前缀。

## 验证

本包无独立测试框架；离线行为断言在 monorepo 的 `packages/agenote/injectors/selftest.sh` （dsh section）。改完源码按序执行，前一步通过才进下一步：

1. 语法：`node --check index.js hooks.js commands.js tools.js lib.js`——五个文件全部无输出退出。
2. 配置 schema：`node --input-type=module -e "import('./index.js').then(m=>{const v=m.Config['~standard'].validate;console.log(JSON.stringify(v(undefined)));console.log(JSON.stringify(v({hooks:{debounceMs:-1}}).issues??null))})"`——第一行是全默认值配置；第二行打出 issues 数组（path 指向 `hooks.debounceMs`），把 `-1` 换成合法值则第二行为 `null`。
3. 逻辑（需 `agenote` 在 PATH）：`node --input-type=module -e "import('./lib.js').then(m=>console.log(m.healthSummary(m.runKb)))"`——打印出健康度摘要而非异常。
4. 工具：`node --input-type=module -e "import('./tools.js').then(m=>{const d=[];m.apply({tools:{register:x=>d.push(x)},on:()=>{}},{enabled:true});console.log(d[0].name, typeof d[0].output.render)})"`——打印 `agenote_write function`；端到端写入再用 `d[0].execute({command:'add',args:['--title',…,'--stdin'],stdin:'…'},{})` 打一张真实卡片。
5. 注入：`bash packages/agenote/injectors/selftest.sh` 的 dsh section 覆盖简报/召回/缓存/短 prompt/subagent/完成信号/语义开关七项；改了注入逻辑必须跑。
6. 激活：`dsh --profile <profile> --no-open --port 3099` 冷启动——日志无 `failed to import`。

改了源码就必须冷启动，运行中进程持有旧模块图。运行中进程上的 `plugin_manager set_bundle` 报 `failed to import` 是该次调用自身的诊断，不代表 bundle 未被采用——能否采用只看第 6 步的冷启动日志与会话里是否真的出现注入，不要据此改代码。

## 发布

发布流程（版本号、CHANGELOG、tag、推送自查）由 monorepo 统一规定，见根 [CODING_STANDARDS.md §发版](../../../../../docs/agenote/CODING_STANDARDS.md#发版)。**tag 前缀即包名**，本包用 `dsh-agenote-vX.Y.Z`；npm 包名为 `@shinebreaker/dsh-agenote`（旧无 scope 的 `dsh-agenote` 已弃用），渠道是 **npm + GitHub Release**（`.github/workflows/release.yml` 的 `agenote-npm` job 解包 `dist/*.tgz` 后执行 `cd pkg && npm publish --provenance --access public --ignore-scripts`），版本声明在 `package.json`。

本包独有的三条约束：

- **新增源文件必须登记进 `package.json` 的 `files`。** npm tarball 只含这份白名单里的条目，没登记的文件不会随包发布——`build.py` 的打包产物直接来自这份列表。
- **推送前按「验证」第 6 步冷启动一遍**（新 manifest 也要过：确认无 `failed to import`、无 `incompatible-version`、行未 disabled）。运行中进程持有旧模块图，冷启动才是判据。
- **DSH 出新 cohort 时必须同步抬 `peerDependencies["@deepseek-ai/dsh"]` 与 `dsh.engines.dsh` 下限，两条保持一致**。0.1.7-rc.1 起安装前与启动时按该范围强制校验（`evaluatePluginCompatibility`，可在本地 app-boot 实测）：不声明则跳过检查（现状安全但无保护），声明了不匹配则安装抛 `incompatible-version`、启动整行 disabled，豁免需 `dsh plugin allow-version`。peer 是兼容性声明不是 import，不触犯禁 import 硬禁令；profile 侧 `autoInstallPeers: false` 保证它不会被平铺成第二份核心包。
