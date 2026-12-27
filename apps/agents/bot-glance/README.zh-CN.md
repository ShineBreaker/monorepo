<div align="center">

<img src="assets/bot-glance.svg" alt="bot-glance icon" width="128" height="128" />

# bot-glance

**为本机 [DeepSeek Harness](https://github.com/deepseek-ai)（`dsh web`）与 Alma 打造的极轻量原生 Wayland 桌面伴侣与多后端工作区。**

桌面常驻、随叫随到；原生设置中心统一管理后端、宠物与交互，DSH 毛玻璃主窗口按需启用，闲置自动释放内存。

<p>
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md"><strong>简体中文</strong></a>
</p>

![Rust & GTK4](https://img.shields.io/badge/GTK4-Rust-orange?style=flat-square&logo=rust)
![Wayland Layer-Shell](https://img.shields.io/badge/Wayland-Layer--Shell-blue?style=flat-square)
![Built with Guix](https://img.shields.io/badge/Built%20with-GNU%20Guix-yellow?style=flat-square)
![双语界面](https://img.shields.io/badge/%E7%95%8C%E9%9D%A2-English%20%7C%20%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-teal?style=flat-square)
![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red?style=flat-square)

</div>

---

## 为什么选择 `bot-glance`？

为了随时查看本机 `dsh web` 或 Alma 的任务进度，长期开着一个完整的浏览器窗口不仅占用数百 MB 内存，还会占满平铺窗口管理器的屏幕空间。

**`bot-glance` 用完全原生的方式解决这件事：**

- **20–40 MB 极轻常驻** —— 以原生 GTK4 悬浮徽章（或原生动画桌宠）贴在桌面上，日常运行零 WebKit 开销。
- **多后端与快捷派发** —— Quick Prompt 的 Bot 切换芯片可选择「跟随最近活跃」或指定某个 Alma / DSH Bot；短按伴侣或按下全局快捷键即可呼出快捷输入框，把文件直接拖上去就能带上路径派发。
- **DSH 主窗口按需启用、闲置自动释放** —— 仅在启用 DSH 后端且编译了 `dsh-webview` feature 时提供毛玻璃 WebKit6 窗口；关闭即隐藏，默认闲置 10 分钟后自动销毁 WebView 进程归还内存。Alma 后端完全不需要 WebKit。

---

## 核心特性

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🪶 极轻量原生悬浮伴侣</h3>
      <p>
        基于 <strong>GTK4 + gtk4-layer-shell</strong> 原生构建。实时以柔和光效反映连接与会话状态（空闲、运行中、等待回复、出错、完成），并在需要人工确认或任务结束时弹出原生提醒条——点击直达对应会话。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🐾 原生动画桌宠</h3>
      <p>
        获取 <a href="https://github.com/PC2005-cloud/dsh-pet">dsh-pet</a> 素材后自动升级为 <strong>GStreamer VP9-alpha</strong> 原生桌宠：不依赖 Electron，支持拖拽与抛掷物理、睡觉模式、点击回应、多宠同屏与实时工作状态气泡。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>⚡ 快捷输入、多 Bot 切换与大爆炸（Big Bang）</h3>
      <p>
        左键短按桌面伴侣（或绑定 <code>bot-glance --toggle-prompt</code>）即刻展开原生输入面板：顶部 Bot 切换芯片可选择「跟随最近活跃」或指定某个 Alma / DSH Bot；提供<strong>一步（One Step）</strong>上下文快捷指令，直接拖入文件、链接、图片或文本即可派发；中键或 <code>bot-glance --big-bang</code> 可呼出<strong>大爆炸</strong>分词/分句面板。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🪟 条件启用的毛玻璃 WebKit 主窗口</h3>
      <p>
        仅在启用 DSH 后端且编译了 <code>dsh-webview</code> feature 时提供延迟加载的 <strong>WebKit6</strong> 工作区，支持 Wayland 原生背景模糊与透明化 DSH 外壳；关闭窗口仅隐藏，超时闲置自动回收 WebKit 内存。未满足条件时 <code>--open-main</code> 会打开设置中心的后端页，Alma 后端完全不需要 WebKit。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🎛️ 原生 GTK4 设置中心与随包插件</h3>
      <p>
        <code>bot-glance --open-settings</code> 打开四页原生设置中心：<strong>后端与插件</strong>（DSH / Alma 探测、热开关、端点与插件修复）、<strong>宠物与形象</strong>（桌宠、形象与 Rust 原生素材下载）、<strong>助手与交互</strong>、<strong>通用</strong>（语言、主窗口偏好、配置与日志路径）。随包附带瘦身后的 DSH 外观插件（7 个外观字段 + <code>launch-url</code> 自动同步）、DS Bot 适配插件与零依赖的 Alma 桥接插件（<code>pet_notify</code> / <code>pet_express</code>）。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 系统托盘与中英双语</h3>
      <p>
        提供标准 <code>StatusNotifierItem</code> 托盘图标与菜单（设置中心、快捷输入、立即重连、退出）；「打开主窗口」仅在 <code>dsh-webview</code> 启用且 DSH 后端打开时显示。界面支持<strong>简体中文</strong>与 <strong>English</strong>（可选跟随系统，重启生效）；<code>ui.language</code> 默认值为 <code>zh-CN</code>。
      </p>
    </td>
  </tr>

---

## 快速上手

### 1. 安装或构建

预编译发行产物（`.deb`、`.rpm`、`.AppImage`）与源码包发布在 [GitHub Releases](https://github.com/ShineBreaker/monorepo/releases)。安装前请先校验 `sha256sum -c SHA256SUMS`；支持的系统与产物说明见 [发布与版本规范](../../../docs/bot-glance/RELEASE.md)。

也可以从源码构建：使用 [GNU Guix](https://guix.gnu.org/)，或使用现代 Linux 发行版的原生工具链（见 [开发与验证](../../../docs/bot-glance/DEVELOPMENT.md)）：

```sh
just pkg-install        # 构建并安装到当前 Guix profile（~/.guix-profile）
# 或本地编译 release 版本：
just app-build          # 编译产物位于 target/release/bot-glance
```

### 2. 启动并开始使用

运行 `bot-glance`（或从桌面启动器打开）：

```sh
bot-glance
```

启动后先以悬浮徽章或原生桌宠常驻，不会自动打开主窗口（`main_window.open_on_startup` 默认 `false`）。按需配置：

1. 执行 `bot-glance --open-settings` 打开**原生设置中心**：在**后端与插件**页开启 DSH 或 Alma（探测、热开关、自动安装/更新随包插件并连接），在**宠物与形象**页管理桌宠与下载素材（`dsh-pet` v0.4.14，Rust 原生下载），在**助手与交互**页配置快捷输入，在**通用**页切换语言（简体中文 / English / 跟随系统）与主窗口偏好。
2. 需要 DSH 毛玻璃主窗口时执行 `bot-glance --open-main`；首次连接且引导未完成时会显示**五步欢迎向导**：安装随包附带的 **bot-glance 设置插件**与 **bot-glance DS Bot 适配插件**（DSH 0.3.0+ 自动同步登录凭据），推荐一并安装兼容 DSH 0.4 的 DS Bot（`0.4.16-alpha.11` 构建），也可下载桌宠素材，再重启 `dsh web` 自动连接或手动粘贴启动行。
3. 未编译 `dsh-webview` 或 DSH 后端未开启时，`--open-main` / `--open-session` 会打开设置中心的后端页。

### 3. 配置全局快捷键（可选，niri 示例）

```kdl
binds {
    Mod+Shift+P { spawn "bot-glance" "--toggle-prompt"; }
    Mod+Shift+G { spawn "bot-glance" "--open-main"; }
}
```

---

## 常用命令行

```sh
bot-glance                      # 启动常驻进程并显示桌面伴侣
bot-glance --open-settings      # 打开原生设置中心（后端与插件 / 宠物与形象 / 助手与交互 / 通用）
bot-glance --open-main          # 打开或前置 DSH 主窗口（不可用时打开后端设置页）
bot-glance --open-session <ID>  # 打开主窗口并直达指定会话
bot-glance --toggle-prompt      # 展开或收起快捷输入面板
bot-glance --big-bang           # 从剪贴板打开大爆炸分词/分句面板
bot-glance --status             # 查看连接、主窗口与伴侣状态
bot-glance --quit               # 优雅退出常驻进程
```

---

## 进阶文档

完整配置项、技术细节与开发指南已拆分至以下文档（英文）：

| 文档 | 内容说明 |
| :--- | :--- |
| [使用指南（User Guide）](../../../docs/bot-glance/GUIDE.md) | 安装打包、首次引导现状、凭据机制、多后端与设置中心、桌面伴侣操作、CLI 与 Wayland/niri 集成、已知限制 |
| [配置与插件参考（Configuration & Plugin）](../../../docs/bot-glance/CONFIGURATION.md) | `config.toml` 全字段表（含 `[backends]`）、热重载规则、语言探测优先级、DSH 外观插件路由 |
| [原生桌宠说明（Native Desktop Pet）](../../../docs/bot-glance/DESKTOP_PET.md) | 素材查找顺序、pet pack、GStreamer 解码与输入区裁剪、物理交互、资源占用 |
| [开发与验证（Development & Verification）](../../../docs/bot-glance/DEVELOPMENT.md) | Guix 开发环境、`justfile` 指令、代码门禁、i18n 检查与真机测试 |
| [当前架构地图（Architecture Map）](../../../docs/bot-glance/engineering/ARCHITECTURE.md) | 运行时模块拓扑、多后端状态所有权与边界约定 |

终端界面已拆为独立顶层项目 [`dsh-tui`](../dsh-tui/README.zh-CN.md)（`apps/agents/dsh-tui/`）。

---

## 许可证与署名

- **程序代码**：采用 [MITNC-1.0](LICENSE) 许可。
- **桌宠素材署名**：桌宠形象与动画素材来自 [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14（代码采用 MIT 许可，素材按 **CC BY-NC-SA 4.0** 授权）。本仓库与安装包**不包含、不分发**任何桌宠素材，仅在运行时读取本机已安装的素材或用户在设置中主动下载到本地的数据目录。
