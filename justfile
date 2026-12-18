set shell := ["bash", "-eu", "-c"]

# 统一入口。项目细节由 tooling/monorepo-task.sh 委派到项目自己的任务。
default:
    @just --list

projects:
    @tooling/monorepo-task.sh list

docs-check:
    python3 tooling/check-docs.py

check:
    just docs-check

agenote-ci:
    tooling/monorepo-task.sh agenote ci

dsh-glance-ci:
    tooling/monorepo-task.sh dsh-glance ci

pi-ui-ci:
    tooling/monorepo-task.sh pi-ui ci

crossinbox-ci:
    tooling/monorepo-task.sh crossinbox ci

dakala-ci:
    tooling/monorepo-task.sh dakala ci

termux-float-modern-ci:
    tooling/monorepo-task.sh termux-float-modern ci

lzsync-ci:
    tooling/monorepo-task.sh lzsync ci

termania-ci:
    tooling/monorepo-task.sh termania ci

guix-center-ci:
    tooling/monorepo-task.sh guix-center ci

nosd-ci:
    tooling/monorepo-task.sh nosd ci

all-ci:
    just docs-check
    just agenote-ci
    just dsh-glance-ci
    just pi-ui-ci
    just crossinbox-ci
    just dakala-ci
    just termux-float-modern-ci
    just lzsync-ci
    just termania-ci
    just guix-center-ci
    just nosd-ci
