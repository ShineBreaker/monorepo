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

- 根级任务与 CI 可以委派给应用内任务；应用**源码**不得依赖根级 tooling/（构建/检查脚本可以调用 `tooling/scripts/` 的共享工具）。
- 根级工具只依赖标准系统工具和项目显式声明的运行时。
- 根级文档引用应用文档，应用文档不得复制根级规范。
- 应用内部的 internal/、src/、packages/ 等边界由各自 AGENTS.md 定义，根级重构不跨越这些边界。

## 共享工具层（不要造轮子）

构建工具、检查脚本与发布辅助必须共享，禁止每个项目各造一份：

- **先查后造**：新增构建/检查/发布逻辑前，先查共享层有没有能用的实现；有就做多项目适配（配置驱动），不要把脚本复制到项目里再改。
- **抽离阈值**：同一机制被 ≥2 个项目复制、且差异只在配置 → 必须抽到共享层；只服务单个项目或含领域逻辑（打包格式、主题生成、第三方库构建）→ 留在项目内。
- **软件内组件**：跨应用可复用的 Rust 组件抽成共享 crate（`packages/rust/`），Go/mygo UI 组件抽成共享包（`packages/go/mygokit`）；共享层只能被应用依赖，禁止反向依赖与循环依赖。
- **验证**：共享工具必须有测试；修改共享工具必须跑所有受影响项目的门禁（至少 `just check` 与受影响项目 `just ci`）。
- **新增项目**：登记矩阵 → 选 `ci_profile` → 复用共享 just 片段与共享脚本（不得复制现有项目再改）→ 在矩阵 `docs` 字段登记文档根 → 写文档入口。

| 共享层目录 | 内容 |
| :--- | :--- |
| `tooling/` | 项目矩阵、发布编排、跨语言脚本与单测 |
| `tooling/just/` | 共享 just 片段（`rust-guix.just`：Guix 环境包装与通用 Rust 配方） |
| `tooling/scripts/` | 共享 Node 脚本（`release.mjs` 版本同步与 release notes、`workspace.mjs` Cargo workspace 查询） |
| `apps/android/` | Android 共享 Gradle 根：单一 wrapper、版本目录、settings 与共享 gradle.properties |
| `packages/` | 共享库：`packages/rust/` 放共享 Rust crate（`dsh-i18n`），`packages/go/` 放共享 Go 组件库（`mygokit`：主题/调色板/token/动效/组件/图标） |
| `.agents/skills/` | 跨项目共享 Agent 技能 |
| `modules/` | 开发期 Guix 包定义 |

## 共享组件裁决

跨语言栈之间没有可直接复用的业务组件；共享的是上表的工具层与同语言栈的共享 crate。现有高质量实现留在其领域内，由根任务统一编排。跨项目共享的事实采用以下 SSOT。

| 事实                                                 | 唯一来源                                                   |
| ---------------------------------------------------- | ---------------------------------------------------------- |
| 项目/嵌套包名、路径、类别、局部 Justfile、文档根、发布前缀与 CI 环境 profile | tooling/project-matrix.toml                                |
| 根级任务契约与局部配方透传                           | justfile、tooling/monorepo-task.sh                         |
| 矩阵解析、嵌套包路由与发布目标解析                   | tooling/monorepo_registry.py                               |
| 统一发版流程（版本累加、版本声明同步、CHANGELOG、tag/push） | tooling/release.py                                          |
| 版本号同步与 release notes                           | tooling/scripts/release.mjs（项目配置：`scripts/release.json`） |
| 变更路径到项目矩阵的映射                             | tooling/changed-projects.py                                |
| 常规 CI 触发、环境档案和矩阵编排                     | .github/workflows/monorepo-ci.yml                          |
| 发版触发、tag 路由与项目 profile                     | .github/workflows/release.yml、tooling/project-matrix.toml |
| GitHub Release 创建、更新与资产上传策略              | .github/scripts/publish-release.sh                         |
| 文档路径、图片、标题锚点、docs 根与矩阵校验          | tooling/check-docs.py                                      |
| 文档站的项目分组                                     | tooling/project-matrix.toml 的 `docs` 字段（`site/src/utils/matrix.ts` 读取） |
| workflow YAML、哈希格式与项目工作目录校验            | .github/scripts/check-workflows.rb                         |
| 跨项目 UI/UX 设计准则                               | docs/DESIGN.md（全仓库最高设计准则；项目级设计规范只做领域落地） |
| 项目内语义源                                         | 各项目自己的 AGENTS.md、spec/ 与 ADR（不得违背 docs/DESIGN.md） |

候选组件的审计证据、保留基准与不合并理由见 [初始统一审计](decisions/0001-monorepo-unification.md)；CI 与 Release 的单入口裁决见 [ADR 0002](decisions/0002-unified-ci-release.md)；共享 Rust 组件的审计与抽离设计见 [ADR 0003](decisions/0003-shared-rust-components.md)。

## 项目任务契约

所有项目的 Justfile 都提供 `build`、`run`、`test`、`ci` 四个入口；根 `justfile` 将它们映射为 `just build <项目>`、`just run <项目>`、`just test <项目>`、`just ci <项目>`。`tooling/monorepo-task.sh` 只负责按矩阵定位并委派，不保存项目命令分支。`just check` 会解析每个 Justfile 并拒绝缺少必选入口的项目。嵌套 monorepo 的包登记在项目条目的 `packages` 列表里：带独立 Justfile 的包（当前 `nosdshell`）能用根任务按包名调用；没有独立 Justfile 的包明确报错并指回父项目任务。

所有带 `release_prefixes` 的软件（顶层项目与嵌套包）都可以用根 `just release <软件> <版本|+版本增量>` 发版。`tooling/release.py` 以矩阵中的发布前缀和包路径为注册表，统一同步版本声明、落 CHANGELOG、校验项目发布脚本、提交并打 tag，默认推送 `main` 与 tag。

共同配方名称采用相同语义：`build` 构建开发/默认产物，`run` 启动程序或项目定义的可操作入口，`test` 运行项目测试，`ci` 对应本地完整 CI 门禁，`lint` 运行静态检查，`fmt` 写入格式化结果（参数形式由项目定义，如 nosd 要求显式文件列表），`fmt-check` 只读检查，`check` 运行快速静态/契约检查。工具链不支持某配方时不造空操作，具体领域任务使用项目专有名称并通过 `just project-task` 调用。

Android 运行入口要求连接设备或模拟器；CrossInbox 通过分享 intent 启动，因为它没有 Launcher Activity。nosd 的运行入口会替换当前桌面 shell，不能当作普通无副作用命令使用。

## 命名与新增项目

常规 CI 与 Release 各只有一个触发 workflow；新增应用若使用已有 `ci_profile`，只需登记项目矩阵并提供标准 Justfile，不新增 CI workflow。Release 新项目需在矩阵登记 tag/profile 并在总 Release workflow 增加项目构建适配，不创建项目级 Release workflow。新技术栈只在各总 workflow 增加一次 profile 适配。新增共享层内容必须说明调用方、依赖方向和迁移后的旧入口。

新项目默认许可证为 MITNC-1.0（MIT + NO CLAUDE License，SPDX `LicenseRef-MITNC-1.0`）。项目根 `LICENSE` 从 `tooling/templates/LICENSE-MITNC-1.0` 复制并替换 `Copyright (c) 2026 <COPYRIGHT HOLDER>` 版权行；包元数据按 `package.json` 的 `SEE LICENSE IN LICENSE`、`Cargo.toml` 的 `license-file = "LICENSE"`、`pyproject.toml` 的 `license = "LicenseRef-MITNC-1.0"` 与 `license-files = ["LICENSE"]` 填写。`just check` 会拒绝项目根仍使用 MIT License 的项目；混合许可项目需在子组件目录保留自己的许可证文件并在项目文档说明。
