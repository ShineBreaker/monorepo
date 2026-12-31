<div align="center">

<img src="packages/nosdshell/Assets/nosdshell.svg" width="110" alt="nosDshell logo" />

# nosDshell

### 经典 deepin 15 毛玻璃美学 × Noctalia v4 全套桌面能力，开箱即用的 Wayland 桌面外壳

[English](packages/nosdshell/README_EN.md) · [Wiki 文档](https://shinebreaker.github.io/nosd/shell/legacy/) · [设计规范](../../../docs/nosd/shell/DESIGN.md) · [更新日志](packages/nosdshell/CHANGELOG.md)

[![GitHub Release](https://img.shields.io/github/v/release/ShineBreaker/monorepo?style=for-the-badge&label=release&color=0081ff)](https://github.com/ShineBreaker/monorepo/releases)
[![License](https://img.shields.io/badge/license-GPL--3.0-red?style=for-the-badge)](packages/nosdshell/LICENSE)
[![Wayland](https://img.shields.io/badge/wayland-native-blueviolet?style=for-the-badge)](https://wayland.freedesktop.org)
[![Quickshell](https://img.shields.io/badge/built%20on-quickshell-green?style=for-the-badge)](https://quickshell.outfoxxed.me)
[![Docs](https://img.shields.io/badge/wiki-noctalia%20v4%20mirror-orange?style=for-the-badge)](https://shinebreaker.github.io/nosd/shell/legacy/)

<img src="packages/nosdshell/Assets/Screenshots/nosdshell-desktop-light.jpg" alt="nosDshell 桌面（亮色主题）" />

</div>

---

## 简介

Wayland 平铺与滚动合成器（Niri、Sway）轻快高效，但要围绕它们搭起一套完整的日常桌面，往往需要分别配置状态栏、启动器、通知守护进程、锁屏、壁纸工具、权限认证弹窗和深色模式同步脚本。

**nosDshell** 用 shell 与守护进程两个进程接管整套桌面体验。QML shell 进程基于 [Quickshell](https://quickshell.outfoxxed.me)（`quickshell-nosd` fork），经极薄的 Qt6 QML 桥 `Nosd.Core 1.0` 直连 Safe Rust 核心守护进程 `nosd-daemon`；系统状态、搜索、成像、主题渲染与配置迁移都在守护进程里完成。它完整继承 [Noctalia](https://github.com/noctalia-dev/noctalia-shell) v4 的业务内核，并按 **deepin 15（DDE 15）** 的视觉与交互规范重做了每一处界面：近黑或浅白毛玻璃、细腻的发丝描边、标志性的深度蓝 `#2CA7F8`，以及从任务栏、控制中心到锁屏和 Polkit 认证的统一体验。

---

## 为什么选择 nosDshell

- **经典 DDE 15 视觉，像素级考据。** 尺寸、透明度、圆角和动效曲线均取自 [GXDE-OS](https://github.com/GXDE-OS)（DDE 15 社区维护版）源码，在 [`docs/nosd/shell/DESIGN.md`](../../../docs/nosd/shell/DESIGN.md) 中逐项标注源文件与行号。针对现代高分屏补充的发丝描边、柔和投影和跟随主题的通知气泡，在规范中明确标为〔演进〕。
- **一个 shell 进程配齐整套界面。** 内置任务栏、可选顶部状态栏、全屏与迷你启动器、右侧滑出式控制中心、应用分组通知、音量与亮度 OSD、壁纸选择器、锁屏、全屏关机界面，以及原生的 Polkit 提权认证对话框，无需再拼装零散组件；系统状态与系统服务由 `nosd-daemon` 统一提供。
- **双形态任务栏与可选状态栏。** 随时在居中的"时尚模式"悬浮任务栏与贴边通栏的"高效模式"之间切换，支持上、下、左、右四个停靠方向。高效模式支持左、中、右三区模块自由编排；时尚模式下还可额外开启独立的 macOS 式状态栏。
- **全桌面统一的明暗切换与壁纸取色。** 毛玻璃表面与 `*-symbolic` 单色图标随亮色、暗色主题自动切换，也支持从当前壁纸提取调色板并生成 GTK、终端与编辑器配色。内置兼容 `darkman` 与 `xdg-desktop-portal` 的单进程守护服务，让 GTK4、Qt、Electron 应用与 `~/.local/share/{dark,light}-mode.d/` 脚本共用同一份明暗状态。
- **双合成器支持与内建模块。** 原生适配 Niri 与 Sway 两种 Wayland 合成器，支持多显示器独立配置、桌面挂件与设置自动迁移。随包内建 USB 存储管理模块（一键挂载、查看容量、安全断电弹出）与 Niri 概览直输搜索模块（在概览视图下直接打字即可唤出启动器搜索）；第三方插件框架已移除。
- **干净纯粹，零遥测打扰。** 移除了上游的遥测上报、内置更新提示和赞助者展示等品牌服务，以及在 DDE 布局下没有对应物的锁屏、会话菜单和面板选项（完整移除清单见 [`docs/nosd/shell/DESIGN.md`](../../../docs/nosd/shell/DESIGN.md) §6.1）。版本更新统一交由系统包管理器。

---

## 界面预览

| 亮色主题 | 暗色主题 |
|:---:|:---:|
| ![亮色桌面](packages/nosdshell/Assets/Screenshots/nosdshell-desktop-light.jpg) | ![暗色桌面](packages/nosdshell/Assets/Screenshots/nosdshell-desktop-dark.jpg) |
| ![亮色迷你启动器](packages/nosdshell/Assets/Screenshots/nosdshell-launcher-mini-light.jpg) | ![暗色迷你启动器](packages/nosdshell/Assets/Screenshots/nosdshell-launcher-mini-dark.jpg) |
| ![亮色设置页](packages/nosdshell/Assets/Screenshots/nosdshell-settings-light.jpg) | ![暗色控制中心](packages/nosdshell/Assets/Screenshots/nosdshell-control-center-dark.jpg) |

<details>
<summary><b>展开更多界面截图</b></summary>

| | |
|:---:|:---:|
| **全屏启动器**（壁纸背景保持深色） | **高效模式任务栏** |
| ![全屏启动器](packages/nosdshell/Assets/Screenshots/nosdshell-launcher-fullscreen.jpg) | ![高效任务栏](packages/nosdshell/Assets/Screenshots/nosdshell-efficient.jpg) |
| **任务栏弹出面板** | **控制中心（亮色）** |
| ![任务栏弹出面板](packages/nosdshell/Assets/Screenshots/nosdshell-dock-panel.jpg) | ![亮色控制中心](packages/nosdshell/Assets/Screenshots/nosdshell-control-center-light.jpg) |
| **通知气泡** | **OSD 状态提示** |
| ![通知](packages/nosdshell/Assets/Screenshots/nosdshell-notification.jpg) | ![OSD](packages/nosdshell/Assets/Screenshots/nosdshell-osd.jpg) |
| **全屏关机界面** | **锁屏** |
| ![关机界面](packages/nosdshell/Assets/Screenshots/nosdshell-session-menu.jpg) | ![锁屏](packages/nosdshell/Assets/Screenshots/nosdshell-lockscreen.jpg) |

</details>

---

## 核心界面一览

- **任务栏与弹出面板。** 时尚模式居中悬浮，高效模式占满屏幕边缘，四种停靠方向任意切换。应用运行指示条、多窗口合并、固定驻留和拖拽排序均遵循 DDE 15 规则；点击音量、Wi-Fi、蓝牙、电池、日历或 USB 模块时，弹出指向对应图标的带箭头毛玻璃气泡。
- **应用启动器。** 全屏模式在预模糊壁纸上平铺应用网格，支持左侧 11 类应用导航，打开期间任务栏仍可正常操作。迷你模式紧贴任务栏弹出，支持两级分类浏览与常用目录直达。两种模式均支持直接打字搜索应用、已打开窗口、系统设置、剪贴板历史、表情符号、四则运算与 Shell 命令。
- **控制中心与设置。** 从屏幕右侧滑出 408 px 宽的抽屉面板。默认首页展示按日期分段、按同一应用折叠的通知列表；底部集成可收起的分页快捷控制区，包含天气、媒体播放、系统监控表盘、音量与亮度滑条，以及最多 10 个带文字标签的快捷开关。点击齿轮或模块格子即可进入带 56 px 左侧图标导航条的设置视图。
- **锁屏与关机界面。** 锁屏以预模糊壁纸为背景，底部展示大号时钟、日期、媒体控制与电源入口，中央提供头像、密码或指纹验证，以及密码错误与大写锁定提示。关机界面在屏幕中央排开 140x140 的电源操作按钮（关机、重启、待机、休眠、锁定、注销、重启到 UEFI），支持方向键与数字键快捷选择。
- **OSD、通知气泡与权限认证。** 调节音量、亮度或切换锁定键时，屏幕底部居中浮现 140x140 的 OSD 方块，连续调节时就地更新数值而不重播动画。新通知以 300 px 宽的气泡在右上角排队呈现。需要管理员权限的操作会直接弹出 DDE 风格的 Polkit 密码对话框，并自动将临时 systemd 单元名解析为实际执行的命令。

---

## 快速开始

### 运行环境

- **Wayland 合成器**：Niri 或 Sway
- **[quickshell-nosd fork](https://github.com/ShineBreaker/quickshell-nosd)**：0.3.x；已发布运行时必须使用包含 `Quickshell.Services.Keyring` 的 fork，上游 `quickshell` 仅用于显式兼容性检查
- **`nosd-daemon`**：Safe Rust 核心守护进程，shell 启动时自动拉起（socket 在 `$XDG_RUNTIME_DIR/nosdshell/daemon.sock`）；缺失时 shell 无法连接，是硬依赖
- **QML 桥 `Nosd.Core 1.0`**：`packages/nosdshell/bridge/` 构建的 Qt6 插件，同样不可缺。Guix/Nix 包安装到 `lib/qt6/qml/Nosd/Core`；自行构建时产物在 `bridge/build/qml/Nosd/Core`，需把 `bridge/build/qml` 加入 `QML_IMPORT_PATH`
- **图标主题**：推荐 Papirus 或 deepin
- **可选命令行工具**（缺失时仅对应功能不可用）：`ddcutil`（外接显示器亮度）、`wlsunset`（夜间模式）、`fastfetch`（关于页系统摘要）、`khal`（Khal 日历）、`wtype`（剪贴板粘贴）；可选 D-Bus 服务：`power-profiles-daemon`（电源模式）、UDisks2（USB 存储）。各工具用途见 [`CREDITS.md`](../../../docs/nosd/shell/CREDITS.md)

### 安装与运行

#### Guix

分发设施在独立的 [nosd-pkgs](https://github.com/nosDshell/nosd-pkgs) 仓库——它同时是 Guix channel 与 Nix flake，提供 nosdshell（连同 `nosd-daemon` 守护进程与 `Nosd.Core` QML 桥）、quickshell-nosd fork 与全部主题包。在 `~/.config/guix/channels.scm` 中加入：

```scheme
(cons* (channel
        (name 'nosd)
        (url "https://github.com/nosDshell/nosd-pkgs")
        (branch "main")
        (introduction
         (make-channel-introduction
          "ffed3941b88829b250a67ce6f8ff0fc6c5d189a0"
          (openpgp-fingerprint
           "62711D5E9CCDEC6907CADBF88637132222571907"))))
       %default-channels)
```

然后 `guix pull` 并安装：`guix install nosdshell`。

开发态构建（打包当前工作区而非远端提交）：在 `packages/nosdshell`
下跑 `just build`；等价于在仓库根跑
`guix build -L "$PWD/modules" -e "(@@ (monorepo packages nosd) nosdshell)"`。

#### Nix / NixOS

`nosd-pkgs` 的 flake 提供软件包 `packages.<system>.nosdshell`、overlay `overlays.default`、Home Manager 模块 `homeModules.default`（`programs.nosdshell`）与 NixOS 模块 `nixosModules.default`（`services.nosdshell`）。

NixOS（在你的 flake 里）：

```nix
{
  inputs.nosd-pkgs.url = "github:nosDshell/nosd-pkgs";

  outputs = { nixpkgs, nosd-pkgs, ... }: {
    nixosConfigurations.<主机名> = nixpkgs.lib.nixosSystem {
      modules = [
        nosd-pkgs.nixosModules.default
        { services.nosdshell.enable = true; }
      ];
    };
  };
}
```

Home Manager：

```nix
{
  inputs.nosd-pkgs.url = "github:nosDshell/nosd-pkgs";

  outputs = { home-manager, nosd-pkgs, ... }: {
    homeConfigurations.<用户名> = home-manager.lib.homeManagerConfiguration {
      modules = [
        nosd-pkgs.homeModules.default
        { programs.nosdshell.enable = true; }
      ];
    };
  };
}
```

临时试用不改配置：`nix run github:nosDshell/nosd-pkgs`。

#### 其他发行版

克隆本仓库，先在 `packages/nosdshell` 下跑 `just tools` 构建守护进程与 QML 桥（`rust/target/release/nosd-daemon` 与 `bridge/build`），并把 `bridge/build/qml` 加入 `QML_IMPORT_PATH`，再执行 `qs -p packages/nosdshell` 启动。守护进程由 shell 自动拉起；缺 `Nosd.Core` 桥时 shell 无法启动。

安装完成后，可执行 `nosdshell --version` 查看当前 shell 与 Quickshell 版本。`bash`、`zsh` 与 `fish` 的命令行补全脚本随包安装至标准目录，新开终端即可生效。

---

## 本仓是 monorepo

nosd 仓同时管理 shell 本体与全部周边主题，用一份 UI 契约保证各端界面一致。组件各自独立版本、独立发版：

| 目录 | 组件 | 说明 | 独立发版 tag |
|---|---|---|---|
| [`packages/nosdshell`](packages/nosdshell/README.md) | nosdshell | Noctalia v4 分叉，DDE 15 呈现层的 Quickshell/QML shell，含 `nosd-daemon` 守护进程与 `Nosd.Core` QML 桥 | `nosdshell-v*` |
| [`packages/nosd-gtk-theme`](packages/nosd-gtk-theme/README.md) | nosd GTK 主题 | `nosd` / `nosd-dark`，GTK 2/3/4（含 libadwaita） | `nosd-gtk-theme-v*` |
| [`packages/nosd-kvantum-theme`](packages/nosd-kvantum-theme/README.md) | nosd Kvantum 主题 | `nosd` / `nosdDark`，与 shell 共用统一令牌生成 | `nosd-kvantum-theme-v*` |
| [`packages/fcitx5-theme-nosd`](packages/fcitx5-theme-nosd/README.md) | fcitx5 主题 | `nosd` / `nosd-dark` 输入法皮肤 | `fcitx5-theme-nosd-v*` |

不在本仓：[`quickshell-nosd`](https://github.com/ShineBreaker/quickshell-nosd)（quickshell fork，独立仓）、[`nosd-pkgs`](https://github.com/nosDshell/nosd-pkgs)（Guix channel + Nix flake 分发）。

### UI 一致性契约

[`spec/tokens.toml`](spec/tokens.toml) 声明跨组件令牌（4 px 格式塔间距阶梯 /
圆角 / 边框 / 控件几何 / 叠加面 / 色彩），[`tools/gen-themes.py`](tools/gen-themes.py)
据此生成 GTK3/GTK4 与 Kvantum 全套主题及运行时模板，[`tools/check-tokens.py`](tools/check-tokens.py)
与 `tools/theme-audit/theme-audit.py` 校验各端实现与像素表现不漂移：

```sh
python3 tools/gen-themes.py --check
python3 tools/check-tokens.py .
```

改数值的流程：[`docs/nosd/shell/DESIGN.md`](../../../docs/nosd/shell/DESIGN.md)（可读权威）
→ `spec/tokens.toml` → Shell 与 `python3 tools/gen-themes.py` 派生产物，同提交落地。

### 发版

各组件独立发版：tag `<component>-v<version>` 由总 Release workflow 按组件路由到对应构建 profile
（`.github/workflows/release.yml` → `tools/release/build.py`）。
流程细节见 [`docs/nosd/shell/RELEASE.md`](../../../docs/nosd/shell/RELEASE.md)
与 [`docs/nosd/adr/0001`](../../../docs/nosd/adr/0001-monorepo.md)。

### 开发与验证

shell 的常用开发命令封装在 `packages/nosdshell/justfile`：

| 目标 | 命令 |
|---|---|
| 静态检查（配置键、翻译、动效、QML 语法） | `packages/nosdshell/Scripts/dev/lint.sh [--changed]` |
| 在隔离环境中运行并自动截图验证 | `packages/nosdshell/Scripts/test/verify.sh <名字>` |
| 启动与面板开合性能基准测试 | `packages/nosdshell/Scripts/test/bench.sh` |

工程架构与维护规范见 [`packages/nosdshell/AGENTS.md`](packages/nosdshell/AGENTS.md)；
仓库级约定见 [`AGENTS.md`](AGENTS.md)。

---

## 文档导航

- **[Wiki 文档站](https://shinebreaker.github.io/nosd/shell/legacy/)**：完整托管上游 Noctalia v4 文档存档（安装配置、主题模板、插件开发、IPC 接口参考）。
- **[`docs/nosd/shell/DESIGN.md`](../../../docs/nosd/shell/DESIGN.md)**：DDE 15 视觉与交互设计规范，所有界面表现以该规范为准。
- **[`AGENTS.md`](packages/nosdshell/AGENTS.md)**：shell 工程规范，按任务类型关联 [`CODING_STANDARDS.md`](../../../docs/nosd/shell/CODING_STANDARDS.md)、[`DEBUGGING.md`](../../../docs/nosd/shell/DEBUGGING.md) 与 [`TOOLS.md`](../../../docs/nosd/shell/TOOLS.md)。
- **[`CHANGELOG.md`](packages/nosdshell/CHANGELOG.md)** 与 **[`docs/nosd/shell/RELEASE.md`](../../../docs/nosd/shell/RELEASE.md)**：版本演进记录与发版流程。

---

## 许可证

各组件独立许可：nosdshell 与 GTK/Kvantum 主题为 GPL-3.0
（[`packages/nosdshell/LICENSE`](packages/nosdshell/LICENSE)），
继承自上游 Noctalia 的代码保留 MIT
（[`packages/nosdshell/LICENSE-MIT`](packages/nosdshell/LICENSE-MIT)），
fcitx5 主题为 CC BY-SA 4.0。许可证文本见
[`LICENSES/`](LICENSES)；文件级标注见 [`.reuse/dep5`](.reuse/dep5)。

## 致谢

- **[Noctalia](https://github.com/noctalia-dev/noctalia-shell)**：提供本项目的功能内核（v4 分支），其 v4 文档存档托管于本项目 Wiki。
- **[GXDE-OS](https://github.com/GXDE-OS)**：DDE 15 的社区维护版本，提供设计规范中的源码级数值依据。默认壁纸 `deepin15-desktop.jpg` 取自其壁纸仓库（CC-BY-3.0 © UnionTech）。
- **deepin / DDE 15**：这套经典桌面视觉与交互语言的原作者。

完整致谢与第三方依赖说明见 [`CREDITS.md`](../../../docs/nosd/shell/CREDITS.md)。
