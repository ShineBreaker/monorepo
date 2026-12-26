<div align="center">

<img src="assets/bot-glance.svg" alt="bot-glance icon" width="128" height="128" />

# bot-glance

**专为本机 [DeepSeek Harness](https://github.com/deepseek-ai)（`dsh web`）打造的极轻量原生 Wayland 桌面伴侣与毛玻璃工作区。**

桌面常驻、随叫随到；闲置自动释放内存，拒绝常驻浏览器吞噬资源。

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

为了随时看一眼本机 `dsh web` 的任务进度，长期开着一个完整的浏览器窗口不仅占用数百 MB 内存，还会占满平铺窗口管理器的屏幕空间。

**`bot-glance` 用完全原生的方式解决这件事：**

- **20–40 MB 极轻常驻** —— 以原生 GTK4 悬浮徽章（或原生动画桌宠）贴在桌面上，日常运行零 WebKit 开销。
- **随时随地一键派发任务** —— 短按伴侣或按下全局快捷键即可呼出快捷输入框，把文件直接拖上去就能带上路径新建会话。
- **主窗口按需加载、闲置自动释放** —— 需要完整 DSH 界面时才唤醒毛玻璃 WebKit6 窗口；关闭即隐藏，默认闲置 10 分钟后自动销毁 WebView 进程归还内存。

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
      <h3>⚡ 快捷输入、一步（One Step）与大爆炸（Big Bang）</h3>
      <p>
        左键短按桌面伴侣（或绑定 <code>bot-glance --toggle-prompt</code>）即刻展开原生输入面板并提供<strong>一步（One Step）</strong>上下文快捷指令；直接拖入文件、链接、图片或文本即可派发；中键或 <code>bot-glance --big-bang</code> 可呼出<strong>大爆炸</strong>分词/分句面板，支持点选与类图库按住划选词块直发 DSH。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🪟 毛玻璃 WebKit 主窗口</h3>
      <p>
        延迟加载完整 <strong>WebKit6</strong> 工作区，支持 Wayland 原生背景模糊、系统明暗主题同步与透明化 DSH 外壳样式。关闭窗口仅隐藏到后台，超时闲置自动回收 WebKit 内存。
      </p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🧩 无缝融入 DSH 设置页</h3>
      <p>
        内置零构建依赖的 <strong>DSH 插件</strong>：主插件直接在 DSH WebUI 中提供「桌面伴侣」设置面板——支持实时磨砂预览、桌宠切换、一键下载素材、保存热重载，并在 DSH 0.3.0+ 上自动同步登录凭据；随包附带的 DS Bot 适配插件让设置搜索保留当前页面背景、完整设置面板铺满 bot-glance 窗口。
      </p>
    </td>
    <td width="50%" valign="top">
      <h3>🔔 系统托盘与中英双语</h3>
      <p>
        提供标准 <code>StatusNotifierItem</code> 托盘图标与菜单；原生界面与 DSH 设置页均完整支持<strong>简体中文</strong>与 <strong>English</strong>，可在设置中随时切换或跟随系统。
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

### 2. 启动并完成引导

运行 `bot-glance`（或从桌面启动器打开）：

```sh
bot-glance
```

首次启动会自动打开**五步欢迎向导**：
1. 勾选安装随包附带的 **bot-glance 设置插件**与 **bot-glance DS Bot 适配插件**（在 DSH 0.3.0+ 上自动同步登录凭据），并推荐一并安装兼容 DSH 0.4 的 DS Bot（`0.4.16-alpha.11` 构建）。
2. 按需一键下载 **桌宠素材**（`dsh-pet` v0.4.14），无需在网页里多装一只宠物。
3. 重启 `dsh web` 自动连接，或手动粘贴一次启动行即可开始使用。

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
bot-glance --open-main          # 打开或前置主窗口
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
| [使用指南（User Guide）](../../../docs/bot-glance/GUIDE.md) | 安装打包、首次引导、凭据机制、桌面伴侣操作、CLI 与 Wayland/niri 集成、已知限制 |
| [配置与插件参考（Configuration & Plugin）](../../../docs/bot-glance/CONFIGURATION.md) | `config.toml` 全字段表、热重载规则、语言探测优先级、DSH 设置插件与路由 |
| [原生桌宠说明（Native Desktop Pet）](../../../docs/bot-glance/DESKTOP_PET.md) | 素材查找顺序、pet pack、GStreamer 解码与输入区裁剪、物理交互、资源占用 |
| [开发与验证（Development & Verification）](../../../docs/bot-glance/DEVELOPMENT.md) | Guix 开发环境、`justfile` 指令、代码门禁、i18n 检查与真机测试 |
| [当前架构地图（Architecture Map）](../../../docs/bot-glance/engineering/ARCHITECTURE.md) | 运行时模块拓扑、状态所有权与边界约定 |

---

## 许可证与署名

- **程序代码**：采用 [MITNC-1.0](LICENSE) 许可。
- **桌宠素材署名**：桌宠形象与动画素材来自 [dsh-pet](https://github.com/PC2005-cloud/dsh-pet) v0.4.14（代码采用 MIT 许可，素材按 **CC BY-NC-SA 4.0** 授权）。本仓库与安装包**不包含、不分发**任何桌宠素材，仅在运行时读取本机已安装的素材或用户在设置中主动下载到本地的数据目录。
