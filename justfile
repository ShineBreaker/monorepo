set shell := ["bash", "-eu", "-c"]

# 统一入口。项目细节由 tooling/monorepo-task.sh 委派到项目自己的任务。
default:
    @just --list

# 列出项目路径、类别与局部 Justfile。
projects:
    @tooling/monorepo-task.sh list

# 通过项目矩阵中登记的 Justfile 执行局部配方。
project-task project recipe *ARGS:
    @tooling/monorepo-task.sh {{ project }} just {{ recipe }} {{ ARGS }}

# 在任一项目执行统一任务。`run` 可能启动图形界面或占用设备。
dev project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just dev {{ ARGS }}

# 编译指定项目的默认开发产物。
build project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just build {{ ARGS }}

# 启动指定项目；Android、桌面 shell 等需要本机运行环境。
run project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just run {{ ARGS }}

# 运行指定项目测试。
test project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just test {{ ARGS }}

# 运行指定项目静态检查（仅项目提供该配方时可用）。
lint project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just lint {{ ARGS }}

# 对指定项目执行写入式格式化。
fmt project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just fmt {{ ARGS }}

# 只读检查指定项目格式。
fmt-check project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just fmt-check {{ ARGS }}

# 运行指定项目完整 CI 门禁。
ci project *ARGS:
    @tooling/monorepo-task.sh {{ project }} just ci {{ ARGS }}

# 发布指定软件/嵌套包：版本支持 x.x.x 或 +x.x.x（在当前版本上累加），默认提交、打 tag 并推送。
# 先准备好 CHANGELOG（[Unreleased] 或目标版本段落）；--no-push 只做本地发布。
release software version *ARGS:
    @PYTHONDONTWRITEBYTECODE=1 python3 tooling/release.py "{{ software }}" "{{ version }}" {{ ARGS }}

# 校验文档链接、矩阵路径与全项目 Just 任务契约。
docs-check:
    PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tooling -p 'test_*.py'
    PYTHONDONTWRITEBYTECODE=1 python3 tooling/check-docs.py

# 启动文档站开发服务器（:4321），实时读取 docs/。
docs-dev:
    @tooling/monorepo-task.sh site just dev

# 构建文档站到 site/dist（含 Pagefind 搜索索引）。
docs-build:
    @tooling/monorepo-task.sh site just build

# 预览已构建的文档站。
docs-preview:
    @tooling/monorepo-task.sh site just preview

# 验证共享 GitHub Release 操作策略，不调用真实 GitHub CLI。
release-check:
    bash .github/scripts/test-publish-release.sh

# 校验 workflow YAML、哈希格式与项目工作目录；需要 PATH 上有 ruby。
workflow-check:
    ruby .github/scripts/check-workflows.rb
    bash .github/scripts/test-check-workflows.sh

# 管理仓库级 agent skills：check / list / update [skill...] [--dry-run] / install [skill...] / pin <skill> <ref> [--dry-run]。
skills *ARGS:
    @PYTHONDONTWRITEBYTECODE=1 python3 tooling/skills.py {{ ARGS }}

# 运行快速根级门禁；传项目名时执行该项目的标准 check 任务。
check project="":
    if [ -z "{{ project }}" ]; then just docs-check && just release-check && just skills check; else tooling/monorepo-task.sh {{ project }} just check; fi

# 运行根门禁，再检查所有项目并汇总失败项。
all-ci:
    just docs-check
    just release-check
    just skills check
    tooling/monorepo-task.sh all-ci
