# bot-glance 多后端治理进度

## 架构测绘

- 当前模块依赖图、状态所有权和调用流以 [ARCHITECTURE.md](ARCHITECTURE.md) 为准；目标契约和阶段边界以 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md) 为准。
- 多后端链路：`bot-glance-backend-api` 维护 Port/schema/event 契约；DSH 与 Alma adapters 依赖 API 和 core 复用服务、彼此无依赖；core manager 只依赖 Port；GTK 组合入口静态注册 adapters 和窗口 launchers。
- 状态所有权：core 持有配置、Auth、DSH bridge/DS-Bot 客户端与 BackendManager；desktop runtime 持有事件泵和 target state；adapter 归一化协议；window launcher 处理外部深链。DSH bridge/DS-Bot service 的多调用方边界继续由 B21 跟踪。
- 当前后端特性与未解决耦合以 `SPEC.md` §9.3 和 backlog B21–B24 为单一状态来源；API-only testkit 检查 Port 行为，manager 组合由 core 侧测试负责。

## 任务池与验证

| 项目 | 状态 | 验证证据 |
| --- | --- | --- |
| Port / schema / adapter crate 迁移和删除 core 平行实现 | 已完成 | just ci bot-glance 通过 |
| 通用窗口目标、Alma 气泡后端路由 | 已完成 | just ci bot-glance 通过；含 Alma 未缓存 thread route 回归 |
| 保存未知内置 backend 配置和 schema 边界测试 | 已完成 | just ci bot-glance 通过；含保存/重载回归 |
| adapter 与 manager conformance 职责文档 | 已完成 | 文档同步 |
| 全量 CI、根级校验、发布 dry-run | 已完成 | just ci bot-glance、just check、just release bot-glance +0.0.1 --dry-run 均通过 |
| 原子提交、快进合并 main 和清理临时状态 | 已完成 | 31d9aff9、ad64559a、f1a28ad9 与 07821011 已合并到 main；项目 CI、根级校验与 release dry-run 通过，临时 worktree 已清理 |

## 最终验证批次

- `just ci bot-glance`：格式、Cargo metadata 边界、私有写入契约、i18n、Clippy、全工作区 Rust 测试、插件测试与 release check 全部通过；一项需真实桌面的测试按既有规则忽略。
- `just check`：根级 57 项 Python 测试、文档/矩阵契约、发布策略与 skills 锁校验全部通过。
- `just release bot-glance +0.0.1 --dry-run`：版本 `0.2.0 → 0.2.1` 预演通过。
