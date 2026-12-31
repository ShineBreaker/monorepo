# TOOLS：Safe Rust 内核与 Qt 桥接

QML 不擅长的工作（重计算、图像处理、系统状态采集、主题渲染与模板生成）统一收进 `apps/linux/nosd/packages/nosdshell/rust/` 工作区和 `bridge/` 插件。旧 `tools/nosd-blur`、`tools/nosd-helpers`、`tools/nosd-theme` 三个独立 crate 已全部下线，功能分别并入 `nosd-daemon` 的成像域、helper 子命令与 `theme` 子命令；仓库里不再有 `packages/nosdshell/tools/` 目录。

## 架构

- `rust/crates/nosd-protocol`：零依赖的协议库，实现长度前缀（`[u32_le payload_len][cbor_bytes]`）的 RFC 8949 CBOR 子集（definite length、最短整数编码、最大帧 16 MiB、最大嵌套深度 64）。QML 桥与 daemon 共用这套帧和消息类型，不依赖外部 CBOR crate。
- `rust/crates/nosd-daemon`：统一的 Safe Rust 守护进程与 CLI，承载 UDS 传输、Topic 订阅引用计数、状态扇出、RPC 路由、`nosdctl` 客户端、同步子命令以及 13 个原生域：`bluetooth`、`calendar`、`clipboard`、`compositor`、`fonts`、`hardware`、`imaging`、`network`、`notifications`、`search`、`spectrum`、`sysstat`、`weather`；配置存储 `config`（settings 原子写入、inotify 热重载、Rust 设置迁移与 i18n）作为基础设施挂在 UDS 绑定之后。
- `bridge/`：极薄 Qt6 C++20 QML 桥接插件 `Nosd.Core 1.0`（`qmldir`、`nosd_core.qmltypes`、`nosd_core_plugin`）。只负责 UDS 连接、CBOR 解码、`NosdTopicState` 订阅、`NosdListModel` 增量列表与 `NosdCore.call()` 转发，零业务规则；QML 通过 `NosdCore.topic("...")`、`NosdCore.listModel(...)`、`NosdCore.call(...)` 直连 daemon。
- Rust 全线 `#![forbid(unsafe_code)]`，不使用不安全代码；`Cargo.lock` 提交在 `rust/Cargo.lock`。

## `nosd-daemon` 入口

- `nosd-daemon daemon [--socket PATH] [--debug-rpc]`：UDS 守护进程。默认 socket 在 `$XDG_RUNTIME_DIR/nosdshell/daemon.sock`（`--socket` 优先，其次 `NOSD_DAEMON_SOCKET`）。`shell.qml` 在正常情况下自动拉起它（`--debug-rpc` 或 `NOSD_DAEMON_DEBUG_RPC=1` 启用 `debug.*` 集成测试 RPC），外部已占用 socket 时直接连接现有 daemon。
- `nosd-daemon ctl [--socket PATH] [--trace] <command>`，或经 `nosdctl`（同一二进制的 argv0 调用名；Guix 包在 `bin/nosdctl` 建软链）：诊断 CLI，命令为 `ping`、`status`、`topics`、`call <method> [json_args]`、`sub <topic>... [--count N]`。`--trace` 把每条协议消息以单行 JSON 打到 stderr。
- 同步 CLI 子命令（由 QML 经 `NosdHelpers` 或测试脚本直接调用）：
  - `theme ...`：原 `nosd-theme` 的进程内移植，复用 `imaging::theme_engine` 渲染调色板与模板（`nosd-daemon theme --help`）。
  - `portal <run|get|set|toggle|hooks|scheduler>`：原 `nosd-helpers portal`，深色/浅色模式的对外权威面。
  - `vinput click|rclick|mclick|jclick|scroll|hold ...`：通过 `zwlr_virtual_pointer_v1` 注入指针事件。
  - `wl-probe`：连接当前 Wayland 合成器并输出一行 JSON（`{"compositor_blur": ..., "globals": [...]}`）。
  - `apply`、`gtk-refresh`、`kde-apply` / `kde-apply-scheme`、`vscode-themes`：主题落地与客户端钩子。
  - `eds`（`check|calendars|events`）、`eds-check`、`eds-calendars`、`eds-events`、`khal-events`：日历后端查询。
- helper 子命令找不到时，QML 侧省略对应功能并输出一次 `Logger.w`（如 `NosdHelpers.qml`、`DarkModeService`）；`nosd-daemon` 与 `Nosd.Core` 是硬必需内核，缺失时 shell 无法连接，不再有旧 CLI/Qt 回退路径。各子命令的行为与降级写进 `DESIGN.md` §4。

## 构建

- `just daemon`：release 构建 `nosd-daemon`（`cargo build --release --manifest-path rust/Cargo.toml -p nosd-daemon`，优先使用 Guix profile 的 rustc），产物在 `rust/target/release/nosd-daemon`；`nosd-daemon ctl ...` 与 `nosdctl` 等价。
- `just bridge`：CMake 构建 `bridge/build` 下的 `Nosd.Core` QML 插件（`libnosd_core_plugin.so` + `qmldir` + `nosd_core.qmltypes`）；本机没有 cmake 时经 Guix shell 的 `cmake-minimal` + `ninja` + `qtbase` + `qtdeclarative` 构建。
- `just tools`：依赖 `daemon` 与 `bridge`，一次构建两者。

## 依赖

- crate 版本精确锁定（`=x.y.z`），不追浮动版本；`Cargo.lock` 必须提交。
- `modules/monorepo/packages/nosd/rust-crates.scm` 是 Guix 离线构建 `nosd-daemon` 的全部 crate 来源。lockfile 里有而它没有的 crate，构建时会报 `no matching package named ...`。每次改依赖都要同步它：
  1. 运行 `guix import crate --lockfile=apps/linux/nosd/packages/nosdshell/rust/Cargo.lock <名字>`。
  2. 把生成的定义并进 `modules/monorepo/packages/nosd/rust-crates.scm`，与已有定义去重。
  3. 确认 `nosd-daemon-cargo-inputs` 覆盖 lockfile 的每一项。
- 只补一个 crate 时也可以手写定义，哈希用 `guix hash $CARGO_HOME/registry/cache/*/<名字>-<版本>.crate` 从本地缓存算出（本机 `CARGO_HOME=~/.local/share/cargo`）。

## 验证

```sh
cargo test --offline --locked --workspace --manifest-path rust/Cargo.toml
cargo clippy --workspace --all-targets --manifest-path rust/Cargo.toml -- -D warnings
cmake -S bridge -B bridge/build -DBUILD_TESTING=ON
cmake --build bridge/build
ctest --test-dir bridge/build --output-on-failure
```

改了 vendor 清单，再用 Guix 构建确认清单完整：

```sh
guix build -L modules nosd-daemon nosd-qml-bridge nosdshell
```

`verify.sh` 与 `bench.sh` 优先使用本 checkout 的 `rust/target/{release,debug}/nosd-daemon` 与 `bridge/build/qml/Nosd/Core` 插件；`just tools` 会一次构建守护进程与 QML 桥。
