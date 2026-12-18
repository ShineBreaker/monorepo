# Monorepo 架构

适用场景是新增项目、抽离共享代码、调整目录或评估跨应用依赖。

~~~~mermaid
flowchart TD
  Apps[apps/ 应用层] --> Tooling[tooling/ 工程入口]
  Apps --> Modules[modules/ 开发期 Guix 包]
  Apps --> Docs[docs/ 共享文档索引]
  CI[.github/workflows] --> Tooling
  CI --> Apps
~~~~

apps/ 按 agents、android、games、linux 分组。应用之间默认没有运行时依赖。共享脚本与项目登记放在 tooling/，共享 Guix 定义放在 modules/，跨项目文档放在根 docs/。

## 依赖方向

- 应用可以调用根级任务与工具。
- 根级工具只能依赖标准系统工具和项目显式声明的运行时。
- 根级文档引用应用文档，应用文档不得复制根级规范。
- 应用内部的 internal/、src/、packages/ 等边界由各自 AGENTS.md 定义，根级重构不跨越这些边界。

## 共享组件裁决

当前没有发现可在不同语言栈之间安全复用的业务组件。现有高质量实现留在其领域内，由根任务统一编排。跨项目共享的事实采用以下 SSOT。

| 事实 | 唯一来源 |
| --- | --- |
| 项目路径、技术栈、根级门禁 | tooling/project-matrix.toml |
| 根级任务契约与委派 | justfile、tooling/monorepo-task.sh |
| 文档链接和矩阵路径校验 | tooling/check-docs.py |
| UI 令牌 | apps/linux/nosd/spec/tokens.toml |
| agenote 注入协议 | apps/agents/agenote/spec/ |

## 命名与新增项目

新增应用必须登记到项目矩阵，提供局部 AGENTS.md、README.md 与至少一个可重复的验证入口。共享层新增内容必须同时说明调用方、依赖方向和迁移后的旧入口。
