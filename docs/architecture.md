# Monorepo 架构

适用场景是新增项目、抽离共享代码、调整目录或评估跨应用依赖。

```mermaid
flowchart TD
  CI[monorepo-ci.yml] --> Registry[project-matrix.toml]
  Registry --> RootTasks[justfile 与 tooling/]
  RootTasks --> ProjectTasks[apps/ 项目任务]
  Release[release.yml] --> ReleaseProfiles[项目 profile jobs]
  ReleaseProfiles --> PublishPolicy[publish-release.sh]
  ReleaseProfiles --> ProjectBuilds[项目构建与平台制品]
  GuixDefs[modules/ Guix 包定义] --> AppSources[apps/ 项目源码]
  RootDocs[AGENTS.md 与 docs/] -. 路由与说明 .-> ProjectDocs[apps/ 项目文档]
```

apps/ 按 agents、android、games、linux 分组，应用之间默认没有运行时依赖。CI 调用根级任务，根级任务按项目矩阵委派到项目自己的 justfile 或构建命令；应用代码不依赖 tooling/。Guix 包定义从 apps/ 取源码，根级文档只路由到项目文档，不构成代码依赖。

## 依赖方向

- 根级任务与 CI 可以委派给应用内任务；应用代码不得导入根级 tooling/。
- 根级工具只依赖标准系统工具和项目显式声明的运行时。
- 根级文档引用应用文档，应用文档不得复制根级规范。
- 应用内部的 internal/、src/、packages/ 等边界由各自 AGENTS.md 定义，根级重构不跨越这些边界。

## 共享组件裁决

当前没有发现可在不同语言栈之间安全复用的业务组件。现有高质量实现留在其领域内，由根任务统一编排。跨项目共享的事实采用以下 SSOT。

| 事实                                                 | 唯一来源                                                   |
| ---------------------------------------------------- | ---------------------------------------------------------- |
| 项目/嵌套包名、路径、类别、局部 Justfile、发布前缀与 CI 环境 profile | tooling/project-matrix.toml                                |
| 根级任务契约与局部配方透传                           | justfile、tooling/monorepo-task.sh                         |
| 矩阵解析、嵌套包路由与发布目标解析                   | tooling/monorepo_registry.py                               |
| 统一发版流程（版本累加、版本声明同步、CHANGELOG、tag/push） | tooling/release.py                                          |
| 变更路径到项目矩阵的映射                             | tooling/changed-projects.py                                |
| 常规 CI 触发、环境档案和矩阵编排                     | .github/workflows/monorepo-ci.yml                          |
| 发版触发、tag 路由与项目 profile                     | .github/workflows/release.yml、tooling/project-matrix.toml |
| GitHub Release 创建、更新与资产上传策略              | .github/scripts/publish-release.sh                         |
| 文档路径、图片、标题锚点和矩阵校验                   | tooling/check-docs.py                                      |
| workflow YAML、哈希格式与项目工作目录校验            | .github/scripts/check-workflows.rb                         |
| 跨项目 UI/UX 设计准则                               | docs/DESIGN.md（全仓库最高设计准则；项目级设计规范只做领域落地） |
| 项目内语义源                                         | 各项目自己的 AGENTS.md、spec/ 与 ADR（不得违背 docs/DESIGN.md） |

候选组件的审计证据、保留基准与不合并理由见 [初始统一审计](decisions/0001-monorepo-unification.md)；CI 与 Release 的单入口裁决见 [ADR 0002](decisions/0002-unified-ci-release.md)。

## 项目任务契约

所有项目的 Justfile 都提供 `build`、`run`、`test`、`ci` 四个入口；根 `justfile` 将它们映射为 `just build <项目>`、`just run <项目>`、`just test <项目>`、`just ci <项目>`。`tooling/monorepo-task.sh` 只负责按矩阵定位并委派，不保存项目命令分支。`just check` 会解析每个 Justfile 并拒绝缺少必选入口的项目。嵌套 monorepo 的包登记在项目条目的 `packages` 列表里：带独立 Justfile 的包（当前 `nosdshell`）能用根任务按包名调用；没有独立 Justfile 的包明确报错并指回父项目任务。

所有带 `release_prefixes` 的软件（顶层项目与嵌套包）都可以用根 `just release <软件> <版本|+版本增量>` 发版。`tooling/release.py` 以矩阵中的发布前缀和包路径为注册表，统一同步版本声明、落 CHANGELOG、校验项目发布脚本、提交并打 tag，默认推送 `main` 与 tag。

共同配方名称采用相同语义：`build` 构建开发/默认产物，`run` 启动程序或项目定义的可操作入口，`test` 运行项目测试，`ci` 对应本地完整 CI 门禁，`lint` 运行静态检查，`fmt` 写入格式化结果（参数形式由项目定义，如 nosd 要求显式文件列表），`fmt-check` 只读检查，`check` 运行快速静态/契约检查。工具链不支持某配方时不造空操作，具体领域任务使用项目专有名称并通过 `just project-task` 调用。

Android 运行入口要求连接设备或模拟器；CrossInbox 通过分享 intent 启动，因为它没有 Launcher Activity。nosd 的运行入口会替换当前桌面 shell，不能当作普通无副作用命令使用。

## 命名与新增项目

常规 CI 与 Release 各只有一个触发 workflow；新增应用若使用已有 `ci_profile`，只需登记项目矩阵并提供标准 Justfile，不新增 CI workflow。Release 新项目需在矩阵登记 tag/profile 并在总 Release workflow 增加项目构建适配，不创建项目级 Release workflow。新技术栈只在各总 workflow 增加一次 profile 适配。新增共享层内容必须说明调用方、依赖方向和迁移后的旧入口。

新项目默认许可证为 MITNC-1.0（MIT + NO CLAUDE License，SPDX `LicenseRef-MITNC-1.0`）。项目根 `LICENSE` 从 `tooling/templates/LICENSE-MITNC-1.0` 复制并替换 `Copyright (c) 2026 <COPYRIGHT HOLDER>` 版权行；包元数据按 `package.json` 的 `SEE LICENSE IN LICENSE`、`Cargo.toml` 的 `license-file = "LICENSE"`、`pyproject.toml` 的 `license = "LicenseRef-MITNC-1.0"` 与 `license-files = ["LICENSE"]` 填写。`just check` 会拒绝项目根仍使用 MIT License 的项目；混合许可项目需在子组件目录保留自己的许可证文件并在项目文档说明。
