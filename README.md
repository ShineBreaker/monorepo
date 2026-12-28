# monorepo

独立项目按领域放在 apps/，各自保留版本、发布流程、许可证和局部开发约定。根级任务、项目矩阵与 Agent 文档提供统一导航。monorepo 新项目默认采用 MITNC-1.0（MIT + NO CLAUDE License）；模板在 `tooling/templates/LICENSE-MITNC-1.0`，`just check` 会拦截项目根仍使用 MIT License 的项目。

## 目录

- `apps/agents/`、`apps/android/`、`apps/games/`、`apps/linux/` — 按领域分组的独立应用
- `docs/` — 唯一的文档目录：仓库级规范、裁决与全部项目内容文档（按项目名分目录）
- `site/` — 文档站点，内容源就是 `docs/`
- `tooling/` — 项目矩阵、根级校验与任务委派；`tooling/just/` 共享 just 片段，`tooling/scripts/` 共享 Node 脚本（版本同步等）
- `.agents/skills/` — 跨项目共享的 Agent 技能
- `.github/` — CI、发布 workflow 与复用 Action
- `modules/` — 开发期 Guix 包定义

使用 `just projects` 查看项目、嵌套包路径、类别与局部 Justfile；`tooling/project-matrix.toml` 是机器可读登记表。

## 文档

所有内容文档集中在 `docs/`，按项目归档；各项目的 `AGENTS.md` 只保留入口与指针。包元数据（`README.md`、`CHANGELOG.md`、`SECURITY.md`、`LICENSE`）留在应用目录，因为 PyPI / npm / Guix / RPM 与发版流程直接读取它们。

- 全仓库最高设计准则：`docs/DESIGN.md`（所有面向用户界面的设计、实现与评审以此为准）
- 仓库级：`docs/architecture.md`、`docs/workflow.md`、`docs/engineering-principles.md`、`docs/user-preferences.md`、`docs/decisions/`
- 项目级：`docs/<项目名>/`，例如 `docs/lzsync/design.md`、`docs/nosd/shell/DESIGN.md`、`docs/guix-center/SPEC.md`
- 文档站：`just docs-dev` 本地预览，`just docs-build` 生成静态站点；`just docs-check` 校验链接与矩阵

`.github/workflows/docs-pages.yml` 把 `site/` 的构建产物发布到 GitHub Pages，是本仓库唯一的 Pages 站点。

## 根级命令

    just --list       # 查看统一任务契约
    just projects     # 查看项目矩阵
    just build lzsync # 编译指定项目
    just run lzsync   # 启动指定项目
    just run nosdshell # 运行嵌套 monorepo 包（使用其局部 Justfile）
    just test lzsync  # 运行指定项目测试
    just ci lzsync    # 运行指定项目完整门禁
    just project-task lzsync gates # 调用项目专有配方
    just release lzsync +0.0.1 # 发版：当前版本按段累加；不写加号则设为该版本
    just release lzsync 1.8.0  # 发版：直接设为 1.8.0
    just check        # 文档、路径与共享元数据检查
    just workflow-check # workflow 结构校验，需要 ruby
    just all-ci       # 按序运行全项目门禁

所有登记项目均实现 `build`、`run`、`test`、`ci` 四个必选配方；`lint`、`fmt`、`fmt-check`、`check` 等按项目工具链提供。嵌套 monorepo（`agenote`、`nosd`）的包登记在各自项目的 `packages` 列表中；带独立 Justfile 的嵌套包（当前为 `nosdshell`）可直接使用根任务，例如 `just run nosdshell`。`fmt` 执行写入式格式化，`fmt-check` 只检查。项目 Justfile 承载真实工具命令，根入口只按矩阵路由，不复制实现。Android 运行入口要求连接设备或模拟器；CrossInbox 通过分享 intent 启动；nosd 的运行配方会替换当前桌面 shell。

`just project-task <项目> <配方> [参数…]` 用于访问项目专有配方。`just ci <项目>` 是唯一的根级项目门禁入口。`.github/workflows/monorepo-ci.yml` 根据变更路径和项目矩阵生成并行任务；已有 CI 环境档案内的新项目只需登记矩阵与局部 Justfile，不需新增 workflow。跨项目规则从 [AGENTS.md](AGENTS.md) 开始，按触发条件进入 docs/ 的深层文档。

## 交付与发布

项目 tag、源码包、Guix 取源和 nosd 组件前缀等规则集中记录在 [docs/workflow.md](docs/workflow.md)。所有登记软件（含 `agenote`、`nosd` 嵌套 monorepo 的包）统一通过根命令 `just release <软件> <版本|+版本增量>` 发布：它会同步版本声明、落 CHANGELOG 版本段落、提交 `chore(release):`、打附注 tag 并推送 `main` 与 tag；`--no-push` 只做本地提交和 tag。发版前必须在 CHANGELOG 中准备好 `[Unreleased]` 或目标版本段落，否则命令直接报错。所有登记的项目发版只由 `.github/workflows/release.yml` 触发和编排，路由信息来自项目矩阵；平台构建、包格式、密钥与注册表差异作为总 workflow 内的项目 profile 执行，Release 元数据与资产操作共用 `.github/scripts/publish-release.sh`。新增 Release 项目登记 tag/profile，并扩展总入口中的构建适配逻辑，不创建第二个发版 workflow。
