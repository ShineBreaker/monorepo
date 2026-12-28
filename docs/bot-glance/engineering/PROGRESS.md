# bot-glance 多后端治理进度

## 架构测绘

- 当前模块依赖图、状态所有权和调用流以 [ARCHITECTURE.md](ARCHITECTURE.md) 为准；目标契约和阶段边界以 [BOT_GLANCE_ARCHITECTURE.md](BOT_GLANCE_ARCHITECTURE.md) 为准。
- 多后端链路：`bot-glance-backend-api` 维护 Port/schema/event 契约；DSH 与 Alma adapters 依赖 API 和 core 复用服务、彼此无依赖；core manager 只依赖 Port；GTK 组合入口静态注册 adapters 和窗口 launchers。
- 状态所有权：core 管理 Port、共享文件与脱敏；DSH adapter 管理认证、连接桥、DS-Bot 和会话；桌面组合层持有运行时与窗口路由。
- 当前接入矩阵见 [架构地图](ARCHITECTURE.md)，治理验收见 [任务池](BACKLOG.md) B21–B24；API-only testkit 检查 Port 行为，manager 组合由 core 侧测试负责。

## 任务池与验证

| 项目 | 状态 | 验证证据 |
| --- | --- | --- |
| Port / schema / adapter crate 迁移和删除 core 平行实现 | 已完成 | just ci bot-glance 通过 |
| 通用窗口目标、Alma 气泡后端路由 | 已完成 | just ci bot-glance 通过；含 Alma 未缓存 thread route 回归 |
| 保存未知内置 backend 配置和 schema 边界测试 | 已完成 | just ci bot-glance 通过；含保存/重载回归 |
| B21 协议与认证归属、Rust 私有写入去重 | 已完成 | 协议/权限回归、共享脱敏与路径测试、`just check bot-glance` |
| 应用配置与管理器分离、后端参数隔离 | 已完成 | `adapter_values_keep_private_fields_separate_from_activation`、`auto_selection_skips_disabled_recent_and_default_targets` |
| DSH 停桥释放订阅与底层连接 | 已完成 | `aborting_bridge_disconnects_an_idle_subscription`：静默 mock 连接超时从 1/1 降到 0/1 |
| 注册表驱动订阅、热重载与工作区隔离 | 已完成 | `file_reload_reconciles_registered_streams_and_preserves_valid_state_on_error`、`workspace_prompts_only_use_the_owning_bridge`、共享契约与 `just ci bot-glance` |
| 窗口语义与组合根收敛 | 已完成 | `recent_targets_never_open_an_unrelated_window`、`missing_and_disabled_launchers_never_open_a_different_backend`、缓存键碰撞及深链编码回归 |
| 全量 CI、根级校验、发布 dry-run | 已完成 | just ci bot-glance、just check、just release bot-glance +0.0.1 --dry-run 均通过 |

## 最终验证批次

- `just build bot-glance`：Release 构建成功；`readelf -d` 确认桌面程序链接 GTK4、Layer Shell 与 GStreamer，无 WebKit 直接依赖。
- `just ci bot-glance`：格式、Cargo metadata 边界、私有写入契约、i18n、Clippy、工作区 539 项 Rust 测试、7 项插件测试与 release check 全部通过；11 项桌面测试和 1 项真实 DSH 测试按既有规则忽略。
- 边界负向验证：在内存中向 manager、运行时、窗口路由各注入一个测试属性之后的生产内置分支，3/3 均被拒绝。
- `just workflow-check`：工作流 YAML、SHA-256 环境与项目目录校验通过。
- `just check`：根级 57 项 Python 测试、文档/矩阵契约、发布策略与 skills 锁校验全部通过。
- `just release bot-glance +0.0.1 --dry-run`：版本 `0.2.0 → 0.2.1` 预演通过。
