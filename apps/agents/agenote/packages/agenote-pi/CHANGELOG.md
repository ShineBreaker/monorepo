# Changelog

本文件记录本组件的显著变更。格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本管理遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

本组件是 [agenote](https://github.com/ShineBreaker/agenote) monorepo 的组成部分（布局与发布约定见 [ADR 0005](../../../../../docs/agenote/adr/0005-monorepo-unify-seven-components.md)），由 `<component>-v<version>` 形式的 tag 触发发布。

## [Unreleased]

发布到 npm 后可走 Pi 原生安装：`pi install npm:@shinebreaker/agenote-pi@<版本>`。

---

### Added

- **npm 包 `@shinebreaker/agenote-pi`**：npm tarball 含 `package.json`、`extensions/` 与三个随包 skill；`repository` 指向 monorepo，补 `files` 白名单。

## [0.2.0] - 2026-12-03

现在是标准的 Pi package：`pi install` 一步装好扩展和三个 agenote skill，更新交给 `pi update --extensions`。完成信号的触发收紧为「任务真的做完」——被打断、没干活、在等你拍板的轮次都不再打扰。

---

### Added

- Pi package 形态：`package.json` + `extensions/index.ts`，Release 另出 `agenote-pi-<ver>-package.tar.gz`（解包根即 package 根，随包携带 agenote-base / review / curator 三个 skill）；`pi install git:` 不支持 monorepo 子目录，这是走原生通道的唯一办法。
- `tool_execution_end` 计本轮工具调用数，作为两条触发路径共同的「有工作」门槛。

### Changed

- 触发锚点从 `agent_end` 改为 `agent_settled`：后者带 `aborted`（Escape 打断）且 `ctx.isIdle()` 为真，是宿主给的「会话真正安静」事实。
- 显式完成信号与空闲兜底统一三道门槛：本轮有工具调用、agent 不是以提问收尾、未被打断。任一不成立既不触发也不武装定时器。此前信号路径不看工具计数，用户描述需求时说出「完成」即触发。
- 空闲兜底阈值 270000 ms（原 300000），比宿主 prompt cache 的 5 分钟 TTL 略短，评估轮仍能命中缓存；提示文案不再写具体时长。

## [0.1.1] - 2026-10-20

`runKb` 只读调用补 `AGENOTE_AGENT=pi` 归因，与注入路径口径一致。

---

### Fixed

- `runKb`（agenote-cli shim）补 `AGENOTE_AGENT=pi` env（98fa1d8）

## [0.1.0] - 2026-10-03

### Added

- **迁入 monorepo**：本组件并入 `ShineBreaker/agenote` 单仓，目录 `packages/agenote-pi/`。原独立仓保留完整历史，迁移决策见 ADR 0005。
- **完成信号与预算常量改为生成块**：真相源是仓库根 `spec/injection.toml`，由 `tools/codegen/generate.py` 产出并提交进仓。生成物进版本库是为了让本扩展继续支持独立安装——omp 直接加载 `.ts` 源码，运行时不依赖 monorepo 存在。
- **发布渠道**：自 0.1.0 起随 `agenote-pi-v*` tag 以 tar.gz 分发。

