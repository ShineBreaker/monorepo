# monorepo

独立项目按领域放在 apps/，各自保留版本、发布流程、许可证和局部开发约定。根级任务、项目矩阵与 Agent 文档提供统一导航。monorepo 新项目默认采用 MITNC-1.0（MIT + NO CLAUDE License）；模板在 `tooling/templates/LICENSE-MITNC-1.0`，`just check` 会拦截项目根仍使用 MIT License 的项目。

## 目录

- `apps/agents/`、`apps/android/`、`apps/games/`、`apps/linux/` — 按领域分组的独立应用
- `tooling/` — 项目矩阵、根级校验与任务委派
- `docs/` — 架构、工程准则、工作流与裁决
- `.agents/skills/` — 跨项目共享的 Agent 技能
- `.github/` — CI、发布 workflow 与复用 Action
- `modules/` — 开发期 Guix 包定义

使用 `just projects` 查看项目路径、类别与局部 Justfile；`tooling/project-matrix.toml` 是机器可读登记表。

## 根级命令

    just --list       # 查看统一任务契约
    just projects     # 查看项目矩阵
    just build lzsync # 编译指定项目
    just run lzsync   # 启动指定项目
    just test lzsync  # 运行指定项目测试
    just ci lzsync    # 运行指定项目完整门禁
    just project-task lzsync gates # 调用项目专有配方
    just check        # 文档、路径与共享元数据检查
    just workflow-check # workflow 结构校验，需要 ruby
    just all-ci       # 按序运行全项目门禁

所有登记项目均实现 `build`、`run`、`test`、`ci` 四个必选配方；`lint`、`fmt`、`fmt-check`、`check` 等按项目工具链提供。`fmt` 执行写入式格式化，`fmt-check` 只检查。项目 Justfile 承载真实工具命令，根入口只按矩阵路由，不复制实现。Android 运行入口要求连接设备或模拟器；CrossInbox 通过分享 intent 启动；nosd 的运行配方会替换当前桌面 shell。

`just project-task <项目> <配方> [参数…]` 用于访问项目专有配方。`just ci <项目>` 是唯一的根级项目门禁入口。`.github/workflows/monorepo-ci.yml` 根据变更路径和项目矩阵生成并行任务；已有 CI 环境档案内的新项目只需登记矩阵与局部 Justfile，不需新增 workflow。跨项目规则从 [AGENTS.md](AGENTS.md) 开始，按触发条件进入 docs/ 的深层文档。

## 交付与发布

项目 tag、源码包、Guix 取源和 nosd 组件前缀等规则集中记录在 [docs/workflow.md](docs/workflow.md)。所有登记的项目发版只由 `.github/workflows/release.yml` 触发和编排，路由信息来自项目矩阵；平台构建、包格式、密钥与注册表差异作为总 workflow 内的项目 profile 执行，Release 元数据与资产操作共用 `.github/scripts/publish-release.sh`。新增 Release 项目登记 tag/profile，并扩展总入口中的构建适配逻辑，不创建第二个发版 workflow。
