# `dsh-glance` 开发与验证

所有命令在 `apps/agents/dsh-glance/` 下执行：

- `just build` / `just run [dsh://…]`：Guix 环境构建、普通环境运行。
- `just ci`：fmt 检查、i18n 检查、clippy（`-D warnings`）、全部 Rust 测试、插件 Node 测试、release 版本一致性。
- `just test-plugin`：`plugins/dsh-glance-plugin/test/*.test.mjs` 的 Node 测试与 `tooling/scripts/check-i18n.mjs --self-test`；项目路径、分组归属与品牌名在 `scripts/i18n.json`，白名单在 `scripts/i18n-allowlist.json`。
- `just pkg-build` / `just pkg-install`：使用 `modules/monorepo/packages/dsh-glance.scm` 构建/安装。
- Guix 包构建期安装桌面入口、图标与 `dsh-glance-plugin`；`x-scheme-handler/dsh` 由 desktop 文件声明。

WebKit 进程沙箱在 Guix shell 环境内无法启动：真机运行请在普通终端执行 `just app-run` / `just app-debug`。

## 崩溃报告与日志

- 持续日志：`~/.local/state/dsh-glance/dsh-glance.log`（0600；超过 2 MiB 轮转为 `dsh-glance.log.1`）。
- 崩溃报告：同目录的 `crash-*.log`，覆盖 Rust panic、致命信号（SIGSEGV / SIGBUS / SIGILL / SIGFPE / SIGABRT）与 WebKit 页面进程终止，不依赖调试模式。
- 信号报告带信号号与故障地址、原始回溯地址和 `/proc/self/maps`（配合 `addr2line` 还原调用栈）、持久日志尾部；panic 报告带符号化回溯、线程、位置与日志快照。报告落盘前给凭据打码。
