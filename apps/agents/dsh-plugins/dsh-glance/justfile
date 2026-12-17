set shell := ["bash", "-cu"]

guix_environment := env_var_or_default("GUIX_ENVIRONMENT", "")
# 只在人机都有 Guix 时自动包一层 shell；普通发行版、CI 与容器里直接使用系统工具链。
guix_bin := if guix_environment == "" { if env_var_or_default("DSH_GLANCE_NO_GUIX", "0") != "1" { shell("sh", "-c", "command -v guix || true") } else { "" } } else { "" }
guix := if guix_environment == "" { if guix_bin != "" { "guix shell -m manifest.scm --" } else { "" } } else { "" }
cargo_cmd := "sh -c 'RUSTC=\"$(command -v rustc)\" RUSTDOC=\"$(command -v rustdoc)\" cargo \"$@\"' --"
debug_flags := env_var_or_default("DSH_GLANCE_DEBUG", "1")
log_level := env_var_or_default("RUST_LOG", "debug")

# 列出全部指令
default:
    @just --list

# 进入 Guix 开发环境
[group('env')]
env-shell:
    guix shell -m manifest.scm

# 查看工具链版本
[group('env')]
env-probe:
    {{guix}} sh -c 'printf "rustc "; command -v rustc; rustc -Vv'
    {{guix}} cargo --version
    {{guix}} sh -c 'printf "clippy-driver "; command -v clippy-driver; clippy-driver -Vv'
    {{guix}} sh -c 'printf "gtk4 "; pkg-config --modversion gtk4'
    {{guix}} sh -c 'printf "webkitgtk-6.0 "; pkg-config --modversion webkitgtk-6.0'
    {{guix}} sh -c 'printf "gtk4-layer-shell "; pkg-config --modversion gtk4-layer-shell-0'

# 运行 cargo check
[group('code')]
code-check:
    {{guix}} {{cargo_cmd}} check

# 清理构建产物
[group('code')]
code-clean:
    {{guix}} {{cargo_cmd}} clean

# 格式化代码
[group('code')]
code-fmt:
    {{guix}} {{cargo_cmd}} fmt --all

# 检查代码格式
[group('code')]
code-fmt-check:
    {{guix}} {{cargo_cmd}} fmt --all -- --check

# 检查领域模块不反向依赖 UI/WebKit/托盘
[group('code')]
code-arch:
    node scripts/check-module-boundaries.mjs
    node scripts/check-private-write-contract.mjs
    node scripts/check-i18n.mjs

# 运行 clippy（警告即错误）
[group('code')]
code-lint:
    {{guix}} {{cargo_cmd}} clippy --all-targets -- -D warnings

# 运行全部测试
[group('code')]
code-test:
    {{guix}} {{cargo_cmd}} test --all-targets

# 提交前检查：格式 + lint + 测试 + check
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
    {{guix}} {{cargo_cmd}} build --release

# 运行 debug 版（构建用 Guix 环境，二进制在普通环境执行，WebKit 沙箱才起得来）
[group('app')]
app-run *ARGS:
    {{guix}} {{cargo_cmd}} build
    RUST_LOG=info target/debug/dsh-glance {{ARGS}}

# 运行 release 版（同上）
[group('app')]
app-run-release *ARGS:
    {{guix}} {{cargo_cmd}} build --release
    RUST_LOG=info target/release/dsh-glance {{ARGS}}

# 运行插件契约测试与 i18n 自检
[group('test')]
test-plugin:
    node --test dsh-glance-plugin/test/*.test.mjs
    node scripts/check-i18n.mjs --self-test

# 真机测试（niri + grim + 已登录 dsh web；普通终端执行）
[group('test')]
test-live *FILTER="live_": outside-guix
    {{guix}} {{cargo_cmd}} test --no-run
    @bin="$(find target/debug/deps -maxdepth 1 -type f -name 'dsh_glance-*' -perm -u+x -printf '%T@ %p\n' | sort -rn | head -n 1 | cut -d' ' -f2-)" && exec "$bin" {{FILTER}} --ignored --nocapture --test-threads=1

# 毛玻璃视觉验收（需要 grim）
[group('test')]
test-blur:
    {{guix}} {{cargo_cmd}} test blurred_region -- --ignored --nocapture

# 调试模式运行 release（先 app-build；普通终端执行）
[group('app')]
app-debug *ARGS: outside-guix
    DSH_GLANCE_DEBUG={{debug_flags}} RUST_LOG={{log_level}} target/release/dsh-glance {{ARGS}}

# 构建 Guix 包
[group('pkg')]
pkg-build:
    guix build -f guix.scm

# 安装 Guix 包到当前 profile
[group('pkg')]
pkg-install:
    guix package -f guix.scm

# 用当前 release 二进制打 .deb（需 Ubuntu/Debian 打包工具）
[group('pkg')]
pkg-deb:
    bash packaging/build-deb.sh

# 用当前 release 二进制打 .rpm（需 rpm-build）
[group('pkg')]
pkg-rpm:
    bash packaging/build-rpm.sh

# 用当前 release 二进制打 AppImage（需 Ubuntu 26.04 运行库与 appimagetool）
[group('pkg')]
pkg-appimage:
    bash packaging/build-appimage.sh

# 校验版本号、tag 与 CHANGELOG 一致性（可传 --tag vX.Y.Z）
[group('release')]
release-check *ARGS:
    node scripts/release.mjs check {{ARGS}}

# 生成指定 tag 的 release notes
[group('release')]
release-notes TAG:
    node scripts/release.mjs notes {{TAG}}

# 同步将版本号更新为指定 SemVer
[group('release')]
release-bump VERSION:
    node scripts/release.mjs bump {{VERSION}}

# 真机与调试运行不能进 Guix 环境：WebKit 的进程沙箱在 profile 里起不来。
[private]
outside-guix:
    #!/usr/bin/env bash
    if [ -n "{{guix_environment}}" ]; then
        echo "在 Guix 环境（direnv 或 guix shell）里跑不了：WebKit 的进程沙箱在那里起不来。请到普通终端再执行一次。" >&2
        exit 1
    fi
