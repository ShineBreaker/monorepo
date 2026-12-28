# `dsh-glance` 发布

- 版本事实源：`apps/agents/dsh-glance/Cargo.toml` 的 `[package].version`；插件 `package.json` 与 `Cargo.lock` 需同步。
- 版本号遵循 SemVer；tag 前缀 `dsh-glance-v`（例如 `dsh-glance-v2.0.0`）。
- 通常使用根级 `just release dsh-glance <version>`，由 `tooling/release.py` 更新版本、CHANGELOG、打 tag 并推送。
- 本地校验：`just release-check` / `node ../../../tooling/scripts/release.mjs check [--tag vX.Y.Z]`。
