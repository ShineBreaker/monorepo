// 视觉：采用共享 UI 组件库（packages/go/mygokit）的 MD3 设计语言。
// 调色板取共享库的暗色基线角色；间距、圆角、字号与阴影全部来自共享 token，
// 本文件只把共享角色映射到本应用沿用的层级名，页面仍然不写裸色值/裸数值。

package nativeui

import (
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	kit "github.com/shinebreaker/monorepo/packages/go/mygokit"
)

// lzPalette 是共享库暗色基线调色板；窗口初始底色与它保持一致。
var lzPalette = kit.BaselinePalette(true)

const hexBase = "#121318" // 与共享库暗色 Surface 一致（窗口初始底色）

// 调色板：共享库 MD3 角色映射到本应用的层级名。
//
//	表面：ColorBase（窗口底）→ ColorRaise（侧栏 / 凹陷块）→ ColorCard（内容卡片）→ ColorHover（浮层 / 控件）
//	文字：ColorTextMax（高饱和面 / 封面反白）→ ColorTextHi（主文）→ ColorTextMid（次要）→ ColorTextLow（弱化元信息）
//	边框：ColorBorder（基础）→ ColorBorderStrong（强调 / 关闭态）
var (
	ColorBase         = lzPalette.Surface                // 窗口底
	ColorRaise        = lzPalette.SurfaceContainerLowest // 侧栏 / 内嵌块
	ColorCard         = lzPalette.SurfaceContainer       // 内容卡片
	ColorHover        = lzPalette.SurfaceContainerHigh   // 浮层 / 控件 / 激活
	ColorBorder       = lzPalette.OutlineVariant         // 基础边框
	ColorBorderStrong = lzPalette.Outline                // 强调边框
	ColorTextMax      = s.Hex("#FFFFFF")                 // 高饱和面 / 封面反白
	ColorTextHi       = lzPalette.OnSurface              // 主文字
	ColorTextMid      = lzPalette.OnSurfaceVariant       // 次要文字
	ColorTextLow      = lzPalette.Outline                // 弱化元信息
	ColorBrand        = lzPalette.Primary                // 品牌色
	ColorBrandHi      = lzPalette.Primary.Mix(lzPalette.OnPrimary, 0.08)
	ColorCyan         = lzPalette.Tertiary       // 图标强调
	ColorOk           = lzPalette.Success        // 成功
	ColorWarn         = lzPalette.Warning        // 警示
	ColorDanger       = lzPalette.Error          // 危险
	ColorOnOk         = lzPalette.OnSuccess      // 成功色填充上的深墨
	ColorOnWarn       = lzPalette.OnWarning      // 警示色填充上的深墨
	ColorForkUnknown  = lzPalette.OutlineVariant // 未识别客户端色点
	ColorDangerSoft   = ColorDanger.Alpha(0.12)  // 危险按钮的淡危险底色
	ColorScrim        = ColorBase.Alpha(0.55)    // 封面遮罩
	ColorShadow       = s.RGBA(0, 0, 0, 0.45)    // 浮层投影
)

// 字号阶梯：取共享库的 MD3 字号刻度。
const (
	FontDisplay = kit.FontPageTitle // 22：页面标题
	FontTitle   = kit.FontCardTitle // 15：条目标题、品牌字
	FontSection = kit.FontBody      // 14：分区 / 分组标题、正文
	FontStrong  = kit.FontLabel     // 13：重点正文、条目名、主按钮
	FontBody    = kit.FontCaption   // 12：说明、胶囊、普通按钮、表单值
	FontCaption = kit.FontCaption   // 12：元信息、计数、徽标、小按钮
)

// 间距标度：与共享库的 4px 体系一致。
const (
	Space1 = kit.Space1 // 4：紧邻
	Space2 = kit.Space2 // 8：组内
	Space3 = kit.Space3 // 12：容器内
	Space4 = kit.Space4 // 16：容器内边距
	Space5 = kit.Space5 // 20：一级分区
	Space6 = kit.Space6 // 24：页面级留白
)

// 圆角阶梯：取共享库的半径刻度。
const (
	RadiusSmall  = kit.RadiusSM   // 8：小控件
	RadiusMedium = kit.RadiusSM   // 8：紧凑容器
	RadiusLarge  = kit.RadiusMD   // 12：卡片 / 行 / 弹层 / 主按钮
	RadiusXLarge = kit.RadiusLG   // 16：顶层主卡片
	RadiusFull   = kit.RadiusFull // 999：胶囊 / 徽标 / 色条
)

const (
	StrokeBase   = kit.BorderThin // 1：结构描边
	StrokeStrong = 1.5            // 强调描边（共享库没有半像素档，保留本应用值）
)

// 弹层高度层级：取共享库的阴影档位（静态单层用切片首项，需叠层的调用点沿用切片）。
var (
	ShadowTip     = kit.ShadowRaised[0]
	ShadowPopover = kit.ShadowPopover[0]
	ShadowToast   = kit.ShadowToastDark[0]
	ShadowBar     = kit.ShadowSheetDark[0]
)

// overlaySurface 弹层共用表面：抬升面 + 强边框。
var overlaySurface = s.Of(s.Background(lzPalette.SurfaceContainerHigh), s.BorderColor(ColorBorderStrong))

// overlayTipStyle 轻提示：小圆角、结构描边与最浅阴影。
var overlayTipStyle = s.Of(overlaySurface, s.BorderWidth(StrokeBase), s.Padding(Space1, Space2),
	s.Radius(RadiusSmall), s.FontSize(FontBody), s.TextColor(ColorTextHi), s.Shadow(ShadowTip))

// DarkTheme 取共享库的暗色基线主题：控件圆角、字号与语义色都由共享库统一。
func DarkTheme() *ui.Theme {
	return kit.BaselinePalette(true).UITheme()
}

// forkColors 各端色点。
var forkColors = map[string]s.Color{
	"lazer":    s.Hex("#66CCFF"),
	"delta":    s.Hex("#C88BF5"),
	"ez2lazer": s.Hex("#FF7EB6"),
	"g0v0":     s.Hex("#7CE8B8"),
	"stable":   s.Hex("#F5C86B"),
}

// KnownForkOrder 已知端的通用顺序（lazer 优先）。
var KnownForkOrder = []string{"lazer", "delta", "ez2lazer", "g0v0", "stable"}

// IdentifyForkOrder 未识别客户端指认栏的 fork 点顺序。
var IdentifyForkOrder = []string{"delta", "ez2lazer", "g0v0", "lazer", "stable"}

// ForkColor fork 色点颜色；未知端取 ColorForkUnknown。
func ForkColor(forkID string) s.Color {
	if c, ok := forkColors[forkID]; ok {
		return c
	}
	return ColorForkUnknown
}

// dotSpec 一个圆点的画法（Draw 内只画常量，不读 signal）。
type dotSpec struct {
	size   float32 // 圆点直径
	fill   s.Color // 零值 = 不填充
	edge   s.Color // 零值 = 无边缘描边（1.5，画在圆点边缘内侧）
	outer  s.Color // 零值 = 无外圈（2 宽，离圆点边缘 1.5）
	dim    bool    // 55% 不透明
	glyph  string  // 非空 = 居中文字（"?"）
	glyphC s.Color
}

// drawDot 用 Box + Draw 画圆点：外圈占位 1.5 偏移 + 2 线宽，元素盒随之放大。
func drawDot(d dotSpec) ui.Element {
	box := d.size
	if d.outer.IsSet() {
		box += 7
	}
	el := ui.Box().Style(s.Width(box), s.Height(box))
	if d.dim {
		el.Style(s.Opacity(0.55))
	}
	return el.Draw(func(p *ui.Painter, r ui.Rect) {
		cx, cy := r.X+r.W/2, r.Y+r.H/2
		if d.outer.IsSet() {
			p.Border(ui.Rect{X: r.X, Y: r.Y, W: r.W, H: r.H}, d.outer, 2, r.W/2)
		}
		dot := ui.Rect{X: cx - d.size/2, Y: cy - d.size/2, W: d.size, H: d.size}
		if d.fill.IsSet() {
			p.Fill(dot, d.fill, d.size/2)
		}
		if d.edge.IsSet() {
			p.Border(dot, d.edge, 1.5, d.size/2)
		}
		if d.glyph != "" {
			l := p.ShapeText(d.glyph, s.FontSize(FontCaption), r.W)
			p.Text(l, cx-l.Width/2, cy-l.Height/2, d.glyphC)
		}
	})
}

// ForkDot fork 色点：size 直径；ring = 外圈同色描边（基准端标记）；dim = 半透明。
func ForkDot(forkID string, size float32, ring, dim bool) ui.Element {
	c := ForkColor(forkID)
	return ForkDotStyled(c, size, ring, dim)
}

// ForkDotStyled 是 ForkDot 的取色版。
func ForkDotStyled(color s.Color, size float32, ring, dim bool) ui.Element {
	var outer s.Color
	if ring {
		outer = color
	}
	return drawDot(dotSpec{size: size, fill: color, outer: outer, dim: dim})
}

// UnknownDot 未识别客户端的「?」头像。
func UnknownDot() ui.Element {
	return drawDot(dotSpec{size: 18, fill: ColorHover, edge: ColorBorderStrong, glyph: "?", glyphC: ColorTextLow})
}

// 共享样式包（s.Of 一次做好；后写的属性覆盖先写的）。
var (
	// PageStyle 页面根：占满、内边距 16、纵向间距 12。
	PageStyle = s.Of(s.Width(s.Fill), s.Height(s.Fill), s.Padding(Space4), s.Gap(Space3))
	// CardStyle 内容卡片：卡片面、基础描边、大圆角。
	CardStyle = s.Of(s.Padding(Space4), s.Gap(Space3), s.Align(s.Center),
		s.Background(ColorCard), s.BorderWidth(StrokeBase), s.BorderColor(ColorBorder), s.Radius(RadiusXLarge))
	// RowStyle 横向行：居中对齐、间距 12。
	RowStyle = s.Of(s.Align(s.Center), s.Gap(Space3))
	// MutedText 辅助小字。
	MutedText = s.Of(s.FontSize(FontBody), s.TextColor(ColorTextLow))
	// TitleText 页面标题。
	TitleText = s.Of(s.FontSize(FontDisplay), s.FontWeight(s.Bold), s.TextColor(ColorTextHi))
	// NavItem 侧栏导航项；激活态叠 NavActive。
	NavItem = s.Of(s.Align(s.Center), s.Gap(Space2), s.Padding(Space2), s.Radius(RadiusSmall),
		s.TextColor(ColorTextMid), s.Cursor(s.CursorPointer), s.Hover(s.Background(ColorHover)))
	// NavActive 导航项激活态。
	NavActive = s.Of(s.Background(ColorHover), s.TextColor(ColorTextHi), s.FontWeight(s.Semibold))
	// DashedStyle 「关」态统一：强调虚线强描边。
	DashedStyle = s.Of(s.BorderWidth(StrokeStrong), s.BorderStyle(s.Dashed), s.BorderColor(ColorBorderStrong), s.Radius(RadiusLarge))
)
