// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package mygokit

import (
	"github.com/egoist/mygo/style"
)

// =============================================================================
// 全局 4px 间距体系与格式塔原则映射
//
// 严格遵守嵌套不等式（内紧外松）：
//   SpaceSeg (2) < Space1 (4) < Space2 (8) < Space3 (12) < Space4 (16) < Space5 (20) < Space6 (24) < Space8 (32)
// =============================================================================

const (
	Space0   = 0
	SpaceSeg = 2 // 唯一半格例外：MD3E 分段列表共同区域缝隙
	Space1   = 4
	Space2   = 8
	Space3   = 12
	Space4   = 16
	Space5   = 20
	Space6   = 24
	Space8   = 32
)

// 语义间距别名（按格式塔知觉组织原则命名）：
const (
	// 1. 共同区域（紧耦合）：分段行缝隙、弹出菜单项间、侧栏同组导航项间
	SegGap = SpaceSeg // 2

	// 2. 亲密性（原子耦合）：图标与文字、标题与紧邻副标题、内联微按钮与标签、面包屑元素
	GapAtom = Space1 // 4

	// 3. 亲密性（组内关联）：同行控件、状态栏元素、卡片内行距、区段标题与下方卡片
	GapTight   = Space2 // 8
	RowGap     = Space2 // 8
	GapHeading = Space2 // 8

	// 4. 共同区域（同级单元）：相邻卡片/瓦片、列表行主列间距、内嵌容器内边距
	CardGap  = Space3 // 12
	PadInset = Space3 // 12

	// 5. 容器边界与树缩进：卡片内边距、分段行左右内距、主按钮左右内距、构建树步长
	CardPadding    = Space4 // 16
	PadRowX        = Space4 // 16
	PadPrimaryX    = Space4 // 16
	TreeIndentStep = Space4 // 16

	// 6. 闭合与图底隔离：跨逻辑区段、悬浮层距窗口底边
	SectionGap  = Space5 // 20
	FloatMargin = Space5 // 20

	// 7. 页面与模态边界：页面主留白、模态对话框内边距
	PagePadding = Space6 // 24
	PadDialog   = Space6 // 24

	// 8. 空白呼吸留白：空状态上下内边距
	PadEmptyY = Space8 // 32

	// 控件内距与微尺寸（全部 4 的倍数）
	PadRowY     = Space2 // 8
	PadControlY = Space1 // 4
	PadControlX = Space3 // 12
	PadBadgeY   = Space1 // 4
	PadBadgeX   = Space2 // 8
	PadPopover  = Space2 // 8

	// 固定结构尺寸与行高基线（全部 4 的倍数）
	MinHeightControl       = 32
	MinHeightTreeRow       = 32
	MinHeightRow           = 44
	SidebarWidth           = 240
	DrawerWidth            = 440
	PrefLabelWidth         = 260
	TreeIndentBase         = Space2 // 8
	SearchBarHeight        = 44
	SearchMaxWidth         = 680
	SearchResultsMaxHeight = 420
	SearchIconBoxSize      = 32
	PackageCardHeight      = 108
	PackageIconSize        = 36
	PrefControlMinWidth    = 240
	PrefControlMaxWidth    = 440
	PrefValuePillMaxWidth  = 260

	// 对话框自适应尺寸边界（全部 4 的倍数）
	DialogCodeMinWidth  = 720  // 代码/文本编辑弹窗最小舒适宽
	DialogCodeMaxWidth  = 1400 // 代码/文本编辑弹窗大屏上限宽
	DialogCodeMinHeight = 480  // 代码/文本编辑弹窗最小舒适高
	DialogCodeMaxHeight = 920  // 代码/文本编辑弹窗大屏上限高
	DialogWizardMaxW    = 1040 // 服务向导弹窗上限宽
	DialogWizardMaxH    = 840  // 服务向导弹窗上限高
	DialogRefsMaxHeight = 104  // 反向引用区封顶高，避免挤压代码区

	// 图形化作业面板尺寸常量
	JobProgressHeight     = Space1 // 4：总体线性进度条高度
	JobBarHeight          = 6      // 构建树多色占比条与行内迷你进度条高度
	JobStageLineHeight    = SpaceSeg
	JobStageCircleSize    = Space6 // 24：水平步骤流节点圆徽标
	JobItemIconBoxSize    = 28     // 子项卡片图标底座
	JobStatusHeroIconSize = 40     // 单步任务状态卡主图标底座
	JobMiniBarWidth       = 76     // 构建树行内迷你进度条宽度
	JobLegendDotSize      = Space2 // 8：构建树图例色点直径
	JobPanelCompactHeight = 172    // 图形化演示紧凑高度（单步状态卡或 1-2 张子项卡）
	JobPanelVisualHeight  = 228    // 图形化演示常规高度（3+ 张并行子项卡）
	JobPanelTreeHeight    = 296    // 构建树模式高度（含步骤流与依赖树）
	JobPanelLogHeight     = 236    // 详细日志模式高度
	JobTreeDetailWidth    = 128    // 构建树右侧状态详情定宽，确保迷你进度条垂直对齐
)

// =============================================================================
// 字号阶梯与行高体系（9 档层级 + 等宽代码 + 4 档图标尺寸）
// =============================================================================

const (
	FontDisplay     = 26 // 部署总览 Hero 世代标题（全应用唯一）
	FontPageTitle   = 22 // 页面主标题（PageHeader）
	FontMetric      = 20 // 指标瓦片核心数值（StatTile）
	FontSection     = 18 // 页内大区段标题（SectionTitle）
	FontDialogTitle = 16 // 模态对话框标题、空状态标题、包详情标题
	FontCardTitle   = 15 // 卡片/集合标题、文件差异头、设置子标题、主行动强调按钮
	FontBody        = 14 // 正文、导航项、偏好行标签、输入框、下拉选项、Toast 主文
	FontLabel       = 13 // 按钮文字、状态胶囊、字段副标题、元信息、行内错误、行内等宽路径
	FontCaption     = 12 // 时间戳、快捷键键帽、侧栏分组标题、微标签（全局准则下限 12px）
	FontCode        = 15 // 多行等宽代码编辑器与预览（textview.go）

	BorderNone = 0
	BorderThin = 1

	LhDisplay = 1.2
	LhHeading = 1.25
	LhTitle   = 1.3
	LhBody    = 1.5
	LhLabel   = 1.35
	LhCaption = 1.4

	IconXS = 12 // 行内微小指示图标、折叠箭头
	IconSM = 14 // 按钮前置图标、状态栏与列表行状态图标
	IconMD = 16 // 侧栏导航图标、横幅图标
	IconLG = 24 // 空状态图标
)

func TextStyleDisplay() style.Attr {
	return style.Of(style.FontSize(FontDisplay), style.FontWeight(style.Bold), style.LineHeight(LhDisplay))
}

func TextStylePageTitle() style.Attr {
	return style.Of(style.FontSize(FontPageTitle), style.FontWeight(style.Semibold), style.LineHeight(LhHeading))
}

func TabularNums() style.Attr {
	return style.FontFeatures("tnum")
}

func TextStyleMetric() style.Attr {
	return style.Of(style.FontSize(FontMetric), style.FontWeight(style.Bold), style.LineHeight(LhHeading), TabularNums())
}

func TextStyleNumeric() style.Attr {
	return style.Of(style.FontSize(FontLabel), style.LineHeight(LhLabel), style.TextColor(TextSecondary), TabularNums())
}

func TextStyleSection() style.Attr {
	return style.Of(style.FontSize(FontSection), style.FontWeight(style.Semibold), style.LineHeight(LhTitle))
}

func TextStyleDialogTitle() style.Attr {
	return style.Of(style.FontSize(FontDialogTitle), style.FontWeight(style.Semibold), style.LineHeight(LhTitle))
}

func TextStyleCardTitle() style.Attr {
	return style.Of(style.FontSize(FontCardTitle), style.FontWeight(style.Semibold), style.LineHeight(LhTitle))
}

func TextStyleBody() style.Attr {
	return style.Of(style.FontSize(FontBody), style.FontWeight(style.Regular), style.LineHeight(LhBody))
}

func TextStyleBodyMedium() style.Attr {
	return style.Of(style.FontSize(FontBody), style.FontWeight(style.Medium), style.LineHeight(LhBody))
}

func TextStyleBodySemibold() style.Attr {
	return style.Of(style.FontSize(FontBody), style.FontWeight(style.Semibold), style.LineHeight(LhBody))
}

func TextStyleLabel() style.Attr {
	return style.Of(style.FontSize(FontLabel), style.FontWeight(style.Medium), style.LineHeight(LhLabel))
}

func TextStyleLabelStrong() style.Attr {
	return style.Of(style.FontSize(FontLabel), style.FontWeight(style.Semibold), style.LineHeight(LhLabel))
}

func TextStyleLabelMuted() style.Attr {
	return style.Of(style.FontSize(FontLabel), style.LineHeight(LhLabel), style.TextColor(TextSecondary))
}

func TextStyleLabelAccent() style.Attr {
	return style.Of(style.FontSize(FontLabel), style.FontWeight(style.Medium), style.LineHeight(LhLabel), style.TextColor(TextAccent))
}

func TextStyleLabelDanger() style.Attr {
	return style.Of(style.FontSize(FontLabel), style.LineHeight(LhLabel), style.TextColor(TextDanger))
}

func TextStyleCaption() style.Attr {
	return style.Of(style.FontSize(FontCaption), style.LineHeight(LhCaption), style.TextColor(TextSecondary))
}

func TextStyleCaptionStrong() style.Attr {
	return style.Of(style.FontSize(FontCaption), style.FontWeight(style.Semibold), style.LineHeight(LhCaption), style.TextColor(TextSecondary))
}

func TextStyleCardTitleText() style.Attr {
	return style.Of(style.FontSize(FontCardTitle), style.FontWeight(style.Semibold), style.LineHeight(LhTitle))
}

func TextStyleCode() style.Attr {
	return style.Of(style.FontSize(FontCode), style.LineHeight(LhBody))
}

func IconSize(sz float32) style.Attr {
	return style.Of(style.Width(sz), style.Height(sz), style.NoShrink(true))
}

// =============================================================================
// 圆角层次与同心嵌套（R_inner <= max(4, R_outer - padding)）
// =============================================================================

const (
	RadiusNone = 0
	RadiusXS   = 4
	RadiusSM   = 8
	RadiusMD   = 12
	RadiusLG   = 16
	RadiusXL   = 20
	Radius2XL  = 28
	RadiusFull = 999

	SegInnerRadius   = RadiusXS   // 4：分段列表相邻内圆角
	KbdRadius        = RadiusXS   // 4：快捷键键帽圆角
	ControlRadius    = RadiusSM   // 8：小型控件、菜单项、嵌套偏好组外角、无图标底座
	PressRadius      = RadiusSM   // 8：胶囊按钮按压形变目标圆角
	WellRadius       = RadiusMD   // 12：代码块、日志、内嵌编辑区、展开内嵌缓冲画布
	TileRadius       = RadiusLG   // 16：软件包瓦片、展开或选中独立成卡的服务分段、Toast
	PopoverRadius    = RadiusLG   // 16：下拉与弹出菜单面板（内距 8 配 8px 菜单项）
	CardRadius       = RadiusXL   // 20：独立卡片、顶层分段列表首尾外角、横幅
	ButtonPillRadius = RadiusXL   // 20：按钮与导航胶囊常态全圆端半径
	DialogRadius     = Radius2XL  // 28：模态对话框
	SheetRadius      = Radius2XL  // 28：浮动批量操作条
	PillRadius       = RadiusFull // 999：不做圆角形变的纯胶囊（输入框、徽标、步进器底栏）
)

// SegRadius 返回 MD3E 分段列表单项的四角圆角：首项顶圆角、末项底圆角为 outer，
// 相邻内侧为 SegInnerRadius；仅有一项时四角均为 outer。
func SegRadius(first, last bool) style.Attr {
	return SegRadiusOuter(first, last, CardRadius)
}

func SegRadiusOuter(first, last bool, outer float32) style.Attr {
	tl, tr, br, bl := float32(SegInnerRadius), float32(SegInnerRadius), float32(SegInnerRadius), float32(SegInnerRadius)
	if first {
		tl, tr = outer, outer
	}
	if last {
		br, bl = outer, outer
	}
	return style.Radius(tl, tr, br, bl)
}

// =============================================================================
// 弹层高度与 Z 轴层次（E0–E5）
// =============================================================================

const (
	ZLayerBase    = 0
	ZLayerRaised  = 10
	ZLayerPopover = 100
	ZLayerSheet   = 200
	ZLayerDialog  = 300
	ZLayerToast   = 400
	ZLayerTooltip = 500
)

// 静态单/双层阴影切片，专用于不支持函数绑定的静态样式位置（Hover、Menu.Style、SetTooltipStyle）。
var (
	ShadowRaised = []style.BoxShadow{
		{Y: 2, Blur: 8, Color: style.RGBA(0, 0, 0, 0.10)},
		{Y: 1, Blur: 3, Color: style.RGBA(0, 0, 0, 0.06)},
	}
	ShadowPopover = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.14)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.08)},
	}
	ShadowTooltip = []style.BoxShadow{
		{Y: 4, Blur: 12, Color: style.RGBA(0, 0, 0, 0.14)},
		{Y: 1, Blur: 4, Color: style.RGBA(0, 0, 0, 0.08)},
	}
)

// 极性自适应双层阴影切片：暗色模式下提升阴影透明度（约 2×），维持表面高度对比。
var (
	ShadowDrawerLight = []style.BoxShadow{
		{X: -4, Y: 0, Blur: 16, Color: style.RGBA(0, 0, 0, 0.08)},
		{X: -1, Y: 0, Blur: 4, Color: style.RGBA(0, 0, 0, 0.05)},
	}
	ShadowDrawerDark = []style.BoxShadow{
		{X: -4, Y: 0, Blur: 16, Color: style.RGBA(0, 0, 0, 0.28)},
		{X: -1, Y: 0, Blur: 4, Color: style.RGBA(0, 0, 0, 0.18)},
	}

	ShadowPopoverLight = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.14)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.08)},
	}
	ShadowPopoverDark = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.34)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.22)},
	}

	ShadowSheetLight = []style.BoxShadow{
		{Y: 8, Blur: 24, Color: style.RGBA(0, 0, 0, 0.16)},
		{Y: 2, Blur: 8, Color: style.RGBA(0, 0, 0, 0.10)},
	}
	ShadowSheetDark = []style.BoxShadow{
		{Y: 8, Blur: 24, Color: style.RGBA(0, 0, 0, 0.38)},
		{Y: 2, Blur: 8, Color: style.RGBA(0, 0, 0, 0.24)},
	}

	ShadowDialogLight = []style.BoxShadow{
		{Y: 12, Blur: 32, Color: style.RGBA(0, 0, 0, 0.18)},
		{Y: 4, Blur: 12, Color: style.RGBA(0, 0, 0, 0.10)},
	}
	ShadowDialogDark = []style.BoxShadow{
		{Y: 12, Blur: 32, Color: style.RGBA(0, 0, 0, 0.44)},
		{Y: 4, Blur: 12, Color: style.RGBA(0, 0, 0, 0.28)},
	}

	ShadowToastLight = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.16)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.09)},
	}
	ShadowToastDark = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.38)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.24)},
	}

	// ShadowNone 供搜索壳静息态使用，mixShadows 会自动平滑插值透明零偏移阴影。
	ShadowNone []style.BoxShadow

	ShadowSearchFloatLight = []style.BoxShadow{
		{Y: 4, Blur: 16, Color: style.RGBA(0, 0, 0, 0.09)},
		{Y: 1, Blur: 4, Color: style.RGBA(0, 0, 0, 0.05)},
	}
	ShadowSearchFloatDark = []style.BoxShadow{
		{Y: 4, Blur: 18, Color: style.RGBA(0, 0, 0, 0.34)},
		{Y: 1, Blur: 5, Color: style.RGBA(0, 0, 0, 0.20)},
	}
)

func ShadowDrawer() []style.BoxShadow {
	if PaletteOf().Dark {
		return ShadowDrawerDark
	}
	return ShadowDrawerLight
}

func ShadowPopoverDynamic() []style.BoxShadow {
	if PaletteOf().Dark {
		return ShadowPopoverDark
	}
	return ShadowPopoverLight
}

func ShadowSheet() []style.BoxShadow {
	if PaletteOf().Dark {
		return ShadowSheetDark
	}
	return ShadowSheetLight
}

func ShadowDialog() []style.BoxShadow {
	if PaletteOf().Dark {
		return ShadowDialogDark
	}
	return ShadowDialogLight
}

func ShadowToast() []style.BoxShadow {
	if PaletteOf().Dark {
		return ShadowToastDark
	}
	return ShadowToastLight
}

func ShadowSearchFloat() []style.BoxShadow {
	if PaletteOf().Dark {
		return ShadowSearchFloatDark
	}
	return ShadowSearchFloatLight
}

// ElevDrawer 为 E1 右侧文档抽屉提供 Z 轴层级与左向自适应阴影。
func ElevDrawer() style.Attr {
	return style.Of(
		style.ZIndex(ZLayerRaised),
		style.Shadow(ShadowDrawer),
	)
}

// ElevPopover 为 E2 下拉面板提供抬升表面、1px 防融边细框、双层阴影与 Z 轴层级。
func ElevPopover() style.Attr {
	return style.Of(
		style.ZIndex(ZLayerPopover),
		style.Background(FillOverlay),
		style.BorderWidth(BorderThin),
		style.BorderColor(BorderHairline),
		style.Shadow(ShadowPopoverDynamic),
	)
}

// ElevSheet 为 E3 浮动批量操作条提供抬升表面、1px 防融边细框、双层阴影与 Z 轴层级。
func ElevSheet() style.Attr {
	return style.Of(
		style.ZIndex(ZLayerSheet),
		style.Background(FillOverlay),
		style.BorderWidth(BorderThin),
		style.BorderColor(BorderHairline),
		style.Shadow(ShadowSheet),
	)
}

// ElevDialog 为 E4 模态对话框提供抬升表面、强双层阴影与 Z 轴层级（靠 PalScrim 分面，不画描边）。
func ElevDialog() style.Attr {
	return style.Of(
		style.ZIndex(ZLayerDialog),
		style.Background(FillOverlay),
		style.Shadow(ShadowDialog),
	)
}

// ElevToast 为 E5 Toast 卡片提供双层阴影与 1px 防融边描边（背景色与边框色由调用点按普通/错误态传入）。
func ElevToast(bg, border func() style.Color) style.Attr {
	return style.Of(
		style.Background(bg),
		style.BorderWidth(BorderThin),
		style.BorderColor(border),
		style.Shadow(ShadowToast),
	)
}
