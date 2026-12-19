# ADR 0001：统一入口而非统一运行时

适用于新增根级共享层、合并同功能实现、调整 CI 复用边界或改变跨项目依赖方向。

## 状态

目录职责、共享边界与组件审计仍有效；CI / Release 入口裁决由 [ADR 0002](0002-unified-ci-release.md) 更新。

## 背景

仓库包含 Python、Rust、Go、TypeScript、Kotlin、Java、QML 等独立项目。它们的构建工具、系统依赖和发布产物不同，直接抽成一个语言级 workspace 会引入跨项目耦合。

## 裁决

- 采用 apps/、tooling/、docs/、.github/、modules/ 的目录职责，不建立跨语言共享运行时。
- 根 justfile 提供统一项目门禁与局部配方透传；`tooling/project-matrix.toml` 登记已有项目 Justfile，底层命令仍由项目自己的 justfile 或构建工具执行。
- 项目矩阵集中记录路径、技术栈和门禁入口。CI 与本地任务复用同一委派脚本。
- 早期裁决未合并发布 workflow；ADR 0002 后续统一 tag 路由与 Release 元数据入口，仍按项目 profile 保留签名、源码包和平台制品差异。
- 文档采用根 L0、项目 L1、领域 L2 三层。根文件只保留路由和不可违背的硬约束。

## 取舍理由

该结构消除入口和文档漂移，同时保留各项目已有的边界处理、生成器和发布语义。跨语言组件没有共同类型系统和稳定 ABI，抽离它们会增加适配层而不产生可验证收益。

## 影响

新增项目需要更新项目矩阵、根任务契约、局部入口文档和对应 CI 路径过滤。共享规则只在根 docs/ 维护，应用文档通过链接引用。

## 全量审计与组件裁决

仓库包含 Python、Rust、TypeScript、Kotlin/Java、Go 与 QML 项目。按语言和产品职责核对 CLI、配置、日志、UI、文件处理、任务运行器、发布脚本与 Agent 技能后，没有可安全合并的跨项目业务实现；项目内代码均留在原目录，没有丢弃旧功能或边界修复。

| 重叠领域                 | 唯一基准 / 共享边界                                                                       | 保留差异的理由                                                                                           |
| ------------------------ | ----------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| 项目登记与本地 / CI 入口 | `tooling/project-matrix.toml`、根 `justfile` 与 `tooling/monorepo-task.sh`                | 根层统一项目门禁、局部配方透传与委派；应用内 justfile 和构建命令仍是项目命令实现。                       |
| just 安装 Action         | `.github/actions/setup-just/action.yml`                                                   | Ubuntu 上统一安装任务运行器；语言版本与系统库由 `.github/workflows/monorepo-ci.yml` 的 CI profile 准备。 |
| 项目源码归档             | `.github/scripts/source-archive.sh` 供 lzsync、guix-center、agenote 共用                  | dsh-glance 与 nosd 的既有 tarball 布局不同，保留各自打包实现，避免改变消费路径。                         |
| Go 原生 UI               | 外部 `github.com/egoist/mygo` 模块                                                        | LZSync 与 Guix Center 已依赖同一上游框架；领域 UI、状态和命令契约不同，不抽取仓内公共业务包。            |
| Android 存储与 UI        | 不设统一实现                                                                              | CrossInbox 的 MediaStore 分享收件、Dakala 的使用统计与 Room、Termux Float 的既有系统集成并非同一功能。   |
| CLI、日志与配置          | 不设跨项目基准                                                                            | 语言类型、配置格式、错误契约及用户数据语义不同，抽象会增加适配层且不能迁移为无损替换。                   |
| Agent 技能               | `.agents/skills/` 管理仓库开发技能；Agenote `packages/agenote-skills/` 管理可发布产品技能 | 消费者、发布方式和生命周期不同，合并会把内部工作流带入产品包或反向污染。                                 |

根层把统一 `just build/run/test/ci <项目>` 门禁、局部 Just 配方透传与 `just` 安装方式收敛为一个入口。项目 Justfile 执行完整本地门禁；中央 CI workflow 按变更路径选择项目并准备 profile 环境。系统依赖、签名、制品格式和发布渠道仍是 profile 差异；复杂项目保留多个 job，以避免共享触发入口隐藏特有门禁。
