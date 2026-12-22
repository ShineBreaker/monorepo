# 更新日志

本文件记录 nosd-gtk-theme 组件面向使用者的变更（nosd monorepo 的
`packages/nosd-gtk-theme/`；历史条目继承自 nosd-app-themes 仓）。
逐步实施过程、验证数据与当时的判断见

[docs/implementation-log.md](../../../../../docs/nosd-gtk-theme/implementation-log.md)。

格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，

版本号遵循[语义化版本](https://semver.org/lang/zh-CN/)。

## [Unreleased]

## [0.4.2] - 2026-12-22

对齐设置页控件与 GTK 控件状态：修正 entry、spinbutton、combobox、switch 与 check/radio 的悬停、选中配色，使明暗主题与 nosDshell 设置界面一致。

---

### 修复

- **控件状态配色**：`entry` / `spinbutton` / `combobox` 悬停恢复为字段底色，`switch` 悬停与选中态改用正确令牌，`check` / `radio` 悬停边框与选中底色对齐（05faa7b5）。

## [0.4.1] - 2026-12-19

内容与 0.4.0 相同：组件随 nosd 并入 `ShineBreaker/monorepo`（`apps/linux/nosd/packages/nosd-gtk-theme`），主题文件没有任何改动。

### 变更

- **仓库迁移**：源码改在 `ShineBreaker/monorepo` 下维护，发版 tag 仍为 `nosd-gtk-theme-v*`。

## [0.4.0] - 2026-12-18

基于统一令牌与生成器单源重建 nosd / nosd-dark 主题：全面支持 GTK4 与 libadwaita，控件几何、间距、圆角与状态梯度全部对齐 nosDshell 与 Kvantum。

### 变更

- 全面基于 `spec/tokens.toml` 经 `tools/gen-themes.py` 重建 `nosd` 与 `nosd-dark` 静态样式表，不再手工维护旧 CSS（83c9fe157）。
- 全面支持 GTK4 与 libadwaita（注入 `:root` `--*-color` 自定义属性、无边框 `32 px` 控件、`inset` 聚焦环、现代 `-gtk-recolor` 符号图标并清理全部 GTK3 废弃属性）（83c9fe157）。
- 对齐 4 px 格式塔间距、`16 px` 胶囊按钮、`32 px` 输入框与下拉框、`40×20` 开关、`2 px` 滑槽/进度条、叠加面阶梯及 38% 禁用态，并修复 `nosd-dark/index.theme`、`gtkrc` 背景色及居中复选图标资产（511472843）。

## [0.3.1] - 2026-11-17

修复 nosd-dark 内容面漂移：列表、侧栏、编辑区收敛到 `view_bg`，与亮色主题
及 Qt 端 `surface` 语义一致。

### 修复

- *暗色主题内容面收敛 `view_bg_color`*：`.view`、`list`、notebook stack、
  `.sidebar` 及 gedit 面板此前用 `shade(@base_color, 0.9)` 烘焙色，绕过了
  nosd.css 注入的 `view_bg_color` 覆盖层，导致 Thunar 侧栏与文件区底色偏暗、
  与 pcmanfm-qt 的 `surface` 面不一致（d8c60af0c）。

## [0.3.0] - 2026-11-16

主题更名 nosd，并与 nosDshell 设置页一比一对齐：控件面、叠加梯、按钮胶囊与
field 形态全部收敛到壳层令牌，11 套配色 × 明暗 22 组跨端截图审计全绿。

### 变更

- *主题更名 nosd*：`deepin`/`deepin-dark` 两套皮肤更名为 `nosd`/`nosd-dark`
  （deepin 为历史残留），GTK 2/3/4 与打包物料同步更新。引用旧主题名的配置需
  改为 `nosd`/`nosd-dark`。
- *与 shell 设置页一比一对齐（DESIGN §8）*：控件面接入壳层叠加梯，模板改用
  `alpha(前景,α)` 相对形式而非烘焙实色，滑槽/进度条未填充段叠在设置行卡上可见；
  按钮胶囊半径、field 去细边、指示器调色板跟随，数值统一走 `spec/tokens.toml`。

### 修复

- *滚动条滑块接入叠加梯 indicator 档*：滑块亮度与 shell 一致。
- *GTK4 spinbutton 文本节点接入字段面*：修复代际节点名导致的取色失效。
- *控件级几何与状态按令牌收敛*：圆角/边距/状态色对齐 shell，消除漂移。

## [0.2.0] - 2026-11-14

### 变更

- *GTK 复选/单选/开关改为调色板跟随的矢量实现*：GTK 3/4 全部皮肤（`deepin`、
  `deepin-dark` 的 `gtk.css` 与 `gtk-dark.css`）不再引用烘焙了旧蓝色 accent 的 PNG
  素材（`checkbox-*`、`radio-*`、`switch-*`）。指示器改为 CSS 盒体几何
  （`background-color` + `border`）配 `-gtk-recolor` 字形（新增
  `check-symbolic.svg`、`dash-symbolic.svg`、`radio-dot-symbolic.svg`），颜色全部走
  `@define-color` 变量，随 shell 模板注入的 `nosd.css` 动态跟随 accent。选中/悬停
  （`menuitem`、`modelbutton`、`row:selected`、`.view:selected`、`infobar`）与禁用态
  一并覆盖；`.view.content-view` 选择角标改为 accent 底 + `accent_fg` 对勾。
- *开关改 CSS 绘制*：`switch` 的灰轨与滑块用 `background-color`/`border-radius`
  画成，新增 `switch_trough_color`、`switch_knob_color` 两个可覆盖变量；`:checked`
  走 `accent_bg_color` 轨道 + 深色滑块，对齐 deepin 原版素材与 Kvantum 侧样式。
- *Kvantum 复选/单选与 GTK 收敛到同一形态*：`nosd.svg(.tpl)` 中
  `checkbox-checked-normal`、`checkbox-tristate-{normal,focused}`、
  `radio-checked-normal` 由「accent 实心底 + 反白字形」改为「中性描边框 +
  accent 字形」，与 GTK 侧（及 deepin 原素材的深色版）一致；`item-checkbox` 等
  菜单指示器保持「面底 + accent 字形」不变。

### 修复

- *GTK 取色覆盖被旁路*：`deepin-dark/` 默认值块中旧变量名持字面值、语义名反向
  引用，导致 `nosd.css` 注入的语义变量到不了选择器。默认值块重写为语义名持值、
  旧名（`fg_color`/`bg_color`/`base_color`/`theme_*`/`wm_*` 等）全部别名化，
  动态取色对 GTK 3/4 各皮肤全链路生效。
- *标题栏颜色脱离契约*：`headerbar`/`titlebar` 原走契约外的 `@toolbar_color`
  并残留 `border-color: blue` 字面量，深色下出现异色条与蓝边；改为
  `@headerbar_bg_color`/`@headerbar_backdrop_color`/`@borders`。
- *弹出层语义与 shell 不对齐*：GTK `popover.background` 由
  `shade(@base_color,0.8)` 改为 `@popover_bg_color`；Kvantum `menu-normal` 由
  `surface` 改为 `surface_container`。GTK/Qt 菜单与弹出层现在取同一语义色
  （shell `surface_container` 层级）。
- *`deepin-dark` 静态白卡*：`card_bg_color`/`card_fg_color` 残留浅色值，无
  `nosd.css` 时深色主题出现白卡；改为 `@view_bg_color`/`@view_fg_color`。
- *模板漂移*：仓库 Kvantum 模板与 `nosDshell/Assets/Templates/` 中副本恢复
  逐字节一致（含指示器收敛与 `menu-normal` 变更）。

## [0.1.0] - 2026-11-13

首个以 `nosd-app-themes` 名义发布的版本，替代 `deepin-gtk-theme`。

### 新增

-  *Kvantum Qt 主题* `kvantum/nosd/`：`nosd.kvconfig` 与 `nosd.svg`，基于 KvAdapta
  形制，按 DDE 15 的平面设计重绘配色与圆角。
-  *模板源* `nosd.svg.tpl`、`nosd.kvconfig.tpl`：把 SVG 的图形颜色与 kvconfig 的
  全套调色板角色改为 Material 3 占位符，由 nosDshell 渲染壁纸取色后写入
  `~/.config/Kvantum/nosd/`。
-  *Cinnamon / GNOME Shell 取色注入点* ：两个桌面环境的皮肤文件末尾以
  `@import url("nosd-accent.css");` 引入覆盖文件，随包分发只含注释的占位版。
-  *形状令牌与校验* ：`tokens.toml` 把 `DESIGN.md` §1.4 / §1.2 的半径、描边与控件
  几何抄成机器可读形式；`scripts/check-tokens.py` 校验 GTK CSS、Kvantum 配置与令牌
  三者的一致性。`make check` 为入口。
-  *三套打包* ：`debian/`、`rpm/`、`arch/`；三者落位一致，均提供
  `deepin-gtk-theme`。
-  *`install-user` 目标* ：装到 `~/.local`。Cinnamon 与 GNOME Shell 的取色覆盖文件
  只能写在用户主题目录内，这是它们生效的唯一安装形态。
-  *GitHub Actions 发布流水线* ：打 tag 触发，产出 tar.gz、deb 与 rpm。

### 变更

- 品牌与包名从 `deepin-gtk-theme` 重定为 `nosd-app-themes`，通过
  `Provides/Replaces/Conflicts` 平滑替换原包。
-  *GTK 主题颜色全量收敛* ：`deepin/` 与 `deepin-dark/` 的 GTK 3/4 皮肤中，所有颜色
  字面量改为 `@define-color` 引用。定义块分三层——基元字面值、与 nosDshell
  `Assets/Templates/gtk{3,4}.css` 同名的语义默认值、旧变量名的链式别名。旧名全量
  保留，外部样式表按旧名覆盖的行为不变。
-  *圆角按 `DESIGN.md` §1.4 校准* ：DDE 风格的 1–3px 微圆角统一收敛到令牌集合
  `{4, 5, 6, 8, 10}`，按选择器语义逐处归位。`-gtk-outline-radius` 作为派生值

（形状半径 + 焦点环外扩）一并核对。

- Kvantum 主题的几何向 DDE 靠拢：`scroll_width` 9→8.`splitter_width` 4→1.
  滑块手柄 18→15.`[LineEdit]` 左右内边距 2→8.`[PanelButtonCommand]` 非对称圆角。

### 修复

-  *深色主题 accent 不跟随调色板* ：`deepin-dark` 把字面值挂在 `active_color` 上，
  而覆盖层只重定义 `accent_bg_color`，导致 `theme_selected_bg_color`、
  `wm_button_active_bg`、`osd_*` 整族停在旧蓝。改为 `active_color @accent_bg_color`，
  并把字面值移到 `accent_bg_color`，避免自引用环。
-  *深色页签栏浅灰带* ：`kvconfig` 省略 `[GeneralColors]` 时，Kvantum 的
  `standardPalette()` 只填出现过的角色，未出现的角色回落到 Qt 默认调色板

（`Window` = `#efefef`）。Kvantum 不绘制菜单栏与工具栏底色，露出的正是这条默认值。

  补齐全套 28 个角色后消除。

-  *Cinnamon / GNOME Shell 边框变透明* ：St 不认识 `@define-color`，
  `border: 1px solid @x` 会保留宽度、丢掉颜色。这两个目录的皮肤回滚为字面值，
  取色改由 `@import` 覆盖文件承担。
-  *存量引用错字* ：`@base_Color`、`@hightlight_color`、`@border` 三处拼写错误
  导致的未定义引用。
-  *`.help_button` 死代码* ：两段同特异性声明中前段被后段的 `border-radius: 0`
  覆盖，删除无效声明。
-  *`linked` 组横纵圆角互换* ：两个文件继承了上游的复制错误，横向组外角被置 0，
  统一到 4px。

### 移除

- 上游的 GXDE / linuxdeepin 复用 workflow、OBS 构建配置与 `program-builder`。
- Kvantum 的浮雕式斜面色：四个斜面色拉平为 surface。KvAdapta 依赖它们画立体感，
  而 DDE 是平面设计。

### 已知限制

- GTK 2 主题为静态配色：`gtkrc` 语法没有颜色变量，明暗与取色均不生效。
- Qt 5 需要发行版额外提供 Kvantum 的 Qt5 插件；仅有 Qt6 插件时 Qt5 应用退回
  qt5ct 调色板。
- Cinnamon 与 GNOME Shell 在系统级安装（`PREFIX=/usr`）下为静态 accent。
- 深色主题独有的 `accent_*` 阴影族（`accent_hover_color` 等 9 条）仍为字面值：
  按 accent 派生明暗需要 `shade()` 等效实现，GTK 4 无对应函数。
