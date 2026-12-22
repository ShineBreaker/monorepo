# Monorepo Agent 入口

本仓库把独立应用放在 apps/，共享工程入口、CI 约定与 Agent 文档。进入某个应用目录后，先读该目录的 AGENTS.md，它只描述局部边界与命令。

## L0 路由

| 需要处理的内容                        | 进入前必须阅读                                                   |
| ------------------------------------- | ---------------------------------------------------------------- |
| 任何 UI/UX 设计、实现与评审            | [docs/DESIGN.md](docs/DESIGN.md)（全仓库最高设计准则）            |
| 分支、提交、验证、CI 任务             | [docs/workflow.md](docs/workflow.md)                             |
| 架构边界、共享代码、依赖方向          | [docs/architecture.md](docs/architecture.md)                     |
| 代码质量、错误处理、测试与依赖准入    | [docs/engineering-principles.md](docs/engineering-principles.md) |
| 语言、交互、工具与禁止项              | [docs/user-preferences.md](docs/user-preferences.md)             |
| 某个应用的实现或发布                  | 应用目录内的 AGENTS.md 与 README.md                              |
| 主题令牌、注入协议、UI 规格等领域细节 | 对应项目的 `docs/<项目>/`、应用内 `spec/` 或根 `.agents/skills/` |

只在触发条件满足时读取 L1/L2 文件，不把所有应用文档预加载到上下文。

## 全局硬约束

- [docs/DESIGN.md](docs/DESIGN.md) 是全仓库所有面向用户界面的最高设计准则；项目级设计规范、现有实现与之冲突时以它为准。
- 分支使用各应用的独立版本与 tag 规则。默认禁止在本地执行 git push、发布制品或创建远端 Release；用户明确授权时允许执行。
- 项目局部 Justfile 必须实现 `build`、`run`、`test`、`ci`；`tooling/project-matrix.toml` 是项目与 CI 环境的登记 SSOT，`just check` 校验契约。统一入口为 `just build/run/test/ci <项目>`。
- 只有一个常规 CI 触发入口 `.github/workflows/monorepo-ci.yml`；项目 CI 通过矩阵与路径差异选择，新增项目无需新建 workflow。
- 所有登记的发版 tag 只进入 `.github/workflows/release.yml`；项目 profile 在总入口内执行，不再创建项目级 Release workflow。新增发布项目在 `tooling/project-matrix.toml` 登记 tag 前缀/profile，并扩展总入口中的专属构建步骤。
- 仓库使用 SHA-256 Git 对象格式。脚本不得按 40 位提交哈希解析。
- 根 .gitattributes 是唯一 LFS 规则来源。构建输入保持普通 Git 文件。
- 共享层只能被应用依赖，禁止反向依赖和循环依赖。跨应用事实只维护一份。
- 新项目默认许可证为 MITNC-1.0（MIT + NO CLAUDE License，SPDX `LicenseRef-MITNC-1.0`）。项目根 `LICENSE` 以 `tooling/templates/LICENSE-MITNC-1.0` 为模板创建并替换版权行；包元数据按 `package.json` 的 `SEE LICENSE IN LICENSE`、`Cargo.toml` 的 `license-file = "LICENSE"`、`pyproject.toml` 的 `license = "LicenseRef-MITNC-1.0"` 与 `license-files = ["LICENSE"]` 填写。带子组件的混合许可项目保留上游 MIT/GPL/CC 声明。禁止把新项目许可回退到 MIT。
- 修改前检查 git status --short。只提交本次任务文件，完成一块可独立验证的工作后做本地原子提交。
- 代码与文档冲突时以代码实际行为为准，并在交付报告中列出不一致。
- 请务必先将更改用分支合并回到main，并清理掉之后再发版

## 根级入口

统一使用 `just` 来包装所有的开发用指令，请利用 `just --list` 来查看所有可用指令。所有软件（含嵌套 monorepo 包）的发版统一走 `just release <软件> <版本|+版本增量>`，使用前先准备好 CHANGELOG 的 `[Unreleased]` 或目标版本段落。

项目局部 Just 配方经 `just project-task <project> <recipe> [args]` 委派；格式化 `fmt` 会写文件，`fmt-check` 只检查。图形界面、设备和桌面 shell 的 `run` 配方不代表可在无用户确认时启动。项目自己的 Justfile 是实现细节的唯一权威入口。

## LayerFS

- 适用范围：仅在需要修改代码时使用 LayerFS 任务分支；修正文档或单纯发版直接在 Git 工作树完成，不创建 LayerFS 分支。
- 项目：`work/monorepo`（SQLite Store `work`，`linux-host`），由 `main` 的干净克隆导入。
- 任务分支：`layerfs branch fork work/monorepo <task> main`；`main` 只经 `branch publish` 前进。流程见 [docs/workflow.md](docs/workflow.md)，细则见 [.agents/skills/develop-in-layerfs/SKILL.md](.agents/skills/develop-in-layerfs/SKILL.md)。
- 只使用 host 工作区（`workspace mount --host`）：本机无 Docker，Linux namespaces Sandbox 需要 root。
- 合并规则：`/.lww` 继承 `.gitignore`，并让 `.git/index` 走新写优先。
- Git 仓库仍是上游记录与发版来源；LayerFS 内的交付不替代 `git push`。
