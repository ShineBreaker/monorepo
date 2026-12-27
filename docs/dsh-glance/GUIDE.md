# `dsh-glance` 使用指南

## 启动

```text
dsh-glance                       # 显示主窗口（首次会进入引导）
dsh-glance dsh://open            # 上游协议：显示并聚焦主窗口
dsh-glance dsh://session/<id>    # 打开窗口并直达指定 DSH 会话
```

`dsh-glance` 是单实例 GTK 应用；再次运行会把 `dsh://` 命令通过 GApplication 转交给已运行实例。

## 与 bot-glance 协作

- 在 `bot-glance` 设置页「通用 → DSH 前端」选择前端（目前仅 `dsh-glance`），勾选「启动时打开 DSH 前端」可让 `bot-glance` 启动时拉起。
- 「打开 DSH 前端」、快捷输入/提醒条跳转、`bot-glance --open-main` 与 `--open-session <id>` 都会生成 `dsh://` URL 并交给配置的前端（默认在 PATH 中查找 `dsh-glance`；开发时可用 `DSH_GLANCE_BIN` 覆盖）。
- 桌面入口 `dsh-glance.desktop` 声明 `MimeType=x-scheme-handler/dsh`；若系统里有其它 `dsh://` 处理器（例如上游桌面壳），用 `xdg-mime default dsh-glance.desktop x-scheme-handler/dsh` 选择默认处理者。

## 首次引导

主窗口会在缺少凭据时显示连接页，并提供：

- 安装 `dsh-glance-plugin`、`dsh-glance-dsbot-plugin`（以及可选的 `ds-bot`）到 DSH web profile；
- 粘贴 `dsh web` 输出的启动行（也可由插件自动写入 `~/.config/dsh-glance/launch-url`）；
- 打开 `~/.config/dsh-glance` 配置目录。

外观（透明度、模糊、主题配色等）在 DSH 的「设置 → 桌面伴侣」中调整，或直接编辑 `~/.config/dsh-glance/config.toml`。
