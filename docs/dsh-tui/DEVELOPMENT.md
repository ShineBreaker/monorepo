# `dsh-tui` 开发与验证指南

`dsh-tui` 可以使用 [GNU Guix](https://guix.gnu.org/)（[`manifest.scm`](../../apps/agents/dsh-tui/manifest.scm)，开发期包定义在 [`modules/monorepo/packages/dsh-tui.scm`](../../modules/monorepo/packages/dsh-tui.scm)）或系统 Rust 工具链构建。[`just`](https://github.com/casey/just)（[`justfile`](../../apps/agents/dsh-tui/justfile)）是统一任务入口并自动探测是否用 Guix 包裹命令。发版规则见 [`RELEASE.md`](RELEASE.md)；完整契约见 [`SPEC.md`](SPEC.md)。

## 架构概览

```mermaid
flowchart TD
  Main[src/main.rs] --> Tui[src/tui 终端界面]
  Main --> Config[src/config.rs 只读配置]
  Main --> I18n[src/i18n 多语言]
  Tui --> Bridge[src/tui/bridge.rs DS-Bot 桥]
  Tui --> NativeBridge[src/tui/native_bridge.rs DSH 桥]
  Tui --> Error[src/tui/error.rs 错误分类与脱敏]
  Bridge --> DsBot[src/ds_bot.rs DS-Bot HTTP/SSE 客户端]
  NativeBridge --> DshClient[src/dsh_client.rs DSH RPC/mux 客户端]
  DshClient --> Auth[src/auth.rs 只读凭据]
  DshClient --> I18n
  Config --> Auth
  Config --> Retry[src/retry.rs]
```

- `src/auth.rs`：`~/.config/dsh-tui` 配置目录、仅当前用户可读的 `launch-url`/`session` 解析与 `redact_text`；只读，不写盘。`credential_dirs()` 返回 `dsh-tui` 与只读回退 `bot-glance` 两个目录。
- `src/config.rs`：只读 `config.toml` 子集（`[dsh]`、`[pet]` 的 DS-Bot 字段、`[ui].language`）与 `read_language_setting`；缺失文件不创建、不写默认值。
- `src/dsh_client.rs`：`connect_for_tui`（只读凭据 + 登录交换不落盘 + `session/list` 健康检查）、unary RPC、`events_result`、`run_native_mux`（`$events` / `workspace/follow` / `session/follow`）与 mux 帧读写。
- `src/ds_bot.rs`：DS-Bot 端点发现（`resolve_binding`/`candidate_homes`）、健康/bot/历史分页、SSE 解码、运行事件解析、流式发送/订阅/取消/续流/应答与错误模型。
- `src/retry.rs`：`[dsh].retry_*` 校验用的固定重试参数（5 次、5 秒步长）。
- `src/i18n/`：编译期内嵌 `zh-CN`/`en` 的 `core.json` 与 `tui.json`，提供 `t`/`t_args`/`t_in`/`Localizable`/`LocalizedMessage` 与 `DSH_TUI_LANG` 优先的 locale 解析。
- `src/tui/`：`mod.rs` 入口参数/事件循环/外部编辑器/信号，`app.rs` 状态机，`render.rs` ratatui 绘制与渲染缓存，`bridge.rs`/`native_bridge.rs` 后台桥，`native.rs` 工作区状态机，`input.rs` CJK 感知编辑，`theme.rs` 语义色板与 `DSH_TUI_THEME`，`osc7501.rs`/`status.rs` 程序状态协议，`terminal.rs` 终端恢复与信号退出码，`error.rs` 错误本地化与脱敏，`clipboard.rs`/`files.rs`/`fuzzy.rs`/`commands.rs`/`config.rs`/`markdown.rs` 辅助模块。

## 本机 `dsh web` 服务

本机 `dsh web`（端口 3080）是 Guix Shepherd 用户服务 `dsh-web`：用 `herd restart dsh-web` 重启（不要用 `kill`/`pkill`），`herd status dsh-web` 查看状态，日志在 `~/.local/state/dsh/web.log`。离线测试不需要它。

## 环境与常用命令

```sh
direnv allow             # 或 just env-shell，加载轻量 manifest.scm
just env-probe           # 查看 rustc / cargo / clippy-driver 版本

just code-verify         # fmt-check + i18n 守卫 + clippy + 测试 + check
just code-arch           # node scripts/check-i18n.mjs
just code-lint           # clippy --all-targets --locked -- -D warnings
just code-test           # cargo test --locked --all-targets
just code-fmt            # 写入 rustfmt 结果
just app-build           # release 二进制 target/release/dsh-tui
just app-run [ARGS...]   # 构建 debug 并运行
just pkg-build           # 通过 modules/monorepo/packages/dsh-tui.scm 构建 Guix 包
just pkg-install         # 安装到当前 Guix profile
just release-check       # 校验 Cargo.toml / Cargo.lock / CHANGELOG.md
just release-bump X.Y.Z  # 同步 Cargo.toml 与 Cargo.lock 版本
just release-notes vX.Y.Z # 输出 CHANGELOG 中该版本对应的 release notes
```

没有 `guix` 命令时 `just` 直接使用系统工具链；在 Guix 机器上可设 `DSH_TUI_NO_GUIX=1` 强制走系统工具链。`manifest.scm` 只包含 `rust`、`rust:cargo`、`rust:tools`、`just`、`git`、`gcc-toolchain`，不得加入 GTK/WebKit/GStreamer/Wayland 包。

`scripts/check-i18n.mjs` 还支持自测：

```sh
node scripts/check-i18n.mjs --self-test
```

## 质量门禁

- **Clippy（[`Cargo.toml`](../../apps/agents/dsh-tui/Cargo.toml)）**：拒绝 `undocumented_unsafe_blocks`、`missing_safety_doc`、`allow_attributes_without_reason`、`dbg_macro`、`await_holding_lock`、`fn_params_excessive_bools`（`todo` 为警告）；[`clippy.toml`](../../apps/agents/dsh-tui/clippy.toml) 允许测试内 `unwrap`/`expect`/`println`。
- **i18n 守卫（[`scripts/check-i18n.mjs`](../../apps/agents/dsh-tui/scripts/check-i18n.mjs)）**：校验 `zh-CN`/`en` 的 `core.json` 与 `tui.json` 键集合、占位符集合、key 前缀与无重复 key；扫描 Rust 源码所有 `i18n::t*`/`LocalizedMessage::new` 字面量 key，要求存在且字典无未用 key；阻止 `mod tests` 之外未登记的硬编码中文文案（可选 `scripts/i18n-allowlist.json` 按文件与字面量精确放行）。
- **零 GUI 依赖**：`cargo tree | grep -iE 'gtk|webkit|gstreamer|wayland'` 必须无输出；新增依赖前先确认不会引入 GUI 系统库或 Wayland C crate。
- **无 `build.rs`**：项目不包含构建脚本与 C FFI。

## 离线测试

测试全部离线运行，不依赖真实 `dsh web`、DS-Bot 或图形显示：

- `auth.rs`：凭据权限/所有权/大小/管道/解析/cookie 校验与 `dsh-tui` 优先、`bot-glance` 回退目录。
- `config.rs` + `tui/config.rs`：只读加载、缺失文件不创建目录、环境变量覆盖、DS-Bot 字段与 `[ui].language` 校验、不写回。
- `dsh_client.rs`：本地 mock TCP HTTP 服务器覆盖登录交换（含代理插入的异 authority cookie）、cookie 不落盘、损坏/不可读凭据组合、`session/list` RPC、`decode_response` 错误映射、mux 升级超时，以及凭据目录优先级与 `bot-glance` 只读回退。
- `ds_bot.rs`：mock HTTP/SSE 覆盖端点发现、健康/bot/历史/流式运行/取消/续跑/应答、SSE 分块解码、错误与脱敏。
- `tui/`：mock HTTP/SSE 桥测试、状态机与 OSC 推导、`ratatui::TestBackend` 渲染（80×24、窄屏、弹层、缓存失效）、终端恢复顺序与幂等/panic/信号、CJK 输入、`--help`/`--version` 与参数约定。

运行全部测试：`just code-test`（即 `cargo test --locked --all-targets`）。

## 手动冒烟

```sh
./target/debug/dsh-tui --help
./target/debug/dsh-tui --version
./target/debug/dsh-tui </dev/null; echo "non-tty exit=$?"    # 期望 1
./target/debug/dsh-tui --bogus; echo "usage exit=$?"         # 期望 2
```

真实终端中的 `Ctrl+Q`/`Ctrl+C`/SIGTERM 冒烟需要 PTY 或交互终端环境，未包含在离线单测中。

## CI 与发布集成

monorepo 的统一 CI 入口为 `.github/workflows/monorepo-ci.yml`，项目矩阵登记为 `tooling/project-matrix.toml`（集成契约：`ci_profile = "rust"`，不安装桌面系统库；`release_prefixes = ["dsh-tui-v"]`）。项目自身的 `justfile` 必须保持根级契约要求的 `build`、`run`、`test`、`ci`、`check`、`fmt`、`fmt-check`、`lint`、`code-verify` 与 `release-*` 配方。详见 [`RELEASE.md`](RELEASE.md)。
