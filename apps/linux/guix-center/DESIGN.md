---
version: alpha
name: Guix Center
description: Guix System 桌面控制中心的设计系统。信息结构学 Windows 设置，形状、配色与状态反馈以 Material Design 3 Expressive 为准，组件排布学 Adwaita 的克制。
---

<!-- SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com> -->
<!-- SPDX-License-Identifier: MIT -->

# Guix Center 设计系统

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

界面任何一处颜色必须来自下表角色，禁止就地取色值：

| 窗口与内容画布 | `surface` / `surface_container_low`（暗色 `surface`） | 页面底板，与内容卡片保持层差；用 `fillCanvas()` |
| 侧栏、状态栏、作业面板 | `surface_container`（暗色 `surface_container_lowest`） | 框架面，退到内容画布之外；用 `fillRail()` |
| 卡片、分段列表项、包瓦片、对话框 | `surface_container_lowest`（暗色 `surface_container`） | 内容面，浮在画布之上；用 `fillCard()` |
| 输入框、代码块、日志、行内编辑 | `surface_container_high`（暗色 `surface`） | 内陷面，沉在内容面里；用 `fillWell()` |
| 卡片内的概念格、目录导航、子主题列表 | `surface_container_low`（暗色 `surface_container_high`） | 轻度色块，不抢正文；用 `fillTint()` |
| 悬停与按下 | `surface_container_high` / `surface_container_highest` | 交互反馈阶梯 |
| 主行动（应用部署、确认） | `primary` 底加 `on_primary` 字 | 一页最多一个；悬停 `primary` 混 8% `on_primary` |
| 次级行动（配置、排序、跳转） | `secondary_container` 底加 `on_secondary_container` 字 | MD3E 的 tonal button |
| 危险与错误 | `error` / `on_error` / `error_container` | 删除、冲突、失败状态 |
| 正向状态（已部署、已安装） | `tertiary` / `tertiary_container` | 状态徽标专用，不做按钮 |
| 正文与次级文字 | `on_surface` / `on_surface_variant` | 两级文字，无第三级 |
| 分隔 | `outline_variant` | 列表行间与卡片头部取消水平分隔线，改用 `fillCanvas` 层差与 `segGap`（2px）分段缝隙；`outline_variant` 仅用于输入控件悬停态细框与工具栏极少数竖向分隔 |
| 焦点环与选中 | `primary` | 键盘导航与选择态 |

MD3 的 container 阶梯没有跨极性的一致方向：亮色里越高越白，暗色里越高越亮。
所以「画布 → 卡片 → 内陷」必须按极性取角色，否则暗色下会把卡片做进地里。
`fillCanvas()` / `fillRail()` / `fillCard()` / `fillWell()` / `fillTint()` 是唯一入口，定义在
`internal/gui/theme.go`；禁止调用点自己挑 container 角色，也禁止在两套极性里
各写一份。状态类属性（`Hover` / `Pressed` / `Focused`）只接受常量主题色，
不能用函数绑定；实心按钮的悬停与按下走 `Palette.AccentHover` / `AccentPressed`，
其余走 `Palette.SurfaceHover` / `SurfacePressed`。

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
  on_surface_variant: "#45464F"
  surface_container_lowest: "#FFFFFF"
  surface_container_low: "#F4F3FA"
  surface_container: "#EEEDF4"
  surface_container_high: "#E8E7EF"
  surface_container_highest: "#E3E2E9"
  outline: "#757680"
  outline_variant: "#C5C6D0"
```

上表是 MD3 baseline 浅色，作为回退与参照。暗色对应值在 `internal/gui/theme.go` 的实现里，取 MD3 baseline dark 的对应角色。

## 字体排印

系统字体（GTK 平台的 fontconfig 默认），中文落 Noto Sans CJK，西文落 Inter 或 Cantarell 一族；等宽用 JetBrains Mono 或 system mono。控制中心不指定品牌字体，它是系统组件，用系统的字。

层级克制为五级，全部 sentence case：

```yaml
typography:
  page-title:
    fontSize: 22px
    fontWeight: 600
    lineHeight: 1.25
    usage: 页面标题，一页一个
  card-title:
    fontSize: 15px
    fontWeight: 600
    lineHeight: 1.3
    usage: 卡片标题与集合名
  body:
    fontSize: 13px
    fontWeight: 400
    lineHeight: 1.5
    usage: 正文、描述、行内容
  label:
    fontSize: 12px
    fontWeight: 500
    lineHeight: 1.3
    usage: 按钮、徽标、字段标签
  caption:
    fontSize: 11px
    fontWeight: 400
    lineHeight: 1.4
    usage: 时间戳、路径、辅助说明；禁用更小字号
```

代码与路径用等宽 12px（比正文小一档，与 label 同频）。不用斜体表达语义，不用字色大小区分超过两级。

## 形状与空间

MD3E 的形状阶梯按容器尺寸与交互形变递进，禁止调用点写裸数值：

```yaml
shape:
  segInnerRadius: 4px    # 分段列表项的相邻内圆角
  controlRadius: 8px     # 行内小型控件、徽标与图标底座
  pressRadius: 8px       # 胶囊按钮按压时的 MD3E 形变目标圆角
  wellRadius: 12px       # 代码块、日志、内嵌编辑区、展开内嵌画布
  tileRadius: 16px       # 软件包卡片网格瓦片、展开或选中独立成卡的服务分段
  cardRadius: 20px       # 独立卡片、分段列表首尾外圆角、指标块
  buttonPillRadius: 20px # 按钮与导航胶囊常态全圆端半径，确保圆角弹簧插值连续
  dialogRadius: 28px     # 对话框与浮动批量条
  pillRadius: 999px      # 不做圆角形变的纯胶囊：输入框、选择器、状态徽标
spacing:
  base: 4px
  seg-gap: 2px
  card-padding: 16px
  card-gap: 12px
  section-gap: 20px
  page-padding: 24px
  sidebar-width: 240px
```

### 形状纪律

- **按钮形变反馈**：filled、tonal、text、危险 text、带图标按钮与导航胶囊常态使用 `buttonPillRadius`（20px），按下时弹簧形变为 `pressRadius`（8px）并伴随轻度缩放（`Scale(0.96)`）；padding 7×18（filled）或 6×14（tonal）决定高度，不单独设 MinHeight。
- **输入类控件共用一个形状**：`inputLook()` 定义胶囊、`fillWell` 填充、常态无描边、悬停 `outline_variant` 细框、焦点 `primary` 细框。单行输入与选择器必须走 `valueInput` / `valueSelect`，不直接调 `ui.TextInput` / `ui.Select`；多行编辑一律经 `textview.go` 的构造器，行内编辑器另用 `editFrame`（`wellRadius`，不是胶囊）。
- **零水平分隔线与闭合描边预算为零**：卡片、列表卡、横幅、胶囊、按钮、对话框一律不画闭合边框，且列表行间与卡片头部不画水平分隔线。需要分隔时使用 `fillCanvas` 层差或 `segGap`（2px）分段缝隙。只有输入控件的交互态细框与开关 / 复选框例外。
- **区段标题上提至画布层**：集合、列表组与偏好组的标题直接落在 `fillCanvas` 上，不再包裹在首行大卡片内；卡片只包裹真正独立的内容片段，避免卡中套卡。
- **对话框靠阴影分面**：`fillCard` 底加 `dialogShadow()`，统一经 `styleDialog` 构造并挂载入场/退场弹簧过渡。
- **状态层**：实心按钮悬停 / 按下用 `Palette.AccentHover` / `AccentPressed`（`primary` 混 8% / 12% `on_primary`）；其余控件用 `Palette.SurfaceHover` / `SurfacePressed`。状态类属性只收常量主题色，不接受函数绑定。
- 间距一律 4 的倍数（分段缝隙 `segGap = 2px` 例外）；密度基调是桌面紧凑，行高 44px、卡片内边距 16px。

## 层级与降噪

一屏同时出现的「框」最多三层：框架面、画布/内容面、内陷面。超过三层就是视觉疲劳，
而不是信息变多。

- 卡片内不再套卡片。区段标题落在 `fillCanvas` 上，下方由分段列表（`fillCard` 行块 + `segGap = 2px`）或 `fillCard` 独立瓦片组成。
- 集合的元信息（层级、种类、条目数、频道/分类）是一行 `on_surface_variant` 灰字，不再是一排胶囊。
- 一行里的动作不超过三个，只有最常用的保留 tonal 底，其余是 text。
- 状态胶囊只给需要读到的状态（待应用、未提交、提交与锁不一致、完成/失败），不做分类装饰。
- 一屏内的胶囊总数不超过 6 个（含状态栏）。超了就把信息降为文字或删掉。
- 同一区域的控件必须同高：胶囊输入框、选择器、胶囊按钮在同一行时视觉高度一致（输入类 34px，按钮由 padding 决定）。

## 成分

### 侧栏

左侧 240px 固定宽，`fillRail` 底，无右边框，底部分组之间以留白代替横线。内容画布（`fillCanvas`）嵌入框架面（`fillRail`）时，左上内角（以及底部存在作业面板时的左下内角）采用 `cardRadius`（20px）圆角裁剪。分组：部署（置顶）、配置（软件、服务、系统、各领域页、机器）、插件页（动态）、文件与设置（置底）。当前页用 `primary_container` 底加 `on_primary_container` 字加 `buttonPillRadius` 的选态，按下形变为 `pressRadius`；未选中图标 `on_surface_variant`，选中图标 `on_primary_container`。条目前缀 16–17px 线性图标，单排一行，溢出省略。

### 状态横条（配置页顶部）

仓库路径、分支、待应用数、未提交数、Guix 提交与锁的差异五个事实一行排开，语义是「仓库现在的健康度」：路径与分支是 `on_surface_variant` 灰字，待应用与提交/锁差异是 `secondary_container` 胶囊，未提交是 `error_container` 胶囊。一行放不下时优先压缩路径（中间省略），胶囊永不换行。状态栏用 `fillRail` 底，不加下边框。

### 卡片、分段列表与软件包网格

- **分段列表（Segmented List）**：`listCard`、`prefGroup` 与服务/配置条目列表采用 MD3E 分段形态。区段标题与元信息直接落在 `fillCanvas` 上；列表项是独立的 `fillCard` 行块，项间留 `segGap = 2px` 画布缝隙，首项顶角与末项底角为 `cardRadius`（20px），相邻内角为 `segInnerRadius`（4px），单项四角均为 20px。服务行展开或被勾选时，圆角弹簧形变为 `tileRadius`（16px）独立成卡；展开内容嵌入 `fillCanvas` 圆角内嵌区中，其内偏好组保持相同的分段反差。
- **软件包卡片网格**：软件包集合恢复应用商店式响应式卡片网格（`ui.GridView`，单元格 `300×108`）。集合标题、正文说明与元信息直接落在 `fillCanvas` 上，头部右侧保留排序与代码片段入口；下方每包是一张无描边的 `fillCard` 瓦片卡片（`tileRadius = 16px`），含 32px 图标（无图标时为 `fillTint` 10px 圆角底座）、包名、单行简述、版本注记以及右下「详情」「移除」动作，悬停微抬 `Y(-1)`。

### 按钮三级

1. **filled**：`primary` 底、`on_primary` 字、全圆端，一页一个的主行动（应用、部署）。
2. **tonal**：`secondary_container` 底、胶囊形，行内次级动作（配置、排序、打开板块）。
3. **text**：无底、字色 `primary`，跳转、查看、取消等弱动作。

危险动作用 text 按钮加 `error` 字色，不做红填充按钮（红色填充是移动端的拇指保险，桌面不需要）。按钮族全部由 `filledButton` / `tonalButton` / `textButton` / `dangerTextButton` / `iconTextButton` / `tonalIconButton` 构造，不直接调 `ui.Button`。

## 两条交互裁决

**图标跟随文本色（currentColor）。** 图标资源是一份 Lucide 描边 SVG，颜色继承所在元素的文本色：导航条目按选中态设 `on_primary_container` / `on_surface_variant`，图标不单独烘焙主题色。

**服务行没有开关。** 配置文件是程序的序列化格式，注释切换会在文件里留下死数据，且与「移除」语义重叠：在即启用，不在即没有。行首是常驻多选框，勾选后底部浮现批量条：批量移除、批量聚类到用户指定的集合（现有 define 或新建领域）。显示模式（跟随系统、浅色、深色）在设置的外观页；主题是桌面属性由 nosdshell 渲染，显示模式是应用内覆盖。

## 偏好行（字段编辑的解剖学）

服务展开区与字段页的每一行是独立 `fillCard` 分段行块：

- 行最小高 44px，左右内边距 16px；行间由 `prefGroup` 的 `segGap = 2px` 缝隙隔开，不画水平分隔线；首尾外圆角 20px，相邻内圆角 4px。
- 行内三段：标签列固定 200px（左），副标题在标签正下方（12px `on_surface_variant`，最多两行），控件右对齐且与标签同一行垂直居中。标签超出省略，永不裁字。
- 值的形态决定控件：字面量（字符串、数字、枚举、布尔）行内直接编辑；符号引用显示符号名加「代码片段」按钮，编辑在符号的定义处进行；gexp 与不透明值单行省略加「代码片段」按钮，编辑走字段级片段替换。每个值都必须有编辑路径，不存在只能看的值。
- 列表值（字符串或符号列表）用 chip 流：已有项是 `fillWell` 胶囊、横向排列可逐个删除，末尾一个添加输入框；禁止「值一列、输入框另一行」的纵向漂移。
- 字段按名称族分组（身份、生命周期、进程、其他），组间 12px 小标题落在画布层上，不长串平铺。
- 编辑反馈在行内：提交失败的原因显示在该行控件下方，`error` 字色。

### 开关与选择

开关用 MD3 形：track `surface_container_highest`，开时 track `primary`、thumb `on_primary`。数字字段用胶囊底栏内的「− 值 ＋」三段步进器（`numberStepper`），不使用 mygo 自带的方框 NumberInput。多选态（服务分类）行首出现 checkbox，进入选择态时底部浮出动作条（`fillCard` 底 + 抬升阴影 + 弹簧入场）。

### 对话框

模态，宽 440 到 680px，`dialogRadius`，`fillCard` 底加 `dialogShadow()`，无描边，统一由 `styleDialog` 赋予弹簧入场与快退动效。标题加正文加按钮行右对齐。snippet 编辑器与定义预览是对话框内嵌的等宽文本区，`fillWell` 底、`wellRadius`、无描边。

## 动效

按 MD3 Expressive 物理弹簧系统设计，全部词表与 `*ui.Transition` 实例集中在 `internal/gui/motion.go`：

- **Effects 弹簧**（临界阻尼 `Bounce: 0`，启用 `Oklab: true` 混色，绝不过冲，用于颜色、透明度与边框色）：
  - `motionFastEffects`：`150ms`，用于行悬停、输入框焦点与纯色反馈（`trEffect`）。
  - `motionDefaultEffects`：`220ms`，用于导航选态切换（`trNav`）与遮罩淡入淡出。
- **Spatial 弹簧**（适度弹性与速度连续，用于位置、尺寸、缩放与圆角形变）：
  - `motionFastSpatial`：`220ms, Bounce: 0.12`，用于卡片瓦片悬停微抬 `Y(-1)` 与按压 `Scale(0.985)`（`trCard`），以及下拉菜单与右键弹出层（`trMenu`，启用 `Flip: true` 按朝向自动翻转位移）；按钮按压圆角形变（`20px → 8px`）与 `Scale(0.96)` 使用 180ms 临界阻尼弹簧兼顾色彩不过冲（`trButton`）。
  - `motionDefaultSpatial`：`320ms, Bounce: 0.12`，用于服务分段圆角形变（`trSegment`）、对话框缩放上浮（`trDialog`）、文档抽屉右滑（`trDrawer`）、底部浮动条上浮（`trSheet`）与 Toast 浮层入场（`trToast`）；展开/折叠容器（`trExpand`）采用 `300ms, Bounce: 0.06` 的 `Collapse` 弹簧与 `180ms` 快退。
  - `motionPage`：`260ms, Bounce: 0.06`，驱动路由切换的 Fade Through 淡入过渡（`ui.PageFade`）；部署页采用嵌套布局路由（`/deploy/{tab...}`），页眉与胶囊标签栏常驻不动，仅内层标签内容区过渡。

浮层、提示与文件树规则：
- 下拉菜单与 `valueSelect` 使用 `fillCard` + `1px outline_variant` + `tileRadius` 浮层面板与 `menuMotion()`，选择器箭头随展开态旋转 `180°`。
- Toast 走 `ui.ToastViewportBase`（`fillCard` / `ErrorContainer` 底、`tileRadius`、`toastMotion()`），同标题消息按 ID 就地合并更新；即时生效的开关与下拉选项修改不再弹出「已保存设置」Toast。
- 文件树左栏固定 `14px` 折叠指示槽 + `15px` 类型图标列，行内全圆端胶囊悬停与 `secondary_container` 选中态；底部保留足够内边距避开外框圆角裁切。

桌面克制底线与文案极简纪律：禁止骨架屏与无意义装饰性循环动画；当桌面环境开启减少动态效果（`ReduceMotion`）时，空间位移、缩放与折叠自动退化为瞬切，保留平滑的颜色与透明度过渡。标题与控件自解释，页面页眉与卡片不写复述标题的副标题或冗长操作说明书；仅在不可逆风险、特权边界或参数格式提示处保留一句短提示（通常 ≤ 18 字）。

## 图标

14–17px 线性图标，stroke 2px，风格取 Lucide 与 Material Symbols outlined 的交集（线性、圆角接头）。一条铁律：图标必须有文字伴随，控制中心没有纯图标按钮；图标不单独烘焙颜色，随所在元素的文本色。

## 主题注入管道

nosdshell 的模板机制接管配色生成：

```mermaid
flowchart LR
    A[nosdshell 取色<br/>壁纸与方案] --> B[渲染模板<br/>~/.config/nosdshell/templates/guix-center.json]
    B --> C[输出<br/>~/.local/state/guix-center/theme.json]
    C --> D[guix-center 启动读取<br/>文件监控热更新]
```

theme.json 的 schema 是 MD3 角色名到 hex 的平坦映射（`{"primary": "#…", "on_primary": "#…", …}`），浅深两个顶层键 `light` / `dark`。guix-center 跟随系统明暗选一套；管道缺失时回退 MD3 baseline。窗口每两秒读取调色板，只在颜色改变时发布新主题。`fillCanvas` / `fillRail` / `fillCard` / `fillWell` / `fillTint` 按当前极性取角色，亮暗两套不各写一份。模板文件与 user-templates.toml 片段在 `assets/theming/`。
