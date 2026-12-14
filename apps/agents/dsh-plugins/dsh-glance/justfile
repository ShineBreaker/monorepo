set shell := ["bash", "-cu"]

guix_environment := env_var_or_default("GUIX_ENVIRONMENT", "")
guix := if guix_environment == "" { "guix shell -m manifest.scm --" } else { "" }
cargo_cmd := "sh -c 'RUSTC=\"$(command -v rustc)\" RUSTDOC=\"$(command -v rustdoc)\" cargo \"$@\"' --"
debug_flags := env_var_or_default("DSH_GLANCE_DEBUG", "1")
log_level := env_var_or_default("RUST_LOG", "debug")

default:
    @just --list

shell:
    guix shell -m manifest.scm

probe:
    {{guix}} sh -c 'printf "rustc "; command -v rustc; rustc -Vv'
    {{guix}} cargo --version
    {{guix}} sh -c 'printf "clippy-driver "; command -v clippy-driver; clippy-driver -Vv'
    {{guix}} sh -c 'printf "gtk4 "; pkg-config --modversion gtk4'
    {{guix}} sh -c 'printf "webkitgtk-6.0 "; pkg-config --modversion webkitgtk-6.0'
    {{guix}} sh -c 'printf "gtk4-layer-shell "; guix show gtk4-layer-shell | sed -n "s/^version: //p" | head -n 1'

check:
    {{guix}} {{cargo_cmd}} check

clean:
    {{guix}} {{cargo_cmd}} clean

fmt:
    {{guix}} {{cargo_cmd}} fmt --all

fmt-check:
    {{guix}} {{cargo_cmd}} fmt --all -- --check

clippy:
    {{guix}} {{cargo_cmd}} clippy --all-targets -- -D warnings

test:
    {{guix}} {{cargo_cmd}} test --all-targets

build:
    {{guix}} {{cargo_cmd}} build --release

run *ARGS:
    RUST_LOG=info {{guix}} {{cargo_cmd}} run -- {{ARGS}}

run-release *ARGS:
    RUST_LOG=info {{guix}} {{cargo_cmd}} run --release -- {{ARGS}}

verify:
    just fmt-check
    just clippy
    just test
    just check

# M4 视觉验收：在真实 Wayland 合成器上截图，比较毛玻璃窗格与对照窗格的高频能量（需要 PATH 上有 grim）。
blur-visual:
    {{guix}} {{cargo_cmd}} test blurred_region -- --ignored --nocapture

# 真机运行要在 Guix 环境（direnv / guix shell）之外：WebKit 的进程沙箱在 profile 里起不来。
[private]
outside-guix:
    #!/usr/bin/env bash
    if [ -n "{{guix_environment}}" ]; then
        echo "在 Guix 环境（direnv 或 guix shell）里跑不了：WebKit 的进程沙箱在那里起不来。请到普通终端再执行一次。" >&2
        exit 1
    fi

# 调试模式启动常驻进程（先 `just build`）：调试日志、页面 console 与主窗口心跳；要在已登录的页面里执行脚本用 DSH_GLANCE_DEBUG=1,eval
debug *ARGS: outside-guix
    DSH_GLANCE_DEBUG={{debug_flags}} RUST_LOG={{log_level}} target/release/dsh-glance {{ARGS}}

# 编译走 guix shell，测试二进制在当前（Guix 之外的）环境里运行。
# M5 真机验收（手动）：需要 niri、grim 与可登录的 dsh web，启动行放在 DSH_GLANCE_TEST_LAUNCH_URL_FILE 指向的 0600 文件里
live *FILTER="live_": outside-guix
    {{guix}} {{cargo_cmd}} test --no-run
    @bin="$(find target/debug/deps -maxdepth 1 -type f -name 'dsh_glance-*' -perm -u+x -printf '%T@ %p\n' | sort -rn | head -n 1 | cut -d' ' -f2-)" && exec "$bin" {{FILTER}} --ignored --nocapture --test-threads=1

guix-build:
    guix build -f guix.scm

guix-install:
    guix package -f guix.scm
