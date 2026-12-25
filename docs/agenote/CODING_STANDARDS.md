# CODING_STANDARDS.md — agenote 各分支改码细则

AGENTS.md 是入口，本文件是它每条指针的目标。**按分支分节，只读你正在做的那条。** 分支清单与触发条件见 [AGENTS.md §5](../../apps/agents/agenote/AGENTS.md#5-分支路由)。

## agenote

Python CLI，唯一实现层。一切落盘的逻辑只在这里，宿主插件不重复实现。

- **写命令的锁登记**必须同时覆盖 `cli.py` 的 `commands` dict 与 `_KB_MUTATING_COMMANDS`；按参数只读的检查/预览形态由 `_read_only_kb_invocation` 判定共享锁，漏登记会失去并发互斥。只读命令（如 `context`）不进入写命令集合；`context` 还保持零写盘、免 KB 锁。
- **只读调用的锁与骨架自愈**：纯只读命令（`list/search/stats/health/...`，见 `cli.py` 的 `_PURE_READ_COMMANDS`）不执行 `ensure_dirs`，但在已有锁文件时取共享锁；检查/预览形态（`lint` 无 `--fix`、`format --check`、`commit --dry-run`）同样取共享锁。锁文件固定在 `<KB>/.agenote.lock`——只读调用以 `O_RDONLY` 打开已存在的锁文件、不创建（不存在即免锁），不可读取已有锁文件时 fail-closed。**不要按环境变量派生锁路径**：混合 env 的进程会各拿一把锁而静默失去互斥。
- **`ensure_dirs` 尽力而为**：只吞 EROFS/EACCES/EPERM（只读挂载 / 沙箱），其余文件系统故障照抛；写命令在真正的写点报带 errno 与目标路径的错误（`_os_error_message`）。
- **卡片状态机**共 4 态：`done / stable / stale / archived`。Org 标题 keyword 恒为 `* DONE`，真实状态存于 `:STATUS:` 属性——标题与属性不是一回事。
- **双域模型**：`--domain human|agenote`；搜索默认跨域。agent 域卡片权重更低，见 `CONTEXT.md` 的 KBContext。
- **`extract/` 只读**：适配器直接读其他 agent 的 SQLite/JSONL，不产生写入。`reconcile` 写的是只读索引 `.reconcile/index.json`，不进权威 `experiences/`。
- **测试按主题分文件**：`test_dream_reconcile.py` / `test_distill_curator.py` / `test_health_*.py` / `test_viz_serve.py` / `test_memory_*.py` 等，新增命令先把测试放到对应主题文件。主门禁是 `uv run pytest -q`。

## agenote-el

Emacs 插件（ELPA）。所有文件系统操作委托给 `agenote` CLI。改 Emacs 端前先确认对应 CLI 子命令的行为；反过来改 CLI 时先读下面的脆弱耦合。

- **内部铁律**：CLI 调用必须走 `agenote-call` / `agenote-call-async`；每次调用重新 `executable-find "agenote"`，不缓存路径；始终显式传 `--domain`；返回值是 plist `(:status :stdout :stderr :command :domain)`，`:status` 按退出码判断成败。

### 脆弱耦合：改 CLI 输出前必读

CLI 的输出形状被两条测试钉死，**改这些命令的措辞或字段会静默破坏 Emacs 端显示**：

| 命令                                             | 耦合方式                               | 守护测试                                                                                  |
| ------------------------------------------------ | -------------------------------------- | ----------------------------------------------------------------------------------------- |
| `list --json`                                    | 必须含 `:id :title :category :created` | `packages/agenote/tests/test_el_contract.py`                                              |
| `stats` / `health` / `review` / `get` / `memory` | 自由文本**原样渲染**，措辞即契约       | `packages/agenote/tests/test_contracts_text.py` 的 golden 快照（`tests/contracts/*.txt`） |
| `inbox-archive --stdin`                          | 吃 `[{"heading":..,"body":..}]`        | `test_el_contract.py`                                                                     |

确认是有意的展示层调整后，**先同步 elisp 侧**，再重生快照：

```bash
cd packages/agenote && AGENOTE_CONTRACT_UPDATE=1 uv run pytest tests/test_contracts_text.py
```

## 宿主适配

五个插件（zcode / hermes / pi / dsh / cindy）职责**仅限**「事件触发 + 注入通道 + 命令快捷入口」。行为规范由 `agenote-skills` 定义，知识库逻辑由 CLI 实现——两者都不在插件里重复。**每个宿主应实现哪些功能、哪些项豁免、验证入口在哪，以 [`docs/agenote/PLUGIN_CAPABILITIES.md`](PLUGIN_CAPABILITIES.md) 为准**：改插件前先对照该表，改完同步矩阵。两处需联动修改时放进同一次 monorepo 提交，这是合仓的主要收益。

- **`agenote-pi`**：单文件 TypeScript，位于 `extensions/index.ts`，同时是标准 Pi package（`package.json` 的 `pi` 键声明 `extensions/` 与 `skills/`；skills 在发版时从 `agenote-skills` 打进 `-package.tar.gz` 与 npm 包 `@agenote/pi`，源码树不复制）。omp 运行时自动扫描加载，无需构建、无需在 `config.yml` 注册；`ExtensionAPI` 是全局类型无需 import。只读 CLI 查询走 `agenote-cli` shim。触发锚点是 `agent_settled`（带 `aborted`），不是 `agent_end`。
- **`agenote-hooks`**：claude / codex / zcode 三宿主共用，一个目录三份 manifest（`.claude-plugin` / `.codex-plugin` / `.zcode-plugin`），hooks 脚本本体共用，宿主名由各 `hooks/hooks.<host>.json` 的 `command` 里 `AGENOTE_HOST=<host>` 传入。**三份 manifest 版本、仓库根 `.claude-plugin/marketplace.json` 条目的 `version` 与 npm source 的 `version` 必须一致**（`tools/codegen/check.py` 守着），条目 `name` 必须等于 manifest `name`（claude 按条目名安装），marketplace 的 npm source package 必须是 `@agenote/hooks`。Stop 的三道门槛（本轮有工具 / 非提问收尾 / `stop_hook_active=false`）在 `stop.mjs`，快路径在 `prompt-submit.mjs`，两者共用 `turn-<host>-<sid>.json` 里的工具计数——**Stop 不清零，下一条用户消息到达时 `prompt-inject.mjs` 才清**，快路径要靠这份证据。改完跑 `claude plugin validate packages/agenote-hooks --strict` 与 `claude plugin validate .`（仓库根即市场）。
- **`agenote-cindy`**：Cindy ghost 插件（`.cindy` = zip）。两层代码分工固定：`main.js` 是**浏览器沙箱电子脑**（无 Node、无文件系统、无网络直连），只做事件分发与协议封装；所有 CLI 调用在 `node/worker.cjs` 里执行，并带 `AGENOTE_AGENT=cindy`。宿主用 `--no-extensions` 启动内置 Pi，所以 omp 扩展（`agenote-pi`）在这条路上不可用。注入走资料节点 `will-compose-context` （2 秒裁决窗口，超时 fail-open）：只往 wire 消息附材料，不动显示与落库的原话。**不要用 `will-user-message` 改写**——用户气泡是纯文本 `whitespace-pre-wrap`，任何注入都会原样显示（0.1.0/0.2.0 两版都在这上面栽过）。资料节点只问选中了本插件的任务，所以简报/召回要逐任务勾选；完成信号走 `message` / `turn` 旁听，全局生效。发布产物由 Cindy 宿主工具 `ghost_forge_pack` 打包，版本号在 `ghost.json`。详细接口与实测结论见该包 `README.md`。
- **`dsh-agenote`**：本包自带 [`packages/dsh-agenote/AGENTS.md`](../../apps/agents/agenote/packages/dsh-agenote/AGENTS.md)，**以那份为准**——它写了 `runKb` 收敛、投递二分、状态二分等更细的规则，以及本包独有的冷启动验证与 peer cohort 约束。本节只留一条跨包禁令：**不 import `@deepseek-ai/*`**（`link:` 部署下解析不到 `$DSH_HOME/profiles/node_modules`）；需要上游纯函数就在 `lib.js` 复刻并注明出处。配置默认值单一真相源是导出的 `Config` schema，`apply()` 不做二次默认值或静默降级。
- **追加型注入器**（zcode / claude / codex / hermes）只做协议适配；三件套（指纹去重、recall 门槛、单会话累计预算）与状态文件由 `agenote inject` 单一实现——改行为改 CLI，不要在插件里补一份。
- **重写型**（opencode / pi / dsh）每请求幂等重写，只要简报预算；宿主侧的指纹缓存只为省一次 spawn，内容与最终裁剪仍由 CLI 决定。
- 预算与阈值都在 `spec/injection.toml`，见 [§spec](#spec)。

## spec

`spec/injection.toml` 是跨组件语义的唯一真相源（完成信号、时序阈值、每宿主预算）。刻意不放 CLI 自身配置项（真相源是 `SCHEMA`），也不放宿主适配胶水逻辑。

三条硬约束：

1. **生成物提交进仓。** 宿主插件是独立安装的（`~/.zcode/plugins/`、omp 扩展目录、hermes 插件目录），运行时不能依赖 monorepo 存在。漂移由 CI 拦截，不靠开发纪律。
2. **生成块必须带 BEGIN/END 标记**，工具只改写两标记之间的内容。所以生成块可以嵌在文件中间，不要求整文件模板化。
3. **不允许未登记的副本。** `check.py` 扫出任何自行定义 `COMPLETION_SIGNALS` 却没有生成块标记的文件并报错。

第 3 条是纪律失效过的实证：信号清单曾逐字复制在 4 处，靠人工同步已经漏过一次—— `agenote-zcode/hooks/hooks.json` 的预筛正则漏了 `完成`，该信号在 zcode 侧从未生效。`check.py` 现在按覆盖度校验，但**为什么 spec 存在**没有任何机器会自述。**新开一份副本前先想清楚它为什么不该进 spec。**

```bash
python3 tools/codegen/generate.py           # 把常量块写进各包（幂等）
python3 tools/codegen/generate.py --check   # 只校验漂移
python3 tools/codegen/check.py              # 校验 JSON 正则 / Markdown 散文 / 副本清点
```

## agenote-skills

`agenote-base` / `agenote-curator` / `agenote-review` 是**行为规范的载体**：写入流程、卡片格式、策展策略写在这里，改策略**不该发版**。

- 仓库根 `.agents/skills/` 是**项目级**副本（随 git 版本化，根目录的 `skills-lock.json` 为每个 skill 记录上游 commit SHA 与 `computedHash`，自建 skill 登记 `sourceType: project`；各项目的 skill 都集中在仓库根），cwd 在本仓库内时优先加载它；`~/.agents/skills/` 是全局副本。用 `just skills update [skill...] [--dry-run]` 升到上游最新 commit、`just skills pin <skill> <ref>` 锁定版本、`just skills check` 校验；用法见 `docs/workflow.md` 的 Agent skills 一节。
- 来自 `mattpocock/skills` 的 skill **保持上游原样**。定制只写进 `packages/agenote-skills/` 或本仓文档；直接改项目级副本会在同步时被覆盖。
- 改本文件或任何 skill 时用 **writing-for-agents** skill。

## commit

一律遵守 `~/.config/git/gitmessage`：`type(scope): 简短描述`。单文件改动 scope 用文件名，多文件用组件名；描述动词开头、小写、无句号；body 只解释**为什么**；不兼容变更 type 后加 `!`。提交前 `git status --short` 确认只含本次相关文件。

**整条消息不超过 100 字符**（header + body 一起算）——全局 `commit-msg` hook 会拒超长消息，所以 body 只能是一两句 Why，写不下就把信息留在 CHANGELOG / 报告里。不加 `Assisted-by` 或任何其他署名 trailer：作者信息已在 `git config user.*` 与提交对象自身的作者字段里，不需要在消息里再声明一遍。

开发流程本身由另一套 skill 规定（来源 `mattpocock/skills`）：**tdd** 先行、提交前 **code-review** 自查（Standards 轴即 AGENTS.md + CHANGELOG 口径）；疑难 bug 走 **diagnosing-bugs**；架构评审走 **improve-codebase-architecture**（领域术语进 `CONTEXT.md`，决策进 `docs/agenote/adr/`）；写改任何 skill 或 AGENTS.md 用 **writing-for-agents**。

## 发版

**tag 前缀即包名**：一个提交可携带多个 tag，每个 tag 只触发自己那条链路，组件版本互不牵制。新发版一律 `<组件名>-v<version>`。

| 组件                                               | 渠道                                                       | 版本声明位置                                                          |
| -------------------------------------------------- | ---------------------------------------------------------- | --------------------------------------------------------------------- |
| `agenote`                                          | PyPI + npm `@agenote/cli` + Release | `packages/agenote/pyproject.toml`                                     |
| `agenote-el`                                       | ELPA tar + Release                           | `packages/agenote-el/agenote-pkg.el` 的 `define-package`              |
| `dsh-agenote`                                      | npm `@agenote/dsh` + Release    | `packages/dsh-agenote/package.json`                                   |
| `agenote-pi`                                       | npm `@agenote/pi` + Release     | `packages/agenote-pi/package.json`                                     |
| `agenote-hermes`                                   | Release tar.gz                               | `packages/agenote-hermes/VERSION`                                      |
| `agenote-skills`                                   | npm `@agenote/skills` + Release  | `packages/agenote-skills/VERSION`                                      |
| `agenote-cindy`                                    | `.cindy` zip + Release                       | `packages/agenote-cindy/ghost.json`                                    |
| `agenote-hooks`                                    | npm `@agenote/hooks` + marketplace + Release | 三份 `plugin.json` manifest + 仓库根 `.claude-plugin/marketplace.json` |

所有 npm 包统一使用 `@agenote/` scope，版本仍按组件各自独立。旧的无 scope 包 `dsh-agenote` 已弃用并指向 `@agenote/dsh`。
npm 首版发布前没有包页，无法提前配置 Trusted Publisher：先在仓库 `npm` environment 配置临时 `NPM_TOKEN`（granular token，勾 Bypass 2FA）；首版发布后逐包在包页登记 Trusted Publisher（GitHub Actions：`ShineBreaker` / `monorepo` / workflow `release.yml` / environment `npm`），全部登记完删掉该 secret，workflow 会自动回落到 OIDC。

流程：

1. 改版本（包内版本声明处）
2. **更新该包的 `CHANGELOG.md`**（Keep a Changelog 格式 + 下方「release 文案结构」，新增 `## [X.Y.Z] - 日期` 段；漏记需事后补）
3. 提交
4. annotated tag 打在 release commit 上 → `git log --oneline -1 <tag>` 核对指向
5. `git push origin main <pkg>-vX.Y.Z`（main 与 tag **一并**推送）
6. push 后 `git ls-remote --tags origin | grep <tag>` 自查远端 tag 确实存在

### release 文案结构

GitHub Release 的正文就是该版本 CHANGELOG 段落——`build.py` 的 `release_notes()` 原样抽取，workflow 用 `--notes-file` 发布。所以段落结构按访客第一屏设计：

```markdown
## [X.Y.Z] - 日期

<一两句营销短段：这次发布给用户带来了什么。面向使用者，不展开实现>

---

### Added / Fixed / Changed

- 大概做了什么（abc1234）
- 大概做了什么（def5678）
```

- **首段只做营销**：一两句话概括本次全部改动的价值，读完知道"值不值得升级"。
- **分割线之后是正文**：每条一句话讲做了什么；细节**不描述**，直接引用对应 commit 短 hash（GitHub 自动渲染成链接，点进去看根因与修法）。
- Keep a Changelog 分类小节保留。2026-10 起的新段落按此结构，历史段落不回改。

### tag 陷阱处置

两个 tag 陷阱的**症状**写在 [AGENTS.md §4 静默失败](../../apps/agents/agenote/AGENTS.md#4-静默失败)（它们必须在动手发版前就看见）。这里是处置细节：

- **tag 漏推**：`release.yml` 认 `on: push: tags`，漏推时远端无 tag 事件、workflow 根本不跑，而本地 tag / commit / CHANGELOG 一切正常。该坑已连续复发多次。
- **一次 push 超过 3 个 tag**：GitHub 官方限制，超过时不产生任何 push 事件、workflow 全部不触发（tag 本身推成功了）。多组件发版分批推（每批 ≤3），或逐个推。已中招时 **无需动 tag**，用 workflow_dispatch 回填：`gh workflow run release.yml -f tag=<pkg>-v<ver>`。
- **PyPI Trusted Publisher**：外部 PyPI 项目配置中的 workflow 文件名必须是 `release.yml`（仓库 `ShineBreaker/monorepo`）；将旧 `agenote-release.yml` 合并后，仓库代码不会自动迁移 PyPI 侧配置。首次部署此变更前需在 PyPI 更新该设置，否则 OIDC 发布会被拒。
- **npm Trusted Publisher**：每个 npm 包要单独在包页登记，workflow 文件名必须是 `release.yml`、environment 名 `npm`；`NPM_TOKEN` 只用于新包首版。`agenote` CLI 的 npm 包首次执行会从 `agenote-v<version>` GitHub Release 下载平台二进制（`agenote-<version>-<platform>`）并用 `SHA256SUMS` 校验，因此 GitHub Release 与 npm 包同版本必须同时可用。
- **悬空 tag**：本地 tag 可能因 amend/rebase 残留指向悬空提交，`git branch -a --contains <tag>` 无输出即为悬空，删了重打。远端 tag 以 `git ls-remote --tags origin` 为准，不要只看本地 `git tag -l`。
- **tag 已在远端但零 run（事件未投递）**：2026-12-03 实测。tag 推成功、`ls-remote` 查得到，但 `gh run list` 没有新 run；GitHub 的 events API 也查不到对应的 `PushEvent`。与「workflow 文件与 tag 同批推送导致首次注册丢事件」不同——这次 workflow 早已注册，**同一小时内前面几个 tag push 都正常**。判定方法：看 events API 有没有 PushEvent，没有就是 GitHub 侧没投递，**不是你的配置问题**，直接 `gh workflow run release.yml -f tag=<tag>` 回填即可。
- **`publish-pypi` 失败但日志是空的**：`gh run view --log-failed` 可能返回零字节（日志滞后）。此时看 run 摘要里的 job 列表——若失败步是 `Run pypa/gh-action-pypi-publish`，最常见原因是**拉 `ghcr.io/pypa/gh-action-pypi-publish` 镜像时网络 EOF**，而不是 OIDC/trusted publishing 失效。判据：重跑一次通过即为瞬时网络问题。命名空间与 token 都没坏时不要去改 PyPI 侧配置。

预构建校验（不推 tag）：

```bash
python3 tools/release/build.py --list                              # 各组件版本
python3 tools/release/build.py --component agenote --tag agenote-v0.3.0
```

## dotfiles

`Guix-configs` **不用 submodule 消费本仓**，改用钉版本的拉取脚本（`dotfiles/mutable/agenote/{sync-agenote.sh,agenote.lock}`）：

- `agenote.lock` 每行 `包:版本:sha256`。**版本变更就是改这一行**——纯文本 diff 友好、天然原子、不可能漏推。
- `sync-agenote.sh` 拉取钉版本 tag 的产物、逐个校验 sha256、解包到内容寻址缓存（`~/.cache/agenote/packages/<包>/<版本>/`，多版本共存），再逐文件铺相对 symlink 到各宿主目录：`~/.config/agents/skills`、`~/.config/omp/extensions/agenote-hooks`、`~/.local/share/hermes/plugins/agenote`（zcode 侧已随旧插件一并退役）。
- CLI / elisp / dsh 不由该脚本部署，分别走 `uv tool install` / `package.el` / `npm install`。

**改了本仓的插件代码 ≠ dotfiles 侧生效。** 生效路径：合仓提交 → 打 `<pkg>-v*` tag → 推上去（tag 一并）→ 拿 `dist/<pkg>/SHA256SUMS` 里的值 → 改 `agenote.lock` 对应行 → 跑 `sync-agenote.sh --dry-run` 确认 → 实跑。

脚本的三个刻意设计：两段式（全部下载校验通过才动任何链接）、拒写非 symlink（目标有真实文件即失败，不替用户决定丢弃）、manifest 精确回滚（`--uninstall` 只删仍指向本脚本记录的源的链接）。

## 验证

按改动分支跑；下面的命令覆盖 `monorepo-ci.yml` 中 Agenote 的项目门禁与 Python 3.10/3.11/3.12 兼容性矩阵。

```bash
# CLI：单元测试 + 契约测试 + 注入器离线自测（实测 30 项断言）
cd packages/agenote && uv sync --extra test && uv run pytest -q
bash packages/agenote/injectors/selftest.sh

# 跨组件契约与漂移
python3 tools/codegen/generate.py --check && python3 tools/codegen/check.py

# 各宿主适配器语法
for f in packages/agenote-hooks/hooks/*.mjs; do node --check "$f"; done
for f in packages/dsh-agenote/*.js; do cp "$f" "/tmp/dsh-$(basename "${f%.js}").mjs"; node --check "/tmp/dsh-$(basename "${f%.js}").mjs"; done
# agenote-hooks（claude / codex / zcode 共用）：上游校验器 + 语法
claude plugin validate packages/agenote-hooks --strict && claude plugin validate "$(git rev-parse --show-toplevel)"
for f in packages/agenote-hooks/hooks/*.mjs; do node --check "$f"; done
# Cindy 插件：main.js 是沙箱脚本，worker 是 CJS；selftest 用桩替身跑分支
node --check packages/agenote-cindy/main.js
node --check packages/agenote-cindy/node/worker.cjs
node packages/agenote-cindy/selftest.mjs
python3 -m py_compile packages/agenote-hermes/__init__.py
cd packages/agenote-el && emacs -Q --batch -L . -l package -f batch-byte-compile *.el

# 7 个组件产物可构建（发版前必跑）
for c in $(python3 tools/release/build.py --list | awk '{print $1}'); do
  python3 tools/release/build.py --component "$c"; done
```

`selftest.sh` 依赖 `.venv` 里的 `agenote`（spawn 真 CLI）；zcode / hermes 的实装直接取本仓 `packages/` 下的包源码。dsh 是 `"type": "module"`，`node --check` 按 CJS 解析会误报 `export`，故复制成 `.mjs` 再检。`agenote-el` 无自动化测试，字节编译兜底。
