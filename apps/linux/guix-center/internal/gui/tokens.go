// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"github.com/egoist/mygo/style"
)

// =============================================================================
// 全局 4px 间距体系与格式塔原则映射
//
// 严格遵守嵌套不等式（内紧外松）：
//   spaceSeg (2) < space1 (4) < space2 (8) < space3 (12) < space4 (16) < space5 (20) < space6 (24) < space8 (32)
// =============================================================================

const (
	space0   = 0
	spaceSeg = 2 // 唯一半格例外：MD3E 分段列表共同区域缝隙
	space1   = 4
	space2   = 8
	space3   = 12
	space4   = 16
	space5   = 20
	space6   = 24
	space8   = 32
)

// 语义间距别名（按格式塔知觉组织原则命名）：
const (
	// 1. 共同区域（紧耦合）：分段行缝隙、弹出菜单项间、侧栏同组导航项间
	segGap = spaceSeg // 2

	// 2. 亲密性（原子耦合）：图标与文字、标题与紧邻副标题、内联微按钮与标签、面包屑元素
	gapAtom = space1 // 4

	// 3. 亲密性（组内关联）：同行控件、状态栏元素、卡片内行距、区段标题与下方卡片
	gapTight   = space2 // 8
	rowGap     = space2 // 8
	gapHeading = space2 // 8

	// 4. 共同区域（同级单元）：相邻卡片/瓦片、列表行主列间距、内嵌容器内边距
	cardGap  = space3 // 12
	padInset = space3 // 12

	// 5. 容器边界与树缩进：卡片内边距、分段行左右内距、主按钮左右内距、构建树步长
	cardPadding    = space4 // 16
	padRowX        = space4 // 16
	padPrimaryX    = space4 // 16
	treeIndentStep = space4 // 16

	// 6. 闭合与图底隔离：跨逻辑区段、悬浮层距窗口底边
	sectionGap  = space5 // 20
	floatMargin = space5 // 20

	// 7. 页面与模态边界：页面主留白、模态对话框内边距
	pagePadding = space6 // 24
	padDialog   = space6 // 24

	// 8. 空白呼吸留白：空状态上下内边距
	padEmptyY = space8 // 32

	// 控件内距与微尺寸（全部 4 的倍数）
	padRowY     = space2 // 8
	padControlY = space1 // 4
	padControlX = space3 // 12
	padBadgeY   = space1 // 4
	padBadgeX   = space2 // 8
	padPopover  = space2 // 8

	// 固定结构尺寸与行高基线（全部 4 的倍数）
	minHeightControl       = 32
	minHeightTreeRow       = 32
	minHeightRow           = 44
	sidebarWidth           = 240
	drawerWidth            = 440
	prefLabelWidth         = 200
	treeIndentBase         = space2 // 8
	searchBarHeight        = 44
	searchMaxWidth         = 680
	searchResultsMaxHeight = 420
	searchIconBoxSize      = 32
	packageCardHeight      = 108
	packageIconSize        = 36
	prefControlMinWidth    = 240
	prefControlMaxWidth    = 440
	prefValuePillMaxWidth  = 260

	// 对话框自适应尺寸边界（全部 4 的倍数）
	dialogCodeMinWidth  = 720  // 代码/文本编辑弹窗最小舒适宽
	dialogCodeMaxWidth  = 1400 // 代码/文本编辑弹窗大屏上限宽
	dialogCodeMinHeight = 480  // 代码/文本编辑弹窗最小舒适高
	dialogCodeMaxHeight = 920  // 代码/文本编辑弹窗大屏上限高
	dialogWizardMaxW    = 1040 // 服务向导弹窗上限宽
	dialogWizardMaxH    = 840  // 服务向导弹窗上限高
	dialogRefsMaxHeight = 104  // 反向引用区封顶高，避免挤压代码区

	// 图形化作业面板尺寸常量
	jobProgressHeight     = space1 // 4：总体线性进度条高度
	jobBarHeight          = 6      // 构建树多色占比条与行内迷你进度条高度
	jobStageLineHeight    = spaceSeg
	jobStageCircleSize    = space6 // 24：水平步骤流节点圆徽标
	jobItemIconBoxSize    = 28     // 子项卡片图标底座
	jobStatusHeroIconSize = 40     // 单步任务状态卡主图标底座
	jobMiniBarWidth       = 76     // 构建树行内迷你进度条宽度
	jobLegendDotSize      = space2 // 8：构建树图例色点直径
	jobPanelCompactHeight = 172    // 图形化演示紧凑高度（单步状态卡或 1-2 张子项卡）
	jobPanelVisualHeight  = 228    // 图形化演示常规高度（3+ 张并行子项卡）
	jobPanelTreeHeight    = 296    // 构建树模式高度（含步骤流与依赖树）
	jobPanelLogHeight     = 236    // 详细日志模式高度
	jobTreeDetailWidth    = 128    // 构建树右侧状态详情定宽，确保迷你进度条垂直对齐
)

// =============================================================================
// 字号阶梯与行高体系（9 档层级 + 等宽代码 + 4 档图标尺寸）
// =============================================================================

const (
	fontDisplay     = 26 // 部署总览 Hero 世代标题（全应用唯一）
	fontPageTitle   = 22 // 页面主标题（pageHeader）
	fontMetric      = 20 // 指标瓦片核心数值（statTile）
	fontSection     = 18 // 页内大区段标题（sectionTitle）
	fontDialogTitle = 16 // 模态对话框标题、空状态标题、包详情标题
	fontCardTitle   = 15 // 卡片/集合标题、文件差异头、设置子标题、主行动强调按钮
	fontBody        = 14 // 正文、导航项、偏好行标签、输入框、下拉选项、Toast 主文
	fontLabel       = 13 // 按钮文字、状态胶囊、字段副标题、元信息、行内错误、行内等宽路径
	fontCaption     = 12 // 时间戳、快捷键键帽、侧栏分组标题、微标签（全局准则下限 12px）
	fontCode        = 15 // 多行等宽代码编辑器与预览（textview.go）

	borderNone = 0
	borderThin = 1

	lhDisplay = 1.2
	lhHeading = 1.25
	lhTitle   = 1.3
	lhBody    = 1.5
	lhLabel   = 1.35
	lhCaption = 1.4

	iconXS = 12 // 行内微小指示图标、折叠箭头
	iconSM = 14 // 按钮前置图标、状态栏与列表行状态图标
	iconMD = 16 // 侧栏导航图标、横幅图标
	iconLG = 24 // 空状态图标
)

func textStyleDisplay() style.Attr {
	return style.Of(style.FontSize(fontDisplay), style.FontWeight(style.Bold), style.LineHeight(lhDisplay))
}

func textStylePageTitle() style.Attr {
	return style.Of(style.FontSize(fontPageTitle), style.FontWeight(style.Semibold), style.LineHeight(lhHeading))
}

func tabularNums() style.Attr {
	return style.FontFeatures("tnum")
}

func textStyleMetric() style.Attr {
	return style.Of(style.FontSize(fontMetric), style.FontWeight(style.Bold), style.LineHeight(lhHeading), tabularNums())
}

func textStyleNumeric() style.Attr {
	return style.Of(style.FontSize(fontLabel), style.LineHeight(lhLabel), style.TextColor(textSecondary), tabularNums())
}

func textStyleSection() style.Attr {
	return style.Of(style.FontSize(fontSection), style.FontWeight(style.Semibold), style.LineHeight(lhTitle))
}

func textStyleDialogTitle() style.Attr {
	return style.Of(style.FontSize(fontDialogTitle), style.FontWeight(style.Semibold), style.LineHeight(lhTitle))
}

func textStyleCardTitle() style.Attr {
	return style.Of(style.FontSize(fontCardTitle), style.FontWeight(style.Semibold), style.LineHeight(lhTitle))
}

func textStyleBody() style.Attr {
	return style.Of(style.FontSize(fontBody), style.FontWeight(style.Regular), style.LineHeight(lhBody))
}

func textStyleBodyMedium() style.Attr {
	return style.Of(style.FontSize(fontBody), style.FontWeight(style.Medium), style.LineHeight(lhBody))
}

func textStyleBodySemibold() style.Attr {
	return style.Of(style.FontSize(fontBody), style.FontWeight(style.Semibold), style.LineHeight(lhBody))
}

func textStyleLabel() style.Attr {
	return style.Of(style.FontSize(fontLabel), style.FontWeight(style.Medium), style.LineHeight(lhLabel))
}

func textStyleLabelStrong() style.Attr {
	return style.Of(style.FontSize(fontLabel), style.FontWeight(style.Semibold), style.LineHeight(lhLabel))
}

func textStyleLabelMuted() style.Attr {
	return style.Of(style.FontSize(fontLabel), style.LineHeight(lhLabel), style.TextColor(textSecondary))
}

func textStyleLabelAccent() style.Attr {
	return style.Of(style.FontSize(fontLabel), style.FontWeight(style.Medium), style.LineHeight(lhLabel), style.TextColor(textAccent))
}

func textStyleLabelDanger() style.Attr {
	return style.Of(style.FontSize(fontLabel), style.LineHeight(lhLabel), style.TextColor(textDanger))
}

func textStyleCaption() style.Attr {
	return style.Of(style.FontSize(fontCaption), style.LineHeight(lhCaption), style.TextColor(textSecondary))
}

func textStyleCaptionStrong() style.Attr {
	return style.Of(style.FontSize(fontCaption), style.FontWeight(style.Semibold), style.LineHeight(lhCaption), style.TextColor(textSecondary))
}

func textStyleCardTitleText() style.Attr {
	return style.Of(style.FontSize(fontCardTitle), style.FontWeight(style.Semibold), style.LineHeight(lhTitle))
}

func textStyleCode() style.Attr {
	return style.Of(style.FontSize(fontCode), style.LineHeight(lhBody))
}

func iconSize(sz float32) style.Attr {
	return style.Of(style.Width(sz), style.Height(sz), style.NoShrink(true))
}

// =============================================================================
// 圆角层次与同心嵌套（R_inner <= max(4, R_outer - padding)）
// =============================================================================

const (
	radiusNone = 0
	radiusXS   = 4
	radiusSM   = 8
	radiusMD   = 12
	radiusLG   = 16
	radiusXL   = 20
	radius2XL  = 28
	radiusFull = 999

	segInnerRadius   = radiusXS   // 4：分段列表相邻内圆角
	kbdRadius        = radiusXS   // 4：快捷键键帽圆角
	controlRadius    = radiusSM   // 8：小型控件、菜单项、嵌套偏好组外角、无图标底座
	pressRadius      = radiusSM   // 8：胶囊按钮按压形变目标圆角
	wellRadius       = radiusMD   // 12：代码块、日志、内嵌编辑区、展开内嵌缓冲画布
	tileRadius       = radiusLG   // 16：软件包瓦片、展开或选中独立成卡的服务分段、Toast
	popoverRadius    = radiusLG   // 16：下拉与弹出菜单面板（内距 8 配 8px 菜单项）
	cardRadius       = radiusXL   // 20：独立卡片、顶层分段列表首尾外角、横幅
	buttonPillRadius = radiusXL   // 20：按钮与导航胶囊常态全圆端半径
	dialogRadius     = radius2XL  // 28：模态对话框
	sheetRadius      = radius2XL  // 28：浮动批量操作条
	pillRadius       = radiusFull // 999：不做圆角形变的纯胶囊（输入框、徽标、步进器底栏）
)

// segRadius 返回 MD3E 分段列表单项的四角圆角：首项顶圆角、末项底圆角为 outer，
// 相邻内侧为 segInnerRadius；仅有一项时四角均为 outer。
func segRadius(first, last bool) style.Attr {
	return segRadiusOuter(first, last, cardRadius)
}

func segRadiusOuter(first, last bool, outer float32) style.Attr {
	tl, tr, br, bl := float32(segInnerRadius), float32(segInnerRadius), float32(segInnerRadius), float32(segInnerRadius)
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
	zLayerBase         = 0
	zLayerRaised       = 10
	zLayerPopover      = 100
	zLayerSheet        = 200
	zLayerDialog       = 300
	zLayerDialogNested = 310
	zLayerToast        = 400
	zLayerTooltip      = 500
)

// 静态单/双层阴影切片，专用于不支持函数绑定的静态样式位置（Hover、Menu.Style、SetTooltipStyle）。
var (
	shadowRaised = []style.BoxShadow{
		{Y: 2, Blur: 8, Color: style.RGBA(0, 0, 0, 0.10)},
		{Y: 1, Blur: 3, Color: style.RGBA(0, 0, 0, 0.06)},
	}
	shadowPopover = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.14)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.08)},
	}
	shadowTooltip = []style.BoxShadow{
		{Y: 4, Blur: 12, Color: style.RGBA(0, 0, 0, 0.14)},
		{Y: 1, Blur: 4, Color: style.RGBA(0, 0, 0, 0.08)},
	}
)

// 极性自适应双层阴影切片：暗色模式下提升阴影透明度（约 2×），维持表面高度对比。
var (
	shadowDrawerLight = []style.BoxShadow{
		{X: -4, Y: 0, Blur: 16, Color: style.RGBA(0, 0, 0, 0.08)},
		{X: -1, Y: 0, Blur: 4, Color: style.RGBA(0, 0, 0, 0.05)},
	}
	shadowDrawerDark = []style.BoxShadow{
		{X: -4, Y: 0, Blur: 16, Color: style.RGBA(0, 0, 0, 0.28)},
		{X: -1, Y: 0, Blur: 4, Color: style.RGBA(0, 0, 0, 0.18)},
	}

	shadowPopoverLight = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.14)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.08)},
	}
	shadowPopoverDark = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.34)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.22)},
	}

	shadowSheetLight = []style.BoxShadow{
		{Y: 8, Blur: 24, Color: style.RGBA(0, 0, 0, 0.16)},
		{Y: 2, Blur: 8, Color: style.RGBA(0, 0, 0, 0.10)},
	}
	shadowSheetDark = []style.BoxShadow{
		{Y: 8, Blur: 24, Color: style.RGBA(0, 0, 0, 0.38)},
		{Y: 2, Blur: 8, Color: style.RGBA(0, 0, 0, 0.24)},
	}

	shadowDialogLight = []style.BoxShadow{
		{Y: 12, Blur: 32, Color: style.RGBA(0, 0, 0, 0.18)},
		{Y: 4, Blur: 12, Color: style.RGBA(0, 0, 0, 0.10)},
	}
	shadowDialogDark = []style.BoxShadow{
		{Y: 12, Blur: 32, Color: style.RGBA(0, 0, 0, 0.44)},
		{Y: 4, Blur: 12, Color: style.RGBA(0, 0, 0, 0.28)},
	}

	shadowToastLight = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.16)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.09)},
	}
	shadowToastDark = []style.BoxShadow{
		{Y: 6, Blur: 20, Color: style.RGBA(0, 0, 0, 0.38)},
		{Y: 2, Blur: 6, Color: style.RGBA(0, 0, 0, 0.24)},
	}

	// shadowNone 供搜索壳静息态使用，mixShadows 会自动平滑插值透明零偏移阴影。
	shadowNone []style.BoxShadow

	shadowSearchFloatLight = []style.BoxShadow{
		{Y: 4, Blur: 16, Color: style.RGBA(0, 0, 0, 0.09)},
		{Y: 1, Blur: 4, Color: style.RGBA(0, 0, 0, 0.05)},
	}
	shadowSearchFloatDark = []style.BoxShadow{
		{Y: 4, Blur: 18, Color: style.RGBA(0, 0, 0, 0.34)},
		{Y: 1, Blur: 5, Color: style.RGBA(0, 0, 0, 0.20)},
	}
)

func shadowDrawer() []style.BoxShadow {
	if paletteOf().Dark {
		return shadowDrawerDark
	}
	return shadowDrawerLight
}

func shadowPopoverDynamic() []style.BoxShadow {
	if paletteOf().Dark {
		return shadowPopoverDark
	}
	return shadowPopoverLight
}

func shadowSheet() []style.BoxShadow {
	if paletteOf().Dark {
		return shadowSheetDark
	}
	return shadowSheetLight
}

func shadowDialog() []style.BoxShadow {
	if paletteOf().Dark {
		return shadowDialogDark
	}
	return shadowDialogLight
}

func shadowToast() []style.BoxShadow {
	if paletteOf().Dark {
		return shadowToastDark
	}
	return shadowToastLight
}

func shadowSearchFloat() []style.BoxShadow {
	if paletteOf().Dark {
		return shadowSearchFloatDark
	}
	return shadowSearchFloatLight
}

// elevDrawer 为 E1 右侧文档抽屉提供 Z 轴层级与左向自适应阴影。
func elevDrawer() style.Attr {
	return style.Of(
		style.ZIndex(zLayerRaised),
		style.Shadow(shadowDrawer),
	)
}

// elevPopover 为 E2 下拉面板提供抬升表面、1px 防融边细框、双层阴影与 Z 轴层级。
func elevPopover() style.Attr {
	return style.Of(
		style.ZIndex(zLayerPopover),
		style.Background(fillOverlay),
		style.BorderWidth(borderThin),
		style.BorderColor(borderHairline),
		style.Shadow(shadowPopoverDynamic),
	)
}

// elevSheet 为 E3 浮动批量操作条提供抬升表面、1px 防融边细框、双层阴影与 Z 轴层级。
func elevSheet() style.Attr {
	return style.Of(
		style.ZIndex(zLayerSheet),
		style.Background(fillOverlay),
		style.BorderWidth(borderThin),
		style.BorderColor(borderHairline),
		style.Shadow(shadowSheet),
	)
}

// elevDialog 为 E4 模态对话框提供抬升表面、强双层阴影与 Z 轴层级（靠 palScrim 分面，不画描边）。
func elevDialog() style.Attr {
	return style.Of(
		style.ZIndex(zLayerDialog),
		style.Background(fillOverlay),
		style.Shadow(shadowDialog),
	)
}

// elevToast 为 E5 Toast 卡片提供双层阴影与 1px 防融边描边（背景色与边框色由调用点按普通/错误态传入）。
func elevToast(bg, border func() style.Color) style.Attr {
	return style.Of(
		style.Background(bg),
		style.BorderWidth(borderThin),
		style.BorderColor(border),
		style.Shadow(shadowToast),
	)
}
