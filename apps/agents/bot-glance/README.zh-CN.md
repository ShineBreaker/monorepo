<div align="center">

<img src="assets/bot-glance.svg" alt="BOT Glance 图标" width="128" height="128" />

# BOT Glance

**为本机 [DeepSeek Harness](https://github.com/deepseek-ai)（`dsh web`）与 Alma 打造的双进程极轻量原生 Wayland 桌面伴侣与多后端工作区。**

桌面常驻进程（`bot-glance`）不加载 GTK；按需 GTK4 窗口进程（`bot-glance-ui`）提供五页设置中心、快捷输入与大爆炸，空闲 5 秒后退出；DSH 工作区默认使用官方 DeepSeek Harness Desktop。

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

- **双进程，常驻端不依赖 GTK** —— 常驻 `bot-glance` 守护进程采用纯 `wayland-client` + `wl_shm` + Cairo/Pango + 单线程 `libvpx` VP9-alpha，彻底剥离 GTK4、GStreamer、WebKit、Jieba 与 Zstd；复杂弹窗由按需拉起的 `bot-glance-ui` 承载，最后一个窗口关闭且发送、下载结束后，前端空闲 5 秒退出。守护进程继续运行，完整安装包仍包含 GTK 及其间接依赖。
- **多后端与快捷派发** —— Quick Prompt 的 Bot 切换芯片可选择「跟随最近活跃」或指定某个 Alma / DSH Bot；短按伴侣或按下全局快捷键即可呼出快捷输入框，把文件直接拖上去就能带上路径派发。
- **可插拔 DSH 前端** —— 在「设置 → 连接」选择官方 DeepSeek Harness Desktop（默认）或 `dsh-glance`。官方版打开主窗口；需要直达指定会话时选 `dsh-glance`。两个前端均需单独安装。
- **随包 DSH 插件的安装 profile** —— 在「连接 → 高级」选择随包插件检测、安装、更新与卸载所用的 profile。默认是官方桌面端使用的 `desktop`；`dsh web` 使用 `web`。

---

## 核心特性

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>🪶 零 GTK 原生 Wayland 常驻伴侣</h3>
      <p>
        常驻 <code>bot-glance</code> 进程直接基于 <code>wayland-client</code> + <code>wl_shm</code> + Cairo/Pango 绘制紧贴尺寸的 Layer-Shell 表面（零 GTK4 / GL / Vulkan 线程）。实时以柔和光效反映连接与会话状态（空闲、运行中、等待回复、出错、完成），并在需要人工确认或任务结束时按需拉起原生提醒条——点击直达对应会话。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🐾 原生动画桌宠（<code>libvpx</code> 直解）</h3>
      <p>
        获取 <a href="https://github.com/PC2005-cloud/dsh-pet">dsh-pet</a> 素材后自动升级为<strong>纯 Rust WebM 解复用 + 单线程 <code>libvpx</code> VP9-alpha</strong> 原生桌宠：无需 GStreamer 或 Electron，支持拖拽与抛掷物理、睡觉模式、点击回应、多宠同屏与按需分配的工作状态气泡。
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
        启用 DSH 后端后，<code>bot-glance</code> 通过 <code>dsh://open</code> 唤起所选前端；未启用时打开后端设置页。WebKit 及其外观插件仅属于独立的 <code>dsh-glance</code>。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🎛️ 按需五页设置中心与随包插件</h3>
      <p>
        <code>bot-glance --open-settings</code> 按需拉起 <code>bot-glance-ui</code>（空闲 5 秒后自动退出），提供无冗余分组头的五页原生设置中心：<strong>连接</strong>（Alma / DSH 探测、热开关、在线 Bot 胶囊、DSH 会话默认项与插件维护）、<strong>外观</strong>（可视化形态缩略卡、图形化宠物卡片画廊、徽章实时预览舞台，以及内嵌 Petdex 社区与立绘编辑器子视图）、<strong>交互与台词</strong>（长按拖动与完成提醒滑块、位置复位、可点击试看的台词气泡与模板导出）、<strong>额度提醒</strong>（带阈值刻度的实时 Cairo 仪表盘、交互式阈值胶囊、直点切换显示目标与提醒开关）、<strong>通用</strong>（即时生效语言切换、均衡双选 DSH 前端卡片、一键打开/复制目录与诊断信息）。随包 Alma/DSH 插件共用统一 <code>bot-glance.sock</code> 驱动协议。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 系统托盘与中英双语</h3>
      <p>
        提供标准 <code>StatusNotifierItem</code> 托盘图标与菜单（快捷输入、大爆炸、重置桌宠位置、设置中心、重新加载配置、立即重连、退出）；「打开 DSH 前端」仅在 DSH 后端打开且所选前端受支持时显示。界面支持<strong>简体中文</strong>与 <strong>English</strong>（可选跟随系统，即时生效）；<code>ui.language</code> 默认值为 <code>zh-CN</code>。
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

启动后先以悬浮徽章或原生桌宠常驻，不会自动打开主窗口（`dsh.open_on_startup` 默认 `false`）。按需配置：

1. 执行 `bot-glance --open-settings` 打开**五页原生设置中心**：在**连接**页管理 Alma / DSH 后端、插件与 DSH 会话默认项，在**外观**页选形态、逛宠物画廊/内嵌 Petdex 与立绘编辑器或实时调徽章，在**交互与台词**页调交互滑块与试看台词包，在**额度提醒**页用可视仪表与阈值胶囊配额，在**通用**页即时切换语言与 DSH 前端。
2. 确认 `PATH` 中有官方的 `deepseek-harness` 命令，执行 `bot-glance --open-main` 打开工作区。已有配置若指定了 `dsh-glance`，可在「连接」中切换到官方版。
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
bot-glance --open-settings      # 打开五页原生设置中心（连接 / 外观 / 交互与台词 / 额度提醒 / 通用）
bot-glance --open-main          # 通过 dsh:// 唤起 DSH 前端（不可用时打开后端设置页）
bot-glance --open-session <ID>  # 官方版打开主窗口；dsh-glance 直达指定会话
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
| [原生桌宠说明（Native Desktop Pet）](../../../docs/bot-glance/DESKTOP_PET.md) | 素材查找顺序、pet pack、单线程 `libvpx` VP9-alpha 解码与输入区裁剪、物理交互、资源占用 |
| [开发与验证（Development & Verification）](../../../docs/bot-glance/DEVELOPMENT.md) | Guix 开发环境、`justfile` 指令、代码门禁、i18n 检查与真机测试 |
| [当前架构地图（Architecture Map）](../../../docs/bot-glance/engineering/ARCHITECTURE.md) | 运行时模块拓扑、多后端状态所有权与边界约定 |

终端界面已拆为独立顶层项目 [`dsh-tui`](../dsh-tui/README.zh-CN.md)（`apps/agents/dsh-tui/`）。

---

## 许可证与署名

- **程序代码**：采用 [MITNC-1.0](LICENSE) 许可。
- **桌宠素材署名**：桌宠形象与动画素材来自 [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14（代码采用 MIT 许可，素材按 **CC BY-NC-SA 4.0** 授权）。本仓库与安装包**不包含、不分发**任何桌宠素材，仅在运行时读取本机已安装的素材或用户在设置中主动下载到本地的数据目录。
