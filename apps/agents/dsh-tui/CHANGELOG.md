# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Versioning and release rules are documented in [docs/dsh-tui/RELEASE.md](../../../docs/dsh-tui/RELEASE.md).

## [Unreleased]

## [0.1.0] - 2026-12-27

### Added

- 从 `dsh-glance` 拆分为独立顶层项目 `dsh-tui`（初版版本号 `0.1.0`），二进制直接以 `dsh-tui [DIR]` 进入终端界面，保留 DSH Workspace 与 DS-Bot Bot 双模式、全部 TUI 交互、OSC 7501 与退出码契约。
- 独立命名空间：配置目录 `${XDG_CONFIG_HOME:-~/.config}/dsh-tui`；环境变量 `DSH_TUI_LANG`、`DSH_TUI_THEME`、`DSH_TUI_PROGRAM_STATUS`；OSC 7501 上报 `app=dsh-tui`。
- 凭据只读加载：优先 `~/.config/dsh-tui/{launch-url,session}`，缺失时只读探测 `~/.config/bot-glance/{launch-url,session}`，登录交换得到的 cookie 从不写回磁盘。
- 零 GTK/WebKit/GStreamer/Wayland 依赖；轻量 Rust `manifest.scm`、独立 `justfile`、`scripts/release.mjs` 与 `scripts/check-i18n.mjs` i18n 守卫。

### Changed

- 配置裁剪为只读 TUI 子集：仅保留 `[dsh]`、`[pet]` 中的 DS-Bot 字段与 `[ui].language`，删除主窗口、徽章、桌宠与主题图形字段。
- DSH 客户端裁剪掉桌面桥、工作状态观察流与 fallback 专用代码，仅保留 `connect_for_tui`、原生 mux、RPC、健康检查与相关单测。
- ASCII 首页 Logo 与页脚更新为 `dsh-tui` 与当前版本；帮助/用法文案统一改用 `dsh-tui`。
- monorepo 根级注册：`tooling/project-matrix.toml` 登记 `ci_profile = "rust"`（不安装 GTK/WebKit/GStreamer）、`release_profile = "dsh-tui"` 与 `release_prefixes = ["dsh-tui-v"]`；`monorepo-ci.yml` 的 `rust` profile 走轻量 `ubuntu-latest`；`release.yml` 新增 `dsh-tui-{preflight,verify,release-build,publish}`，发布源码包 `dsh-tui-<version>.tar.gz` + `SHA256SUMS` + release notes（不构建 `.deb`/`.rpm`/AppImage）；`site/src/consts.ts` 与根文档入口接入。
- `tooling/release.py` 同步 `dsh-tui` 的 `Cargo.toml` 与 `Cargo.lock`（2 个文件），并在发布校验阶段调用 `node scripts/release.mjs check --tag v{version}`。
