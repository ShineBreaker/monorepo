# Monorepo 架构

适用场景是新增项目、抽离共享代码、调整目录或评估跨应用依赖。

~~~~mermaid
flowchart TD
  CI[.github/workflows] --> RootTasks[justfile 与 tooling/]
  RootTasks --> ProjectTasks[apps/ 项目任务]
  GuixDefs[modules/ Guix 包定义] --> AppSources[apps/ 项目源码]
  RootDocs[AGENTS.md 与 docs/] -. 路由与说明 .-> ProjectDocs[apps/ 项目文档]
~~~~

apps/ 按 agents、android、games、linux 分组，应用之间默认没有运行时依赖。CI 调用根级任务，根级任务按项目矩阵委派到项目自己的 justfile 或构建命令；应用代码不依赖 tooling/。Guix 包定义从 apps/ 取源码，根级文档只路由到项目文档，不构成代码依赖。

## 依赖方向

- 根级任务与 CI 可以委派给应用内任务；应用代码不得导入根级 tooling/。
- 根级工具只依赖标准系统工具和项目显式声明的运行时。
- 根级文档引用应用文档，应用文档不得复制根级规范。
- 应用内部的 internal/、src/、packages/ 等边界由各自 AGENTS.md 定义，根级重构不跨越这些边界。

## 共享组件裁决

当前没有发现可在不同语言栈之间安全复用的业务组件。现有高质量实现留在其领域内，由根任务统一编排。跨项目共享的事实采用以下 SSOT。

| 事实 | 唯一来源 |
| --- | --- |
| 项目名、路径、类别、局部 Justfile 与根级门禁 | tooling/project-matrix.toml |
| 根级任务契约、局部配方透传与 CI 委派 | justfile、tooling/monorepo-task.sh |
| 文档路径、图片、标题锚点和矩阵校验 | tooling/check-docs.py |
| 项目内语义源 | 各项目自己的 AGENTS.md、spec/ 与 ADR |

候选组件的审计证据、保留基准与不合并理由见 [统一决策记录](decisions/0001-monorepo-unification.md)。

## 命名与新增项目

新增应用必须登记到项目矩阵，提供局部 AGENTS.md、README.md 与至少一个可重复的验证入口。共享层新增内容必须同时说明调用方、依赖方向和迁移后的旧入口。
