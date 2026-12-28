---
version: alpha
name: Guix Center
description: Guix System 桌面控制中心的设计系统。信息结构学 Windows 设置，形状、配色与状态反馈以 Material Design 3 Expressive 为准，组件排布学 Adwaita 的克制。
---

<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: LicenseRef-MITNC-1.0 -->

# Guix Center 设计系统

> 本文件服从 [全局设计准则](../DESIGN.md)；与全局准则冲突时以全局准则为准。

## 设计意图

Guix Center 是控制中心，不是展示品。全部视觉工作服务于一件事：让非技术用户在配置、部署、世代三个认知层级里不迷路。参照系按职责分工：

- **Windows 设置**贡献信息架构：左侧栏分组导航、顶部状态横条、卡片内分区、页面浅层级（最多两级）。用户在任何页面都应能回答「我在哪、这层还有什么、怎么回去」。
- **Adwaita（GNOME 40+）**贡献桌面成分：宽幅留白、标题与正文的两级对比、行内动作的克制排布。
- **Material Design 3 Expressive**贡献配色、形状与状态反馈：全套 MD3 颜色角色、MD3E 的圆角阶梯与全圆端按钮、用 container 对与状态层表达交互。配色与形状权重最高，因为用户的桌面（nosdshell）本身就是 Material You 动态取色体系，控制中心必须与桌面同色同调。

明确拒绝：Fluent 的亚克力与云母材质（Linux 桌面无对应物且徒增 GPU 成本）、Windows 11 的标题栏云母高亮、MD3 的浮动动作按钮（桌面控制中心没有拇指热区问题）、装饰性插画与营销式排版。

## 颜色

颜色是第一等公民，也是唯一允许随外部环境变化的设计维度。

### 三态配色

1. **跟随桌面（默认）**：配色由 nosdshell 的模板管道注入，用户换壁纸，控制中心跟着换调。主题不是应用内偏好，而是桌面的属性。
2. **MD3 基准回退**：nosdshell 管道缺失或 theme.json 不存在时，用 MD3 baseline 配色（下面的 tokens），浅深两套随系统明暗。
3. **手动覆盖**：用户可在设置里锁定一套配色不再跟随桌面（高级选项，默认关闭）。

### 角色映射纪律

界面任何一处颜色必须来自下表角色，禁止就地取色值或直接调用 `surface_container*` 与 `style.Palette.*`：

| 层级与角色 | 表面 / 文字 Token | 明暗映射与用途 |
|---|---|---|
| `L-1` 框架面 | `fillRail()` | 亮 `surface_container` / 暗 `surface_container_lowest`；侧栏、状态栏、作业面板底、文档抽屉外壳 |
| `L0` 内容画布 | `fillCanvas()` | 亮 `surface_container_low` / 暗 `surface`；页面底板、展开服务的内嵌缓冲画布 |
| `L-in` 内陷面 | `fillWell()` | 亮 `surface_container_high` / 暗 `surface`；输入框、代码块、日志、行内编辑、步进器槽、键帽 |
| `L+1` 内容面 | `fillCard()` | 亮 `surface_container_lowest` / 暗 `surface_container`；卡片、分段列表项、包瓦片、指标卡 |
| `L+1s` 次级色块 | `fillTint()` | 亮 `surface_container_low` / 暗 `surface_container_high`；概念格、目录导航、子主题列表、无图标底座、行内文档微按钮 |
| `L+1f` 搜索静息面 | `fillSearchRest()` / `fillSearchHover()` | 亮 `surface_container_high` / `surface_container_highest`，暗 `surface_container` / `surface_container_high`；悬浮搜索壳静息底与悬停态（对齐侧栏搜索胶囊与输入控件，并在展开/滚动时平滑抬升至 `fillOverlay()`） |
| `L+2` 抬升弹层面 | `fillOverlay()` | 亮 `surface_container_lowest` / 暗 `surface_container_high`；下拉面板、浮动批量条、Toast、模态对话框（暗色较 `fillCard` 抬升一档） |
| 静态弹层底/字 | `colorOverlayBg` / `colorOverlayText` | 仅用于 `Menu.Style` 与 `SetTooltipStyle` 等静态 `baseStyle` 上下文 |
| 语义细节底色 | `semDetailBg()` | `surface_container_highest` 40% 透明叠底，用于差异与语义摘要预览块 |
| `T1` 主文字 | `textPrimary()` | `on_surface`；正文、标题、主要标签 |
| `T2` 次级文字 | `textSecondary()` | `on_surface_variant`；副标题、说明、元信息、时间戳、未选中图标 |
| `T3` 禁用与弱分隔 | `textDisabled()` | `outline`；仅用于禁用图标与面包屑分隔符 `›`，正文保持两级 |
| 4 态语义色 | `textAccent()` / `textSuccess()` / `textWarn()` / `textDanger()` | `primary` / 专用绿 `success` / 专用琥珀 `warning` / `error`；链接与文本动作、正向、告警、危险与错误（与全局 [DESIGN.md](../DESIGN.md) 语义色职责对齐） |
| 主行动 | `palPrimary` 底加 `palOnPrimary` 字 | 一页最多一个；悬停 `stateAccentHover`，按下 `stateAccentPressed` |
| 次级行动 | `palSecondaryContainer` 底加 `palOnSecondaryContainer` 字 | MD3E 的 tonal button 与选中芯片 |
| 状态徽标与提示容器 | `palPrimaryContainer` / `palSecondaryContainer` / `palTertiaryContainer` / `palErrorContainer` | 配对应 `on_*_container`；状态徽标专用 |
| 交互态与边框常量 | `stateHover` / `statePressed` / `stateSelected` / `borderHover` / `borderFocus` / `borderHairline` / `dividerSubtle()` | 控件悬停/按下/选中/焦点及无遮罩弹层 `1px` 柔和防融边细框（`outline_variant`，仅配合阴影防同色融边） |
| 模态蒙层 | `palScrim` | 黑色 45% 透明蒙层，不随配色方案变化 |

MD3 的 container 阶梯没有跨极性的一致方向：亮色里越高越白，暗色里越高越亮。
所以「画布 → 卡片 → 弹层 → 内陷」必须按极性取角色，否则暗色下会把卡片做进地里。
`fillRail()` / `fillCanvas()` / `fillWell()` / `fillCard()` / `fillTint()` / `fillSearchRest()` / `fillSearchHover()` / `fillOverlay()` 是表面色唯一入口，定义在
共享库 `packages/go/mygokit/theme.go`（gui 包内经 `internal/gui/kit_aliases.go` 映射）；禁止调用点自己挑 container 角色，也禁止在两套极性里
各写一份。状态类属性（`Hover` / `Pressed` / `Focused`）只接受常量主题色，
不能用函数绑定；实心按钮的悬停与按下走 `stateAccentHover` / `stateAccentPressed`，
其余走 `stateHover` / `statePressed` / `stateSelected`。

```yaml
colors:
  primary: "#495D92"
  on_primary: "#FFFFFF"
  primary_container: "#DAE2FF"
  on_primary_container: "#001849"
  secondary: "#585E71"
  on_secondary: "#FFFFFF"
  secondary_container: "#DCE2F9"
  on_secondary_container: "#151B2C"
  tertiary: "#715573"
  on_tertiary: "#FFFFFF"
  tertiary_container: "#FBD7FC"
  on_tertiary_container: "#29132D"
  error: "#BA1A1A"
  on_error: "#FFFFFF"
  error_container: "#FFDAD6"
  on_error_container: "#410002"
  surface: "#FAF8FF"
  on_surface: "#1A1B21"
  on_surface_variant: "#626472"
  surface_container_lowest: "#FFFFFF"
  surface_container_low: "#F4F3FA"
  surface_container: "#EEEDF4"
  surface_container_high: "#E8E7EF"
  surface_container_highest: "#E3E2E9"
  outline: "#757680"
  outline_variant: "#C5C6D0"
```

上表是 MD3 baseline 浅色，作为回退与参照。暗色对应值在共享库 `packages/go/mygokit/theme.go` 的 `baselineDark` 表里，取 MD3 baseline dark 的对应角色。

## 字体排印

系统字体（GTK 平台的 fontconfig 默认），中文落 Noto Sans CJK，西文落 Inter 或 Cantarell 一族；等宽用 JetBrains Mono 或 system mono。控制中心不指定品牌字体，它是系统组件，用系统的字。

层级克制为九档字号阶梯加等宽代码，全部定义在共享库 `packages/go/mygokit/tokens.go`（`textStyle*()`，gui 包内经 `kit_aliases.go` 映射），禁止调用点写裸 `FontSize`；图标尺寸独立使用 `iconXS`（12px）、`iconSM`（14px）、`iconMD`（16px）、`iconLG`（24px）与 `iconSize()`，禁止用 `style.FontSize` 给 `ui.Icon` 定尺寸：

```yaml
typography:
  fontDisplay:
    fontSize: 26px
    fontWeight: Bold
    lineHeight: 1.2
    usage: 部署总览核心世代 Hero 标题（全应用唯一）
  fontPageTitle:
    fontSize: 22px
    fontWeight: Semibold
    lineHeight: 1.25
    usage: 页面主标题（pageHeader，一页一个）
  fontMetric:
    fontSize: 20px
    fontWeight: Bold
    lineHeight: 1.25
    usage: 指标瓦片核心数值（statTile）
  fontSection:
    fontSize: 18px
    fontWeight: Semibold
    lineHeight: 1.3
    usage: 页内大区段标题（sectionTitle）
  fontDialogTitle:
    fontSize: 16px
    fontWeight: Semibold
    lineHeight: 1.3
    usage: 模态对话框标题、空状态标题、包详情标题
  fontCardTitle:
    fontSize: 15px
    fontWeight: Semibold
    lineHeight: 1.3
    usage: 卡片标题、集合名、文件差异头、设置子标题、主行动强调按钮
  fontBody:
    fontSize: 13px
    fontWeight: Regular / Medium
    lineHeight: 1.5
    usage: 正文、导航项、偏好行标签、输入框、下拉选项、Toast 主文
  fontLabel:
    fontSize: 12px
    fontWeight: Medium / Regular
    lineHeight: 1.35
    usage: 按钮文字、状态胶囊、字段副标题、元信息、行内错误、行内等宽路径
  fontCaption:
    fontSize: 12px
    fontWeight: Regular / Semibold
    lineHeight: 1.4
    usage: 时间戳、快捷键键帽、侧栏分组标题、微标签；禁用更小字号
  fontCode:
    fontSize: 15px
    usage: 多行等宽代码编辑器与预览（textview.go）
```

不用斜体表达语义，同一文本块内不用字色大小区分超过两级。

## 形状、空间与弹层高度

全部间距、圆角、尺寸与弹层高度 token 定义在共享库 `packages/go/mygokit/tokens.go`，禁止调用点写裸数字字面量（包括 `0`，统一使用 `space0` / `radiusNone`）。

### 全局 4px 间距体系与格式塔原则

基础标尺以 4px 为步长（`space0 = 0`, `space1 = 4`, `space2 = 8`, `space3 = 12`, `space4 = 16`, `space5 = 20`, `space6 = 24`, `space8 = 32`），仅保留 `spaceSeg = 2` 作为分段列表共同区域的唯一半格例外。

按格式塔知觉组织原则赋予语义间距，并严格遵守嵌套不等式（内紧外松：`2 < 4 < 8 < 12 < 16 < 20 < 24 < 32`）：

| 格式塔原则 | 间距 Token | 数值 | 适用场景 |
|---|---|---|---|
| 共同区域（紧耦合） | `segGap` (`spaceSeg`) | `2px` | 同一分段卡片组内相邻行块、弹出菜单项间、侧栏同组导航项间 |
| 亲密性（原子耦合） | `gapAtom` (`space1`) | `4px` | 图标与文字、标题与紧邻副标题、标签与内联「文档」入口、字段行控件与错误文案、面包屑元素间 |
| 亲密性（组内关联） | `gapTight` / `rowGap` / `gapHeading` (`space2`) | `8px` | 同行动作按钮组、状态栏元素、卡片内行距、区段标题与其下方内容卡（`8 << 20`，明确标题归属） |
| 共同区域（同级单元） | `cardGap` / `padInset` (`space3`) | `12px` | 同区段相邻卡片/瓦片间距、列表行主列间距、内嵌缓冲容器内边距（严格小于外层 `16px`） |
| 容器边界与缩放步长 | `cardPadding` / `padRowX` / `padPrimaryX` / `treeIndentStep` (`space4`) | `16px` | 独立卡片内边距、分段行左右内边距、主按钮左右内边距、构建树缩进步长 |
| 闭合与图底隔离 | `sectionGap` / `floatMargin` (`space5`) | `20px` | 跨逻辑区段间距、Toast 与浮动批量条距窗口底边距离 |
| 页面与模态边界 | `pagePadding` / `padDialog` (`space6`) | `24px` | 页面主留白、模态对话框内边距 |
| 空白呼吸留白 | `padEmptyY` (`space8`) | `32px` | 空状态上下留白 |

控件内距与行高基线同样取 4 的倍数：`padControlY = 4`、`padControlX = 12`、`padRowY = 8`、`padPopover = 8`、`padBadgeY = 4`、`padBadgeX = 8`、`minHeightControl = 32`（同行输入、选择器、按钮等高）、`minHeightTreeRow = 32`、`minHeightRow = 44`、`sidebarWidth = 240`、`drawerWidth = 440`、`prefLabelWidth = 260`。

### 圆角层次与同心嵌套

MD3E 的形状阶梯按容器尺寸递进，且任何嵌套容器的内层圆角必须严格小于外层圆角（`R_inner <= max(4, R_outer - padding)`）：

```yaml
radius:
  radiusNone: 0px        # 无圆角重置
  radiusXS: 4px          # segInnerRadius（分段项相邻内角）、kbdRadius（快捷键键帽）
  radiusSM: 8px          # controlRadius（小型控件、菜单项、嵌套偏好组外角、无图标底座）、pressRadius（胶囊按下形变）
  radiusMD: 12px         # wellRadius（代码块、日志、内嵌编辑区、展开内嵌画布）
  radiusLG: 16px         # tileRadius（包网格瓦片、展开或选中服务独立卡、Toast）、popoverRadius（下拉与弹出菜单面板）
  radiusXL: 20px         # cardRadius（独立卡片、顶层分段列表首尾外角、横幅）、buttonPillRadius（按钮与导航胶囊常态半径）
  radius2XL: 28px        # dialogRadius（模态对话框）、sheetRadius（浮动批量条）
  radiusFull: 999px      # pillRadius（不做圆角形变的纯胶囊：输入框、状态徽标、步进器底栏）
```

同心递减落点：
- 弹出面板（`popoverRadius = 16`）配 `padPopover = 8` 与内部菜单项（`controlRadius = 8`），满足 `16 - 8 = 8`。
- 展开服务独立卡（`tileRadius = 16`）内包 `padInset = 12` 的缓冲画布（`wellRadius = 12`），再内嵌嵌套偏好组 `prefGroupNested`（`controlRadius = 8` 外角 / `segInnerRadius = 4` 内角），杜绝内角大于外角的倒挂。
- 软件包瓦片（`tileRadius = 16`）内的无图标底座采用 `controlRadius = 8`。
- 模态对话框（`dialogRadius = 28`）内嵌代码井（`wellRadius = 12`）与内部控件（`8` / `999`）。

### 弹层高度与 Z 轴层次（E0–E5）

界面使用六个明确的高度层级，配合 Z 轴顺序、极性自适应双层阴影（Key + Ambient，暗色透明度约 2 倍于亮色）以及无遮罩浮层的 `1px borderHairline`（`outline_variant`）柔和防同色面融边（内建勾选框等需满足 WCAG ≥ 3.0:1 的控件边界仍走 `UITheme().Border = Outline`）：

| 高度层级 | Z-Index Token | 表面 / 描边 / 蒙层 | 对应组件与构造器 |
|---|---|---|---|
| `E0` Base | `zLayerBase = 0` | `fillCanvas` / `fillCard` / `fillWell`，无阴影无描边 | 窗口主画布、静态卡片、列表行 |
| `E1` Raised / Drawer | `zLayerRaised = 10` | `fillCard` 悬停微抬（`shadowRaised`）；`fillRail` 侧滑抽屉左向阴影 `shadowDrawer()`（`elevDrawer()`） | 悬停瓦片与指标卡、右侧文档抽屉 |
| `E2` Popover / Menu | `zLayerPopover = 100` | `fillOverlay`（静态上下文用 `colorOverlayBg`）+ `1px` 细框 + `shadowPopover` / `shadowPopoverDynamic()`（`elevPopover()`） | 右键菜单、排序菜单、`valueSelect` 下拉面板 |
| `E3` Floating Sheet | `zLayerSheet = 200` | `fillOverlay` + `1px borderHairline` + `shadowSheet()`（`elevSheet()`） | 服务多选底部浮动批量条 |
| `E4` Modal Dialog | `zLayerDialog = 300` | `palScrim` 蒙层 + `fillOverlay`（无描边）+ `shadowDialog()`（`elevDialog()`） | 全部模态对话框、命令面板、确认弹窗（禁止模态套模态，二级确认改为弹窗内联确认条） |
| `E5` Transient Feedback | `zLayerToast = 400` / `zLayerTooltip = 500` | Toast：`fillOverlay`（或 `palErrorContainer`）+ `1px` 细框 + `shadowToast()`（`elevToast()`）；Tooltip：`colorOverlayBg` + `1px borderHover` + `shadowTooltip` | 全局底部 Toast 视口、元素 Tooltip |

### 形状纪律

- **按钮形变反馈**：filled、tonal、text、危险 text、带图标按钮与导航胶囊常态使用 `buttonPillRadius`（20px），按下时弹簧形变为 `pressRadius`（8px）并伴随轻度缩放（`Scale(0.96)`）；`MinHeight(minHeightControl)`（32px）与 4 倍数 padding（filled `8×16`、tonal `4×16`、text `4×12`）保证全站按钮与输入控件同高。
- **输入类控件共用一个形状**：`inputLook()` 定义胶囊、`fillWell` 填充、常态无描边、悬停 `borderHover` 细框、焦点 `borderFocus` 细框。单行输入与选择器必须走 `valueInput` / `valueSelect`，不直接调 `ui.TextInput` / `ui.Select`；多行编辑一律经 `textview.go` 的构造器，行内编辑器另用 `editFrame`（`wellRadius`，不是胶囊）。
- **零水平分隔线与闭合描边预算为零**：卡片、列表卡、横幅、胶囊、按钮、模态对话框一律不画闭合边框，且列表行间与卡片头部不画水平分隔线。需要分隔时使用 `fillCanvas` 层差或 `segGap`（2px）分段缝隙。只有输入控件交互态细框、开关/复选框以及无遮罩浮层（`E2`/`E3`/`E5`）防融边细框例外。
- **区段标题上提至画布层**：集合、列表组与偏好组的标题直接落在 `fillCanvas` 上，不再包裹在首行大卡片内；卡片只包裹真正独立的内容片段，避免卡中套卡。
- **对话框靠蒙层与阴影分面**：`fillOverlay` 底加 `shadowDialog()` 与 `palScrim`，统一经 `styleDialog` 构造并挂载入场/退场弹簧过渡。
- **状态层**：实心按钮悬停 / 按下用 `stateAccentHover` / `stateAccentPressed`（`primary` 混 8% / 12% `on_primary`）；其余控件用 `stateHover` / `statePressed` / `stateSelected`。状态类属性只收常量主题色，不接受函数绑定。
- 间距一律 4 的倍数（分段缝隙 `segGap = 2px` 例外）；密度基调是桌面紧凑，行高 44px、卡片内边距 16px。

## 层级与降噪

一屏同时出现的「框」最多三层：框架面、画布/内容面、内陷面。超过三层就是视觉疲劳，
而不是信息变多。

### 三阶视觉权重纪律（拉大主次差距）

每一屏严格区分三个信息权重层级，杜绝主次同重、满屏抢眼：

| 权重层级 | 视觉预算 | 承担内容 | 字阶与色阶约束 |
|---|---|---|---|
| **Tier 1 焦点层** | ≤15% 视觉墨水 | 页面唯一视觉锚点（如部署 Hero 世代与主行动按钮）、每页最多 1 个 Filled CTA、真正需要干预的错误/警告异常态 | `fontDisplay`/`fontPageTitle`/`fontCardTitle` + `Semibold`/`Bold` + `T1` 或语义色 |
| **Tier 2 扫描骨架** | ~60% 视觉墨水 | 实体主名称（软件包名、服务名、频道名、字段名、世代号）、当前可编辑值 | `fontBody` + `Regular`/`Medium`（非主标题克制使用粗体）+ `T1` |
| **Tier 3 退后层** | ~25% 视觉墨水 | 元信息（时间戳、短哈希、来源域名、模块路径、默认说明）、常态行内次级动作、顶部导航框架 | `fontLabel`/`fontCaption` + `Regular` + `T2`（弱分隔/禁用项 `T3`） |

可执行红线：
- **常态静默（Quiet by Default）**：列表行、表格行与卡片内的次级操作（详情、文档、刷新、移除、排序、代码片段）常态呈现为低饱和 `textSecondary` 灰字，仅在悬停所在行/卡片或键盘聚焦时点亮主蓝或警示红；禁止在静态页面上同时亮起一排鲜红「移除」与多个高饱和次级胶囊。
- **例外专属徽标（Exception-Only Badges）**：默认常态（「已完成」「已安装」「已同步」）不挂彩色胶囊徽标（必要时仅用极轻的图标或单字注记）；彩色语义徽标只留给需要用户干预的例外态（失败、缺失、当前运行世代、待应用、未提交、频道锁漂移）。
- **每页单一重锚**：次级信息卡片（如部署页辅助摘要条）不得使用与页面主 Hero 同量级的 `20px Bold` 大字和大白卡片抢占焦点。
- **卡片内不再套卡片**：区段标题落在 `fillCanvas` 上，下方由分段列表（`fillCard` 行块 + `segGap = 2px`）或 `fillCard` 独立瓦片组成；单输入框（如频道页搜索）不单独套外层卡片。
- **同一区域的控件必须同高**：胶囊输入框、选择器、胶囊按钮在同一行时统一 `minHeightControl = 32px`。

## 成分

### 侧栏

左侧 240px 固定宽，`fillRail` 底，无右边框，底部分组之间以留白代替横线。内容画布（`fillCanvas`）嵌入框架面（`fillRail`）时，左上内角（以及底部存在作业面板时的左下内角）采用 `cardRadius`（20px）圆角裁剪。分组：部署（置顶）、配置（软件、服务、系统、各领域页、机器）、插件页（动态）、文件与设置（置底）。当前页用 `primary_container` 底加 `on_primary_container` 字加 `buttonPillRadius` 的选态，按下形变为 `pressRadius`；未选中图标 `on_surface_variant`，选中图标 `on_primary_container`。条目前缀 16–17px 线性图标，单排一行，溢出省略。全局待办计数（待应用数、未提交数）统一落在侧栏对应导航项右侧的紧凑数字徽标上。

### 顶部导航条（安静框架层）

顶栏退居纯导航与快捷工具框架（`fillRail` 底、无下边框），不再堆砌彩色状态胶囊：左侧放后退/前进、两级面包屑与中间省略的仓库名/分支（全部 `on_surface_variant` 弱化呈现），右侧放上下文撤销（仅可撤销时出现）、手册（F1）与刷新（Ctrl+R）。仓库异常与待办状态由侧栏数字徽标与部署页上下文横幅承担，彻底消除多处重复告警与窄窗溢出。

### 卡片、分段列表与软件包网格

- **分段列表（Segmented List）**：`listCard`、`prefGroup` 与服务/配置条目列表采用 MD3E 分段形态。区段标题与元信息直接落在 `fillCanvas` 上；列表项是独立的 `fillCard` 行块，项间留 `segGap = 2px` 画布缝隙，首项顶角与末项底角为 `cardRadius`（20px），相邻内角为 `segInnerRadius`（4px），单项四角均为 20px。服务行展开或被勾选时，圆角弹簧形变为 `tileRadius`（16px）独立成卡；展开内容嵌入 `fillCanvas` 的 `wellRadius`（12px）内嵌画布中，其内偏好组走 `prefGroupNested`（`controlRadius = 8px` 外角 / `segInnerRadius = 4px` 内角），严格保持嵌套圆角递减。
- **软件包卡片网格**：软件包集合采用应用商店式响应式卡片网格（CSS Grid 自动分列，轨道最小 300px、行高 `packageCardHeight = 108px`、瓦片间距 `cardPadding = 16px`）。集合标题、正文说明与元信息直接落在 `fillCanvas` 上，头部右侧保留排序与代码片段入口；下方每包是一张无描边的 `fillCard` 瓦片卡片（`tileRadius = 16px`），内边距 `16/16/12/16`，含 `packageIconSize = 36px` 图标（无图标时为 `fillTint` `controlRadius = 8px` 圆角底座）、`15px Semibold` 包名、`12px` 柔和简述（不以版本号顶替简述位）、底行左侧等宽版本号注记以及右下「详情」「移除」动作（`cardMutedButton`，常态次级灰降噪、悬停卡片或按钮时点亮语义色），悬停微抬 `Y(-1)` 并激活 `shadowRaised`。

### 按钮三级

1. **filled**：`primary` 底、`on_primary` 字、全圆端，一页一个的主行动（应用、部署）。
2. **tonal**：`secondary_container` 底、胶囊形，行内次级动作（配置、排序、打开板块）。
3. **text**：无底、字色 `primary`，跳转、查看、取消等弱动作。

行内危险动作用 text 按钮加 `error` 字色；不可逆破坏性确认弹窗的主确认按钮允许使用红填充 `destructiveFilledButton`（默认焦点落在取消按钮）。按钮族全部由 `filledButton` / `tonalButton` / `textButton` / `dangerTextButton` / `destructiveFilledButton` / `iconTextButton` / `tonalIconButton` 构造，不直接调 `ui.Button`。

## 两条交互裁决

**图标跟随文本色（currentColor）。** 图标资源是一份 Lucide 描边 SVG，颜色继承所在元素的文本色：导航条目按选中态设 `on_primary_container` / `on_surface_variant`，图标不单独烘焙主题色。

**服务行没有开关。** 配置文件是程序的序列化格式，注释切换会在文件里留下死数据，且与「移除」语义重叠：在即启用，不在即没有。行首是常驻多选框，勾选后底部浮现批量条：批量移除、批量聚类到用户指定的集合（现有 define 或新建领域）。显示模式（跟随系统、浅色、深色）在设置的外观页；主题是桌面属性由 nosdshell 渲染，显示模式是应用内覆盖。

## 偏好行（字段编辑的解剖学）

服务展开区与字段页的每一行是独立 `fillCard` 分段行块；模态浮层与悬浮搜索胶囊统一使用 `fillOverlay` 底面：

- 行最小高 44px，上下内边距 `padInset = 12px`、左右 `padRowX = 16px`，列间距 `cardGap = 12px`；行间由 `prefGroup` 的 `segGap = 2px` 缝隙隔开，不画水平分隔线；首尾外圆角 20px，相邻内圆角 4px。
- **同组统一固定左列宽与垂直对齐**：标题用 `14px Medium`（`textStyleBodyMedium`），副标题用 `12px` 柔和次级灰（`textStyleCaption`，最多 3 行）。同一组内所有宽控件行无论是否带副标题，统一使用固定左列宽 `prefLabelWidth = 260px`（说明文本在左列内自动折行），确保右侧全部输入框左缘严格对齐成一条垂直线；紧凑控件行（`prefRowCompact`：开关、步进器、分段选择、短枚举、无符号胶囊值+代码片段）让左列 `Grow(1)` 舒展吃满剩余宽度，控件紧贴右侧；单独的符号/gexp/opaque 值收进 `fillWell` `controlRadius` 短胶囊（最大 `prefValuePillMaxWidth = 260px`），紧邻右侧「代码片段」按钮。
- 值的形态决定控件：字面量（字符串、数字、枚举、布尔）行内直接编辑；符号引用显示符号名加「代码片段」按钮，编辑在符号的定义处进行；gexp 与不透明值单行省略加「代码片段」按钮，编辑走字段级片段替换。每个值都必须有编辑路径，不存在只能看的值。
- 列表值（字符串或符号列表）用 chip 流：已有项是 `fillWell` 胶囊、横向排列可逐个删除，末尾一个添加输入框；禁止「值一列、输入框另一行」的纵向漂移。
- 字段按名称族分组（身份、生命周期、进程、其他），组间 12px 小标题落在画布层上，不长串平铺。
- 编辑反馈在行内：提交失败的原因显示在该行控件下方，`error` 字色。

### 开关与选择

开关用 MD3 形：track `surface_container_highest`，开时 track `primary`、thumb `on_primary`。数字字段用胶囊底栏内的「− 值 ＋」三段步进器（`numberStepper`），不使用 mygo 自带的方框 NumberInput。多选态（服务分类）行首出现 checkbox，进入选择态时底部浮出动作条（`fillOverlay` 底 + `elevSheet()` 抬升阴影 + 弹簧入场）。

### 软件与服务页一体化悬浮搜索壳

软件页与服务页采用单一滚动容器与一体化可变形 `Sticky` 悬浮搜索壳（无外层卡片底板与冗余「集合」标题）：

- `ui.ScrollView` 配 `.ScrollbarInsets(style.Pad(68, 0, 0))`，根 `ui.Column` 严格保持 3 个直接子元素（页眉、固定 `searchBarHeight = 44px` 的 Sticky 锚点、集合列表容器），以保留列表 O(log N) 裁剪性能且不挤压下方集合卡片。
- **三态表面与形变动效（`trSearchShell` 240ms 弹簧 + Oklab 混色）**：
  - 静息态：`fillSearchRest()` 柔和底色、透明无描边、无阴影（`shadowNone`）、完整胶囊圆角 `sheetRadius`（28px），右侧仅显示 `/` 键帽（不塞置灰「联网搜索」死按钮）。
  - 悬停/聚焦/滚动态：底色平滑抬升至 `fillSearchHover()` / `fillOverlay()`，滚动浮起激活 `shadowSearchFloat()` 与柔和 `borderHairline()`（`outline_variant`）；聚焦时描边与放大镜图标切换至 `palPrimary()`。
  - 展开查询态：外框圆角由 `sheetRadius`（28px）弹簧形变为 `cardRadius`（20px），保持统一 `searchMaxWidth`（680px），右侧经 `trSearchControl` 按需滑入 `×` 清空与定宽 `loadingButton` 联网搜索；壳内经 `trSearchResults`（220ms 展开 / 150ms 快退）无缝展开限高滚动（`searchResultsMaxHeight = 420px`）的结果区，顶部以 `1px` 内缩 `dividerSubtle` 分隔，结果行采用透明底 `wellRadius` 悬停高亮、左侧 `32×32` `fillSearchRest()` 图标底座与 `·` 拼接元信息，彻底消除暗色融底与卡中套卡。
- 外围透明区设置 `.PassThrough(true)` 不拦截滚轮与点击；支持 `/` 聚焦、`Esc` 清空（IME 组合态安全）。

### 对话框

所有模态由 `styleDialog` 统一配置 `backdrop` 视口呼吸边距（`pagePadding = 24px`），面板采用 `Width(Fill) + MaxWidth + MaxHeight(Fill)`，窄窗口自动收缩、绝不触边溢出。表面统一走 `elevDialog()`（`fillOverlay` 底加 `shadowDialog()` 与 `zLayerDialog`）、`dialogRadius`（28px）、无描边，并赋予弹簧入场与快退动效。

### 任务进度与过程可视化（去终端化原则）

底部作业面板与部署页「近期作业」面向非技术用户，以**图形化过程演示**为唯一默认形态，遵循渐进披露原则（见全局 [DESIGN.md](../DESIGN.md) §3）：

- **常规视图零终端字样**：面板顶栏摘要、步骤条、子任务卡片与部署页「近期作业」只展示结构化的中文人话状态（如「正在同步 4 个频道 (3/4)」「正在预构建组件」「已释放 1.4 GiB 存储空间」），严禁直接暴露 stdout/stderr 原始行、`!` 前缀、退出码、原始命令行或英文终端日志。
- **日志按需披露（「详细」开关）**：原始终端输出默认隐藏，仅在用户主动点击面板右上角「详细」按钮后展开只读等宽日志查看器（`fillWell` 表面、`textview.go`）；再次点击「收起详细」切回图形化视图。
- **全过程图形化覆盖**：所有异步作业（部署管线、频道并行更新、垃圾回收、世代回滚与修剪、频道索引重建、定位数据库更新、Git 提交、服务控制、插件动作）统一由 `JobProgress` 驱动以下视觉组件：
  - **总体进度条**：全圆角细胶囊轨道（`fillWell` 底轨 + `palPrimary` 填充，成功转 `textSuccess`，失败转 `textDanger`），确定比例平滑过渡，不确定阶段以柔和往复流光指示活动（遵守 `ReduceMotion`）。
  - **水平步骤流（Stepper）**：多阶段任务横排各步骤节点，以图标与语义色区分「等待 / 进行中 / 完成 / 失败 / 跳过」，节点间由状态连接线衔接，节点下附阶段名与简短耗时或子计数。
  - **阶段可视化舞台**：按任务类型自动呈现对应图形卡片。频道更新与 `time-machine` 拉取阶段以响应卡片网格展示各频道同步状态与短提交；构建与 Home 阶段展示升级版构建树（含多色占比条、无衬线包名与版本拆分、行内迷你进度条、中文构建阶段译名以及「活动 / 全部」一键筛选）；单步维护作业（GC、回滚、修剪、索引、插件）展示结构化进度状态卡与关键指标。
- **失败三要素引导**：作业失败时不强行铺开满屏原始日志，而在图形化步骤条标红失败环节，并在上方展示三要素错误横幅（失败对象 + 简明原因 + 下一步操作：「查看详细」切入日志或「复制日志路径」）。

- **禁止模态套模态**：所有二级确认（如代码片段编辑检测到 define 重命名时的引用重写确认）一律在当前对话框底栏上方平滑展开内联确认横幅，不再叠开第二层模态弹窗。
- **统一解剖学（标题与底栏分离）**：
  - 顶栏第 1 行为单行省略标题（`SingleLine + Ellipsis`，完整文本放 Tooltip）及至多 1 个类型徽标；
  - 顶栏第 2 行为柔和行内元信息（`file:line · 引用数 · 快捷键/说明`），不堆砌胶囊徽标；
  - 中部为弹性内容/等宽编辑器区（`fillWell` 底、`wellRadius = 12px`、无描边）；
  - 底栏为统一动作行：左侧放辅助动作（如「在文件页定位」「格式化」「检查缺失导入」），右侧固定 `[取消]` `[主操作]`；禁止把保存/取消按钮塞入顶栏与长标题争抢宽度。

## 动效

按 MD3 Expressive 物理弹簧系统设计，全部词表与 `*ui.Transition` 实例集中在共享库 `packages/go/mygokit/motion.go`：

- **Effects 弹簧**（临界阻尼 `Bounce: 0`，启用 `Oklab: true` 混色，绝不过冲，用于颜色、透明度与边框色）：
  - `motionFastEffects`：`150ms`，用于行悬停、输入框焦点与纯色反馈（`trEffect`）。
  - `motionDefaultEffects`：`220ms`，用于导航选态切换（`trNav`）与遮罩淡入淡出。
- **Spatial 弹簧**（适度弹性与速度连续，用于位置、尺寸、缩放与圆角形变）：
  - `motionFastSpatial`：`220ms, Bounce: 0.12`，用于卡片瓦片悬停微抬 `Y(-1)` 与按压 `Scale(0.985)`（`trCard`），以及下拉菜单与右键弹出层（`trMenu`，启用 `Flip: true` 按朝向自动翻转位移）；按钮按压圆角形变（`20px → 8px`）与 `Scale(0.96)` 使用 180ms 临界阻尼弹簧兼顾色彩不过冲（`trButton`）。
  - `motionDefaultSpatial`：`240ms, Bounce: 0.12`，用于服务分段圆角形变（`trSegment`）、对话框缩放上浮（`trDialog`）、文档抽屉右滑（`trDrawer`）、底部浮动条上浮（`trSheet`）与 Toast 浮层入场（`trToast`）；展开/折叠容器（`trExpand`）采用 `220ms, Bounce: 0.06` 的 `Collapse` 弹簧与 `160ms` 快退。
  - `motionPage`：`200ms, Bounce: 0.06`，驱动路由切换的 Fade Through 淡入过渡（`ui.PageFade`）；所有过渡时长严格 `<= 250ms`（对齐全局 [DESIGN.md](../DESIGN.md) §9）。部署页采用嵌套布局路由（`/deploy/{tab...}`），页眉与胶囊标签栏常驻不动，仅内层标签内容区过渡。

浮层、提示与文件树规则：
- 下拉菜单与 `valueSelect` 使用 `elevPopover()` / `popoverRadius`（16px）与 `menuMotion()`，内边距 `padPopover`（8px）配 `controlRadius`（8px）菜单项，选择器箭头随展开态旋转 `180°`。
- Toast 走 `ui.ToastViewportBase`（`elevToast()`、`popoverRadius` 16px、`toastMotion()`、`zLayerToast` 400），同标题消息按 ID 就地合并更新；即时生效的开关与下拉选项修改不再弹出「已保存设置」Toast。
- 文件树左栏固定 `16px` 折叠指示槽 + `16px` 类型图标列，行内全圆端胶囊悬停与 `secondary_container` 选中态；底部保留足够内边距避开外框圆角裁切。

桌面克制底线与文案极简纪律：对于 `>1s` 的异步操作必须提供行内加载指示与进度/取消反馈；当桌面环境开启减少动态效果（`ReduceMotion`）时，空间位移、缩放与折叠自动退化为瞬切，保留平滑的颜色与透明度过渡。标题与控件自解释，页面页眉与卡片不写复述标题的副标题或冗长操作说明书；仅在不可逆风险、特权边界或参数格式提示处保留一句短提示（通常 ≤ 18 字）。

## 图标

`iconXS`（12px）、`iconSM`（14px）、`iconMD`（16px）、`iconLG`（24px）线性图标，stroke 2px，风格取 Lucide 与 Material Symbols outlined 的交集（线性、圆角接头），尺寸统一由 `iconSize()` 设置。一般业务按钮带文字伴随；通用无歧义图标按钮（如 `←` / `→` / `×` / `⋯`）允许纯图标，但必须同时提供 `.Label()`、`.Tooltip()` 与充足点击热区（内联至少 `32px`）。图标不单独烘焙颜色，随所在元素的文本色。

## 主题注入管道

nosdshell 的模板机制接管配色生成：

```mermaid
flowchart LR
    A[nosdshell 取色<br/>壁纸与方案] --> B[渲染模板<br/>~/.config/nosdshell/templates/guix-center.json]
    B --> C[输出<br/>~/.local/state/guix-center/theme.json]
    C --> D[guix-center 启动读取<br/>文件监控热更新]
```

`theme.json` 的 schema 是 MD3 角色名到 hex 的平坦映射（`{"primary": "#…", "on_primary": "#…", …}`），浅深两个顶层键 `light` / `dark`。guix-center 跟随系统明暗选一套；管道缺失时回退 MD3 baseline。窗口每两秒读取调色板，只在颜色改变时发布新主题。`fillCanvas` / `fillRail` / `fillCard` / `fillWell` / `fillTint` / `fillOverlay` 按当前极性取角色，亮暗两套不各写一份。模板文件与 user-templates.toml 片段在 `assets/theming/`。
