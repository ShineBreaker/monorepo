# `dsh-tui` 发布与版本策略

本文档定义 `dsh-tui` 的版本、发布校验与集成约定。产品行为以 [`SPEC.md`](SPEC.md) 为准。

## 版本规则

`dsh-tui` 遵循 [Semantic Versioning 2.0.0](https://semver.org/)：

- `MAJOR`：不兼容的用户可见行为、CLI、配置或协议变更。
- `MINOR`：向后兼容的新功能。
- `PATCH`：向后兼容的缺陷修复。
- 预发布使用 SemVer 预发布后缀（如 `0.1.0-rc.1`）；不接受 build metadata（`+...`）。

约定：

- Git tag 为 `dsh-tui-v` + SemVer 版本（如 `dsh-tui-v0.1.0`、`dsh-tui-v0.2.0-rc.1`），使用 annotated tag（`git tag -a`）。
- 版本唯一事实源为 [`Cargo.toml`](../../apps/agents/dsh-tui/Cargo.toml) 的 `[package].version`；以下文件必须保持同一版本：
  - `Cargo.toml`
  - `Cargo.lock` 中的 `dsh-tui` 包条目
- Guix 包定义 [`modules/monorepo/packages/dsh-tui.scm`](../../modules/monorepo/packages/dsh-tui.scm) 直接读取 `Cargo.toml` 的版本，不保存副本。
- Tag 一旦推送不可变：不要删除、移动或强推已发布的 tag；需要修正时发布新的补丁或预发布版本。
- `0.1.0` 是从 `dsh-glance` 拆分独立后的初始版本。

## Changelog

[`CHANGELOG.md`](../../apps/agents/dsh-tui/CHANGELOG.md) 使用 [Keep a Changelog](https://keepachangelog.com/) 格式：

- 顶部保留 `## [Unreleased]`。
- 打 tag 前把条目移入 `## [X.Y.Z] - YYYY-MM-DD`，并保留空的 `## [Unreleased]`。
- 正式版（`X.Y.Z`）必须带日期；预发布可省略日期。
- 使用标准小节：`Added`、`Changed`、`Deprecated`、`Removed`、`Fixed`、`Security`。
- Release 正文由 `node ../../../tooling/scripts/release.mjs notes vX.Y.Z` 从对应版本小节原样提取（脚本接受 `v` 前缀，不包含项目名前缀）。

## 发布流程

1. 从干净的 `main` 分支开始，确保对应 CI 通过。
2. 更新 `CHANGELOG.md`（写清 `[Unreleased]` 或目标版本条目）。
3. 同步版本并校验：

   ```sh
   just release-bump X.Y.Z
   just release-check
   just release-check --tag vX.Y.Z
   ```

4. 运行完整本地门禁：

   ```sh
   just ci
   ```

5. 以 Conventional Commit 提交发布准备（如 `chore(release): prepare dsh-tui vX.Y.Z`），按仓库流程合并到 `main`；**默认不推送**，只有用户明确授权时才 push。
6. 打 annotated tag 并（在获得授权后）推送：

   ```sh
   git tag -a dsh-tui-vX.Y.Z -m "dsh-tui vX.Y.Z"
   git push origin main dsh-tui-vX.Y.Z
   ```

7. 将 tag 对应的小节内容（`just release-notes vX.Y.Z`）作为 Release 正文。

## monorepo 集成契约

- 项目登记（由 monorepo 集成分支维护）：`tooling/project-matrix.toml` 中 `name = "dsh-tui"`、`path = "apps/agents/dsh-tui"`、`kind = "rust"`、`ci_profile = "rust"`（仅 Rust 工具链，不安装 GTK/WebKit/GStreamer）、`release_profile = "dsh-tui"`、`release_prefixes = ["dsh-tui-v"]`。
- 统一 CI 入口使用该 profile 运行 `just ci dsh-tui`；Release 入口按 `dsh-tui-v*` tag 路由并构建源码归档。本应用不提供 `.deb`、`.rpm` 或 AppImage 桌面包。
- 构建验证：`cargo tree | grep -iE 'gtk|webkit|gstreamer|wayland'` 必须无输出；release 二进制为 `target/release/dsh-tui`。
- `modules/monorepo/packages/dsh-tui.scm` 使用纯 `cargo-build-system`，仅声明 crates 输入，不引入任何图形、Wayland 或 GStreamer 依赖。
