# termania

**term-mania** 是一个 Linux-first 的终端 osu!mania 固定轨道铺面游玩器（Rust + ratatui + cpal）。核心目标：高帧率、低延迟、无撕裂；判定窗口与 ACC 规则对齐 osu! 官方；autoplay 可稳定取得理论满分（100% ACC / 全 MAX）。

- 单 crate 二进制，入口 `crates/main.rs`（bin 名 `term-mania`），edition 2021，MITNC-1.0。
- 技术栈：`ratatui 0.30`（渲染）、自研 `BufferedBackend`（`render/backend.rs`）、`crossterm 0.29`（终端控制）、`cpal 0.18` + `symphonia 0.6`（音频解码/播放；重采样用 `rubato 5`）、`clap 4`（CLI）、`tracing`（日志）。
- 子命令：`play` / `autoplay` / `menu` / `replay` / `clock-test` / `calibrate`。
- evdev 后端为 feature-gated（`--features evdev`）。
- release profile：`lto=true`、`codegen-units=1`、`strip=true`。

## 文档索引

- [ARCHITECTURE.md](ARCHITECTURE.md) — 模块边界、分层规则与关键文件速查
- [SPEC.md](SPEC.md) — 判定语义、渲染约束、输入约束与配置参考
- [DEVELOPMENT.md](DEVELOPMENT.md) — 构建环境、测试与诊断、日志
- [TRAPS.md](TRAPS.md) — 已知陷阱与约定
- 项目根 `AGENTS.md` — Agent 入口
