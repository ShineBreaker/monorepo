<div align="center">

<img src="assets/bot-glance.svg" alt="BOT Glance 图标" width="128" height="128" />

# BOT Glance

**为本机 [DeepSeek Harness](https://github.com/deepseek-ai)（`dsh web`）与 Alma 打造的极轻量原生 Wayland 桌面伴侣与多后端工作区。**

桌面常驻、随叫随到；原生设置中心统一管理后端、宠物与交互，DSH 工作区由独立前端处理，bot-glance 通过 `dsh://` 深链唤起。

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

## 为什么选择 BOT Glance？

为了随时查看本机 `dsh web` 或 Alma 的任务进度，长期开着一个完整的浏览器窗口不仅占用数百 MB 内存，还会占满平铺窗口管理器的屏幕空间。

**BOT Glance 用完全原生的方式解决这件事：**

- **20–40 MB 极轻常驻** —— 以原生 GTK4 悬浮徽章（或原生动画桌宠）贴在桌面上，日常运行零 WebKit 开销。
- **多后端与快捷派发** —— Quick Prompt 的 Bot 切换芯片可选择「跟随最近活跃」或指定某个 Alma / DSH Bot；短按伴侣或按下全局快捷键即可呼出快捷输入框，把文件直接拖上去就能带上路径派发。
- **可插拔 DSH 前端** —— DSH 工作区与外观设置由独立的 `dsh-glance` 提供；`bot-glance` 只生成 `dsh://open` / `dsh://session/<id>` 深链，本体不依赖 WebKit。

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
      <h3>🪟 可插拔 DSH 工作区前端</h3>
      <p>
        DSH 工作区由独立的 <strong>dsh-glance</strong> 应用提供。启用 DSH 后端且前端受支持时，<code>bot-glance</code> 通过 <code>dsh://open</code> / <code>dsh://session/&lt;id&gt;</code> 深链唤起前端；不可用时打开后端设置页。WebKit 依赖只属于独立前端。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🎛️ 原生 GTK4 设置中心与随包插件</h3>
      <p>
        <code>bot-glance --open-settings</code> 打开分组侧栏 + 图标卡片的六页原生设置中心：<strong>后端与插件</strong>（已注册后端探测、热开关与适配器提供的插件操作）、<strong>外观</strong>（大尺寸角色预览、形态卡片、形象缩略图、徽章外观与 Rust 原生素材下载）、<strong>额度与提醒</strong>（Magpie / AI UsageBar 目标、提醒范围、阈值与可视化额度概览）、<strong>台词包</strong>（JSON 台词文件与模板指南）、<strong>助手与交互</strong>、<strong>通用与关于</strong>（语言、前端偏好、配置与日志路径）。本体随包附带零依赖的 Alma 桥接插件（<code>pet_notify</code> / <code>pet_express</code>）；DSH 外观与 DS-Bot UI 插件归独立 <code>dsh-glance</code> 项目。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 系统托盘与中英双语</h3>
      <p>
        提供标准 <code>StatusNotifierItem</code> 托盘图标与菜单（设置中心、快捷输入、立即重连、退出）；「打开 DSH 前端」仅在 DSH 后端打开且所选前端受支持时显示。界面支持<strong>简体中文</strong>与 <strong>English</strong>（可选跟随系统，重启生效）；<code>ui.language</code> 默认值为 <code>zh-CN</code>。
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

1. 执行 `bot-glance --open-settings` 打开**原生设置中心**：在**后端与插件**页管理已注册后端（插件安装和刷新由适配器决定），在**外观**页管理并预览桌宠、徽章与下载素材（`dsh-pet` v0.4.14，Rust 原生下载），在**额度与提醒**页配置套餐来源、显示目标、提醒范围与阈值，在**台词包**页接入自定义 JSON 台词，在**助手与交互**页配置快捷输入，在**通用与关于**页切换语言（简体中文 / English / 跟随系统）与 DSH 前端启动偏好。
2. 需要 DSH 工作区时执行 `bot-glance --open-main`，或用 `--open-session <ID>` 直达会话；首次配置与登录流程由独立 `dsh-glance` 前端负责。
3. DSH 后端未开启或所选前端不受支持时，`--open-main` / `--open-session` 会打开设置中心的后端页。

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
bot-glance --open-settings      # 打开原生设置中心（后端与插件 / 外观 / 额度与提醒 / 台词包 / 助手与交互 / 通用与关于）
bot-glance --open-main          # 通过 dsh:// 唤起 DSH 前端（不可用时打开后端设置页）
bot-glance --open-session <ID>  # 通过 dsh:// 打开前端并直达指定会话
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
| [使用指南（User Guide）](../../../docs/bot-glance/GUIDE.md) | 安装打包、设置与凭据、多后端与设置中心、桌面伴侣操作、CLI 与 Wayland/niri 集成、已知限制 |
| [配置与插件参考（Configuration & Plugin）](../../../docs/bot-glance/CONFIGURATION.md) | `config.toml` 全字段表（含 `[backends]`）、热重载规则、语言探测优先级、DSH 外观插件路由 |
| [原生桌宠说明（Native Desktop Pet）](../../../docs/bot-glance/DESKTOP_PET.md) | 素材查找顺序、pet pack、GStreamer 解码与输入区裁剪、物理交互、资源占用 |
| [开发与验证（Development & Verification）](../../../docs/bot-glance/DEVELOPMENT.md) | Guix 开发环境、`justfile` 指令、代码门禁、i18n 检查与真机测试 |
| [当前架构地图（Architecture Map）](../../../docs/bot-glance/engineering/ARCHITECTURE.md) | 运行时模块拓扑、多后端状态所有权与边界约定 |

终端界面已拆为独立顶层项目 [`dsh-tui`](../dsh-tui/README.zh-CN.md)（`apps/agents/dsh-tui/`）。

---

## 许可证与署名

- **程序代码**：采用 [MITNC-1.0](LICENSE) 许可。
- **桌宠素材署名**：桌宠形象与动画素材来自 [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14（代码采用 MIT 许可，素材按 **CC BY-NC-SA 4.0** 授权）。本仓库与安装包**不包含、不分发**任何桌宠素材，仅在运行时读取本机已安装的素材或用户在设置中主动下载到本地的数据目录。
