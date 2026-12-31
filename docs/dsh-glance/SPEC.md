# `dsh-glance` 工程规格说明书（SPEC）

## 1. 项目定位

- **项目与可执行文件名称**：`dsh-glance`（Cargo package `dsh-glance`，二进制 `target/debug/dsh-glance`）。
- **定位**：从 `bot-glance` 拆分出的独立顶层项目，原生 GTK4 + WebKit6 的 DeepSeek Harness Web 轻量化前端外壳。只负责 DSH 前端（主窗口、连接、DSH 外观设置项与 `dsh://` 深链）；bot 的接入/连接（Alma、DS Bot 等）归 `bot-glance`。
- **独立配置命名空间**：`~/.config/dsh-glance/`（`config.toml`、`launch-url`、`session`、`ui-state`、日志位于 `~/.local/state/dsh-glance/`），不读写 `~/.config/bot-glance/` 的外观配置。
- **零 bot-glance 代码依赖**：自包含配置、凭据、i18n、引导流程、冻结样式与 Wayland 毛玻璃实现。

## 2. `dsh://` 深链协议

上游 DeepSeek Harness 的桌面壳定义了 `dsh://open`（前置主窗口）。`dsh-glance` 注册 `x-scheme-handler/dsh`，并在 DSH WebUI 插件中扩展会话路由：

| URL | 行为 | 归属 |
| :--- | :--- | :--- |
| `dsh://open`（可带尾斜杠） | 显示并聚焦主窗口 | 上游协议 |
| `dsh://session/<urlencoded-id>` | 显示主窗口并经 DSH 插件切换到指定会话 | `dsh-glance-plugin` 扩展 |
| `dsh://open?session=<id>` | 同上，作为兼容别名 | `dsh-glance-plugin` 扩展 |

CLI 只接受零个或多个上述 `dsh://` URL，以及 `--help`/`--version`；旧 `--open-main` / `--open-session` 参数不再支持。`bot-glance` 与 `dsh-glance` 之间的所有交互统一生成并传递 `dsh://` URL。

## 3. 配置

`~/.config/dsh-glance/config.toml`：

```toml
[dsh]
url = "http://127.0.0.1:3080/"
home = "~/.dsh"
retry_max_attempts = 5
retry_step_secs = 5

[main_window]
width = 1100
height = 760
opacity = 0.90
blur = true
blur_radius = 20
inject_transparent_css = true
idle_destroy_enabled = true
idle_destroy_secs = 600

[theme]
palette = "dsh"
variant = "base24"
custom_colors = ""

[ui]
language = "zh-CN"
```

`theme` 与 `main_window` 由 `dsh-glance-plugin` 在 DSH 通用设置自带主题三开关下方（「界面样式」）图形化编辑；插件还同步 `launch-url` 到 `~/.config/dsh-glance/launch-url`。

## 4. 插件

随包附带一个纯 JS DSH 插件（安装到 `share/dsh-glance/plugin`）：

- `dsh-glance-plugin`：并入 DSH 通用设置的外观项、`config.toml` 读写、`launch-url` 同步、`window.__dshGlanceOpenUrl` 与 `dsh://session/<id>` 链接拦截；对外发布当前外观快照（`window.__dshGlanceAppearance` 与 `dsh-glance:appearance` 事件）。

本插件的引导只安装 `dsh-glance-plugin`，不安装或推荐 DS Bot 等 bot 侧插件。DS Bot 等 bot 的界面、主题与设置适配归 `bot-glance` 项目的 `bot-glance-dsh-plugin`（它消费上面的外观快照）。
