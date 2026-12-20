# Changelog

本文件记录本组件的显著变更。格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本管理遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

本组件是 [agenote](https://github.com/ShineBreaker/agenote) monorepo 的组成部分（布局与发布约定见 [ADR 0005](../../../../../docs/agenote/adr/0005-monorepo-unify-seven-components.md)），由 `<component>-v<version>` 形式的 tag 触发发布。

## [0.1.2] - 2026-12-03

完成信号不再被问句误触发。

---

### Changed

- 用户消息本身是疑问 / 请求确认（「完成了吗？」「这样算完成了吧？」）时不触发完成信号。`pre_llm_call` 拿不到工具计数与 agent 收尾文本，三道门槛只能做到这一层。

## [0.1.1] - 2026-10-20

注入状态机移到 CLI（`agenote inject`）——插件只传事件与预算，累计预算跨会话延续的问题随状态机下沉一并消除。**依赖 agenote CLI ≥ 0.2.2** （旧版 CLI 无 `inject` 子命令，注入将静默降级为空）。

---

### Changed

- 注入状态机移到 CLI（`agenote inject`）：插件不再自己算指纹、拼 query、读写状态文件；简报（system prompt section）与召回（`pre_llm_call`）都只传事件与预算。此前累计预算跨会话延续的问题随状态机下沉一并消除——`inject --event session` 按 session_id 重置，render 时即完成。（41a8d02）

### Fixed

- recall 调用透传会话 cwd：`_pre_llm_call` 此前不带 cwd，CLI 侧 query 伪词与项目匹配退化为插件进程 cwd。（3da56cd）

## [0.1.0] - 2026-10-03

### Added

- **迁入 monorepo**：本组件并入 `ShineBreaker/agenote` 单仓，目录 `packages/agenote-hermes/`。原独立仓保留完整历史，迁移决策见 ADR 0005。
- **本插件首次获得 git 边界**：此前只作为 Guix-configs dotfiles 里的裸目录存在，没有独立历史、CI 零覆盖、他人无法安装。迁移时按路径提取了 dotfiles 的 2 个历史提交并保留原作者与日期。
- **完成信号与预算常量改为生成块**：真相源是仓库根 `spec/injection.toml`。
- **发布渠道**：自 0.1.0 起随 `agenote-hermes-v*` tag 以 tar.gz 分发。

