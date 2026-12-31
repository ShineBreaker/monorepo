# dsh-glance

`dsh-glance` 是原生 GTK4 + WebKit6 的 DeepSeek Harness Web 前端外壳，从 `bot-glance` 拆分出的独立顶层项目。

界面与交互设计遵循仓库 [全局设计准则](../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

## 协作约定

- 动手前先读本文件与 [`docs/dsh-glance/SPEC.md`](../../../docs/dsh-glance/SPEC.md)（工程规格）。
- 配置命名空间为 `~/.config/dsh-glance/`（`config.toml`、`launch-url`、`session`、`ui-state`）；不读写 `~/.config/bot-glance/` 的外观配置。
- 与 `bot-glance` 的所有交互通过 `dsh://` 深链（`dsh://open`、`dsh://session/<id>`）；项目不依赖 `bot-glance` 的代码。
- 边界：`dsh-glance` 只负责 DSH 前端与 DSH 外观设置项；DS Bot 等 bot 的接入、主题与界面适配归 `bot-glance`（经本插件发布的外观快照解耦）。
- 开发环境用 direnv + `manifest.scm`（Guix）。构建、检查、测试、运行统一走 `justfile`：`just ci` 是本地完整门禁（fmt-check、i18n、clippy、Rust 测试、插件 Node 测试、release 版本一致性）。
- WebKit 沙箱在 Guix shell 内无法启动：真机运行用普通终端执行 `just app-run` / `just app-debug`。
- 不提交 `target/`、本地配置、凭据、token、`launch-url` / `session` 文件。
- 共享技能在仓库根 `.agents/skills/`，不放在项目内。

## 文档

- [`docs/dsh-glance/SPEC.md`](../../../docs/dsh-glance/SPEC.md) — 工程规格
- [`docs/dsh-glance/GUIDE.md`](../../../docs/dsh-glance/GUIDE.md) — 使用指南
- [`docs/dsh-glance/DEVELOPMENT.md`](../../../docs/dsh-glance/DEVELOPMENT.md) — 开发与验证
- [`docs/dsh-glance/RELEASE.md`](../../../docs/dsh-glance/RELEASE.md) — 发布流程
