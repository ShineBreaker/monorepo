# Changelog

本文件记录本组件的显著变更。格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本管理遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

本组件是 [agenote](https://github.com/ShineBreaker/agenote) monorepo 的组成部分（布局与发布约定见 [ADR 0005](../../../../../docs/agenote/adr/0005-monorepo-unify-seven-components.md)），由 `<component>-v<version>` 形式的 tag 触发发布。

## [Unreleased]

发布 npm 包 `@shinebreaker/agenote-hooks` 并恢复仓库根 marketplace：Claude Code / Codex 通过 npm 插件源安装，三宿主共用同一目录。

---

### Added

- **npm 包 `@shinebreaker/agenote-hooks`**：npm tarball 保留 `.claude-plugin` / `.codex-plugin` / `.zcode-plugin` 三份 manifest、hooks 与 commands。
- **恢复仓库根 `.claude-plugin/marketplace.json`**：条目改为 npm 插件源 `@shinebreaker/agenote-hooks@<版本>`，版本随组件发版同步。

## [0.1.0] - 2026-12-03

Claude Code、Codex、ZCode 第一次有了原生的 agenote 插件：一个目录三份 manifest，从仓库根的 marketplace 一条命令装上。它比 pi / dsh 更懂「任务真的做完了」——Claude Code 和 Codex 的 `Stop` 事件由宿主保证只在正常结束时触发，用户打断、API 报错都不走这条路。

---

### Added

- 三宿主共用插件包：`.claude-plugin/plugin.json`、`.codex-plugin/plugin.json`、`.zcode-plugin/plugin.json` 共用 `hooks/*.mjs` 与 `commands/`；宿主名经 `AGENOTE_HOST` 环境变量传入脚本。
- `Stop` hook（claude / codex）：会话安静 + 本轮有工具调用 + agent 不是以提问收尾 → 提醒留痕。claude 用 `hookSpecificOutput.additionalContext`，codex 用 `decision:block` 自动生成 continuation prompt。
- `Interrupt` hook（codex）：用户打断时清掉本轮证据。
- `PostToolUse` hook：给本轮「有工作」计数器 +1，Stop 据此裁决。
- `UserPromptSubmit` 快路径：用户主动说「搞定」立即提醒，要求上一轮有工具调用且 agent 不是以提问收尾。
- `SessionStart` / `UserPromptSubmit`（每轮召回）/ `PreToolUse`（归因提醒）从 `agenote-zcode` 迁入并参数化。
- 仓库根 `.claude-plugin/marketplace.json`：`claude plugin marketplace add ShineBreaker/agenote` → `claude plugin install agenote@agenote`；codex / zcode 用各自的等价命令。`tools/codegen/check.py` 校验条目版本与三份 manifest 一致。
- `/agenote:summarize` `/agenote:curate` `/agenote:health` 斜杠命令。

