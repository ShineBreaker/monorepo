# `dsh-glance` 开发与验证

所有命令在 `apps/agents/dsh-glance/` 下执行：

- `just build` / `just run [dsh://…]`：Guix 环境构建、普通环境运行。
- `just ci`：fmt 检查、i18n 检查、clippy（`-D warnings`）、全部 Rust 测试、插件 Node 测试、release 版本一致性。
- `just test-plugin`：两个 JS 插件测试目录与 `tooling/scripts/check-i18n.mjs --self-test`；项目路径、分组归属与品牌名在 `scripts/i18n.json`，白名单在 `scripts/i18n-allowlist.json`。
- `just pkg-build` / `just pkg-install`：使用 `modules/monorepo/packages/dsh-glance.scm` 构建/安装。
- Guix 包构建期安装桌面入口、图标与两个插件；`x-scheme-handler/dsh` 由 desktop 文件声明。

WebKit 进程沙箱在 Guix shell 环境内无法启动：真机运行请在普通终端执行 `just app-run` / `just app-debug`。
