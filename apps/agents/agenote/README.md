# agenote

> One memory, all agents sharing it. / 一个知识库，所有 agent 共享。

[![CI](https://github.com/ShineBreaker/monorepo/actions/workflows/monorepo-ci.yml/badge.svg)](https://github.com/ShineBreaker/monorepo/actions/workflows/monorepo-ci.yml)
[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red.svg)](LICENSE)

你在 Claude Code 踩过的坑，到 Codex 还得再踩一次——每个宿主都把记忆锁进只有自己能读的私有格式：Markdown 碎片、SQLite、JSONL。换个宿主就失忆，你辛苦喂出来的经验永远带不走。

agenote 把所有 agent 的经验收进**一个 Org 目录**：纯文本、人可读、git 友好，人与 agent 读写同一批文件——没有数据库，没有服务端。开工时相关经验自动注入会话，任务结束时教训自动沉淀成卡片。你的 agent 越用越顺手，而这份积累属于你，不属于任何一家工具。

## 为什么不是又一个记忆插件

| | 宿主内置记忆 | agenote |
| --- | --- | --- |
| 范围 | 单宿主私有 | zcode / Claude Code / Codex / oh-my-pi / opencode / Hermes / DSH 共享一个库 |
| 存储 | 私有格式，你读不了也改不了 | 统一 Org 纯文本：Emacs 直接打开，diff 一目了然 |
| 写入 | 各宿主各写各的 | 宿主只读，CLI 独占写入——flock + 原子写，多 agent 并发不冲突 |
| 检索 | 宿主内逐条匹配 | 全局 BM25，中文句子里嵌英文命令名照样命中 |
| 策展 | 无 | 健康报告 / 去重 / 降级 / 归档：agent 提建议，CLI 给证据 |
| 泄露 | — | secret 扫描默认开启；敏感条目只留本地，永不注入会话 |

还有两件事内置记忆做不到：**每条经验都能溯源**到原始对话（完整工具调用与推理，不是一句转述摘要）；`agenote viz` 把整个知识库渲染成单个可搜索的 HTML。

## 30 秒上手

```bash
uv tool install agenote
agenote init                  # 建知识库，默认 ~/Documents/Org
agenote setup                 # 探测本机装了哪些 agent，走各自原生通道装插件 + skill
agenote add "标题" --body "一条经验" --category debug
agenote search "关键词"       # 跨域搜索
```

`agenote setup` 会找出本机的 Claude Code / Codex / ZCode / Pi / DSH / Hermes / Cindy（配置根**先看环境变量再退默认目录**，`CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `DSH_HOME` 之类都认），多个宿主时弹一张预勾选的多选表单，然后调**宿主自己的安装命令**——`claude plugin install`、`codex plugin add`、`pi install`、`dsh plugin add`……而不是替你铺文件。`agenote setup --update --apply` 更新，`agenote doctor` 顺带提示有没有新版。

装上之后就是全自动：会话开始注入简报，任务真正做完（不是被打断、不是在等你拍板）时提醒 agent 留痕。你随时可以用 Emacs 打开知识库直接改——`org agenda` 按状态列卡片，`org-refile` 移动它们。它是你的文件，不是 agent 的黑盒。

## 适合谁 / 不适合谁

**适合**：同时用多个 agent 宿主；已经在用 org-mode 记笔记，想让 AI 加入同一套系统；想要一份自己拥有、可 git 版本化的 agent 记忆。

**不适合**：只用一个宿主（内置记忆够用）；已经有一套不想让 AI 读写的笔记系统；需要团队共享或实时协作（agenote 是单机 git 仓库）。

## 组件

monorepo，9 个组件共用一套语义真相源，各自独立发版（[ADR 0005](../../../docs/agenote/adr/0005-monorepo-unify-seven-components.md)）：

| 组件 | 是什么 | 发布渠道 |
| --- | --- | --- |
| [`packages/agenote`](packages/agenote) | Python CLI，**唯一实现层**：卡片状态机、双域搜索、注入简报 | PyPI `agenote` / npm `@shinebreaker/agenote`（可执行入口） |
| [`packages/agenote-el`](packages/agenote-el) | Emacs 插件，纯 CLI 适配层 | ELPA tar |
| [`packages/agenote-hooks`](packages/agenote-hooks) | **Claude Code / Codex / ZCode 共用插件**（三份 manifest + 共用 hooks；`Stop` 事件由宿主保证只在正常结束触发） | npm `@shinebreaker/agenote-hooks` + marketplace（monorepo 仓库根 `.claude-plugin/`） |
| [`packages/agenote-cindy`](packages/agenote-cindy) | Cindy ghost 插件 | `.cindy` zip |
| [`packages/agenote-pi`](packages/agenote-pi) | Pi 扩展，标准 Pi package（随包带三个 skill） | npm `@shinebreaker/agenote-pi` / Release tar.gz |
| [`packages/agenote-hermes`](packages/agenote-hermes) | hermes Python 插件 | Release tar.gz |
| [`packages/dsh-agenote`](packages/dsh-agenote) | DSH cordis bundle（npm） | npm `@shinebreaker/dsh-agenote` |
| [`packages/agenote-skills`](packages/agenote-skills) | 3 个 agent skill（base / curator / review），行为规范的载体 | npm `@shinebreaker/agenote-skills`（`skills/` 目录，配 `npx skills sync`） / Release tar.gz |

## 文档

- [使用指南](../../../docs/agenote/packages/agenote/usage.md) — 安装、命令全集、配置、架构
- [CONTRIBUTING.md](../../../docs/agenote/CONTRIBUTING.md) — 开发环境与 commit 规范
- [AGENTS.md](AGENTS.md) — monorepo 规范本体（改代码前必读）
- [docs/agenote/adr/](../../../docs/agenote/adr) — 跨组件架构决策
- [docs/agenote/PLUGIN_CAPABILITIES.md](../../../docs/agenote/PLUGIN_CAPABILITIES.md) — 各宿主插件功能基线与豁免记录
- [docs/agenote/SETUP_AND_PLUGIN_CHANNELS.md](../../../docs/agenote/SETUP_AND_PLUGIN_CHANNELS.md) — 各宿主原生安装通道调研（2026-12）
- [CONTEXT.md](../../../docs/agenote/CONTEXT.md) — 领域术语：卡片、记忆条目、reconcile 是什么

## License

[MITNC-1.0](LICENSE)
