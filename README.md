# monorepo

10 个独立项目按领域放在 apps/，每个项目保留自己的版本、发布流程、许可证和局部开发约定。根级任务、项目矩阵与 Agent 文档提供统一导航。

## 目录

    apps/
    ├── agents/   agenote · dsh-glance · pi-ui
    ├── android/  crossinbox · dakala · termux-float-modern
    ├── games/    LZSync · termania
    └── linux/    guix-center · nosd
    tooling/      项目矩阵、根级校验与任务委派
    docs/         L0 之外的架构、工程准则、工作流与裁决
    .github/      CI 与发布 workflow
    modules/      开发期 Guix 包定义

## 项目导航

| 项目 | 路径 | 技术栈 | 根级门禁 |
| --- | --- | --- | --- |
| agenote | apps/agents/agenote | Python、Emacs Lisp、TypeScript | just agenote-ci |
| dsh-glance | apps/agents/dsh-glance | Rust、GTK4、WebKitGTK | just dsh-glance-ci |
| pi-ui | apps/agents/pi-ui | TypeScript、Bun | just pi-ui-ci |
| crossinbox | apps/android/crossinbox | Kotlin、Android | just crossinbox-ci |
| dakala | apps/android/dakala | Kotlin、Compose | just dakala-ci |
| termux-float-modern | apps/android/termux-float-modern | Java、Android | just termux-float-modern-ci |
| LZSync | apps/games/LZSync | Go、MyGo、Realm | just lzsync-ci |
| termania | apps/games/termania | Rust、ratatui、cpal | just termania-ci |
| guix-center | apps/linux/guix-center | Go、MyGo、GTK4 | just guix-center-ci |
| nosd | apps/linux/nosd | QML、Rust、Python | just nosd-ci |

## 根级命令

    just --list       # 查看统一任务契约
    just projects     # 查看项目矩阵
    just check        # 文档、路径与共享元数据检查
    just <project>-ci # 运行单个项目门禁

各项目的完整命令、运行环境与发布说明位于项目目录内。跨项目规则从 [AGENTS.md](AGENTS.md) 开始，按触发条件进入 docs/ 的深层文档。

## 交付与发布

项目 tag、源码包、Guix 取源和 nosd 组件前缀等规则集中记录在 [docs/workflow.md](docs/workflow.md)。CI workflow 位于 .github/workflows/，发布 workflow 保留项目特化的打包与凭据处理。
