# term-mania — Agent 入口

term-mania 是 Linux-first 的终端 osu!mania 固定轨道铺面游玩器（Rust + ratatui + cpal），判定窗口与 ACC 规则对齐 osu! 官方。项目详细文档在仓库根 [`docs/termania/`](../../../docs/termania/index.md)。

界面与交互设计遵循仓库 [全局设计准则](../../../docs/DESIGN.md)；与全局准则冲突时以全局准则为准。

## 必读顺序

1. [`docs/termania/ARCHITECTURE.md`](../../../docs/termania/ARCHITECTURE.md) — 模块边界与分层规则（改代码前先看）
2. [`docs/termania/SPEC.md`](../../../docs/termania/SPEC.md) — 判定语义、渲染约束、输入约束、配置参考
3. [`docs/termania/DEVELOPMENT.md`](../../../docs/termania/DEVELOPMENT.md) — 构建环境、测试与诊断、日志
4. [`docs/termania/TRAPS.md`](../../../docs/termania/TRAPS.md) — 已知陷阱与约定

## 硬约束

- 所有构建/测试/运行命令必须经 `just` 包装（`just build` / `just test` / `just gate`；`just gate` = build + clippy -D warnings + test，提交前必跑）。
- 判定逻辑只属 `crates/judge/mod.rs`；`offset.rs` 的 `Offset` 持有 offset 语义并在 Judge 内部闭合。
- 渲染/颜色 bug 先查 `crates/render/backend.rs` 字节流；渲染/遍历逻辑改动后必须用 tmux 看实际画面（单测通过 ≠ 实机正确）。
- 修改判定/渲染/滚动/backend 语义后，同步更新 `docs/termania/` 对应文档并跑 `just gate`；新增事实须先核对源码再写入。
- 文档只写当前事实；详细设计、迁移与事故记录放 `docs/termania/`。
