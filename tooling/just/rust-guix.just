# 共享的 Rust + Guix 开发环境与通用配方。
# 使用方式：项目 justfile 顶部 `import "../../../tooling/just/rust-guix.just"`。
# 导入方必须定义：
#   no_guix_env — 强制系统工具链的环境变量名（如 BOT_GLANCE_NO_GUIX）
#   pkg         — Guix 包表达式，如 "(@@ (monorepo packages dsh-tui) dsh-tui)"

guix_environment := env_var_or_default("GUIX_ENVIRONMENT", "")
# 只在人机都有 Guix 时自动包一层 shell；普通发行版、CI 与容器里直接使用系统工具链。
guix_bin := if guix_environment == "" { if env_var_or_default(no_guix_env, "0") != "1" { shell("command -v guix || true") } else { "" } } else { "" }
guix := if guix_environment == "" { if guix_bin != "" { "guix shell -m manifest.scm --" } else { "" } } else { "" }
cargo_cmd := "sh -c 'RUSTC=\"$(command -v rustc)\" RUSTDOC=\"$(command -v rustdoc)\" cargo \"$@\"' --"
# 开发期 Guix 包定义在仓库根的 modules/（monorepo channel）；guix 的 -L 必须是绝对路径
repo_root := shell("git rev-parse --show-toplevel")
modules := repo_root + "/modules"

# 列出全部指令
default:
    @just --list

# 根级跨项目任务契约。
setup:
    just env-shell

build:
    just app-build

run *ARGS:
    just app-run {{ ARGS }}

fmt:
    just code-fmt

fmt-check:
    just code-fmt-check

lint:
    just code-lint

# 进入 Guix 开发环境
[group('env')]
env-shell:
    guix shell -m manifest.scm

# 查看基础工具链版本（项目可另加 env-probe 调它再补项目特有依赖）
[group('env')]
env-probe-base:
    {{ guix }} sh -c 'printf "rustc "; command -v rustc; rustc -Vv'
    {{ guix }} cargo --version
    {{ guix }} sh -c 'printf "clippy-driver "; command -v clippy-driver; clippy-driver -Vv'

# 运行 cargo check
[group('code')]
code-check:
    {{ guix }} {{ cargo_cmd }} check --locked

# 清理构建产物
[group('code')]
code-clean:
    {{ guix }} {{ cargo_cmd }} clean

# 格式化代码
[group('code')]
code-fmt:
    {{ guix }} {{ cargo_cmd }} fmt --all

# 检查代码格式
[group('code')]
code-fmt-check:
    {{ guix }} {{ cargo_cmd }} fmt --all -- --check

# 运行 clippy（警告即错误）
[group('code')]
code-lint:
    {{ guix }} {{ cargo_cmd }} clippy --all-targets --locked -- -D warnings

# 运行全部测试
[group('code')]
code-test:
    {{ guix }} {{ cargo_cmd }} test --locked --all-targets

# 提交前检查：格式 + 项目守卫 + lint + 测试 + check
[group('code')]
code-verify:
    just code-fmt-check
    just code-arch
    just code-lint
    just code-test
    just code-check

# 编译 release 二进制
[group('app')]
app-build:
    {{ guix }} {{ cargo_cmd }} build --release --locked

# 构建 Guix 包（取当前检出）
[group('pkg')]
pkg-build:
    guix build -L "{{ modules }}" -e "{{ pkg }}"

# 安装 Guix 包到当前 profile
[group('pkg')]
pkg-install:
    guix package -L "{{ modules }}" -e "{{ pkg }}"

# 校验版本号、tag 与 CHANGELOG 一致性（可传 --tag vX.Y.Z）
[group('release')]
release-check *ARGS:
    node {{ repo_root }}/tooling/scripts/release.mjs check {{ ARGS }}

# 生成指定 tag 的 release notes
[group('release')]
release-notes TAG:
    node {{ repo_root }}/tooling/scripts/release.mjs notes {{ TAG }}

# 同步将版本号更新为指定 SemVer
[group('release')]
release-bump VERSION:
    node {{ repo_root }}/tooling/scripts/release.mjs bump {{ VERSION }}

# 真机与调试运行不能进 Guix 环境（WebKit 进程沙箱在 profile 里起不来）。
[private]
outside-guix:
    #!/usr/bin/env bash
    if [ -n "{{ guix_environment }}" ]; then
        echo "在 Guix 环境（direnv 或 guix shell）里跑不了：WebKit 的进程沙箱在那里起不来。请到普通终端再执行一次。" >&2
        exit 1
    fi
