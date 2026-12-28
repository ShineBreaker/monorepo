# ADR 0003：共享 Rust 组件审计与抽离设计

适用于评估三个 Rust 应用（`bot-glance`、`dsh-glance`、`dsh-tui`）之间的代码复用、新增共享 crate，或调整 `packages/` 共享层边界。

## 状态

审计与设计完成；共享 crate 试点待实施。

## 背景

三个 Rust 项目同源拆分：`dsh-glance` 从 `bot-glance` 拆出，`dsh-tui` 从 `dsh-glance` 拆出。拆分时把 DSH 相关模块连同实现一起复制到各自项目，之后各自演进。按 [architecture.md](../architecture.md) 的「不要造轮子」规则与抽离阈值，先审计重复现状，再决定抽离顺序。

审计方法：对同名模块做行数统计，并把项目名/环境变量名归一化后比较 diff 行数（diff 行数越低越同构）。

## 审计证据

| 模块 | bot-glance | dsh-glance | dsh-tui | 归一化后 diff 行 | 判断 |
| :--- | ---: | ---: | ---: | :--- | :--- |
| `i18n/`（`locale.rs` / `message.rs` / `mod.rs`） | 999 行 | 952 行 | 955 行 | `locale.rs` 8；`message.rs` 34；`mod.rs` 109（glance vs tui） | 强候选：运行时几乎一致，只有字典内容与少量 key 组差异 |
| `auth.rs` | 951 行 | 1048 行 | 879 行 | bot-glance↔dsh-glance 175；dsh-glance↔dsh-tui 339；bot-glance↔dsh-tui 436 | 强候选：登录 URL、会话 cookie、凭据文件解析逻辑高度同构 |
| `dsh_client.rs` | 4960 行 | 53 行（仅状态类型） | 1433 行 | 差异大（bot-glance 还含 DS-Bot 桥接与事件流） | 需先做接口审计，暂不直接抽 |
| `config.rs` | 1844 行 | 468 行 | 586 行 | 配置结构与字段归属不同 | 不抽：属于各项目自己的配置模型 |
| `retry.rs` | — | 232 行 | 17 行 | 语义不同（dsh-tui 只有固定常量） | 不抽 |

## 裁决

- **共享 crate 位置**：`packages/rust/<crate-name>/`，以 path 依赖被应用引用（`{ path = "../../../../packages/rust/<name>" }`）。共享 crate 不单独发版，版本随引用它的应用 tag 发布；不得依赖任何应用 crate、GTK、WebKit 或 GStreamer。
- **共享边界**：共享 crate 只放与项目无关的机制（类型、解析、协议、运行时）；字典 JSON、配置结构、错误文案 key 等仍留在各自项目。
- **抽离顺序**（按收益/风险比）：
  1. **`dsh-i18n`**（试点首选）：`Locale`、`LocalizedMessage`、`Localizable`、`t` / `t_in` / `t_args` 等运行时；字典目录与 key 组留在各项目，通过 trait/泛型注入。
  2. **`dsh-auth`**：`LaunchUrl`、`SessionCookie`、凭据文件读取与登录交换；先对齐三个项目的错误类型与重试策略差异。
  3. **`dsh-client`**：先审计 bot-glance 的 4960 行里哪些是 DS-Bot 桥接（项目专属）、哪些是纯 DSH RPC/SSE 客户端；确认边界后再决定是否抽离。
  4. **不抽**：`config.rs`、`retry.rs`。
- **准入规则**：共享 crate 必须有单元测试；迁移一个项目后先跑该项目 `just ci`，再迁移下一个；任一项目迁移期间不得改变对外行为（只搬代码不改语义）。
- **目录与命名**：`packages/rust/dsh-i18n`、`packages/rust/dsh-auth`；crate 名 `dsh-i18n`、`dsh-auth`；不得与 `apps/` 内 crate 重名。
- **依赖方向**：`apps/*` → `packages/rust/*`；共享 crate 之间允许 `dsh-auth` 依赖 `dsh-i18n`（错误本地化），反向禁止。

## 迁移步骤（试点：`dsh-i18n`）

1. 新建 `packages/rust/dsh-i18n`（`Cargo.toml` + `src/lib.rs` + 单元测试），从 `dsh-tui`（最小项目）复制 `locale.rs`/`message.rs`/`mod.rs` 中与项目无关的部分。
2. `dsh-tui` 改为 path 依赖共享 crate，删除本地重复模块，保留 `src/i18n/locales/*.json` 与项目 key 组；跑 `just ci dsh-tui`。
3. 依次迁移 `dsh-glance`、`bot-glance`（`bot-glance-core` 的 i18n 模块），每个项目迁移后跑 `just ci <项目>`。
4. 用共享 i18n 检查（`tooling/scripts/check-i18n.mjs`）确认字典与 key 引用无回归。

## 后果

- 三个项目共享一份 i18n 运行时与认证逻辑，修 bug 只改一处；`packages/` 成为 Rust 共享层的事实来源。
- 迁移需要逐项目验证，短期增加跨项目改动；`dsh-client` 是否抽离留待接口审计后另议。
