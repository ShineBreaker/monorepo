# monorepo

独立项目按领域放在 apps/，各自保留版本、发布流程、许可证和局部开发约定。根级任务、项目矩阵与 Agent 文档提供统一导航。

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
    just project-task lzsync gates # 通过根入口调用已登记的项目配方
    just check        # 文档、路径与共享元数据检查
    just <project>-ci # 运行单个项目门禁
    just all-ci       # 按序运行全项目门禁

`just project-task <项目> <配方> [参数…]` 通过矩阵登记的局部 Justfile 调用项目配方；其他项目的根级门禁统一使用 `just <项目>-ci`。运行环境与发布说明位于项目目录内。跨项目规则从 [AGENTS.md](AGENTS.md) 开始，按触发条件进入 docs/ 的深层文档。

## 交付与发布

项目 tag、源码包、Guix 取源和 nosd 组件前缀等规则集中记录在 [docs/workflow.md](docs/workflow.md)。CI workflow 位于 .github/workflows/，发布 workflow 保留项目特化的打包与凭据处理。
