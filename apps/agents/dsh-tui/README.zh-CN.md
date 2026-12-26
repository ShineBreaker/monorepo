<div align="center">

# dsh-tui

**面向 [DeepSeek Harness](https://github.com/deepseek-ai) Workspace 与 DS-Bot 本地 API 的自包含纯终端客户端。**

单一二进制、双模式，零 GTK / WebKit / GStreamer 依赖。

<p>
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md"><strong>简体中文</strong></a>
</p>

</div>

---

`dsh-tui` 是从 `dsh-glance --tui` 拆出的独立顶层项目。它在任意交互式终端中运行，不需要 `DISPLAY` 或 `WAYLAND_DISPLAY`，可与桌面客户端并行运行，也可单独使用。

## 模式

- **工作区模式（默认）**：通过 RPC 与 `/api/remote.mux` 事件流连接本机 `dsh web`。以当前目录（或 `DIR`）作为工作区打开 opencode 风格对话主页，支持原生会话、模型、工作区分组、审批/提问、鼠标输入与 OSC 7501 状态上报。
- **Bot 模式**：对接 DS-Bot 本地 HTTP/SSE API：bot 列表与健康检查、长期保存的对话历史、流式运行、取消/续流、审批与提问。用 `Ctrl+T` 或可点击的 `Chat / Bot` 切换。

## 用法

```sh
dsh-tui                 # 以当前目录进入工作区模式
dsh-tui ~/Projects/demo # 以 DIR 进入工作区模式
dsh-tui --help          # 帮助
dsh-tui --version       # 版本
```

`stdin` 与 `stdout` 必须都是 TTY。退出码：

| 退出码 | 含义 |
| :--- | :--- |
| `0` | 正常空闲状态且无弹层/帮助/活跃 run 时按 `Ctrl+Q` |
| `1` | 非 TTY 输入/输出、终端初始化/渲染失败，或在启动配置错误页按 `Ctrl+Q` 退出 |
| `2` | 命令行用法错误（未知选项、多余参数、无效或不存在的目录） |
| `130` | `Ctrl+C`（或 SIGINT） |
| `143` | SIGTERM |

## 配置与凭据

`dsh-tui` 只读：绝不创建或改写 `config.toml`、`launch-url` 或 `session`。

- 配置：`${XDG_CONFIG_HOME:-~/.config}/dsh-tui/config.toml`，只读取 `[dsh]`（`url`、`home`、`retry_*`）、`[pet]` 中的 DS-Bot 字段（`ds_bot_enabled`、`ds_bot_id`、`ds_bot_endpoint`、`ds_bot_token`）与 `[ui].language`。缺失时回退到 `DSH_URL`、`DSH_HOME`、`DS_BOT_API_ENDPOINT`、`DS_BOT_API_TOKEN`、候补 DSH home 与系统 locale。
- DSH 凭据：优先读取 `${XDG_CONFIG_HOME:-~/.config}/dsh-tui/` 下的 `launch-url` 与 `session`；缺失时**只读**探测 `${XDG_CONFIG_HOME:-~/.config}/bot-glance/`。登录交换得到的新 cookie 只留在内存中。
- 环境变量：`DSH_TUI_LANG`（`zh-CN`、`en`、`auto`）、`DSH_TUI_THEME`（`dark`、`light`）、`DSH_TUI_PROGRAM_STATUS`（设为 `0`/`false` 关闭 OSC 7501）、`DS_BOT_API_ENDPOINT`、`DS_BOT_API_TOKEN`、`DSH_URL`、`DSH_HOME`、`NO_COLOR`。

## 构建与测试

需要 Rust 1.96+（或带轻量 `manifest.scm` 的 GNU Guix）。

```sh
just build          # 构建 target/release/dsh-tui
just run            # 构建 debug 并启动 dsh-tui
just test           # 离线 Rust 测试
just ci             # fmt-check + i18n 守卫 + clippy + 测试 + check + 版本检查
just release-check  # 校验 Cargo.toml / Cargo.lock / CHANGELOG.md
```

依赖树不含 GTK、WebKit、GStreamer 或 Wayland crate（`cargo tree | grep -iE 'gtk|webkit|gstreamer|wayland'` 无输出）。

## 文档

- [工程规格](../../../docs/dsh-tui/SPEC.md)
- [用户指南](../../../docs/dsh-tui/GUIDE.md)
- [开发指南](../../../docs/dsh-tui/DEVELOPMENT.md)
- [发版策略](../../../docs/dsh-tui/RELEASE.md)
- [变更日志](CHANGELOG.md)

## 许可证

- **程序代码**：采用 [MITNC-1.0](LICENSE) 许可（`LicenseRef-MITNC-1.0`，MIT + NO CLAUDE License）。
- **子组件**：本项目目前不内嵌任何采用独立许可证的第三方源码；Markdown 渲染器 `tui-markdown` 作为 crates.io 依赖按其上游许可使用，且不包含内嵌的 Mermaid 渲染器。Mermaid 代码围栏按语法高亮代码渲染。依赖许可见 `Cargo.lock` 与各 crate 元数据。
