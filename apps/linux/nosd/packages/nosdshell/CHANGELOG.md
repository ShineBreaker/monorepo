# Changelog

每次发版时，本文件中对应版本的条目就是 GitHub Release 的正文（流程见 `docs/nosd/shell/RELEASE.md`）。
日常开发把变化记在 `[Unreleased]` 下，发版时改成新版号并写上日期。

条目结构（自 v1.1.1 起）分三部分。开头一段面向用户的简介，可以带宣传口吻，用一两句话概括本次全部改动。
然后是一条 `---` 分割线。正文按类别列出做了什么，每条引用相关 commit，不复述实现细节。

格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，tag 命名为 `v<版号>`。

## [Unreleased]

nosDshell 的运行时内核迁入 Safe Rust：统一守护进程 `nosd-daemon` 经 UDS 承接系统状态采集、搜索、成像、主题渲染与配置迁移，QML 经极薄 Qt6 C++ 桥 `Nosd.Core 1.0` 直连原生状态与列表；同步完成 QML 懒加载、列表虚拟化、FBO 瘦身与第三方插件框架大清洗。隔离无头 Sway（llvmpipe 软件渲染，3 轮中位数）实测空载 CPU 从 1.64% 降到 0.15%，空闲 RSS 从 628.8–659.6 MB 降到 245.2 MB，常驻子进程从 3+ 降到 1。

---

### 变更

- **Safe Rust 内核与 Qt 桥**：新增零依赖 RFC 8949 CBOR 协议库 `nosd-protocol` 与统一守护进程 `nosd-daemon`（13 个原生域 + `nosdctl` 诊断 CLI + `theme`/helper 子命令），全线 `#![forbid(unsafe_code)]`；新增 Qt6 C++20 QML 插件 `Nosd.Core 1.0`（`NosdCore.topic` / `listModel` / `call`），QML 直接绑定原生状态与增量列表模型。
- **原生系统服务**：Wi-Fi/VPN 改由 NetworkManager D-Bus 原生交互，蓝牙改由 BlueZ D-Bus 原生交互，合成器收敛为 Niri + Sway 原生状态机；系统监控、硬件/电源/存储、日历（EDS/Khal）、天气、字体、通知、剪贴板历史（Wayland data-control）与音频频谱（Pulse）均由 `nosd-daemon` 原生域提供。
- **成像、搜索与主题**：壁纸索引、缩略图/预模糊缓存、通知图标缓存、应用/设置/Emoji 搜索、配色提取与模板渲染（`theme.render_templates`）全部在 daemon 进程内完成，不再 fork 外部图像/搜索/主题工具。
- **配置迁移与国际化**：原 QML 设置迁移链（v27–v87）迁至 `rust/crates/nosd-daemon/src/config/migrations.rs`，配置经 daemon 原子落盘并 inotify 热重载；i18n 翻译包由 daemon 提供。
- **QML 渲染层瘦身**：主屏面板懒加载并在关闭后卸载重型面板；动态列表改用 `ListView` / `GridView` 虚拟化直绑 `NosdListModel`；空闲 FBO 层门控与 `Image.sourceSize` 有界化；`IconsTabler.qml` 从 6,206 行（209 KB）裁剪到 615 行（19 KB），`lint.sh` 覆盖文件从 489+ 降到 414。

### 性能

- 隔离无头 Sway（llvmpipe 软件渲染；`Scripts/test/bench.sh` 3 轮中位数）：空载 CPU 1.64% → **0.15%**（shell 进程树 0.45%）；空闲 RSS 628.8–659.6 MB → **245.2 MB**（-61% 至 -63%）；空闲 PSS 522.0–552.8 MB → **181.8 MB**（-65% 至 -67%）；空闲 Swap **0.0 MB**；启动耗时 1637 ms → **1323 ms**（-19.2%）；面板开合 234 ms → **216 ms**；常驻子进程 3+ → **1**（仅 `nosd-daemon`，0 后台轮询 fork）；QML 告警数 **0**。
- `nosd-daemon` 独立资源与延迟（隔离实测）：空载 `VmRSS` **14.7 MiB**（`VmSwap=0`），活跃查询后 **15.8 MiB**；`nosdctl` 端到端中位数（含 1.23 ms CLI 进程启动）：`core.ping` **1.58 ms**、`search.query` **1.67 ms**（净查询+IPC ~0.44 ms）、`sysstat` 首条快照 **1.65 ms**。
- Guix 闭包（`guix size nosdshell`）：3294.3 MiB / 562 项 → **3177.8 MiB / 535 项**（-116.5 MiB，-27 项），并移除 16 项废弃输入/wrapper `PATH`（含 `nmcli`、`bluetoothctl`、`brightnessctl`、`cava`、`cliphist`、`wl-clipboard`、`convert`、`fc-list`、`elogind-inhibit`、`python3`、`which` 等）。

### 移除

- 删除 Noctalia 第三方插件框架（`Services/Plugins/`、`Assets/Plugins/` 及设置页插件子页），内置 `UsbDrive` 取代原 `usb-drive-manager` 插件。
- 删除 `Services/System/ProgramCheckerService.qml`，外部程序探测迁入 `nosd-daemon` 的 `hardware.host`。
- 删除旧独立工具包 `tools/nosd-blur`、`tools/nosd-helpers`、`tools/nosd-theme`，能力并入 `nosd-daemon` 与 `bridge/`。
- 删除 `Commons/Migrations/` QML 迁移目录与迁移注册表，统一由 Rust 迁移承载；移除旧合成器（Hyprland/Labwc/Mango 等）后端与模板。
- 设置项移除与迁移清单见 `docs/nosd/shell/DESIGN.md` §6.1。

### 验证

- Rust workspace `cargo test --offline --locked --workspace` 346 passed / 0 failed / 1 ignored，`cargo clippy --workspace --all-targets -- -D warnings` 0 error / 0 warning；Qt6 桥 CTest 4/4 passed；`Scripts/dev/lint.sh` 414 files / 0 errors；隔离 Sway `verify.sh` 全矩阵 0 FAIL、`motion.sh` 19/19 `monotonic:true`；隔离嵌套 Niri 协议链验证通过（`compositor.state backend="niri"`，`niri msg` fork = 0）；`guix build -L modules nosd-daemon nosd-qml-bridge nosdshell` 全绿。

## [1.8.4] - 2026-12-27

补齐本机已安装的可自定义主题软件的内置模板，并按官方接口修正 Flea 与 Emacs：Flea 的配色/界面配方改走官方读取路径与键名，Emacs 主题统一落到 `$XDG_CONFIG_HOME/emacs/theme/`；新增 Guix Center、bot-glance、Alma、Pi Agent、GitUI、fish 与 Atuin 模板，社区目录同步本机探测规则，并补上 Alma 的 REST 主题落地。

---

### 新功能

- **内置模板扩展**：Guix Center 的 MD3 角色注入、bot-glance 的 base24 自定义配色、Alma 的 base30/base16 深浅自定义主题（经 REST API 落地）、Pi Agent 的用户主题（XDG 路径）、GitUI 的 RON/tmTheme、fish 主题与 Atuin 用户主题（01e55131、f369f6ba）。
- **社区模板探测**：ungoogled-chromium 兼容 Guix 的 `chromium` 二进制与 `~/.config/chromium`；pi-agent 由内置 XDG 版本接替（01e55131）。

### 修复

- **Flea 主题接口**：`colors.toml` 走 `$XDG_CONFIG_HOME/flea/colors.toml`（Omarchy 状态缺失时的官方首选），`shell.toml` 改写到 Flea 实际读取的用户级 `~/.config/omarchy/shell.toml`；删除解析器不认识的 wash 键，只保留 `[font]` / `[controls]` 官方键（01e55131）。
- **Emacs 主题落点**：主题固定输出到 `$XDG_CONFIG_HOME/emacs/theme/nosdshell-theme.el`，不再按 doom/modern/traditional 客户端目录分发；`emacs-apply.sh` 同时支持 `emacsclient` 与 `neomacsclient`（01e55131）。
- **bot-glance 模板更名**：模板 id、输出路径与 apply 脚本从 dsh-glance 同步为 bot-glance（aa92bae9）。
- **测试环境**：Guix 后端的 `guix shell` 增加 `-L modules`——`quickshell-nosd-git` 是 monorepo `modules/` 里的公开开发包，jeans channel 中的同名 fork 定义是私有的；`verify.sh` 场景恢复可运行（f369f6ba）。

## [1.8.3] - 2026-12-22

统一设置面板的控件构造与列表校验：修复重复 ID 和索引漂移导致的 lint 失败与搜索误筛，并对齐 GTK 控件的悬停、选中状态。

---

### 修复

- **设置列表与主题校验**：设置项条件去重后重建搜索索引，清理设置页重复 ID 与索引漂移；motion 曲线运行时探针补齐 Qt 导入路径解析和超时提示，主题审计在缺少滚动条滑块采样时明确报错（49a4f15e）。
- **设置控件与 GTK 主题**：各设置页统一使用 `NSettingsGroup` / `NDccRow` 等公共构造，新增 `check-settings-construction.py` 守卫；同步校正 GTK3/GTK4 主题中 entry、spinbutton、combobox、switch 与 check/radio 的悬停和选中配色（05faa7b5）。

## [1.8.2] - 2026-12-20

修复内置文档与社区模板的图片链接：生成脚本保留并改写图片引用，图片随仓库分发，不再依赖失效的外链。

---

### 修复

- **内置文档图片链接**：`Scripts/docs/vendor-legacy-docs.py` 复制本地 Markdown 图片资源并改写相对路径，恢复 `docs/legacy` 中 discord、steam、gtk-qt 等页面的截图显示（e95764e4）。
- **社区模板图片链接**：`Scripts/dev/sync-community-templates.py` 把模板 README 的相对图片引用改写为钉版本的上游原始地址（e95764e4）。
- **回归测试**：新增 `Scripts/test/test-vendor-doc-images.py` 覆盖两份脚本的图片复制与改写行为（e95764e4）。

## [1.8.1] - 2026-12-19

源码并入 `ShineBreaker/monorepo` 后的首个版本，界面与行为与 1.8.0 相同。

---

### 变更

- **仓库迁移**：nosd 的源码改在 `ShineBreaker/monorepo` 的 `apps/linux/nosd` 下维护，发版 tag 仍为 `nosdshell-v*`；各项目的 agent skill 集中到 monorepo 仓库根（2b1a15c6）。
- **开发期 Guix 定义**搬进 monorepo 仓库根的 `modules/monorepo/packages/`，项目内的 `guix.scm` 随之删除，`justfile` 与测试夹具改指新位置（75d62c79）。
- **遗留文档对齐**：`docs/legacy` 的抓取脚本修正 FAQ 源句匹配并恢复 `quickshell-nosd-git` 包名，重新生成后零差异（babce615）。

## [1.8.0] - 2026-12-18

这一版把 nosDshell 的界面体系收敛到 4 px 格式塔间距阶梯与单一令牌源（`spec/tokens.toml`）：Shell、GTK3/GTK4 与 Kvantum 三端由生成器统一产出，并补齐 accentOverride 透传、深浅主题切换与 22 角色调色板对齐。

---

### 变更

- 建立全量 4 px 格式塔间距阶梯与统一令牌契约（`spec/tokens.toml`、`DESIGN.md`、`Style.qml`、`Colors.qml`），清理全部旧版 `radius*` 别名与硬编码绕过，并在 `check-raw-values.py` 增设 4 px 与旧圆角静态护栏：[`430c18528`](https://github.com/nosDshell/nosd/commit/430c185280c7b9136ccb2cbd8b2f7687fcd3afb0)
- 对齐 shell 的 4 px 令牌与公共控件，收敛模块里的旧圆角与绕过令牌写法：[`0dc875d1c`](https://github.com/nosDshell/nosd/commit/0dc875d1cad93766e244c9b6aa9f1156e0900256)、[`77ff0107a`](https://github.com/nosDshell/nosd/commit/77ff0107a7009547b9dc99ab9b1463364f44624b)
- 重建 GTK3/GTK4（`gtk3.css` / `gtk4.css` 模板）与 Kvantum 模板（`kvantum-nosd.{svg,kvconfig}` / `kvantum-nosd-dark.{svg,kvconfig}`），全面替代旧 `kvantum-colloid.*`，统一由 `tools/gen-themes.py` 从 `spec/tokens.toml` 单源生成：[`83c9fe157`](https://github.com/nosDshell/nosd/commit/83c9fe15796e7a335ee0d54135dae5531433c070)、[`28bff6430`](https://github.com/nosDshell/nosd/commit/28bff6430a954c11a380ec2eed8c80b0747122f7)
- `nosd-theme` 增加 `--accent-override`、`nosd-helpers` 修复 `gtk_refresh` 深浅主题镜像切换、`qtct.conf` 对齐全 22 角色调色板与 38% 禁用态：[`1b4fb8fda`](https://github.com/nosDshell/nosd/commit/1b4fb8fdabcb395cbc81c89b99c25cefe4fdfaaf)
- 升级全量令牌/主题校验与四列视觉验收，并同步设计文档：[`511472843`](https://github.com/nosDshell/nosd/commit/511472843fc14807fc8ab764cc1fe46f018ae24f)

## [1.7.8] - 2026-12-05

这一版把主题模板接进上游社区生态：支持的应用从原来的几十个扩到一百多个，模板页按「已安装 / 未安装」分区，PATH 里探测到的应用直接可点，未安装的支持项收进默认折叠的清单；nosd-theme 同时补齐上游 v5 清单格式与终端 ANSI 色合成，社区终端主题也能生成完整配色。

---

### 新功能

- 模板页按已安装/未安装分区重设计：[`eefc83fc7`](https://github.com/nosDshell/nosd/commit/eefc83fc708abb0dab3377332589eb24aa71df5c)
- vendored 上游社区模板目录：[`6ca90900c`](https://github.com/nosDshell/nosd/commit/6ca90900cd671d08fdc2ddf01e1b6c61481d7973)
- 兼容上游 v5 清单：[`cae8bde79`](https://github.com/nosDshell/nosd/commit/cae8bde79dca6a7cb8d881b6afcf4630fac651b1)

### 重构

- 共用启动器的桌面应用夹具：[`2a277a139`](https://github.com/nosDshell/nosd/commit/2a277a13980ef71d6e726c0fb7d3b0ee14d480e5)
- 合并变体共用的控件样式：[`8de679442`](https://github.com/nosDshell/nosd/commit/8de679442f0196416b77294ab9dfb539162d859d)

### 性能

- 共用按首次出现顺序统计的颜色直方图：[`3621709c9`](https://github.com/nosDshell/nosd/commit/3621709c940cc71e6c379eeffbe3a997307e1b31)
- 对每份 GTK 样式只解析一次：[`91714a128`](https://github.com/nosDshell/nosd/commit/91714a128cb1f37d319cb21bdb4f0c796d8f11c4)

## [1.7.7.5] - 2026-11-29

这一版集中加固启动器、服务生命周期、壁纸与图片缓存，也修好了标签页初始化与设置响应；测试环境统一改用 nosDshell 的 Quickshell fork，让验证链更贴近实际运行。

---

### 修复

- harden nested niri runtime selection：[`52db8ed14`](https://github.com/nosDshell/nosd/commit/52db8ed14e2b730db9060be14fb73e7b7c1855a7)
- keep stacked tab groups reactive：[`3d683a2c5`](https://github.com/nosDshell/nosd/commit/3d683a2c5b29b86b5a430f73b5d8b9d87216e1e1)
- guard deferred tab bar signal wiring：[`ca51f9cdb`](https://github.com/nosDshell/nosd/commit/ca51f9cdb7d0f5611b40bd8f89ab83ea85a5d653)
- align lint and nested niri with fork runtime：[`da7bdd7c0`](https://github.com/nosDshell/nosd/commit/da7bdd7c0ace5a028de2bdb7fb96958670d80331)
- resolve locked nixpkgs path from flake：[`cc1b2ceb6`](https://github.com/nosDshell/nosd/commit/cc1b2ceb6b512a4b3d3d8a9d9104badb7d961759)
- pass screen to wallpaper IPC：[`7483b8ab2`](https://github.com/nosDshell/nosd/commit/7483b8ab282f6eb27698bf59e767ff6afe331a1d)
- defer tab view initialization through timer：[`ab8ea58d2`](https://github.com/nosDshell/nosd/commit/ab8ea58d2d8dac0548d703983129ac27da88cb4b)
- preserve deferred tab view context：[`1c14ae239`](https://github.com/nosDshell/nosd/commit/1c14ae2394b9920251f908d5404ccdd4cf782c3b)
- use fork runtime in Nix backend：[`9e2c44319`](https://github.com/nosDshell/nosd/commit/9e2c443198bd3c4f44707960c70136a33d86ec40)
- close plugin providers and harden cache writes：[`858dd2bc9`](https://github.com/nosDshell/nosd/commit/858dd2bc98485718f7169e2ec293abbd0a33cd62)
- isolate launcher providers and cache keys：[`8ff4ee5d6`](https://github.com/nosDshell/nosd/commit/8ff4ee5d63f8e0a0521387691784f692d541bef9)
- harden launcher and service lifetimes：[`7033cffec`](https://github.com/nosDshell/nosd/commit/7033cffec68eb4fda3d4ac4a541f29cb1f4413b3)
- restore benchmark startup：[`6ac752115`](https://github.com/nosDshell/nosd/commit/6ac752115c00b6ad5d811219381121fcc0a1eaa6)
- preserve active scan reference：[`5d0c8ca99`](https://github.com/nosDshell/nosd/commit/5d0c8ca99a4bdfab4d906c2b683bc85f4685a47f)
- cancel stale scans：[`db5379131`](https://github.com/nosDshell/nosd/commit/db53791318b46bb2d30dd0dd039d8e502e28a2cd)
- bound image cache and lint working directory：[`2b9ac32e8`](https://github.com/nosDshell/nosd/commit/2b9ac32e8f567745dbc430c117092fa5005e4090)

### 性能

- coalesce app reloads and harden cache processes：[`9acafa91c`](https://github.com/nosDshell/nosd/commit/9acafa91c0b7310262c7bba6102fc916460eba66)
- batch changed-file lint lookup：[`fbf6aaee3`](https://github.com/nosDshell/nosd/commit/fbf6aaee382e424e047441487dead42de17be106)

### 文档

- describe quickshell nosd runtime：[`6ab3b7a6d`](https://github.com/nosDshell/nosd/commit/6ab3b7a6dfddf2b162d0d1716d4a8301d77cfca0)
- document fork runtime requirement：[`63499502e`](https://github.com/nosDshell/nosd/commit/63499502eed4749533da0ff7e829b4fde141ddc1)
- 修正 1.7.7.4 的提交链接：[`630c09561`](https://github.com/nosDshell/nosd/commit/630c09561bc05a1436545dd18ad5ddfdaa21bfa6)

## [1.7.7.4] - 2026-11-21

Kvantum 激活标签页的高亮重新浮现：状态面从与底色相同的实色改为前景叠加，并补上守护这条规则的契约与审计基准。

---

### 修复

- 修复激活 tab 高亮消失：[`523b9b16e`](https://github.com/nosDshell/nosd/commit/523b9b16e)

### 文档

- 契约基准落档 + 审计重定向到 adw-gtk3：[`ae71a47fa`](https://github.com/nosDshell/nosd/commit/ae71a47fa)

### 工程

- 发布脚本接受多段点分版号，四段版本线不再被三段校验挡住：[`61af78b03`](https://github.com/nosDshell/nosd/commit/61af78b03)

## [1.7.7.3] - 2026-11-17

Kvantum 自动染色与 adw-gtk3 逐像素对齐：控件状态层统一为前景叠加语义，菜单悬停、按钮选中/按下、列表选中态的颜色全部收敛。

### 修复

- 控件状态层从 black×α 暗洗改为 on_surface×α 前景叠加（暗态提亮、亮态压暗），accent 面文字统一 on_primary，Qt 调色板 base/light/button 收敛 surface（fcbd1fed8）。
- 工具栏 toolbutton 的 checked/pressed 面收敛回前景弱叠加，不再渲染成 accent 色块（e2b4ebff0）。
- 修正 itemview 状态语义：聚焦视图中的选中行（`-pressed` 元素）渲染 accent，与 GTK `view:selected` 一致（5d10429a5）。
- 菜单与 menubar 悬停回退为前景 10% 叠加，与 GTK `menuitem:hover` 一致（d8faa6dc1）。
- 按钮/工具按钮态层按 adw-gtk3 的 mix 梯档校准：常态 0.10、悬停 0.15、按下/选中 0.30，与 GTK 实测像素一致（b29b253fe）。
- 主题审计工具跟上模板改名，修正 Qt 探针的假 hover/焦点采样与 transient 滚动条采样（fcbd1fed8）。

## [1.7.7.2] - 2026-11-17

Qt 控件主题同步上游 Colloid，修掉 pcmanfm-qt 的灰底与直角标签；控件圆角按 adw-gtk3 对齐。

### 变更

- Kvantum 形状来源换成上游 Colloid（vinceliuice/Colloid-kde），主题名保持
  `KvLibadwaita` 不变；`nosd-kvantum-theme` 素材同步为上游 `Kvantum/Colloid/` 原样。
- 圆角按 adw-gtk3 对齐：按钮/输入框/下拉框 9px、菜单 10px、菜单项 6px、ToolTip 8px；
  菜单项内边距收紧（上下 6px、文字左右 8px）。
- 禁用 Kvantum 焦点框：上游没有 `focus` 图形，回落的内置直角虚框与圆角控件不协调。
- Qt 调色板 `base` 从 `overlay_field` 改为 `surface_container_lowest`：pcmanfm-qt
  等 Qt 应用的图标视图与侧栏不再发灰。

## [1.7.7.1] - 2026-11-16

Kvantum 主题改用上游形状，本仓只负责把调色板注入模板。

### 变更

- Kvantum 模板换成由上游 KvLibadwaita 草稿版生成的
  `kvantum-kvlibadwaita.{svg,kvconfig}`；主题名与上游一致，
  `ThemeCatalog` 输出改为 `~/.config/Kvantum/<上游主题名>/`。
- 分发包 `nosd-kvantum-theme` 同步为上游 src 原样（GPL-3.0-only）。
- `check-tokens` 不再校验 Kvantum 控件几何（形状不由本仓控制），
  保留 `[GeneralColors]` 与 SVG 良构检查。

### 升级注意

- 需把 `~/.config/Kvantum/kvantum.kvconfig` 的 `theme` 改为新主题名，
  然后重启 Qt 应用；旧的 `~/.config/Kvantum/nosd/` 可以删除。


## [1.7.7] - 2026-11-16

这一版把 nosDshell 搬进 monorepo，并让应用主题与壳层界面真正浑然一体：GTK/Kvantum/fcitx5 主题更名 nosd 并与设置页一比一对齐，同时修掉了让 accent 墨水色恒黑的信号处理器命名冲突。

---

### 新功能

- 应用主题对齐 shell 控件契约（设置控件族 + 菜单/弹层/提示框，DESIGN §8）：[`19499abc1`](https://github.com/nosDshell/nosD/commit/19499abc18110168853985f6056d983c5bc24657)、[`8d3758a51`](https://github.com/nosDshell/nosD/commit/8d3758a5120e9178999de7d60229d7677de03e8a)
- 叠加梯与控件几何机器可读契约 + DESIGN §8 应用主题映射：[`1f1ea1581`](https://github.com/nosDshell/nosD/commit/1f1ea1581b98cf6111727acf694f6115889d2c60)
- 控件面接入壳层叠加梯（nosd-theme 派生 overlay_* 键）：[`69cc33849`](https://github.com/nosDshell/nosD/commit/69cc338497d5c1be83b7b0857d57cb3e4ae70fde)
- Flea 文件管理器主题模板：[`1ff769343`](https://github.com/nosDshell/nosD/commit/1ff7693436b1e25b56727eab77909e8ea06f15d1)
- onX/X 同名碰撞 lint 护栏（信号处理器名遮蔽检测）：[`a07d51d05`](https://github.com/nosDshell/nosD/commit/a07d51d052c0b200e28e8d66d9c7d3932c7a6b95)

### 修复

- onAccent 改名 onPrimary——信号处理器命名冲突致颜色恒黑：[`087b3a0a9`](https://github.com/nosDshell/nosD/commit/087b3a0a9b549c243fc7c0797f5e4e6062ebdd80)
- 滚动条滑块接入叠加梯 indicator 档：[`c04653fe8`](https://github.com/nosDshell/nosD/commit/c04653fe8e8682012f7602d1d606ed736095dbcf)
- 控件级几何与状态按令牌收敛对齐 shell：[`6ef25e055`](https://github.com/nosDshell/nosD/commit/6ef25e0554d111d4511de357743d134ddae24f37)

### 重构

- monorepo 布局——shell 整体移入 packages/nosdshell/：[`dd0620e4d`](https://github.com/nosDshell/nosD/commit/dd0620e4df75e9a7195f6e70a2a95a1a9db2209e)
- monorepo 适配——组件版本/发布/CI/文档全部就位：[`a3a985e47`](https://github.com/nosDshell/nosD/commit/a3a985e475fa7cc8a698c30984716e0195b0a9b8)

## [1.7.6.1] - 2026-11-14

修掉 gtk-refresh 取 GTK 主题名时对 darkman 配置的依赖：改用标准的 GTK settings.ini，不用 darkman 的系统也能正确同步明暗主题。

---

### 修复

- gtk-refresh 主题名改读 settings.ini，不再依赖 darkman 配置：[`93af58a460`](https://github.com/nosDshell/nosDshell/commit/93af58a46904a699dc8a5562411595954c071da1)

## [1.7.6] - 2026-11-09

这版把藏在交互层的老毛病一次拔掉：挂件设置在写入后立刻生效、开关整行可点，电池面板的电源模式与性能模式开关终于接通了真正的行为；同时面板的隐式生命周期收进了可机读的显式状态机，智能体可以直接读出每个面板正处于哪一相。

---

### 新功能

- explicit state-machine primitives for shell lifecycles：[`9f11d198`](https://github.com/ShineBreaker/nosDshell/commit/9f11d19838b522ff92635e306f6299ece1e3ef46)
- add check-raw-values guard, tokenize raw colors and sizes：[`7b3d70b1`](https://github.com/ShineBreaker/nosDshell/commit/7b3d70b1fbcf3984328b667dcb06223aa79967f4)
- 仓库内 skill 补齐 nosDshell 调试参考并允许 references 入库：[`1d26181c`](https://github.com/ShineBreaker/nosDshell/commit/1d26181c0f539ca238595dcd52719e10e120e669)

### 修复

- labelled NToggle rows toggle on full-row click：[`bb872fca`](https://github.com/ShineBreaker/nosDshell/commit/bb872fca72971bb74f6b6e8fd5c78640be5d4e98)
- reapply widgetProps when settings writes replace widget entries：[`95f9ae9f`](https://github.com/ShineBreaker/nosDshell/commit/95f9ae9f20067c01a84d23277315f76c8a1dcd56)
- pass live widget instance to panel instead of a value snapshot：[`0fcca0b8`](https://github.com/ShineBreaker/nosDshell/commit/0fcca0b8288022d126d9eea126f7941dcb8fede9)

### 重构

- converge lifecycle flags onto NStateMachine：[`19b75fcb`](https://github.com/ShineBreaker/nosDshell/commit/19b75fcbc2bb87d0eb17e15fa31a95cfe83dc382)
- converge session menu + lock screen onto shared machines：[`29a80555`](https://github.com/ShineBreaker/nosDshell/commit/29a80555630c4979aa36618271b6a94a9c834616)
- converge show/hide lifecycle onto NStateMachine：[`c0ba85b6`](https://github.com/ShineBreaker/nosDshell/commit/c0ba85b61cddedd1b1f3390b23d525620a173beb)

### 文档

- document the raw-values guard and nosd:raw-ok escape：[`63dd5d30`](https://github.com/ShineBreaker/nosDshell/commit/63dd5d30023923f5503db66940977f69a7a12b06)
- register state-machine primitives + convergence rule：[`af6eaa76`](https://github.com/ShineBreaker/nosDshell/commit/af6eaa76aace5a3522c9b7b860182bb973f44214)

### 测试

- battery-panel-toggles scene for live widget settings：[`c438af97`](https://github.com/ShineBreaker/nosDshell/commit/c438af97d0793d3464b72e0ac5d09d7bc6865eb9)

## [1.7.5] - 2026-11-08

这版把设置页的版式逐条对齐到 GXDE：组标题从块外收进内容块内，模块间距、返回箭头和导航条图标全部换成从 GXDE 源码量出来的数值，状态栏与桌面挂件的分区编辑器也从芯片云改成了 DDE 列表页。分组行的节奏收进公共件 `NSettingsGroup`，规格固化在 `DESIGN.md` §3.5.4。

---

### 新功能

- add NSettingsGroup, fix clear button, drop color-choice caption：[`13c1708b6`](https://github.com/ShineBreaker/nosDshell/commit/13c1708b6408b8065e40742bd9455f5a3998683d)

### 修复

- provide correct env to run.：[`bfaf1b9c7`](https://github.com/ShineBreaker/nosDshell/commit/bfaf1b9c739a29535ff23d7728a2bbccf365365d)
- frame the account identity block in a row：[`40e38ba1e`](https://github.com/ShineBreaker/nosDshell/commit/40e38ba1e1a431b7d4353bec4551a97e1ed22d52)

### 观感

- render widget zone editors as DDE list pages：[`b872efdb2`](https://github.com/ShineBreaker/nosDshell/commit/b872efdb25a3ec1b67b28c184189cf674af9fd61)
- match GXDE module-view geometry and in-block group heads：[`2483ce7c5`](https://github.com/ShineBreaker/nosDshell/commit/2483ce7c54d6a6e45412f3fe7af5d1a1ab5faf8f)

### 重构

- one group rhythm, no static captions：[`e16a6f977`](https://github.com/ShineBreaker/nosDshell/commit/e16a6f977016a35db2b6eb5cb267c875543975ce)

### 文档

- codify the settings-row rhythm in §3.5.4：[`19cc560ab`](https://github.com/ShineBreaker/nosDshell/commit/19cc560ab4d4f2bb667078bf7ab54831a9f39cba)
- the tag alone publishes the release：[`84afb01f0`](https://github.com/ShineBreaker/nosDshell/commit/84afb01f067bf6959b8f0ec77e1c02673ffcbcd2)

### CI

- stop asking jeans to bump the pin：[`7925022a3`](https://github.com/ShineBreaker/nosDshell/commit/7925022a3613986eb98d73cd17a637c0b25b5b60)

### 工程

- drop keys orphaned by the settings-caption cleanup：[`7ffeb1cab`](https://github.com/ShineBreaker/nosDshell/commit/7ffeb1cabfe33964085b3e8a7850172ae97389b3)

## [1.7.4] - 2026-11-05

这版把壁纸解码拦在屏幕尺寸上。一张 9000×6000 的原图以前会被背景、概览、锁屏和启动器各自解一份，现在统一按屏幕解码：长期挂着的 shell 从 1.3 GiB 降到 755 MiB，换出内存直接归零。

---

### 性能

- decode wallpapers at screen size：[`db254bf24`](https://github.com/ShineBreaker/nosDshell/commit/db254bf2438af5f6ccc304bacff9bbacacb98c19)

## [1.7.3] - 2026-11-03

这版专治内存莫名变高：壁纸纹理、通知闭包、JS 堆和 glibc 分配器四条增长路径一起收口，长期挂着的 shell 不再往 1 GB 爬，换出内存也不再只进不出。quickshell fork 一并推进——自带分配器约束、可编 Qt 6.6，构建矩阵 34 项全绿。

---

### 修复

- disconnect replaced close handlers in updatePopup：[`c6089d28a`](https://github.com/ShineBreaker/nosDshell/commit/c6089d28afe9859ad289d2d151e7833bb0a0dc2c)
- stop retaining every shown wallpaper texture：[`03c5cac47`](https://github.com/ShineBreaker/nosDshell/commit/03c5cac47e8847eb33b0c561d8339b6625123391)

### 观感

- run qmlfmt over Background and NotificationService：[`217a5db30`](https://github.com/ShineBreaker/nosDshell/commit/217a5db30b33c390834dd1bbacac92653a8da0c8)

### 性能

- cap glibc arenas and pin malloc thresholds：[`6205782d1`](https://github.com/ShineBreaker/nosDshell/commit/6205782d140a4cca8e0e1b324bf05cfba6091db0)
- collect the V4 JS heap on a slow cadence：[`4affd7f6a`](https://github.com/ShineBreaker/nosDshell/commit/4affd7f6a5342da218253c0fdb0d6b2ae79ef089)

### CI

- tag 之后的机械步骤交给 workflow：[`cdff4ca25`](https://github.com/ShineBreaker/nosDshell/commit/cdff4ca25b47154e6063d4e5d39c5336a221352c)

### 工程

- advance quickshell-nosd pin to b0a8a7f：[`5313c0039`](https://github.com/ShineBreaker/nosDshell/commit/5313c0039b36d788fca76070ea6949ea22e33aa0)
- bump the jeans channel pin during release：[`ff64db80b`](https://github.com/ShineBreaker/nosDshell/commit/ff64db80b316d36897a9a68ccbfdbb36941211be)

## [1.7.2] - 2026-11-01

niri 的模糊这回盖满整块对话框底板，不再只糊中间一圈；启动器学会在应用注册时即时刷新列表，新装的应用不会再从全屏网格里凭空消失。设置页做了一轮版式收敛：列表头接缝统一为 1 px，蓝牙行改用与 Wi-Fi 相同的悬停操作，控件各归其列，芯片标签不再被空齿轮位吃字。截图全部在带模糊的 niri 桌面上重拍。

---

### 修复

- refresh settings search index and drop orphaned translation keys：[`7f5e194df`](https://github.com/ShineBreaker/nosDshell/commit/7f5e194df36ca56d79c61e9cc4a2ada14c5d2c54)
- publish a new provider map when apps register：[`8c1707c87`](https://github.com/ShineBreaker/nosDshell/commit/8c1707c8770ee47f60c218e055f4cabc7c7d541f)
- stop empty gear slots from eliding chip labels：[`3316e2e09`](https://github.com/ShineBreaker/nosDshell/commit/3316e2e092c6a681457996e217cd170a4e436e08)
- equal chip insets and hide disabled pages：[`237c204b9`](https://github.com/ShineBreaker/nosDshell/commit/237c204b9beb099608ce2822d715dfefdece9fb2)
- stop layout fixes from sliding onto the next row：[`2e6feb2fa`](https://github.com/ShineBreaker/nosDshell/commit/2e6feb2fafcd6402bf6c6306d1b3d497f0e23b1e)
- put every control back on the column：[`58692609a`](https://github.com/ShineBreaker/nosDshell/commit/58692609a6f9b82a989f431182854303065fab4d)
- keep the control column inside the row：[`02195c672`](https://github.com/ShineBreaker/nosDshell/commit/02195c67200c87840047189553b55af1467aea64)
- use one list-head seam and one row action rule：[`b13e01db1`](https://github.com/ShineBreaker/nosDshell/commit/b13e01db1d2c6a69e35ae5b9aa659d2dad00f60a)
- cover the full dialog plate under niri：[`34cdf8f74`](https://github.com/ShineBreaker/nosDshell/commit/34cdf8f74b2084c746e9d19349bb0a5d26fcf017)

### 文档

- refresh fullscreen launcher screenshot：[`8351f84cd`](https://github.com/ShineBreaker/nosDshell/commit/8351f84cd4a0a097b73f4a7d4848315d979e3948)
- refresh screenshots on niri with blur：[`f21da1dfa`](https://github.com/ShineBreaker/nosDshell/commit/f21da1dfa6fab66c9a097218dc6ae74f52d7498e)

## [1.7.1] - 2026-10-31

GTK 配色接上最后一根线：模板写下的调色板文件和 helper 要找的文件从此同名，设置里勾选 GTK 模板就会真正生效——GTK 应用跟着 shell 的配色方案走，不再被半年前留下的旧导入按在深色。

---

### 修复

- make gtk-refresh look for nosd.css like the template writes：[`73f978f52`](https://github.com/ShineBreaker/nosDshell/commit/73f978f527e46ca0fd78718a10dfcbb25b216f48)

## [1.7.0] - 2026-10-30

这一版把全部动效换成了一套有出处的设计语言：所有时长收进五档令牌、所有曲线取自一张
CDS 曲线表——弹出层从锚点长出、带一点回弹，按钮按下微缩、松手弹回，通知和 OSD 沿屏
幕边滑入滑出，行类元素的指针态依旧瞬变；切主题时全部颜色做一次交叉淡化，关掉动画或
进入性能模式时这一切同时归零。配套地，弹出层、菜单、对话框的阴影重画成轮廓外侧的双
层投影，深色弹出层上沿多了一道 1 px 高光，滚动区边缘的内容不再被色块盖住，而是沿曲
线溶进背景；键盘操作也终于有了焦点环。

顺手修掉一批"看不见的拦截者"：会话菜单关掉后不再以一块透明全屏表面继续吃掉点击和按
键，滚动区边缘层不再在重建瞬间吞掉偶发的按下，通知超时退场也有了自己的动画而不是瞬
灭。验证侧新添了逐帧拍动效曲线的取证工具，和一套 Nix 测试环境，云端容器里也能跑完整
的校验。

---

### 新功能

- debug findAll, and hit-tests that see through wheel layers：[`79a47960a`](https://github.com/ShineBreaker/nosDshell/commit/79a47960a15d0472656d5feccc76e62827d51de7)
- top-edge highlight on dark popups：[`28b7408d6`](https://github.com/ShineBreaker/nosDshell/commit/28b7408d6316c72d370b44021afe36204f997cef)
- non-linear CDS edge fade as an alpha mask：[`c46f19be3`](https://github.com/ShineBreaker/nosDshell/commit/c46f19be396f0fea3e32b730fab46a363ebfdaef)
- NFocusRing for keyboard focus; notification cards use it：[`b64bc6fcc`](https://github.com/ShineBreaker/nosDshell/commit/b64bc6fcc0b66753207b609e9fd42fc30cd1bfd8)
- theme crossfade on motionTheme with the swift curve：[`5583af7d7`](https://github.com/ShineBreaker/nosDshell/commit/5583af7d779d83a05f9449ad6cc7171aba8f0ae2)
- finish the migration; every loop honours reduced motion：[`6f299f7d2`](https://github.com/ShineBreaker/nosDshell/commit/6f299f7d22416d69dd1be9a8dd406715432271f2)
- control-centre page pushes on motionPage：[`87c3c597d`](https://github.com/ShineBreaker/nosDshell/commit/87c3c597d720076e7bee3aa28b226160a448fece)
- app strips, workspaces and bar pills on §1.7 tokens：[`3bc5075eb`](https://github.com/ShineBreaker/nosDshell/commit/3bc5075eb95fb2eed8b1be3c94c7c2ffcbad966c)
- NPressScale press squish on button-class controls：[`64d9c533c`](https://github.com/ShineBreaker/nosDshell/commit/64d9c533c0fd5ee9b3984d107a03f2cc76cf0a59)
- data, reorder and focus colours on tokens; gate loops：[`b975d9d5a`](https://github.com/ShineBreaker/nosDshell/commit/b975d9d5a2c6dfc3fc08ac31a6fe4e4161a9a4a0)
- scroll views on §1.7 curves; reduced motion covers them：[`3253aa324`](https://github.com/ShineBreaker/nosDshell/commit/3253aa324f20466748c284bc93d205a7b4d75a35)
- switch, collapsible and page transitions on §1.7 curves：[`fc62a2412`](https://github.com/ShineBreaker/nosDshell/commit/fc62a24120696a1df94b8860dc6d641b07d62c2d)
- full-screen surfaces on the §1.7 tokens：[`853fc8ecd`](https://github.com/ShineBreaker/nosDshell/commit/853fc8ecda75753a1fbaeb1c2cab0b94d2ad1488)
- CDS enter/exit on the OSD tile：[`dddd54dae`](https://github.com/ShineBreaker/nosDshell/commit/dddd54daed9196f290269413c9b106611fab1f19)
- bubble recipe for enter and exit; animate dismissal：[`2acd04b3f`](https://github.com/ShineBreaker/nosDshell/commit/2acd04b3f5de028908476bc10b0c065323c7e27e)
- CDS enter/exit for bubbles and the history list：[`b89f459fb`](https://github.com/ShineBreaker/nosDshell/commit/b89f459fb82723f8f3593d13d9346a25cc689369)
- popover motion and room for the shadow：[`d06fe10c1`](https://github.com/ShineBreaker/nosDshell/commit/d06fe10c12d5eb7e0975672cf2d083c5171a0ab9)
- move panels, dimmer and bar slide onto the §1.7 tokens：[`072756b21`](https://github.com/ShineBreaker/nosDshell/commit/072756b21eff035e4a27ed27df2e5c7774a897b6)
- draw shadows outside the silhouette only, in two CDS layers：[`31b6af3be`](https://github.com/ShineBreaker/nosDshell/commit/31b6af3becf11c8e77f3e9101aeed72546ebd173)
- grow popups out of their anchor on the CDS popover recipe：[`7b7a71caa`](https://github.com/ShineBreaker/nosDshell/commit/7b7a71caa93010ee876a5ef3fa6c29b4f03e4b2a)
- add NAnim/NColorAnim motion primitives：[`2129bf309`](https://github.com/ShineBreaker/nosDshell/commit/2129bf309742df89cf0106664469ed7ce407f21f)

### 修复

- let the anchor group through the missing-property check：[`8c40184d3`](https://github.com/ShineBreaker/nosDshell/commit/8c40184d3aa2477619187692fb03d0d53edd8bf8)
- run the section editor's drop pulse from a binding：[`2410d6bfb`](https://github.com/ShineBreaker/nosDshell/commit/2410d6bfb4d17e13fa85b44f0cf9dd289bf6c298)
- unmap the session menu once its close fade is over：[`15b2c2369`](https://github.com/ShineBreaker/nosDshell/commit/15b2c2369e97cf2ae2e1442c9dbf72ed92c08da2)
- keep a resident virtual pointer so injected clicks are not lost：[`2e6690e7f`](https://github.com/ShineBreaker/nosDshell/commit/2e6690e7f3e6eb0a475610f1ff80d8ddc0367d34)
- hand the bundled launcher icon over as a file URL：[`05b561c6e`](https://github.com/ShineBreaker/nosDshell/commit/05b561c6e7ab39ea7f08849ecaf0bd0b78ca8eb7)
- size the section editor title from the editor, not its row：[`27bc89629`](https://github.com/ShineBreaker/nosDshell/commit/27bc89629e766e9dd663a92cf5ce9b6a5a01f492)
- reserve the scrollbar column one turn after overflow changes：[`26c583fb7`](https://github.com/ShineBreaker/nosDshell/commit/26c583fb7e8e6a50e01a31a9660f14e0e1b17246)
- declare the tab-ready Connections target as null：[`e960b97e5`](https://github.com/ShineBreaker/nosDshell/commit/e960b97e53a2fbbbfc58cc89cdf6d5a25b1b1cd3)
- give the module scroll an explicit content size：[`e10743751`](https://github.com/ShineBreaker/nosDshell/commit/e1074375121028c7c7a683c2b935f832f6ef32b2)
- draw the top highlight with rectangles, not Shape strokes：[`e5f87b4ca`](https://github.com/ShineBreaker/nosDshell/commit/e5f87b4caf2f1fc14a09c925820b2f2561e96dad)
- draw the focus ring only for keyboard selection：[`51133a04e`](https://github.com/ShineBreaker/nosDshell/commit/51133a04ea82266ddee00578f788941e1874e799)
- send the pointer motion before every click, not only held ones：[`c3a960203`](https://github.com/ShineBreaker/nosDshell/commit/c3a960203ae6a751691ac99cfd37120769e40a11)
- keep the edge-fade layer stable so clicks are not lost：[`513d8b6ba`](https://github.com/ShineBreaker/nosDshell/commit/513d8b6baf835f3ac1379384cebe00e66b4e5a80)
- deliver the press of a held click：[`8d71d27bc`](https://github.com/ShineBreaker/nosDshell/commit/8d71d27bc4bf3c541b60e2cdd7c1a19b6d37a761)
- let dismissOldest play the bubble exit：[`9dd791c73`](https://github.com/ShineBreaker/nosDshell/commit/9dd791c7380898a502fbf6ee70bb6c1e900755f8)
- give popup menu windows room for their shadow：[`f1c902ff8`](https://github.com/ShineBreaker/nosDshell/commit/f1c902ff8d9817a3fe9053978e7c44f94d5b8f79)
- keep fitted curves under the QEasingCurve 11-segment crash：[`ff72a76b3`](https://github.com/ShineBreaker/nosDshell/commit/ff72a76b3b72c1bfa6c123a57960ecd5aa7efdda)
- repair debug-smoke assertions that drifted from the debug IPC：[`69a2f5d90`](https://github.com/ShineBreaker/nosDshell/commit/69a2f5d90c3d7d4122972fdd07ce5045ca2f7190)
- replace the `//` comment that broke flake evaluation：[`2aeb9c76b`](https://github.com/ShineBreaker/nosDshell/commit/2aeb9c76bd64d5038085bf41d232ba2332a54851)

### 观感

- run qmlformat over DebugService：[`e2b017ed8`](https://github.com/ShineBreaker/nosDshell/commit/e2b017ed8716d61583997ab13eb31d28025634c4)
- add CDS duration tiers, curve tokens and reduceMotion：[`c50f30a24`](https://github.com/ShineBreaker/nosDshell/commit/c50f30a24dfa095894d4ad65ea2cfdb056e0e2fa)

### 重构

- converge tabular numerals on NText.numeric：[`e9a854140`](https://github.com/ShineBreaker/nosDshell/commit/e9a8541405e9834e6e9e204e387f6436a628a9ce)

### 性能

- fade arrow-popup backgrounds by item opacity, not path colour：[`a64a6da65`](https://github.com/ShineBreaker/nosDshell/commit/a64a6da652fe06ada1550e423bf31711d355beb8)

### 文档

- how to tell a lost press from a QML bug; known issue：[`4332151e8`](https://github.com/ShineBreaker/nosDshell/commit/4332151e87003bd9aece6ba05f2f2f28a52f301b)
- record the arrow-panel scale exception and the spline cap：[`163605412`](https://github.com/ShineBreaker/nosDshell/commit/163605412cd3ace74a322b38173d8ea266d0f49e)
- adopt the CDS motion language and surface finish：[`232877667`](https://github.com/ShineBreaker/nosDshell/commit/2328776670d964bdf17de144e5b6589eba958404)

### 验证

- read settings-tree's contentY directly, not from a tree dump：[`688682864`](https://github.com/ShineBreaker/nosDshell/commit/688682864db29a836f7795311f8b140d27ef980a)
- move item_centre next to the other scene helpers：[`d05a17198`](https://github.com/ShineBreaker/nosDshell/commit/d05a171985d68e83bbe69398365589c67105a849)
- make cc-switch find its switch by objectName and assert it：[`260cf95b0`](https://github.com/ShineBreaker/nosDshell/commit/260cf95b0ce79be4f9b2c38873cf8cdbfad29040)
- run lockscreen last in the default scene set as well：[`742a3ebea`](https://github.com/ShineBreaker/nosDshell/commit/742a3ebea5aa10628e5f5f993594a81162804df5)
- select the Papirus icon theme in isolated sessions：[`362905c30`](https://github.com/ShineBreaker/nosDshell/commit/362905c30aad140bdd8d2ab55a4fcf0efc3df64f)
- say so when edge-fade has no scrollable page to test：[`988a1ca47`](https://github.com/ShineBreaker/nosDshell/commit/988a1ca47634bdccf22def55bfe51dc508a5379c)
- park edge-fade at the middle of the scroll range：[`b88bb5ee6`](https://github.com/ShineBreaker/nosDshell/commit/b88bb5ee67ecc0ab09a32e51fef75e35a15c0b63)
- make cc-notif-groups run all four steps and assert them：[`18ec80ef4`](https://github.com/ShineBreaker/nosDshell/commit/18ec80ef42ca2f3ffbea222f4136b74e91477630)
- add an edge-fade scene that asserts the fade widths：[`b9c5a03df`](https://github.com/ShineBreaker/nosDshell/commit/b9c5a03df848b8b1a301321a367a55387353c24f)
- add cc-notif-focus for the keyboard focus ring：[`8bfa0ddea`](https://github.com/ShineBreaker/nosDshell/commit/8bfa0ddeab0045b4ea1d12ef84c4f5f99c01e2e4)
- let a burst skip the still-screen wait：[`cf0166dcb`](https://github.com/ShineBreaker/nosDshell/commit/cf0166dcb270a68e24ef414ea5af4cb1d23b2c5f)
- add a motion-tooltip scene：[`8585a0ab3`](https://github.com/ShineBreaker/nosDshell/commit/8585a0ab3bf35c38212ab28837a4dfafe30f4aa8)
- assert the menu shadow margin is click-through; fix VINPUT clash：[`e80f38d62`](https://github.com/ShineBreaker/nosDshell/commit/e80f38d62c2ac34a9464ba1aa2e9f3a4a6f6394c)
- fail runs on config load failures and crashes; add motion-panel：[`68b3b85d6`](https://github.com/ShineBreaker/nosDshell/commit/68b3b85d611057d5c3beafda31e0c282b5677562)
- wait for lazily painted layers before the first burst：[`c3ecb0047`](https://github.com/ShineBreaker/nosDshell/commit/c3ecb00471c68c7d0feb7ba1557d288fedea1a66)
- let qmlfmt.sh fall back to the nix test environment：[`2a9c64a85`](https://github.com/ShineBreaker/nosDshell/commit/2a9c64a857e75ec18a348cb487ab75815fd1f330)
- add frame-burst motion capture with filmstrips and curves：[`fa5d0caf8`](https://github.com/ShineBreaker/nosDshell/commit/fa5d0caf8bdcd5d29d79c350974ec09d52bf228c)
- add a nix package backend to the test and lint harness：[`893922430`](https://github.com/ShineBreaker/nosDshell/commit/893922430014c58d7808a99b59d07731039baf30)

### 工程

- replace check-color-motion with check-motion：[`53b28d388`](https://github.com/ShineBreaker/nosDshell/commit/53b28d38805d5e3dfac4d05eaea30a5bc795cd2e)
- catch unknown property assignments and lint a type's users：[`1a9f0eded`](https://github.com/ShineBreaker/nosDshell/commit/1a9f0eded0f0aeb0c6400cfca89c8c8bd56e9b45)

## [1.6.4] - 2026-10-30

这一版修掉一个困扰已久的"幽灵换肤"：主题总是在计划时间之外自己翻动，一天里能来回
好几次。根因是亮暗调度有两个权威——shell 按你设的手动时刻走，portal 守护进程却另
按经纬度的日出日落各走一套，谁的断言后到谁"赢"，每次覆盖都会连带刷新整套系统主题。
现在调度权全局只有一个所有者，两个方向的行为也都顺了：跟随系统时由守护进程执掌太
阳时边界，其余模式由 shell 说了算，手动切换不再被定时复查悄悄踩回去。

---

### 修复

- harden client race, hook dedup, and polar solar mode：[`c3992ecc3`](https://github.com/ShineBreaker/nosDshell/commit/c3992ecc360bd7e89f213c090a5b1e83a04aba8f)
- gate the daemon's solar timer behind single-owner policy：[`8a2078a75`](https://github.com/ShineBreaker/nosDshell/commit/8a2078a75b3c43b35d38c519084b16b65833e828)

### 验证

- add dark-mode-flag scene and pin in-tree helpers on PATH：[`329b2e6d1`](https://github.com/ShineBreaker/nosDshell/commit/329b2e6d1084ff5bd723cd95e6c32b107770d9c1)

## [1.6.3] - 2026-10-27

控制中心与设置里的模块图标终于成了一家人：此前 DDE 原版剪影、仓库自绘仿品和
Tabler 描边字形三套并排，线宽粗细对不上；现在统一到 Papirus 的单色 symbolic 家族，
跟随你当前的图标主题解析，主题缺图时用打包副本兜底，未选中态靠不透明度分级而
不是另存一份素材。

另一处修的是半透明遮罩的磨砂：通知、OSD、桌面挂件这些浮在真实窗口之上的半透明层
此前被 niri 的模糊强制关闭规则误判在门外，看上去"透明但不糊"；现在这些层会正式
发布模糊区域，磨砂按设计生效。

另外把三个 quickshell 系的开发 skill 一并入库，方便后续接着演进。

---

### 新功能

- unify module icons on the Papirus symbolic family：[`72ccf749e`](https://github.com/ShineBreaker/nosDshell/commit/72ccf749edff001395ee177708468780e6269c6f)
- publish blur regions from remaining translucent surfaces：[`d4b624891`](https://github.com/ShineBreaker/nosDshell/commit/d4b62489139eebc6db378df9067eeef0a97047c3)
- 从 hermes 平移 quickshell 系三个 skill 入库：[`2642d4a8c`](https://github.com/ShineBreaker/nosDshell/commit/2642d4a8c2002f848821e0d2b001e8f7a0cf6e8e)

### 修复

- move blur-region publishers out of the force-off layer tier：[`790c4324c`](https://github.com/ShineBreaker/nosDshell/commit/790c4324cd34c5c59900e2ad27da2eab98e1bdfb)

## [1.6.2] - 2026-10-24

这一版修掉一个在 Qt 6.12 下暴露的界面问题：设置面板、控制中心这类带背景的窗口一打开就整块发黑，界面几乎全透明，底栏也跟着失色——原因是新版本 Qt 引入了一个同名的颜色类型，把主题色单例挡在了后面，主题色全部取空。现在主题色重新由自己的令牌接管，面板恢复半透明磨砂，底栏配色与之前一致。

同时把一类"越攒越多"的常驻进程收干净：深浅色守护进程此前每启动一次就多排一份新的等待队列，现在全局只保留一份；剪贴板监听、事件流、网络与设备监控等子进程改为随主进程一同退出，崩溃后不再留在后台悄悄吃内存。

另外修正了输出分辨率变更后壁纸背景被清掉的问题，以及构建时会随 channel 漂移的问题。

---

### 新功能

- add IPC/property-debug hooks for live shell introspection：[`4ff30d8ba`](https://github.com/ShineBreaker/nosDshell/commit/4ff30d8ba541c70fd6fd0e405f8fb0b3f1264f50)

### 修复

- use try_lock for portal daemon so duplicate spawns exit fast：[`ecc6db1db`](https://github.com/ShineBreaker/nosDshell/commit/ecc6db1dbdc4c32fd7d56976056fadf10f8a16d9)
- rename Color singleton to Colors to escape Qt 6.12 QQuickColor shadowing：[`e2e8198c6`](https://github.com/ShineBreaker/nosDshell/commit/e2e8198c6507f872b79859ec20f8287d994ef77d)
- build nosdshell inside guix time-machine pinned to channel.lock：[`832a5eac6`](https://github.com/ShineBreaker/nosDshell/commit/832a5eac6d13dc51eecf8faf8757115d812ae2e3)
- compare screens by name so background survives output renegotiation：[`c61e1d7be`](https://github.com/ShineBreaker/nosDshell/commit/c61e1d7be15c02215bff3dcb22c31cc3b6589bcc)
- make managed child processes die with the shell (PR_SET_PDEATHSIG)：[`cafe892df`](https://github.com/ShineBreaker/nosDshell/commit/cafe892dff1d7813ab9e3c9bd87d4d558d36a2fd)

### 工程

- update `.gitignore`：[`f0b1ed33d`](https://github.com/ShineBreaker/nosDshell/commit/f0b1ed33d4d195a69a82ab591de2311423efef13)

## [1.6.1] - 2026-10-23

这一版修掉一个会卡死整个会话的问题：按时间自动切换深浅色时，日出日落边界可能触发深色/浅色每秒两次的死斗——主题、GTK 设置和夜灯钩子被反复拉起，桌面直接冻住。根因（边界定时器提前触发后又被旧逻辑反向写回）已铲除，边界处现在只翻一次。顺带还带上了一批挂件生命期修复、设置页与启动器的性能优化，以及网络、VPN、图标解析的若干小修。

---

### 修复

- stop schedule-boundary fight that flipped dark/light in a loop：[`ebfc52450`](https://github.com/ShineBreaker/nosDshell/commit/ebfc52450fe3f23d5fddc6d467fd84845d05d532)

### 其他

- commit numeric widget settings on finished editing only：[`5ee5599dd`](https://github.com/ShineBreaker/nosDshell/commit/5ee5599dd504afea98b4a6e4e953c75678d176cd)
- fix four lifecycle and value bugs in shared widgets：[`0a608d19c`](https://github.com/ShineBreaker/nosDshell/commit/0a608d19c569e18d810d1214b7a0da72e68477ac)
- stop paying for the settings view before anyone opens it：[`7a969d6fb`](https://github.com/ShineBreaker/nosDshell/commit/7a969d6fb1d6052255fff5452ab4448060b9fae2)
- stop rebuilding the launcher result set on every open：[`179ce7d3f`](https://github.com/ShineBreaker/nosDshell/commit/179ce7d3fab9a275e0d1bcc92eef2af3c75b1749)
- keep transient service-name resolution across dialog shows：[`c40485119`](https://github.com/ShineBreaker/nosDshell/commit/c404851190f491332467491d01bef46c9f1d7707)
- resolve fashion-dock workspace filter on every backend：[`5a7f2993a`](https://github.com/ShineBreaker/nosDshell/commit/5a7f2993a87270ed543f347fc4734b11db354ed3)
- count discovery owners in the service instead of each surface：[`65b20b047`](https://github.com/ShineBreaker/nosDshell/commit/65b20b0474eabd1cf62464da29001094aa58b4ef)
- poll VPN connections slowly when no profiles exist：[`a5f82eb2e`](https://github.com/ShineBreaker/nosDshell/commit/a5f82eb2e18e6a820ad218ccd05f283e0058d7dd)
- keep the nmcli monitor alive across NetworkManager restarts：[`20bd7a8b4`](https://github.com/ShineBreaker/nosDshell/commit/20bd7a8b45e2e827c561c4546676290d2d9b4c5c)
- cache icon-name resolution and cap fuzzy fallback at one result：[`5978a07f2`](https://github.com/ShineBreaker/nosDshell/commit/5978a07f2c6f3f78929fd24ce87e37436d744f1e)
- floor popup alpha at 0.9 without blur and mute write-echo reloads：[`d72830ff7`](https://github.com/ShineBreaker/nosDshell/commit/d72830ff71ea6870bb0a6ffc386df71530201cd8)
- force explicit reload when the translation path is unchanged：[`61138f714`](https://github.com/ShineBreaker/nosDshell/commit/61138f714ed9280c13246b213d7e32df4e4748a2)
- guard settings load against corrupt JSON and unreadable files：[`062376f39`](https://github.com/ShineBreaker/nosDshell/commit/062376f39f0a49a2649a08f965ec23d1e42b12bb)

## [1.6.0] - 2026-10-20

这一版把两块「看着像、用不了」的地方改成了真家伙：高效任务栏的排布从写死的布局变成可编辑模型，配套的分区式 widget 编辑器让你自己决定每个格子里放什么；时尚坞的应用条则换上一套统一的模型与动画，应用进出时沿边缘交错滑入。底下顺手扫掉了一批 ListModel 的老毛病——空值写入、委托角色类型、绑定里读行元素导致的报错与漏渲染，连带着工作区胶囊切换、任务栏溢出收缩、亮色主题强调色可读性一起修好，界面文案与 README 也全部重写了一遍。

---

### 新功能

- staggered edge-slide lifecycle for app-strip add/remove：[`0028f73ca`](https://github.com/ShineBreaker/nosDshell/commit/0028f73ca35c28e38857edb08ce857f4b4737673)
- unify app-strip model/animation and make fashion dock content configurable：[`1340797da`](https://github.com/ShineBreaker/nosDshell/commit/1340797da27fb525d32a71bc9c5390f0876d0b03)
- tighten UI copy and converge widget/plugin display names：[`e82c68ce4`](https://github.com/ShineBreaker/nosDshell/commit/e82c68ce4fb56a858402fceb13da1ba2d351b182)
- sectioned widget editor for the efficient taskbar：[`c4a013d58`](https://github.com/ShineBreaker/nosDshell/commit/c4a013d583105dd97bc6347993df5320f448bf90)
- make the efficient taskbar layout a real editable model：[`89bb23529`](https://github.com/ShineBreaker/nosDshell/commit/89bb235298cd67467b33d3eed28f1bbe01da529f)

### 修复

- never write null values into workspace ListModel rows：[`5f999bc07`](https://github.com/ShineBreaker/nosDshell/commit/5f999bc0750129b75edd57b5e8a88c182ab64d94)
- make workspace delegate roles var and coerce backend fields：[`17ab267c0`](https://github.com/ShineBreaker/nosDshell/commit/17ab267c02b4648777833b28339ad1134cbe39aa)
- purge binding-side reads of live ListModel row elements：[`0076ef3c5`](https://github.com/ShineBreaker/nosDshell/commit/0076ef3c5149caa62f682e8d410e5c34b4139ddc)
- incubation-safe list models for the dock/taskbar strips：[`225550277`](https://github.com/ShineBreaker/nosDshell/commit/2255502773f43928bbcc04849b1d2d16d073891f)
- host dialogs on the blur surface and stop cross-model widget writes：[`6e1385f45`](https://github.com/ShineBreaker/nosDshell/commit/6e1385f45cdf4a7ce2c2905d82415554220f1292)
- animate workspace pill on focus switch：[`38cedb5fe`](https://github.com/ShineBreaker/nosDshell/commit/38cedb5fedff6974779b25eaf3b4091d98c724b6)
- size overflow shrink off the zone's real free span：[`d3b10c597`](https://github.com/ShineBreaker/nosDshell/commit/d3b10c5977d799835b7db9197fe5f49ae6926f5c)
- pack efficient left zone and honor colorizeIcons defaults：[`39bb6ed9a`](https://github.com/ShineBreaker/nosDshell/commit/39bb6ed9aae00c8ecae49994821a723d02e28f5c)
- split positive into dark/light values for light-shell legibility：[`863493992`](https://github.com/ShineBreaker/nosDshell/commit/863493992c4fb3c3873f4d1d028722ebb687bb80)
- converge efficient-mode indicator on the pill delegates：[`48c6f98df`](https://github.com/ShineBreaker/nosDshell/commit/48c6f98dfeab3f751d30afee96bc3fb7ae943e7e)

### 文档

- rewrite READMEs and repo docs for clarity and product pitch：[`2b946462e`](https://github.com/ShineBreaker/nosDshell/commit/2b946462e4130e5323690d2b4d679e73ee6e4008)

## [1.5.0] - 2026-10-18

这一版补上了两块 DDE 形态下一直缺着的能力：shell 终于自带 polkit 认证代理——需要提权的操作不再静默失败，而是弹出 DDE 风格的认证对话框；插件机制多了一层「内置插件」，随包分发、默认启用、不可卸载——首发成员是停靠栏里的 USB 设备管理器和「概览里直接打字搜索」两个真实痛点。顺带修掉了日历被天气卡片盖住、Wi-Fi 面板首开塌陷又会无界拉长、设置行标签贴着控件三处观感问题。

---

### 新功能

- always-on auth agent with DDE dialog (DESIGN 3.11)：[`f2b839957`](https://github.com/ShineBreaker/nosDshell/commit/f2b83995795238568bec8a911de5f07ef7217756)
- bundle niri-overview-launcher for overview typing：[`1f4b259b2`](https://github.com/ShineBreaker/nosDshell/commit/1f4b259b2452b5694663a4dc8369e2d5258c27b0)
- bundle usb-drive-manager for disk mount management：[`2bc1d9f77`](https://github.com/ShineBreaker/nosDshell/commit/2bc1d9f77ccdfbcc6a46f5c08b962fc964197a9e)
- scan bundled Assets/Plugins as read-only builtin plugins：[`9ec7fbaa6`](https://github.com/ShineBreaker/nosDshell/commit/9ec7fbaa69e20530a28fbe0f0de60a8e6e99f1b2)

### 修复

- re-derive widget lists when plugin widgets register：[`092841235`](https://github.com/ShineBreaker/nosDshell/commit/092841235d3b35d405ec18487c840f1d5031af5b)
- bound popup list viewports, converge scroll sizing：[`bf48f2c78`](https://github.com/ShineBreaker/nosDshell/commit/bf48f2c7834404e1cb557ed916164111556f6ec0)
- one label-to-control gap on field-style rows：[`b94d0e76c`](https://github.com/ShineBreaker/nosDshell/commit/b94d0e76c80853f4811a3f0b3ec8956d8367b08a)
- weather card painted over the month grid：[`c553839e5`](https://github.com/ShineBreaker/nosDshell/commit/c553839e5716baf6766ba994c440bc8f248f0ecc)

### 验证

- pass NIRI_SOCKET to the nested shell：[`ea9ca3399`](https://github.com/ShineBreaker/nosDshell/commit/ea9ca339943e86495d41bc2ba215458aa673a9d0)

## [1.4.0] - 2026-10-18

设置体验做了一次「可读性 + 有用性」的整体大修：重型编辑器搬进二级页、标签筛选常显，每个设置对话框都有「重置为默认值」，右键菜单弹出的设置补上了背景模糊、不再透出底下的窗口内容，当前形态下不生效的控件也不再摆在那里骗人。时尚坞的工作区插件长成了与状态栏一致的胶囊行——索引、占用分色、分组应用视图和逐格切换全部在线；状态栏默认布局则对齐了 macOS 菜单栏的左右分区。

---

### 新功能

- align default status-bar layout with the macOS menu bar：[`698e0ecfe`](https://github.com/ShineBreaker/nosDshell/commit/698e0ecfe38cbe46310f6c4651afe61e47f6dda7)
- reuse bar pill presentation for the fashion Workspace widget：[`3b2ca27c4`](https://github.com/ShineBreaker/nosDshell/commit/3b2ca27c4e6bd1dd26ca6827edccc4824a965743)
- render Workspace fashion cell as clickable mini squares：[`3e1ab34a6`](https://github.com/ShineBreaker/nosDshell/commit/3e1ab34a6d027eaae908ec17d9a8b50acab7152b)
- render Workspace plugin as a fashion tile：[`54e713ef9`](https://github.com/ShineBreaker/nosDshell/commit/54e713ef935fde002335700cdef15fdaaaa4c81e)
- reset-to-default buttons in all settings dialogs：[`081b6088e`](https://github.com/ShineBreaker/nosDshell/commit/081b6088eda3eec747201541e5893eb2522a7a0c)

### 修复

- blur region behind popup dialogs, hide dead workspace controls：[`ba9360e32`](https://github.com/ShineBreaker/nosDshell/commit/ba9360e320097f33367c99093dbffee015b20ffa)
- push heavy editors onto §3.5.3 sub-pages, flatten tag filters：[`ca64c03f7`](https://github.com/ShineBreaker/nosDshell/commit/ca64c03f7c0c46553ad675e6341496035b95e7da)
- manual-schedule row layout + darkman hooks toggle：[`5f72a164e`](https://github.com/ShineBreaker/nosDshell/commit/5f72a164edb0fd4caff40ee7b72fb550360e7cc6)
- publish opaque-body blur region for arrowed popups：[`15dcb4740`](https://github.com/ShineBreaker/nosDshell/commit/15dcb4740b9d002f9d1dbc5b58c0df094dd85b32)

## [1.3.0] - 2026-10-16

深色模式的对外权威面收口了：nosDshell 自带 darkman 兼容的 portal 后端，`darkman get|set|toggle`、GTK4/Electron 的 SettingChanged 订阅和 `~/.local/share/{dark,light}-mode.d/` 钩子目录全部收敛到单个守护进程，根治 darkman 双 daemon 互不同步导致主题跟随时灵时不灵的老毛病。配合颜色方案的「跟随系统」调度与按经纬度的日出日落计时，shell 与桌面应用的明暗从此共用一份权威状态。

---

### 新功能

- add `portal` — single-process darkman-compatible backend：[`49add1552`](https://github.com/ShineBreaker/nosDshell/commit/49add1552c60d4d3fc969038b5d919073bd85633)

### 修复

- parameterize solar timezone so tests are TZ-hermetic：[`b9dadf380`](https://github.com/ShineBreaker/nosDshell/commit/b9dadf380d230ea38d38286e70f99b248f94fe35)
- start portal daemon when helpers resolve before service init：[`f618b71b8`](https://github.com/ShineBreaker/nosDshell/commit/f618b71b8b0ee5d0e9ef3573b336d409de52bff9)

## [1.2.1] - 2026-10-15

一轮以手感与一致性为主题的收敛：niri 下滚轮穿透、遮罩层滚动与面板避让全部修好，滚轮翻页不再丢事件；壁纸、锁屏、卡片与面板的表面全部收进共享令牌，深浅主题切换不再有杂色。

顺手把重复器模型、设置子页条带与搜索索引收敛到一处实现，迁移 82 兜底已盖章的旧配置，删掉失效的壁纸 darkMode 与死垫片。

---

### 修复

- attribute shared settings blocks in the search index：[`a3d4da9a8`](https://github.com/ShineBreaker/nosDshell/commit/a3d4da9a8290fd532d5f1a64579446ca8870ffd0)
- register migration 82 and recover the stamped configs：[`58f0be44c`](https://github.com/ShineBreaker/nosDshell/commit/58f0be44ce7c8e67659329a9fa61a833217c8d37)
- password field reads the wallpaper overlay ladder：[`b3a4925af`](https://github.com/ShineBreaker/nosDshell/commit/b3a4925af6f3720513d4d4b4d954a9af5793b6c0)
- finish edgeClearance migration for remaining setPosition assemblies：[`7bfda79d5`](https://github.com/ShineBreaker/nosDshell/commit/7bfda79d5282cb7ba286dc6d221342021b6383c0)
- compute smart-panel clearance via BarService edge functions：[`a72d8a2d8`](https://github.com/ShineBreaker/nosDshell/commit/a72d8a2d8f5933f5ed4b5feee5822173eba15099)
- set wheel.accepted explicitly at remaining onWheel sites：[`4916daccc`](https://github.com/ShineBreaker/nosDshell/commit/4916dacccf0fad61b5f3ee02001b62abbac81aea)
- use index-based result models in fullscreen and mini views：[`2a2a545af`](https://github.com/ShineBreaker/nosDshell/commit/2a2a545afb6341d1c4b5d1552ab99eb328e1ff95)
- use index-based repeater model for app streams：[`b52939552`](https://github.com/ShineBreaker/nosDshell/commit/b529395526af247d3f4b27325758cc71170bf5d0)
- use index-based repeater models in bluetooth sub-tab：[`3f3e41a1b`](https://github.com/ShineBreaker/nosDshell/commit/3f3e41a1be96792dda0cf81694bf69c72a266fe4)
- decline wheel events explicitly so they propagate under niri：[`7f99675cf`](https://github.com/ShineBreaker/nosDshell/commit/7f99675cff1dd28affe7c1a10210b82b4fb11d39)
- bind real content extent on ScrollView's internal flickable：[`5337c8000`](https://github.com/ShineBreaker/nosDshell/commit/5337c8000372eb553448774f2a11863f357de7b6)
- fold the row gap into the delegate cell：[`49057e4d1`](https://github.com/ShineBreaker/nosDshell/commit/49057e4d1e480253dbc4559030bdeadb3d9f0838)
- wheel scrolling via MouseArea on masked layer surfaces：[`bbff135bb`](https://github.com/ShineBreaker/nosDshell/commit/bbff135bb836c2a51b7c9012b309bdf97a1f0a92)
- dock.launcherIconSize no longer inflates the top-bar capsule：[`ccdf266d1`](https://github.com/ShineBreaker/nosDshell/commit/ccdf266d1ee745fce36e388632215ca9fd10d3f6)

### 观感

- page-surface dropdown plates get a popupPage token：[`a7b3e7dc8`](https://github.com/ShineBreaker/nosDshell/commit/a7b3e7dc81d039ba1597cfe88b5f4b4d17f5140a)
- surfaces on the maskDark glass read overlay levels：[`785baea96`](https://github.com/ShineBreaker/nosDshell/commit/785baea96d244b0267b8e4257290dd27887441c7)
- theme-flipping card plates read constant surface tokens：[`af4e53831`](https://github.com/ShineBreaker/nosDshell/commit/af4e53831590f4ce920ee6c5de54f65a1a2826af)
- scroll fade bands match the maskShell popup glass：[`f7d19a201`](https://github.com/ShineBreaker/nosDshell/commit/f7d19a201cde5febd986d5f4e6119cdf0389a14f)
- band buttons read the wallpaper overlay ladder：[`4df288016`](https://github.com/ShineBreaker/nosDshell/commit/4df28801682eb664c2d3641da17af7ec1156bfc9)
- dim veils read the veilWallpaper token：[`03660d43c`](https://github.com/ShineBreaker/nosDshell/commit/03660d43cfbf04dcb7337822e1b24de65e120a48)
- route default panel background through maskShell：[`d81784348`](https://github.com/ShineBreaker/nosDshell/commit/d81784348ddf962cc38b5612914bdc70602fb3b9)
- on-image veil chips for the strip action buttons：[`052b8662a`](https://github.com/ShineBreaker/nosDshell/commit/052b8662acaf87728ab103553ec48edc2ba64c6a)

### 重构

- migrate remaining sub-tab strips to NSubTabsPane：[`ba4a02ff8`](https://github.com/ShineBreaker/nosDshell/commit/ba4a02ff82e487e4410f2a57d36939eb3a85f0f9)
- drop per-favorite darkMode via migration：[`55460f93d`](https://github.com/ShineBreaker/nosDshell/commit/55460f93de8cf4a7aa3ee77b51ff6310a6ddccba)

### 文档

- usage strings and provenance notes match the binary：[`3b61ead66`](https://github.com/ShineBreaker/nosDshell/commit/3b61ead66ffdb004dde4b4957ccc99724e15dc33)
- align stale comments with the code they describe：[`97d911279`](https://github.com/ShineBreaker/nosDshell/commit/97d9112796357be2e1a978fd3776b00fb1061d37)

### 工程

- drop dead shims and NCheckbox's self-recursive hover signals：[`dfb99c740`](https://github.com/ShineBreaker/nosDshell/commit/dfb99c740766fc9c74d707bdcb1bd37fcde626b8)

## [1.2.0] - 2026-10-14

控制中心重排成 DDE 的样子：默认页是通知列表，卡片成为底部分页条的第一页，模块网格成了"所有设置"的入口页，启动器和各处的设置入口统一落在网格上；快捷开关一页两行十个封顶，溢出页取消。顺手把全 shell 的贴边避让收敛到一个函数——通知、气泡、OSD、菜单和启动器在时尚 dock 上方都不会再被压住。底部分页槽按当前页内容定高，监控卡要显示哪几个表盘可以在设置里挑，整条还能从顶部的把手收起来翻通知。

niri 的模糊规则改成按面分档——之前那种罩住全屏的巨雾没了，模糊只花在真正垫在窗口上的面上。壁纸选择条支持滚轮和两端翻页钮，悬停按钮按浅色/深色槽位标注；启动器按钮的图标、颜色、大小收进一组控件，Dock 与启动器设置页共用，两种模式都能调。通知历史有了日期分节和应用分组，下拉弹层补回阴影与滚动提示，一批标签、日期和文案也顺手现代化了一遍。

---

### 修复

- keep bubbles, OSD, menus and launchers off the dock strip：[`01dec6e09`](https://github.com/ShineBreaker/nosDshell/commit/01dec6e09ce542af2f7a95af3e100d861049044c)
- lift the wallpaper selector strip clear of the fashion dock：[`ede8e44f1`](https://github.com/ShineBreaker/nosDshell/commit/ede8e44f12bf26f99002e313f7fe7093a9e80538)
- notification list interaction and grouping bugs：[`582636b06`](https://github.com/ShineBreaker/nosDshell/commit/582636b06ea4615cde7c09d4c62ece92834628cb)
- import Networking service module in BtDeviceRow：[`57acb5a5b`](https://github.com/ShineBreaker/nosDshell/commit/57acb5a5b984e8bd22f970fa35369dc35436631b)
- locale-correct long dates：[`31732fe0c`](https://github.com/ShineBreaker/nosDshell/commit/31732fe0ce293a3e84b6984580aa8c1b750a8045)
- efficient-mode launcher, menus, pinning and battery pill：[`e21ff1dbc`](https://github.com/ShineBreaker/nosDshell/commit/e21ff1dbce40e79a6912a343180d16876d14d9f1)
- declare mouse param in empty-space click handler：[`f80ac75cb`](https://github.com/ShineBreaker/nosDshell/commit/f80ac75cb06967098ca6c54badf8ea13378a8683)
- top-anchor notification history：[`04c46bc6b`](https://github.com/ShineBreaker/nosDshell/commit/04c46bc6b1be24c2b59b1aeead99e37ba27eab1a)
- NDccRow head/tail scan survives async delegate incubation：[`2c32a14f3`](https://github.com/ShineBreaker/nosDshell/commit/2c32a14f31eeccb338b6bee730e03ed4463b5570)
- combo popups get the shared surface treatment：[`cdb91539f`](https://github.com/ShineBreaker/nosDshell/commit/cdb91539fbd7c27fbd82d84c3f496f0d14b39e32)
- niri layer rules switch to per-surface blur tiers — fixes the fullscreen blur：[`9bb20ada6`](https://github.com/ShineBreaker/nosDshell/commit/9bb20ada68de3e0026594f7b274b851e6d85c5d9)
- filmstrip wheel paging and slot-labelled apply buttons：[`60ec61098`](https://github.com/ShineBreaker/nosDshell/commit/60ec61098835b5203539c1b305dcae2df3a197d6)

### 变更

- notification-first home, module grid as all-settings page：[`b44b8941a`](https://github.com/ShineBreaker/nosDshell/commit/b44b8941a74fd6c5b0f7bdfb69c4378df319ff8a)
- rail highlight follows the scroll live：[`95c37fd6d`](https://github.com/ShineBreaker/nosDshell/commit/95c37fd6d2415c530f703c1e49c2892ca19b4ea0)
- two quick-switch rows, no overflow pages：[`116108cb5`](https://github.com/ShineBreaker/nosDshell/commit/116108cb59fdeff20f220d25d51d9b2e97b09295)
- cards are the quick-control pager's first page：[`dfa3f196b`](https://github.com/ShineBreaker/nosDshell/commit/dfa3f196bfa5e39fa520637d62905444d24e827b)
- selectable gauges on the system monitor card：[`0de3ffa29`](https://github.com/ShineBreaker/nosDshell/commit/0de3ffa2965783dfe0424ec377e0fa2137c6f652)
- quick-control slot sized for the cards page：[`c63f115d6`](https://github.com/ShineBreaker/nosDshell/commit/c63f115d6a2d027680495ce3bad272f621ebabe4)
- compact quick-control strip + collapse handle：[`5aa15985a`](https://github.com/ShineBreaker/nosDshell/commit/5aa15985a6a995d3ca72e9dccc20347ae24b404f)
- display detail page dropped (all controls duplicated), detail pages hug content：[`3374a18b3`](https://github.com/ShineBreaker/nosDshell/commit/3374a18b3fab14a5a9a1148fce33c025ace2ac75)
- collapse chevron pinned to the strip's bottom-right corner：[`9e9aef239`](https://github.com/ShineBreaker/nosDshell/commit/9e9aef23967b790ea9563a67d99aa4aae40a5f7a)
- notification list bottom-anchors to the quick-control strip：[`d108b4193`](https://github.com/ShineBreaker/nosDshell/commit/d108b419336483d54403dd6904b188a77c310b2d)
- anchor the whole notification column — empty state too — and drop phantom zero-height card loaders that ate layout slots：[`b9f4ff125`](https://github.com/ShineBreaker/nosDshell/commit/b9f4ff1259554e18cd0e68aae438063d925b4110), [`f115af00f`](https://github.com/ShineBreaker/nosDshell/commit/f115af00fa508a9a726c353be385d9810a43f5be)
- card toggles hide their actual regions (sliders, switch grid included); strip page order is user-configurable：[`e6e17df42`](https://github.com/ShineBreaker/nosDshell/commit/e6e17df42d6c1cb9f3d0071c186388410b33da57)
- modernised surfaces — labels, row actions, copy and zh terms：[`fd8c2ff25`](https://github.com/ShineBreaker/nosDshell/commit/fd8c2ff25e0f1ea02c002b79b4eb8770ce15b4a5)
- classify pointer/state colour feedback per DESIGN §1.7：[`6267027e2`](https://github.com/ShineBreaker/nosDshell/commit/6267027e20b97fc7b97454aaa85f8d5a45945f9f)
- launcher icon group shared by Dock and Launcher tabs：[`ec7f3bb38`](https://github.com/ShineBreaker/nosDshell/commit/ec7f3bb385e900976e06d61893ea482b4a7caac9)
- NListView scrolls the wheel along its layout axis：[`1e12cf11c`](https://github.com/ShineBreaker/nosDshell/commit/1e12cf11cd7a2f69f3f631899023267f4523bfad)
- launcher icon size slider applies in both dock modes：[`58e511b1d`](https://github.com/ShineBreaker/nosDshell/commit/58e511b1d928d9043e7c41dc286f652a0710287c)
- notification history day sections and app groups：[`f67595ea2`](https://github.com/ShineBreaker/nosDshell/commit/f67595ea2504372f68184e20c58472fa512a433f)

## [1.1.8] - 2026-10-12

一轮针对上游 issue 清单的核验修复：晚到的蓝牙适配器能恢复供电，应用自己调的音量不再被面板值压回，保持唤醒真正拦得住熄屏与锁屏，多屏 Dock 不再丢固定应用，窗口标题刷屏时任务栏图标也不再闪烁。顺手把三处复制的桌面项启动路径和三处工作区标签写法各收敛成了一处。

---

### 修复

- stop taskbar/workspace icons blinking on window title churn：[`e40af9958`](https://github.com/ShineBreaker/nosDshell/commit/e40af9958f29d935ca95b4b8ea8c5c36e3203534)
- elide long titles in media player without buttons：[`2df2969b5`](https://github.com/ShineBreaker/nosDshell/commit/2df2969b5e894666c998eca33456bf8dd0cf0947)
- keep pinned apps on other outputs with onlySameOutput：[`cd416d9d7`](https://github.com/ShineBreaker/nosDshell/commit/cd416d9d73e3b62c910a3808571a2ab6b24e80a5)
- let Keep Awake suppress the shell's own idle actions：[`e51ef83ed`](https://github.com/ShineBreaker/nosDshell/commit/e51ef83edb147961c703fa57780ce80607f260b5)
- stop sticky per-app volume from overriding the app itself：[`e4a85e34a`](https://github.com/ShineBreaker/nosDshell/commit/e4a85e34ab73225579af414ecd3d03b172794b67)
- re-sync adapter power when the adapter appears late：[`b20d25a47`](https://github.com/ShineBreaker/nosDshell/commit/b20d25a472f45da1bfc90a26ed1c35417e128796)

### 重构

- drop the dead search-focus hook from LauncherModel：[`04d3a9687`](https://github.com/ShineBreaker/nosDshell/commit/04d3a96877a328bf9d4a55e4d49d0255d7e8eb33)
- derive workspace label text in one place：[`4b2b2247f`](https://github.com/ShineBreaker/nosDshell/commit/4b2b2247f1bc0111beb00fbadd2a41ac061a8201)
- one launch path for desktop entries：[`e2dd5f151`](https://github.com/ShineBreaker/nosDshell/commit/e2dd5f15189d5f4b0b4fd72ccf9df9d3c44d3615)

## [1.1.7] - 2026-10-12

一次设置体系的整体审计与收口：每个声明过的键都有了读者、读者或归宿，设置页补上了缺失的控件，壁纸面板找回了纯色与收藏入口；悬浮从栏形态里独立出来，简约/边框两种形态都能叠加；凹槽线、行高、字号、空态图标这些散落在各处的字面量全部收进了令牌；配套的检查器护栏会让同类退化在 lint 阶段就被拦下。

---

### 新功能

- `nosdshell --version` 显示 shell 与 quickshell 版本（Guix 构建附带 fork commit）
- bash/zsh/fish 终端补全（`completions/`），随 Guix/Nix 包安装到标准目录
- add controls for appLauncher.displayMode and ethernetDetailsViewMode：[`7a595d4e6`](https://github.com/ShineBreaker/nosDshell/commit/7a595d4e65ce4b933660561b99c71873a572efe4)

### 修复

- restore solid-color and favorite entry points：[`577c5ec62`](https://github.com/ShineBreaker/nosDshell/commit/577c5ec62d71dd72a686f7913a6c2f971c98e238)
- clean up keys removed in d3f2097f2：[`1fedcd52b`](https://github.com/ShineBreaker/nosDshell/commit/1fedcd52bf321debcbaadaf6e5629673b24f8e92)
- read seed settingsVersion from Settings.qml：[`2b24dd57e`](https://github.com/ShineBreaker/nosDshell/commit/2b24dd57e2481b7cdfa1aab717f652182150ff79)
- sync settingsVersion and assert it in check-settings-keys：[`65d70c014`](https://github.com/ShineBreaker/nosDshell/commit/65d70c014a71e22eefcb6801e8f0ba2c24bb00a3)

### 观感

- add missing tokens for tray/lock/cc/empty-state：[`11a33415d`](https://github.com/ShineBreaker/nosDshell/commit/11a33415d3c67d0e1dee68bf710e6119c517539c)

### 重构

- add NDivider variant for DDE groove separators：[`e0f5f2ef3`](https://github.com/ShineBreaker/nosDshell/commit/e0f5f2ef320d51fa48bdccff5821bdd92094a613)
- remove ?? fallbacks on declared settings keys：[`25227fef3`](https://github.com/ShineBreaker/nosDshell/commit/25227fef385d5065e04382026482d97b93593888)
- make floating an independent bar option (v81)：[`94b17c78d`](https://github.com/ShineBreaker/nosDshell/commit/94b17c78d19c795ef8939b1ce14336f271a7606a)

### 文档

- dedupe provenance rule and fix README scope：[`21aa1d511`](https://github.com/ShineBreaker/nosDshell/commit/21aa1d511f867ba46c370570e5ff9dc34675d5cb)
- complete §6.1 removal registry：[`4b1303670`](https://github.com/ShineBreaker/nosDshell/commit/4b1303670645253eddd6beaf2edbfccf1e3e1d80)
- mark compat/unexposed keys at declaration and DESIGN §6：[`d70979951`](https://github.com/ShineBreaker/nosDshell/commit/d70979951e610b44238b3c3151f7062c90016376)
- regenerate for bar.rightClick*; lint guards the key set：[`388dfb590`](https://github.com/ShineBreaker/nosDshell/commit/388dfb590b3706ff31850615679cd11aedd7ec4e)

### 工程

- guard orphaned entry points and control-to-key refs：[`8d8e3ae64`](https://github.com/ShineBreaker/nosDshell/commit/8d8e3ae64aba498129a7ce34d2edba4536c76c1d)

## [1.1.6] - 2026-10-12

状态栏的可定制项补全了：形态（简约/悬浮/边框）、非独占显示模式、工作区切换时唤出、空白处右键动作（含自定义命令和跟随光标）都回到了设置页；老配置里残留的右键设置会被保留。

---

### 新功能

- restore upstream status-bar customization surface：[`f083f3dee`](https://github.com/ShineBreaker/nosDshell/commit/f083f3deebe22920bf9b75eda1385afb3974dda4)

### 修复

- install python in the qmllint container：[`b503a8902`](https://github.com/ShineBreaker/nosDshell/commit/b503a89024f4c65535bcf2be4b1b141872ffeefb)

### 文档

- regenerate settings reference for v1.1.5：[`0c5cb0c9b`](https://github.com/ShineBreaker/nosDshell/commit/0c5cb0c9bdfdeefabcb35bd6ce4a1857c790dfa4)

## [1.1.5] - 2026-10-11

一轮动效与稳定性的整体打磨：右键菜单、小组件弹层和全部下拉框、对话框补上了统一的淡入滑出动效，关闭弹层后偶发残留的模糊色块一并清除；通知图标在加高的气泡里垂直居中、气泡阴影不再偶发变形；还修掉了一类偶发崩溃——窗口或设备恰好在列表刷新的间隙被销毁时，dock、媒体、蓝牙、托盘、音频、电池等列表都可能踩到，这次统一收口。通用设置页正式接入 DDE 各视图，dock 设置按功能分组并可给插件条加间距、拼成时尚一体的胶囊。

---

### 新功能

- fade and slide popups, menus and tooltips on popup motion tokens：[`ee4c08d10`](https://github.com/ShineBreaker/nosDshell/commit/ee4c08d10587ca23dce1b539517067cecfff73c1)
- consistency checkers for settings keys and translations：[`46c9e6f82`](https://github.com/ShineBreaker/nosDshell/commit/46c9e6f8242e1e834d7e47414c9fa5f413c8f8f6)
- regroup the dock page by feature and hide what its switch disables：[`bbcf8c852`](https://github.com/ShineBreaker/nosDshell/commit/bbcf8c852366bcba1797d75967f2a4c1051d640e)
- plugin strip spacing knob + optional fused pill (fashion)：[`2f1c04513`](https://github.com/ShineBreaker/nosDshell/commit/2f1c04513242990d7bd05b364cf949035d1aed58)
- wire general settings into the DDE views, drop overlay frontend：[`390d8de79`](https://github.com/ShineBreaker/nosDshell/commit/390d8de7937def9d611ee8047873374767534f64)

### 修复

- keep service-owned QObjects out of remaining delegate models：[`db0b4f582`](https://github.com/ShineBreaker/nosDshell/commit/db0b4f582f6c28000221ab4b2c21d5b71cc22151)
- never nest NDropShadow inside its source; center bubble icon：[`559660a19`](https://github.com/ShineBreaker/nosDshell/commit/559660a19041a69c1a8ccd9a2c9945c3cdb331a5)
- keep Toplevel refs out of the app Repeater's delegate model：[`4f3563d8a`](https://github.com/ShineBreaker/nosDshell/commit/4f3563d8a22fc7244b9dacd927fe07a82f4bcdf4)
- re-send settled surface regions to dodge niri's blur cache race：[`11073ca12`](https://github.com/ShineBreaker/nosDshell/commit/11073ca12ec6ef53e2b2734ae9d84df31a5b8d0e)
- skip open watchdog for zero-frame popups：[`6ee22258a`](https://github.com/ShineBreaker/nosDshell/commit/6ee22258a4f9b2a4efa27a9948505a870b4c8af3)
- ride zero-frame popup cleanup on the hide commit：[`2d9ad9e95`](https://github.com/ShineBreaker/nosDshell/commit/2d9ad9e95e98b67ac1a7a23e575f2bcb7b145538)
- force pending blur-region commits on stock quickshell：[`97847f810`](https://github.com/ShineBreaker/nosDshell/commit/97847f810bb588d1e9c9b536939f2d3116cde404)
- commit blur region swaps so stale bands can't ghost：[`1af3caf9e`](https://github.com/ShineBreaker/nosDshell/commit/1af3caf9e91210b9f2653e928a9c5fab95b2e228)
- anchor popups and edge sheets to their host surface edge：[`2716aacda`](https://github.com/ShineBreaker/nosDshell/commit/2716aacda85850e14e6a5f1937dea099a7abff18)
- track animated bubble rects in notification and toast masks：[`ce27217c5`](https://github.com/ShineBreaker/nosDshell/commit/ce27217c584a8bf14c8a7625b157057c0c55aab4)
- keep resolvable clauses of compound visibleWhen in search index：[`2af064177`](https://github.com/ShineBreaker/nosDshell/commit/2af064177b972c225ba8d3891422e4533453ab81)
- wire strings to I18n.tr and drop unreferenced keys：[`f9f26f83a`](https://github.com/ShineBreaker/nosDshell/commit/f9f26f83a9391a4f89b6f30ee324908950addb5d)
- drop dead Noctalia layout keys via v78 migration：[`5fbffb3ce`](https://github.com/ShineBreaker/nosDshell/commit/5fbffb3ce42a7f4be14ad2f4b491857c4fea7b0a)
- center collapsed pill icons in their tile and normalize fashion cell padding：[`69713bc2c`](https://github.com/ShineBreaker/nosDshell/commit/69713bc2c05e92fc7754cd842f826417d27fa5b2)
- measure the real plugin area and restore the fashion clock's full item slot：[`e4a1db595`](https://github.com/ShineBreaker/nosDshell/commit/e4a1db595f396bd418874256f87175cb3c7b94f4)
- uniform dockPresentation interface and fashion tiles for every plugin：[`41bf38c2c`](https://github.com/ShineBreaker/nosDshell/commit/41bf38c2cc14858986af34777a86e0d6696a1b1f)
- detach launcher blur regions while their windows are hidden：[`c320aa9e2`](https://github.com/ShineBreaker/nosDshell/commit/c320aa9e2e2e134f19b675290a77503ccce18060)
- settings context menu follows the shell theme：[`05da309d8`](https://github.com/ShineBreaker/nosDshell/commit/05da309d8cff787b491b53592571a825d21d17e0)
- apply dock.deadOpacity to pinned apps in the taskbar widget：[`9f61def00`](https://github.com/ShineBreaker/nosDshell/commit/9f61def0099acf057a7fb73630c314c41f9af224)
- clearSearchOnClose now actually preserves text on reopen：[`bb5cf532c`](https://github.com/ShineBreaker/nosDshell/commit/bb5cf532c1fc6e95bc844da2865b273af6f39b69)

### 文档

- drop unverifiable plug-icon attribution：[`b80cc1a2f`](https://github.com/ShineBreaker/nosDshell/commit/b80cc1a2ff641e081859ec5e61bf1a438e0ca818)
- plain prose, one source per value, stale rules corrected：[`0b9042793`](https://github.com/ShineBreaker/nosDshell/commit/0b90427939dfa08161fd25a83055f09ed28fed9d)
- regroup by layer, migration recipes, general QML rules：[`157fa3f4d`](https://github.com/ShineBreaker/nosDshell/commit/157fa3f4d956df6bda802d9caebee2546311c48f)
- name the layer each fix belongs to：[`670fb8103`](https://github.com/ShineBreaker/nosDshell/commit/670fb8103148499c099da3ecb69f14f5abe9048a)
- plain, checked descriptions in README and CREDITS：[`e370d59e7`](https://github.com/ShineBreaker/nosDshell/commit/e370d59e78b51774fa458f125c980725362fdd48)
- plain prose and current facts in the auxiliary docs：[`afc6e35c1`](https://github.com/ShineBreaker/nosDshell/commit/afc6e35c126c8f5b54ff9224269d1bc3390147fc)
- root-cause working method and one source per rule：[`c26c0b865`](https://github.com/ShineBreaker/nosDshell/commit/c26c0b8653891b1874d666cbcbeb84703c419f0e)
- global-token integration + settings↔frontend parity：[`d953b6f1f`](https://github.com/ShineBreaker/nosDshell/commit/d953b6f1f115bf197ab5383ccc8e6231a3acf0a2)

### 其他

- just task runner + automated release script：[`4e5513a20`](https://github.com/ShineBreaker/nosDshell/commit/4e5513a20416adf4bee5c56cba366e619a66ede7)

## [1.1.1] - 2026-10-10

一轮观感抛光，顺带补了两项功能：深色模式可以跟随系统切换，电池挂上充电绿/低电红并支持滚轮调亮度；dock 小弹层不再压暗全屏，悬浮阴影的半透明黑块、下拉菜单透出页面文字、右键菜单省略文字这批毛边一并修平。

---

### 新功能

- 深色模式计划新增"跟随系统"，走 freedesktop portal 外观偏好：[`f23fc3de1`](https://github.com/ShineBreaker/nosDshell/commit/f23fc3de1efa349ef0561a7c4ba058ed6ba07b0c)
- 电池挂件按充电（绿）/低电量（红，阈值可调）着色；滚轮调亮度从电源键移到电池：[`c12e4fb6f`](https://github.com/ShineBreaker/nosDshell/commit/c12e4fb6fa47bc406b3c5d741e2d582f0fbedc45) [`c8df3851b`](https://github.com/ShineBreaker/nosDshell/commit/c8df3851bc7d80648c74841fcbdf0d03b4fe27d0)

### 观感修复

- dock 快弹面板不再触发全屏压暗：[`ca7e3ce94`](https://github.com/ShineBreaker/nosDshell/commit/ca7e3ce9482f1af3fe70da82ff403d13c5add88e)
- 悬浮控件阴影的半透明高原区 alpha 减半：[`10f7255a6`](https://github.com/ShineBreaker/nosDshell/commit/10f7255a63e59345fd49ab9cd6055890b1b80eb1)
- 壁纸压暗层固定纯黑，不再随主题染色：[`e592c5429`](https://github.com/ShineBreaker/nosDshell/commit/e592c54293c187ef3bfb066e592b33834098527f)
- 设置页下拉弹层改不透明底，菜单 accent 高亮块加 `radiusRow` 圆角：[`32979f75f`](https://github.com/ShineBreaker/nosDshell/commit/32979f75f970947e168c6d4e69cfa7cbc6a1f53b) [`f3aa14b1d`](https://github.com/ShineBreaker/nosDshell/commit/f3aa14b1de19d7b20080223875d592ff6c809245)
- 右键菜单宽度计入行内边距，短标签不再省略：[`3e1da7312`](https://github.com/ShineBreaker/nosDshell/commit/3e1da73125aa0dc3a299152f2b1bdc00512e6291)
- 勿扰通知的分组续行缩进恢复：[`590209e96`](https://github.com/ShineBreaker/nosDshell/commit/590209e96a4d7f55617764b02bbe1dd3350cec46)

### 设置修复

- 蓝牙/账户等模块页只渲染自己拥有的设置组：[`90228f713`](https://github.com/ShineBreaker/nosDshell/commit/90228f713cdc6772d27e1f3c0f5baee5107fa166)
- 配色方案卡栅格高度塌陷修复：[`ec1e4ec5e`](https://github.com/ShineBreaker/nosDshell/commit/ec1e4ec5e862535bcf56a19f666688a922560aad)

### 工程

- CI 增加 qmllint / 脚本 / 文档同步检查，tag 自动发版：[`90e456816`](https://github.com/ShineBreaker/nosDshell/commit/90e4568162732ca3acdc2d99bb22a7ff9db18c9d)
- README 双语化，Pages 挂载 Noctalia v4 wiki 存档镜像：[`6afbd7252`](https://github.com/ShineBreaker/nosDshell/commit/6afbd72522ca587cb57d3cbb7b73279323e61f01)
- 验证场景新增 settings-combo、dock-context-menu 等：[`05c7578c9`](https://github.com/ShineBreaker/nosDshell/commit/05c7578c994898abf071da0a6459a8088b8b22c3) [`22cb82894`](https://github.com/ShineBreaker/nosDshell/commit/22cb8289418dccfda0bbab3c7abb5a7279e9efcb)

## [1.1.0] - 2026-10-10

主题令牌体系补齐 + 全局白色图标自适应，另有一轮启动器/控制中心修复、性能与重构。

### 主题与图标

- 新增 `Color.onWallpaper` 令牌族（壁纸面恒白前景/叠加层/投影，DESIGN §1.5），壁纸面统一改用它，`onShell`/`overlay()` 在壁纸面禁用。
- 瞬时面（OSD/通知/吐司）整体主题化：`maskTransient` 令牌族 + light/dark 形态与 `ui.transientOpacity` 调节旋钮。
- 表面角色改走配色方案路由（MD3/Noctalia 染色），`accentOverride` 解析到 `m*` 角色层；剩余硬编码颜色全部替换为令牌；亮色模式 `onShell` 弱化层对比度提高。
- 烘焙成白色的 DDE 素材（设置导航、控制中心宫格与铃铛、mini 启动器右栏全套）按面重着色为 `onShell`——亮色面深色、暗色面白色；壁纸面按规范保持白色。
- freedesktop `*-symbolic` 图标按约定染为面墨：通知气泡/历史、mini/全屏/覆盖启动器应用图标、音频面板、图标预览全链路（`ThemeIcons.isSymbolicPath` + `NSymbolicImage.detectSymbolic` + `NImageRounded.symbolicColor`）；彩色图标与照片内容不受影响。

### 启动器

- mini 启动器两级分类列表（重分类点击回 "全部"）、时钟日期不省略、描边收敛为 1 px 发丝。
- 壁纸/空白处点击关闭、点击项直接激活而非旧选中、关闭时可选清空搜索框、打开设置/关机菜单前先关启动器。
- 全屏启动器亮色模式可读性修复；合成器提供模糊时保留 0.55 压暗层（壁纸面保持暗色，§1.5）。
- `LauncherCore` 状态管线并入内嵌 `LauncherModel`；网格右键菜单懒实例化。

### 控制中心与通知

- 页指示点主题化；快捷控制页几何统一并支持滑入分页；滑条恢复跟手；修复 switch 页 1 重复行与分页 chevron/wheel 的 TypeError。
- 边缘 scrim 改为局部阴影带并可按部分调节；通知历史列表虚拟化。
- `NotificationServer` 不再随每次设置保存重建（`org.freedesktop.Notifications` 自竞态）；溢出驱逐改为先删行后 `dismiss()`，修复快速通知间隔一条不弹的问题。

### Dock / 任务栏 / 其他修复

- 时尚托盘胶囊与电池按面令牌渲染；blur/mask region 跟踪重构（`NSurfaceRegion`）；全屏覆盖时释放 strip 输入区。
- "dock" 挂件设置写路由修复（此前静默丢弃）；工作区按屏过滤与 appId 匹配提取为共享件。
- OSD 显示期间再次触发就地刷新数值，不再重播弹出动画（对齐上游）。
- 位置服务无坐标告警每周期一次；蓝牙 discoverable/scanning 乒乓停止；SNI 模型冗余重写合并。
- 锁屏倒计时与快捷键说明在亮色模式保持白色。

### 性能与重构

- keep-alive 面板隐藏期预热；列表边缘按真实表面淡出到无（玻璃面统一）。
- 设置页折叠出 `NDisplayModeComboBox`、`NSubTabsPane`、`IconColorSettings`、`WidgetSettingsHelper` 等共享件；高级溢出页按对象重排；会话电源动作统一 `SessionActions`。
- 合成器 blur region 隐藏时分离；`debug` IPC 增加场景坐标与属性 setter 取证能力。

### 工具与打包

- `quickshell-nosd` 改为我们的 fork `ShineBreaker/quickshell-nosd`（上游 0.3.2 + 两个 pipewire UAF 修复 commit），原 `packaging/patches/` 本地补丁随之移除。
- `Scripts/test/bench.sh` 隔离性能基线；`verify.sh` 新增 cc-slider/launcher-dismiss/category/dock-widget-menu/notification-resave/notification-icon 等场景；`vinput` extent 参数解析修复。
- `DESIGN.md` 增补现代化演绎层说明（结构忠于 DDE 15，渲染层按现代惯例精修）。

## [1.0.2] - 2026-10-08

动效按 DDE 15 规范全面打磨并补充设计规范，另修复启动器崩溃与设置页滚动的两个结构性问题。

### 动效规范与实现

- `DESIGN.md` 新增三层动效规范（瞬变清单、曲线词汇表、不对称退场），`Commons/Style.qml` 补齐 DDE 节拍令牌；全部数值可溯源到 GXDE-OS 源码行号。
- 违禁曲线清零：`OutBack`/`OutInBounce`/`BezierSpline`/无效 overshoot 全部换成规范词汇。
- tooltip、菜单、箭头弹层显隐改为瞬变；22 处指针态颜色/透明度渐变瞬变化（对齐 DDE 即时重绘）。
- OSD：进入 160 ms `OutCubic` 淡入 + 上移 12 px，退出 120 ms `InCubic` 下移 8 px；数值条直跳不补间。
- 通知气泡：进入 180 ms 沿锚定边水平滑入 12 px，退出 300 ms `OutCubic`；错峰延迟的外漂修正。
- Toast 入/出拆分 180/300 ms；面板与遮罩退场统一 `InCubic`。
- 滚轮惯性 800 ms `OutQuint` 与程序化滚动 300 ms `OutQuad` 分开驱动。
- dock 提醒摆动按 `appswingeffectbuilder.h` 帧表重做（±8° 阻尼 + 18 px 抬升，约 2.2 s 一轮）。
- 控制中心 home↔模块页切恢复水平滑动（几何 Behavior 误挂换肤守卫修复）。
- 启动器：底框与内容统一进可动画面，mini 8 px 位移真正生效，黑幕/遮罩随面板透明度渐变；壁纸默认过渡对齐 DDE 约 1 s。

### 修复

- 启动器快速切换模式时偶发 `QQmlIncubator` 崩溃：委托孵化窗口内的服务回调用 `Qt.callLater` 移出孵化窗口，搜索结果模型每键入两次全量重置改为单次赋值。
- 设置页从启动器/IPC 打开时直跳目标模块（此前 1400 ms 从头滚到尾，懒加载期间看似卡住）；滚动动画只保留给 rail 点击与键盘翻页。
- dock 图标静止时倾斜 8°：摆动相位公式在 `swingPhase=0` 处读出 8°，旋转改为仅在摆动动画运行时生效。
- 长时间运行后偶发 `QQmlIncubator` 崩溃：toplevel/SNI 信号突发期间 `dockApps` 全量重赋值重入 Repeater 委托孵化；重建合并到事件循环单回合执行，且应用序/类型/置顶态/toplevel 集合不变时跳过赋值。
- 窗口全屏时该输出的任务栏/dock 自动隐藏（不留感应条、悬停不唤出），退出即恢复；niri 端经 ext-foreign-toplevel 关联窗口判定全屏，`DESIGN.md` §3.1 已记录语义。

## [1.0.1] - 2026-10-08

设置页 DDE 化收尾与一轮 Noctalia 业务逻辑保真审计整改：所有设置项统一行样式，几处在改造中丢失或断线的上游能力全部接回。

### 设置界面

- 统一行样式：裸行全部换成 `NDccRow`（设备单选、通知规则、自定义空闲命令、钩子、空闲状态、启动器图标、颜色选择行），同组行合并为一张卡、1 px 缝、首尾圆角自动推断。
- 标题列加宽度下限，"一周的第一天"等长标签不再折行；`NComboBox` 默认字段宽收窄。
- 快捷键录制器修复：已绑按键恢复显示，胶囊等分宽度、空槽改居中图标、清除按钮改为悬停显现。
- 消除 `NTabView.stacked` 下的重复组头；堆叠组间距统一。
- 高级设置拆分为任务栏 / 状态栏 / 显示器 / 面板与圆角四个堆叠组（复用每屏覆盖页，配置键零丢失）。
- 配色模板列表改为自适应多列网格；Toast、取色器、时间日期令牌等弹层统一到 transient/overlay 令牌。
- `settings openTab` 支持子页直达（`tab/sub` 路由兜底），`verify.sh` 新增 `settings-<tab>/<sub>` 与 `settings-scroll-*` 截图场景。

### 业务逻辑保真

- 恢复在线配色方案下载（`SchemeDownloader` + `ShellState` 方案缓存）。
- 恢复状态栏挂件编辑器：全局编辑器接入任务栏页，每屏覆盖页恢复位置/密度/显示模式/挂件编辑。
- 恢复通知历史键盘导航（Tab/方向键/Enter/Delete，动作项高亮）。
- IPC 修正：`openTab bar` 路由到任务栏页，`non_exclusive` 写回 `bar.displayMode`，启动器搜索透传不再被吞。
- vicinae 模板指向现存的 `nosdshell.svg`；迁移器不再产生孤儿设置键。
- Rust 工具（`nosd-theme`/`nosd-helpers`/`nosd-blur`）探测链回退 `target/debug`——开发机上非 release 构建不再让着色/输入注入静默失效。
- 确认有意移除项（更新检查、Changelog、遥测/赞助服务）并在 `DESIGN.md` §6.1 记录理由；关于页注明"更新由系统包管理器统一分发"。

## [1.0] - 2026-10-07

首个正式版本，也是仓库的第一个 tag（此前本地、远端均无任何 tag）。
nosDshell 基于 Noctalia v4（Quickshell/QML），保留其全部功能，以 DDE 15 的视觉语言重做每个界面；全部尺寸、透明度与动效时长取自 GXDE-OS 源码，规范见 `DESIGN.md`。

### 界面

- 统一任务栏：高效模式（通栏）与时尚模式（悬浮 dock），四个停靠方向；弹出层为锚定图标的带箭头矩形气泡。
- 启动器：DDE 风格全屏启动器（模糊壁纸背景，任务栏保持可交互）与迷你启动器；应用 / 命令 / 计算搜索与分类浏览。
- 控制中心：408 px 右缘框架，全屏毛玻璃；15 模块宫格、快捷开关分页与通知历史；设置页默认内嵌。
- 会话菜单：居中一排 140×140 按钮（关机 / 重启 / 挂起 / 休眠 / 锁屏 / 退出登录），默认选中锁屏，带数字键提示。
- OSD：底部居中 140×140 浅色气泡，覆盖音量、亮度与过载状态。
- 通知与 Toast：300 px 气泡逐条排队，DDE 风格动作按钮。
- 锁屏：底部信息带（时钟、日期、媒体与电源控制）+ 居中认证区。

### 继承自 Noctalia 的能力

- Niri / Hyprland / Sway / Scroll / Labwc / MangoWC 多合成器支持，多显示器、壁纸管理、桌面挂件、插件体系、设置迁移。

### 工具与打包

- Rust 工具：`nosd-blur`（壁纸预模糊）、`nosd-helpers`（单二进制多子命令）、`nosd-theme`（Material 主题处理）。
- Guix 打包（`nosdshell.scm`）与 Nix flake（含 home-manager / NixOS 模块）。
- 运行在上游 Quickshell 0.3.1，另带两个 pipewire UAF 补丁（`packaging/patches/`）。

[Unreleased]: https://github.com/nosDshell/nosD/compare/nosdshell-v1.8.0...HEAD
[1.8.0]: https://github.com/nosDshell/nosD/compare/nosdshell-v1.7.8...nosdshell-v1.8.0
[1.7.8]: https://github.com/nosDshell/nosD/compare/nosdshell-v1.7.7.5...nosdshell-v1.7.8
[1.7.7.5]: https://github.com/nosDshell/nosD/compare/nosdshell-v1.7.7.4...nosdshell-v1.7.7.5
[1.7.7.4]: https://github.com/nosDshell/nosD/compare/nosdshell-v1.7.7.3...nosdshell-v1.7.7.4
[1.7.7]: https://github.com/nosDshell/nosD/compare/v1.7.6.1...nosdshell-v1.7.7
[1.7.6.1]: https://github.com/nosDshell/nosDshell/compare/v1.7.6...v1.7.6.1
[1.7.6]: https://github.com/ShineBreaker/nosDshell/compare/v1.7.5...v1.7.6
[1.7.5]: https://github.com/ShineBreaker/nosDshell/compare/v1.7.4...v1.7.5
[1.7.4]: https://github.com/ShineBreaker/nosDshell/compare/v1.7.3...v1.7.4
[1.7.3]: https://github.com/ShineBreaker/nosDshell/compare/v1.7.2...v1.7.3
[1.7.2]: https://github.com/ShineBreaker/nosDshell/compare/v1.7.1...v1.7.2
[1.7.1]: https://github.com/ShineBreaker/nosDshell/compare/v1.7.0...v1.7.1
[1.7.0]: https://github.com/ShineBreaker/nosDshell/compare/v1.6.4...v1.7.0
[1.6.4]: https://github.com/ShineBreaker/nosDshell/compare/v1.6.3...v1.6.4
[1.6.3]: https://github.com/ShineBreaker/nosDshell/compare/v1.6.2...v1.6.3
[1.6.2]: https://github.com/ShineBreaker/nosDshell/compare/v1.6.1...v1.6.2
[1.6.1]: https://github.com/ShineBreaker/nosDshell/compare/v1.6.0...v1.6.1
[1.6.0]: https://github.com/ShineBreaker/nosDshell/compare/v1.5.0...v1.6.0
[1.5.0]: https://github.com/ShineBreaker/nosDshell/compare/v1.4.0...v1.5.0
[1.4.0]: https://github.com/ShineBreaker/nosDshell/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/ShineBreaker/nosDshell/compare/v1.2.1...v1.3.0
[1.2.1]: https://github.com/ShineBreaker/nosDshell/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/ShineBreaker/nosDshell/compare/v1.1.8...v1.2.0
[1.1.8]: https://github.com/ShineBreaker/nosDshell/compare/v1.1.7...v1.1.8
[1.1.7]: https://github.com/ShineBreaker/nosDshell/compare/v1.1.6...v1.1.7
[1.1.6]: https://github.com/ShineBreaker/nosDshell/compare/v1.1.5...v1.1.6
[1.1.5]: https://github.com/ShineBreaker/nosDshell/compare/v1.1.1...v1.1.5
[1.1.1]: https://github.com/ShineBreaker/nosDshell/compare/v1.1.0...v1.1.1
[1.1.0]: https://github.com/ShineBreaker/nosDshell/compare/v1.0.2...v1.1.0
[1.0.2]: https://github.com/ShineBreaker/nosDshell/compare/v1.0.1...v1.0.2
[1.0.1]: https://github.com/ShineBreaker/nosDshell/compare/v1.0...v1.0.1
[1.0]: https://github.com/ShineBreaker/nosDshell/releases/tag/v1.0
