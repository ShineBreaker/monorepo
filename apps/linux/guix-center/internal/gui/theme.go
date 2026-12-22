// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"time"
	"weak"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// Palette is the MD3 role set guix-center needs beyond ui.Theme. The roles
// follow DESIGN.md: components read these fields, never raw color literals.
type Palette struct {
	Dark bool

	Primary              style.Color
	OnPrimary            style.Color
	PrimaryContainer     style.Color
	OnPrimaryContainer   style.Color
	Secondary            style.Color
	OnSecondary          style.Color
	SecondaryContainer   style.Color
	OnSecondaryContainer style.Color
	Tertiary             style.Color
	OnTertiary           style.Color
	TertiaryContainer    style.Color
	OnTertiaryContainer  style.Color
	Error                style.Color
	OnError              style.Color
	ErrorContainer       style.Color
	OnErrorContainer     style.Color
	Success              style.Color
	OnSuccess            style.Color
	SuccessContainer     style.Color
	OnSuccessContainer   style.Color
	Warning              style.Color
	OnWarning            style.Color
	WarningContainer     style.Color
	OnWarningContainer   style.Color

	Surface                 style.Color
	OnSurface               style.Color
	OnSurfaceVariant        style.Color
	SurfaceContainerLowest  style.Color
	SurfaceContainerLow     style.Color
	SurfaceContainer        style.Color
	SurfaceContainerHigh    style.Color
	SurfaceContainerHighest style.Color
	Outline                 style.Color
	OutlineVariant          style.Color
	// Scrim 是对话框背后的蒙层，MD3 规范角色，恒为黑色半透明，
	// 不随配色方案变化；入 Palette 是为了界面无一处就地取色。
	Scrim style.Color
}

// ThemeState is the active palette and the ui.Theme built from it.
type ThemeState struct {
	Palette Palette
	UI      *ui.Theme
	Path    string
}

// UITheme maps the MD3 roles to the fields mygo knows. Accent is the
// primary; the sidebar subtree overrides Accent to primary_container for
// its navigation-drawer pill, and filled buttons use Palette.Primary through
// filledButton.
func (p Palette) UITheme() *ui.Theme {
	t := &ui.Theme{
		Dark:            p.Dark,
		Background:      p.Surface,
		Surface:         p.SurfaceContainer,
		SurfaceHover:    p.SurfaceContainerHigh,
		SurfacePressed:  p.SurfaceContainerHighest,
		Border:          p.Outline,
		Text:            p.OnSurface,
		TextMuted:       p.OnSurfaceVariant,
		Accent:          p.Primary,
		AccentHover:     p.Primary.Mix(p.OnPrimary, 0.08),
		AccentPressed:   p.Primary.Mix(p.OnPrimary, 0.12),
		AccentText:      p.OnPrimary,
		InactiveAccent:  p.Primary,
		Danger:          p.Error,
		Warning:         p.Warning,
		Success:         p.Success,
		Selection:       p.PrimaryContainer,
		Focus:           p.Primary,
		FocusRingWidth:  2,
		FocusRingOffset: 1,
		Inverse:         p.OnSurface,
		InverseText:     p.Surface,
		Scrollbar:       p.Outline,
		Radius:          8,
		Spacing:         4,
		FontSize:        fontBody,
	}
	return t
}

// baselineLight is DESIGN.md's MD3 baseline light table.
var baselineLight = Palette{
	Primary:                 style.Hex("#495D92"),
	OnPrimary:               style.Hex("#FFFFFF"),
	PrimaryContainer:        style.Hex("#DAE2FF"),
	OnPrimaryContainer:      style.Hex("#001849"),
	Secondary:               style.Hex("#585E71"),
	OnSecondary:             style.Hex("#FFFFFF"),
	SecondaryContainer:      style.Hex("#DCE2F9"),
	OnSecondaryContainer:    style.Hex("#151B2C"),
	Tertiary:                style.Hex("#715573"),
	OnTertiary:              style.Hex("#FFFFFF"),
	TertiaryContainer:       style.Hex("#FBD7FC"),
	OnTertiaryContainer:     style.Hex("#29132D"),
	Error:                   style.Hex("#BA1A1A"),
	OnError:                 style.Hex("#FFFFFF"),
	ErrorContainer:          style.Hex("#FFDAD6"),
	OnErrorContainer:        style.Hex("#410002"),
	Success:                 style.Hex("#1B6B3A"),
	OnSuccess:               style.Hex("#FFFFFF"),
	SuccessContainer:        style.Hex("#D6F5E0"),
	OnSuccessContainer:      style.Hex("#0B3D1F"),
	Warning:                 style.Hex("#8A4F00"),
	OnWarning:               style.Hex("#FFFFFF"),
	WarningContainer:        style.Hex("#FDECC8"),
	OnWarningContainer:      style.Hex("#4A2800"),
	Surface:                 style.Hex("#FAF8FF"),
	OnSurface:               style.Hex("#1A1B21"),
	OnSurfaceVariant:        style.Hex("#45464F"),
	SurfaceContainerLowest:  style.Hex("#FFFFFF"),
	SurfaceContainerLow:     style.Hex("#F4F3FA"),
	SurfaceContainer:        style.Hex("#EEEDF4"),
	SurfaceContainerHigh:    style.Hex("#E8E7EF"),
	SurfaceContainerHighest: style.Hex("#E3E2E9"),
	Outline:                 style.Hex("#757680"),
	OutlineVariant:          style.Hex("#C5C6D0"),
	Scrim:                   style.RGBA(0, 0, 0, 0.45),
}

// baselineDark is the MD3 baseline dark counterpart of the light table.
var baselineDark = Palette{
	Dark:                    true,
	Primary:                 style.Hex("#B4C5FF"),
	OnPrimary:               style.Hex("#1A2E5F"),
	PrimaryContainer:        style.Hex("#31456F"),
	OnPrimaryContainer:      style.Hex("#DAE2FF"),
	Secondary:               style.Hex("#C0C6DD"),
	OnSecondary:             style.Hex("#2A3042"),
	SecondaryContainer:      style.Hex("#414659"),
	OnSecondaryContainer:    style.Hex("#DCE2F9"),
	Tertiary:                style.Hex("#DEBCDF"),
	OnTertiary:              style.Hex("#402843"),
	TertiaryContainer:       style.Hex("#593F5B"),
	OnTertiaryContainer:     style.Hex("#FBD7FC"),
	Error:                   style.Hex("#FFB4AB"),
	OnError:                 style.Hex("#690005"),
	ErrorContainer:          style.Hex("#93000A"),
	OnErrorContainer:        style.Hex("#FFDAD6"),
	Success:                 style.Hex("#8AD9A4"),
	OnSuccess:               style.Hex("#0B3D1F"),
	SuccessContainer:        style.Hex("#1B4A2C"),
	OnSuccessContainer:      style.Hex("#D6F5E0"),
	Warning:                 style.Hex("#F5C16C"),
	OnWarning:               style.Hex("#4A2800"),
	WarningContainer:        style.Hex("#5C3B00"),
	OnWarningContainer:      style.Hex("#FDECC8"),
	Surface:                 style.Hex("#121318"),
	OnSurface:               style.Hex("#E3E1E9"),
	OnSurfaceVariant:        style.Hex("#C5C6D0"),
	SurfaceContainerLowest:  style.Hex("#0D0E13"),
	SurfaceContainerLow:     style.Hex("#1A1B21"),
	SurfaceContainer:        style.Hex("#1E1F25"),
	SurfaceContainerHigh:    style.Hex("#292A2F"),
	SurfaceContainerHighest: style.Hex("#34343A"),
	Outline:                 style.Hex("#8F909A"),
	OutlineVariant:          style.Hex("#45464F"),
	Scrim:                   style.RGBA(0, 0, 0, 0.45),
}

// BaselinePalette returns the MD3 fallback for the requested appearance.
func BaselinePalette(dark bool) Palette {
	if dark {
		return baselineDark
	}
	return baselineLight
}

// themePalettes maps a ui.Theme pointer to its full MD3 palette, so widgets
// can read roles ui.Theme does not carry.
var themePalettes sync.Map

func registerTheme(p Palette) *ui.Theme {
	t := p.UITheme()
	key := weak.Make(t)
	themePalettes.Store(key, p)
	runtime.AddCleanup(t, func(k weak.Pointer[ui.Theme]) { themePalettes.Delete(k) }, key)
	return t
}

// themePaletteSig 与 themeObjSig 是主题状态的响应式出口：1.0 的视图只
// 挂载一次，自定义角色色必须经信号跟踪才能随主题切换重算。SyncSignals
// 在窗口线程把 ThemeManager 的当前值推进来；初始值是亮色基线，保证
// 测试器与截图路径（不挂 ThemeManager）也有合法主题。
var themePaletteSig = ui.NewSignal(baselineLight)
var themeObjSig = ui.NewSignal(baselineLight.UITheme())

// paletteOf returns the active MD3 palette, tracked: a binding or attribute
// function reading it runs again when SyncSignals publishes a new palette.
// 直接读信号而不是反查 ui.Theme：Themed 子树的主题变化只标脏重绘，
// 不会重跑属性绑定，信号是唯一可靠的跟踪源。
func paletteOf() Palette {
	return themePaletteSig.Get()
}

// 包级角色函数：属性签名接受 func() Color，下面这些直接传给
// s.Background / s.TextColor / s.BorderColor / s.Border 等，随主题重算。
// 用法：s.Background(palSurfaceContainer)。禁止在视图里 paletteOf().X
// 捕获具体色——那样颜色冻在挂载一刻。
func palPrimary() style.Color                 { return paletteOf().Primary }
func palOnPrimary() style.Color               { return paletteOf().OnPrimary }
func palPrimaryContainer() style.Color        { return paletteOf().PrimaryContainer }
func palOnPrimaryContainer() style.Color      { return paletteOf().OnPrimaryContainer }
func palSecondary() style.Color               { return paletteOf().Secondary }
func palOnSecondary() style.Color             { return paletteOf().OnSecondary }
func palSecondaryContainer() style.Color      { return paletteOf().SecondaryContainer }
func palOnSecondaryContainer() style.Color    { return paletteOf().OnSecondaryContainer }
func palTertiary() style.Color                { return paletteOf().Tertiary }
func palOnTertiary() style.Color              { return paletteOf().OnTertiary }
func palTertiaryContainer() style.Color       { return paletteOf().TertiaryContainer }
func palOnTertiaryContainer() style.Color     { return paletteOf().OnTertiaryContainer }
func palError() style.Color                   { return paletteOf().Error }
func palOnError() style.Color                 { return paletteOf().OnError }
func palErrorContainer() style.Color          { return paletteOf().ErrorContainer }
func palOnErrorContainer() style.Color        { return paletteOf().OnErrorContainer }
func palSurface() style.Color                 { return paletteOf().Surface }
func palOnSurface() style.Color               { return paletteOf().OnSurface }
func palOnSurfaceVariant() style.Color        { return paletteOf().OnSurfaceVariant }
func palSurfaceContainerLowest() style.Color  { return paletteOf().SurfaceContainerLowest }
func palSurfaceContainerLow() style.Color     { return paletteOf().SurfaceContainerLow }
func palSurfaceContainer() style.Color        { return paletteOf().SurfaceContainer }
func palSurfaceContainerHigh() style.Color    { return paletteOf().SurfaceContainerHigh }
func palSurfaceContainerHighest() style.Color { return paletteOf().SurfaceContainerHighest }
func palOutline() style.Color                 { return paletteOf().Outline }
func palOutlineVariant() style.Color          { return paletteOf().OutlineVariant }
func palScrim() style.Color                   { return paletteOf().Scrim }

// 表面层差：MD3E 用同一色阶的明暗差划分区域，不用描边与横线。下面六个按当前
// 明暗极性各取对应层级，调用点不再自己挑 container 角色：
//
//	fillRail    L-1  侧栏、状态栏、作业面板、文档抽屉外壳：框架面，退到画布之外
//	fillCanvas  L0   内容画布：页面底板，与内容卡片保持层差
//	fillWell    L-in 输入框、代码块、日志、行内编辑、键帽：内陷面，沉在内容面里
//	fillCard    L+1  卡片、分段列表项、包瓦片、指标卡：内容面，浮在画布之上
//	fillTint    L+1s 卡片内的概念格、目录导航、子主题列表、无图标底座：轻度色块，不抢正文
//	fillOverlay L+2  下拉面板、浮动批量条、Toast、模态对话框：抬升弹层面（暗色较卡片抬升一档）
//
// 亮色页面画布是 SurfaceContainerLow（#F4F3FA），暗色页面画布是 Surface（#121318）。
func fillCanvas() style.Color {
	if paletteOf().Dark {
		return palSurface()
	}
	return palSurfaceContainerLow()
}

func fillRail() style.Color {
	if paletteOf().Dark {
		return palSurfaceContainerLowest()
	}
	return palSurfaceContainer()
}

func fillCard() style.Color {
	if paletteOf().Dark {
		return palSurfaceContainer()
	}
	return palSurfaceContainerLowest()
}

func fillWell() style.Color {
	if paletteOf().Dark {
		return palSurface()
	}
	return palSurfaceContainerHigh()
}

// fillOverlay 是抬升弹层面：亮色保持最亮白，暗色较 fillCard（SurfaceContainer）
// 抬升一档至 SurfaceContainerHigh，保证无遮罩或带蒙层浮层在暗色下仍有清晰面层感。
func fillOverlay() style.Color {
	if paletteOf().Dark {
		return palSurfaceContainerHigh()
	}
	return palSurfaceContainerLowest()
}

// wash 是透明底上的状态层：c 的半透明覆盖，叠在所在表面之上。
func wash(c func() style.Color, a float32) func() style.Color {
	return func() style.Color { return c().Alpha(a) }
}

// fillTint 是内容面里的轻度色块：首页卡片上的概念格、目录导航与子主题
// 列表。靠近卡片而不抢内容。
func fillTint() style.Color {
	if paletteOf().Dark {
		return palSurfaceContainerHigh()
	}
	return palSurfaceContainerLow()
}

// fillSearchRest 是悬浮搜索壳静息态的柔和底色：亮色对齐侧栏与输入控件，
// 暗色较画布微抬一档，为聚焦/滚动态跃迁至 fillOverlay 留出层次。
func fillSearchRest() style.Color {
	if paletteOf().Dark {
		return palSurfaceContainer()
	}
	return palSurfaceContainerHigh()
}

// fillSearchHover 是悬浮搜索壳静息态悬停的柔和提亮底色。
func fillSearchHover() style.Color {
	if paletteOf().Dark {
		return palSurfaceContainerHigh()
	}
	return palSurfaceContainerHighest()
}

// 文字与语义色阶 token（T1–T3 与 4 态语义色），供视图直接引用，替代零散的
// palOnSurface* 与 style.Palette.* 混用。
func palSuccess() style.Color            { return paletteOf().Success }
func palOnSuccess() style.Color          { return paletteOf().OnSuccess }
func palSuccessContainer() style.Color   { return paletteOf().SuccessContainer }
func palOnSuccessContainer() style.Color { return paletteOf().OnSuccessContainer }
func palWarning() style.Color            { return paletteOf().Warning }
func palOnWarning() style.Color          { return paletteOf().OnWarning }
func palWarningContainer() style.Color   { return paletteOf().WarningContainer }
func palOnWarningContainer() style.Color { return paletteOf().OnWarningContainer }

func textPrimary() style.Color   { return paletteOf().OnSurface }
func textSecondary() style.Color { return paletteOf().OnSurfaceVariant }
func textDisabled() style.Color  { return paletteOf().Outline }
func textAccent() style.Color    { return paletteOf().Primary }
func textSuccess() style.Color   { return paletteOf().Success }
func textWarn() style.Color      { return paletteOf().Warning }
func textDanger() style.Color    { return paletteOf().Error }

// borderHairline 是浮层与阴影配合的 1px 柔和防融边描边（OutlineVariant），
// 避免在无描边 MD3E 表面层级里画出刺眼深灰线框。
func borderHairline() style.Color { return palOutlineVariant() }

// dividerSubtle 是极少数工具栏分隔色（实色低干扰角色，避免透明褪色）。
func dividerSubtle() style.Color { return palOutlineVariant() }

// semDetailBg 是语义变更摘要预览块的轻量叠底。
func semDetailBg() style.Color { return palSurfaceContainerHighest().Alpha(0.4) }

// 静态主题色常量：MyGo 1.0 的 style.Hover / Pressed / Focused 与 Menu.Style /
// SetTooltipStyle 仅接受静态 style.Color（不能传入响应式 func() Color），统一
// 经下列常量别名访问 style.Palette.*，禁止在其余 GUI 文件直接引用 style.Palette。
var (
	stateHover         = style.Palette.SurfaceHover
	statePressed       = style.Palette.SurfacePressed
	stateSelected      = style.Palette.Selection
	stateAccentHover   = style.Palette.AccentHover
	stateAccentPressed = style.Palette.AccentPressed
	borderHover        = style.Palette.Border
	borderFocus        = style.Palette.Accent
	colorOverlayBg     = style.Palette.Surface
	colorOverlayText   = style.Palette.Text
)

// themeFile is the on-disk schema: MD3 role names to hex strings, in a
// light and a dark table.
type themeFile struct {
	Light map[string]string `json:"light"`
	Dark  map[string]string `json:"dark"`
}

var hexRole = regexp.MustCompile(`^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$`)

// DefaultThemePath is $XDG_STATE_HOME/guix-center/theme.json, or the
// ~/.local/state default.
func DefaultThemePath() string {
	if state := os.Getenv("XDG_STATE_HOME"); state != "" {
		return filepath.Join(state, "guix-center", "theme.json")
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return ""
	}
	return filepath.Join(home, ".local", "state", "guix-center", "theme.json")
}

// LoadTheme reads one theme.json. A missing file is not an error: it means
// the baseline. A malformed file or invalid color is an error; the caller
// decides whether to fall back (startup) or keep the last good theme (hot
// reload).
func LoadTheme(path string, dark bool) (Palette, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return BaselinePalette(dark), nil
		}
		return Palette{}, err
	}
	var f themeFile
	if err := json.Unmarshal(data, &f); err != nil {
		return Palette{}, fmt.Errorf("%s: %w", path, err)
	}
	p := BaselinePalette(dark)
	roles := f.Light
	if dark {
		roles = f.Dark
	}
	for name, value := range roles {
		if err := applyRole(&p, name, value); err != nil {
			return Palette{}, fmt.Errorf("%s: %w", path, err)
		}
	}
	ensureReadablePairs(&p)
	return p, nil
}

// ensureReadablePairs keeps every text/background role pair legible when a
// theme overrides only one half of a container pair. MD3's on_* role is
// normally the right answer; a baseline on_* left beside a new dark or light
// container can be unreadable, so choose black or white in that case.
func ensureReadablePairs(p *Palette) {
	p.OnPrimary = readableOn(p.Primary, p.OnPrimary)
	p.OnPrimaryContainer = readableOn(p.PrimaryContainer, p.OnPrimaryContainer)
	p.OnSecondary = readableOn(p.Secondary, p.OnSecondary)
	p.OnSecondaryContainer = readableOn(p.SecondaryContainer, p.OnSecondaryContainer)
	p.OnTertiary = readableOn(p.Tertiary, p.OnTertiary)
	p.OnTertiaryContainer = readableOn(p.TertiaryContainer, p.OnTertiaryContainer)
	p.OnError = readableOn(p.Error, p.OnError)
	p.OnErrorContainer = readableOn(p.ErrorContainer, p.OnErrorContainer)
	p.OnSuccess = readableOn(p.Success, p.OnSuccess)
	p.OnSuccessContainer = readableOn(p.SuccessContainer, p.OnSuccessContainer)
	p.OnWarning = readableOn(p.Warning, p.OnWarning)
	p.OnWarningContainer = readableOn(p.WarningContainer, p.OnWarningContainer)
	p.OnSurface = readableOn(p.Surface, p.OnSurface)
	p.OnSurfaceVariant = readableOn(p.Surface, p.OnSurfaceVariant)
}

func readableOn(bg, fg style.Color) style.Color {
	if contrastRatio(bg, fg) >= 4.5 {
		return fg
	}
	black := style.Hex("#000000")
	white := style.Hex("#FFFFFF")
	if contrastRatio(bg, black) >= contrastRatio(bg, white) {
		return black
	}
	return white
}

func contrastRatio(a, b style.Color) float64 {
	la, lb := relativeLuminance(a), relativeLuminance(b)
	if la < lb {
		la, lb = lb, la
	}
	return (la + 0.05) / (lb + 0.05)
}

func relativeLuminance(c style.Color) float64 {
	channel := func(v uint8) float64 {
		s := float64(v) / 255
		if s <= 0.04045 {
			return s / 12.92
		}
		return math.Pow((s+0.055)/1.055, 2.4)
	}
	return 0.2126*channel(c.R) + 0.7152*channel(c.G) + 0.0722*channel(c.B)
}

func applyRole(p *Palette, name, value string) error {
	value = strings.TrimSpace(value)
	if !hexRole.MatchString(value) {
		return fmt.Errorf("角色 %s 的颜色 %q 不是 #RRGGBB", name, value)
	}
	color := style.Hex(value)
	switch name {
	case "primary":
		p.Primary = color
	case "on_primary":
		p.OnPrimary = color
	case "primary_container":
		p.PrimaryContainer = color
	case "on_primary_container":
		p.OnPrimaryContainer = color
	case "secondary":
		p.Secondary = color
	case "on_secondary":
		p.OnSecondary = color
	case "secondary_container":
		p.SecondaryContainer = color
	case "on_secondary_container":
		p.OnSecondaryContainer = color
	case "tertiary":
		p.Tertiary = color
	case "on_tertiary":
		p.OnTertiary = color
	case "tertiary_container":
		p.TertiaryContainer = color
	case "on_tertiary_container":
		p.OnTertiaryContainer = color
	case "error":
		p.Error = color
	case "on_error":
		p.OnError = color
	case "error_container":
		p.ErrorContainer = color
	case "on_error_container":
		p.OnErrorContainer = color
	case "success":
		p.Success = color
	case "on_success":
		p.OnSuccess = color
	case "success_container":
		p.SuccessContainer = color
	case "on_success_container":
		p.OnSuccessContainer = color
	case "warning":
		p.Warning = color
	case "on_warning":
		p.OnWarning = color
	case "warning_container":
		p.WarningContainer = color
	case "on_warning_container":
		p.OnWarningContainer = color
	case "surface":
		p.Surface = color
	case "on_surface":
		p.OnSurface = color
	case "on_surface_variant":
		p.OnSurfaceVariant = color
	case "surface_container_lowest":
		p.SurfaceContainerLowest = color
	case "surface_container_low":
		p.SurfaceContainerLow = color
	case "surface_container":
		p.SurfaceContainer = color
	case "surface_container_high":
		p.SurfaceContainerHigh = color
	case "surface_container_highest":
		p.SurfaceContainerHighest = color
	case "outline":
		p.Outline = color
	case "outline_variant":
		p.OutlineVariant = color
	default:
		// Forward-compatible: a newer nosdshell may add roles. An unknown
		// role is not a reason to lose the whole theme.
	}
	return nil
}

// ThemeManager owns the active palette, loads it at startup and reloads it
// when the file changes. A bad reload keeps the previous good palette.
type ThemeManager struct {
	path       string
	dark       func() bool
	systemDark atomic.Bool
	mode       string // "system", "light", "dark"

	reloadMu     sync.Mutex
	lastBytes    []byte
	lastDark     bool
	mu           sync.RWMutex
	current      ThemeState
	onChange     func()
	pollInterval time.Duration
}

// NewThemeManager loads the theme at path; a broken file falls back to the
// baseline so the window always opens. dark is read once here (never under
// reloadMu from Watch) to prevent AB-BA deadlocks with the UI thread.
func NewThemeManager(path string, dark func() bool, mode string) *ThemeManager {
	m := &ThemeManager{path: path, dark: dark, mode: mode, pollInterval: themePollInterval}
	if dark != nil {
		m.systemDark.Store(dark())
	}
	m.reload(true)
	return m
}

// Theme is the current ui.Theme, safe for a frame to read.
func (m *ThemeManager) Theme() *ui.Theme {
	m.mu.RLock()
	defer m.mu.RUnlock()
	return m.current.UI
}

// Current returns the current palette and theme.
func (m *ThemeManager) Current() ThemeState {
	m.mu.RLock()
	defer m.mu.RUnlock()
	return m.current
}

// OnChange installs the redraw callback used after a successful reload.
func (m *ThemeManager) OnChange(fn func()) {
	m.mu.Lock()
	m.onChange = fn
	m.mu.Unlock()
}

// SyncSignals publishes the manager's current palette and theme into the
// package-level signals views track. It must run on the window thread:
// signal writes elsewhere race the engine. Call it after reload reports a
// change (the OnChange callback in main.go runs inside win.Update) and
// once at startup before the view mounts.
func (m *ThemeManager) SyncSignals() {
	st := m.Current()
	if st.UI != nil {
		themeObjSig.Set(st.UI)
	}
	themePaletteSig.Set(st.Palette)
}

// ThemeSignal exposes the current ui.Theme as a signal for ui.Themed.
func ThemeSignal() *ui.Signal[*ui.Theme] { return themeObjSig }

// SetDark follows the system appearance; it reloads the matching table.
func (m *ThemeManager) SetDark(dark bool) {
	m.systemDark.Store(dark)
	m.mu.RLock()
	same := m.current.Palette.Dark == dark
	m.mu.RUnlock()
	if same {
		return
	}
	m.reload(false)
}

func (m *ThemeManager) darkNow() bool {
	m.mu.RLock()
	mode := m.mode
	m.mu.RUnlock()
	switch mode {
	case "light":
		return false
	case "dark":
		return true
	}
	return m.systemDark.Load()
}

// SetMode switches among following the system, forcing light and forcing
// dark, reloading the matching table. An unknown mode means the system.
func (m *ThemeManager) SetMode(mode string) {
	if mode != "light" && mode != "dark" {
		mode = "system"
	}
	m.mu.RLock()
	same := m.mode == mode
	m.mu.RUnlock()
	if same {
		return
	}
	m.mu.Lock()
	m.mode = mode
	m.mu.Unlock()
	m.reload(false)
}

// Mode reports the display mode: system, light or dark.
func (m *ThemeManager) Mode() string {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.mode == "" {
		return "system"
	}
	return m.mode
}

// Reload reads the file now and reports whether the active palette changed.
func (m *ThemeManager) Reload() bool {
	return m.reload(false)
}

func (m *ThemeManager) reload(initial bool) bool {
	m.reloadMu.Lock()
	dark := m.darkNow()
	raw, readErr := os.ReadFile(m.path)
	if !initial && dark == m.lastDark && readErr == nil && bytes.Equal(raw, m.lastBytes) {
		m.reloadMu.Unlock()
		return false
	}
	p, err := LoadTheme(m.path, dark)
	if err != nil && !initial {
		m.reloadMu.Unlock()
		return false
	}
	if err != nil {
		p = BaselinePalette(dark)
	}
	m.lastDark = dark
	if readErr == nil {
		m.lastBytes = raw
	} else {
		m.lastBytes = nil
	}
	m.mu.Lock()
	changed := initial || m.current.Palette != p
	if changed {
		m.current = ThemeState{Palette: p, UI: registerTheme(p), Path: m.path}
	}
	cb := m.onChange
	m.mu.Unlock()
	m.reloadMu.Unlock()
	if changed && cb != nil {
		cb()
	}
	return changed
}

const themePollInterval = 2 * time.Second

// Watch reloads the small palette file at each poll. A file replaced with the
// same size and timestamp can still carry different colors.
func (m *ThemeManager) Watch(ctx context.Context) {
	ticker := time.NewTicker(m.pollInterval)
	defer ticker.Stop()
	for {
		m.Reload()
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}
