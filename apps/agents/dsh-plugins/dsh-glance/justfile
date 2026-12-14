set shell := ["bash", "-cu"]

guix_environment := env_var_or_default("GUIX_ENVIRONMENT", "")
guix := if guix_environment == "" { "guix shell -m manifest.scm --" } else { "" }
cargo_cmd := "sh -c 'RUSTC=\"$(command -v rustc)\" RUSTDOC=\"$(command -v rustdoc)\" cargo \"$@\"' --"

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

guix-build:
    guix build -f guix.scm

guix-install:
    guix package -f guix.scm
