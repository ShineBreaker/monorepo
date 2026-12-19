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

# 校验文档链接、矩阵路径并运行根级测试。
docs-check:
    PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tooling -p 'test_check_docs.py'
    python3 tooling/check-docs.py

# 运行快速根级门禁；传项目名时执行该项目的标准 check 任务。
check project="":
    if [ -z "{{ project }}" ]; then just docs-check; else tooling/monorepo-task.sh {{ project }} just check; fi

# Agenote 完整工作流门禁；各 job 对应下方的独立子任务。
agenote-ci:
    just agenote-cli-ci
    just agenote-spec-ci
    just agenote-adapters-ci
    just agenote-elisp-ci
    just agenote-injectors-ci
    just agenote-packages-ci

# Agenote CLI 测试。
agenote-cli-ci:
    tooling/monorepo-task.sh agenote cli-ci

# Agenote 规格生成与契约检查。
agenote-spec-ci:
    tooling/monorepo-task.sh agenote spec-ci

# Agenote 插件语法检查。
agenote-adapters-ci:
    tooling/monorepo-task.sh agenote adapters-ci

# Agenote Elisp 字节编译。
agenote-elisp-ci:
    tooling/monorepo-task.sh agenote elisp-ci

# Agenote 注入器行为测试。
agenote-injectors-ci:
    tooling/monorepo-task.sh agenote injectors-ci

# Agenote 组件发布产物构建检查。
agenote-packages-ci:
    tooling/monorepo-task.sh agenote packages-ci

# dsh-glance 根级项目门禁。
dsh-glance-ci:
    tooling/monorepo-task.sh dsh-glance ci

# pi-ui 根级项目门禁。
pi-ui-ci:
    tooling/monorepo-task.sh pi-ui ci

# CrossInbox 根级项目门禁。
crossinbox-ci:
    tooling/monorepo-task.sh crossinbox ci

# Dakala 根级项目门禁。
dakala-ci:
    tooling/monorepo-task.sh dakala ci

# Termux Float Modern 根级项目门禁。
termux-float-modern-ci:
    tooling/monorepo-task.sh termux-float-modern ci

# LZSync 根级项目门禁。
lzsync-ci:
    tooling/monorepo-task.sh lzsync ci

# termania 根级项目门禁。
termania-ci:
    tooling/monorepo-task.sh termania ci

# Guix Center 根级项目门禁。
guix-center-ci:
    tooling/monorepo-task.sh guix-center ci

# nosd 完整工作流门禁；各 job 对应下方的独立子任务。
nosd-ci:
    tooling/monorepo-task.sh nosd ci

# nosd QML 与令牌检查。
nosd-qml-ci:
    tooling/monorepo-task.sh nosd qml-ci

# nosd Shell、Python、设置与翻译检查。
nosd-scripts-ci:
    tooling/monorepo-task.sh nosd scripts-ci

# nosd 仓库工具与发版脚本检查。
nosd-tools-ci:
    tooling/monorepo-task.sh nosd tools-ci

# nosd 生成式 legacy 文档漂移检查。
nosd-docs-sync-ci:
    tooling/monorepo-task.sh nosd docs-sync-ci

# 依序运行文档门禁与全部十个项目门禁。
all-ci:
    just docs-check
    tooling/monorepo-task.sh all-ci
