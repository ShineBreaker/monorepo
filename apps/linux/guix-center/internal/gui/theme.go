// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"context"
	"encoding/json"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/egoist/mygo/ui"
)

// Palette is the MD3 role set guix-center needs beyond ui.Theme. The roles
// follow DESIGN.md: components read these fields, never raw color literals.
type Palette struct {
	Dark bool

	Primary              ui.Color
	OnPrimary            ui.Color
	PrimaryContainer     ui.Color
	OnPrimaryContainer   ui.Color
	Secondary            ui.Color
	OnSecondary          ui.Color
	SecondaryContainer   ui.Color
	OnSecondaryContainer ui.Color
	Tertiary             ui.Color
	OnTertiary           ui.Color
	TertiaryContainer    ui.Color
	OnTertiaryContainer  ui.Color
	Error                ui.Color
	OnError              ui.Color
	ErrorContainer       ui.Color
	OnErrorContainer     ui.Color

	Surface                 ui.Color
	OnSurface               ui.Color
	OnSurfaceVariant        ui.Color
	SurfaceContainerLowest  ui.Color
	SurfaceContainerLow     ui.Color
	SurfaceContainer        ui.Color
	SurfaceContainerHigh    ui.Color
	SurfaceContainerHighest ui.Color
	Outline                 ui.Color
	OutlineVariant          ui.Color
	// Scrim 是对话框背后的蒙层，MD3 规范角色，恒为黑色半透明，
	// 不随配色方案变化；入 Palette 是为了界面无一处就地取色。
	Scrim ui.Color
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
		Border:          p.OutlineVariant,
		Text:            p.OnSurface,
		TextMuted:       p.OnSurfaceVariant,
		Accent:          p.Primary,
		AccentHover:     p.Primary,
		AccentPressed:   p.Primary,
		AccentText:      p.OnPrimary,
		InactiveAccent:  p.Primary,
		Danger:          p.Error,
		Warning:         p.Secondary,
		Success:         p.Tertiary,
		Selection:       p.PrimaryContainer,
		Focus:           p.Primary,
		FocusRingWidth:  2,
		FocusRingOffset: 1,
		Inverse:         p.OnSurface,
		InverseText:     p.Surface,
		Scrollbar:       p.Outline,
		Radius:          8,
		Spacing:         4,
		FontSize:        13,
	}
	return t
}

// baselineLight is DESIGN.md's MD3 baseline light table.
var baselineLight = Palette{
	Primary:                 ui.Hex("#495D92"),
	OnPrimary:               ui.Hex("#FFFFFF"),
	PrimaryContainer:        ui.Hex("#DAE2FF"),
	OnPrimaryContainer:      ui.Hex("#001849"),
	Secondary:               ui.Hex("#585E71"),
	OnSecondary:             ui.Hex("#FFFFFF"),
	SecondaryContainer:      ui.Hex("#DCE2F9"),
	OnSecondaryContainer:    ui.Hex("#151B2C"),
	Tertiary:                ui.Hex("#715573"),
	OnTertiary:              ui.Hex("#FFFFFF"),
	TertiaryContainer:       ui.Hex("#FBD7FC"),
	OnTertiaryContainer:     ui.Hex("#29132D"),
	Error:                   ui.Hex("#BA1A1A"),
	OnError:                 ui.Hex("#FFFFFF"),
	ErrorContainer:          ui.Hex("#FFDAD6"),
	OnErrorContainer:        ui.Hex("#410002"),
	Surface:                 ui.Hex("#FAF8FF"),
	OnSurface:               ui.Hex("#1A1B21"),
	OnSurfaceVariant:        ui.Hex("#45464F"),
	SurfaceContainerLowest:  ui.Hex("#FFFFFF"),
	SurfaceContainerLow:     ui.Hex("#F4F3FA"),
	SurfaceContainer:        ui.Hex("#EEEDF4"),
	SurfaceContainerHigh:    ui.Hex("#E8E7EF"),
	SurfaceContainerHighest: ui.Hex("#E3E2E9"),
	Outline:                 ui.Hex("#757680"),
	OutlineVariant:          ui.Hex("#C5C6D0"),
	Scrim:                   ui.RGBA(0, 0, 0, 0.45),
}

// baselineDark is the MD3 baseline dark counterpart of the light table.
var baselineDark = Palette{
	Dark:                    true,
	Primary:                 ui.Hex("#B4C5FF"),
	OnPrimary:               ui.Hex("#1A2E5F"),
	PrimaryContainer:        ui.Hex("#31456F"),
	OnPrimaryContainer:      ui.Hex("#DAE2FF"),
	Secondary:               ui.Hex("#C0C6DD"),
	OnSecondary:             ui.Hex("#2A3042"),
	SecondaryContainer:      ui.Hex("#414659"),
	OnSecondaryContainer:    ui.Hex("#DCE2F9"),
	Tertiary:                ui.Hex("#DEBCDF"),
	OnTertiary:              ui.Hex("#402843"),
	TertiaryContainer:       ui.Hex("#593F5B"),
	OnTertiaryContainer:     ui.Hex("#FBD7FC"),
	Error:                   ui.Hex("#FFB4AB"),
	OnError:                 ui.Hex("#690005"),
	ErrorContainer:          ui.Hex("#93000A"),
	OnErrorContainer:        ui.Hex("#FFDAD6"),
	Surface:                 ui.Hex("#121318"),
	OnSurface:               ui.Hex("#E3E1E9"),
	OnSurfaceVariant:        ui.Hex("#C5C6D0"),
	SurfaceContainerLowest:  ui.Hex("#0D0E13"),
	SurfaceContainerLow:     ui.Hex("#1A1B21"),
	SurfaceContainer:        ui.Hex("#1E1F25"),
	SurfaceContainerHigh:    ui.Hex("#292A2F"),
	SurfaceContainerHighest: ui.Hex("#34343A"),
	Outline:                 ui.Hex("#8F909A"),
	OutlineVariant:          ui.Hex("#45464F"),
	Scrim:                   ui.RGBA(0, 0, 0, 0.45),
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
	themePalettes.Store(t, p)
	return t
}

// paletteOf returns the palette behind the frame's current theme, falling
// back to the baseline of the same appearance for a theme built elsewhere.
func paletteOf(c *ui.Context) Palette {
	if c != nil {
		if p, ok := themePalettes.Load(c.Theme()); ok {
			return p.(Palette)
		}
	}
	return BaselinePalette(c != nil && c.Theme().Dark)
}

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
	p.OnSurface = readableOn(p.Surface, p.OnSurface)
	p.OnSurfaceVariant = readableOn(p.Surface, p.OnSurfaceVariant)
}

func readableOn(bg, fg ui.Color) ui.Color {
	if contrastRatio(bg, fg) >= 4.5 {
		return fg
	}
	black := ui.Hex("#000000")
	white := ui.Hex("#FFFFFF")
	if contrastRatio(bg, black) >= contrastRatio(bg, white) {
		return black
	}
	return white
}

func contrastRatio(a, b ui.Color) float64 {
	la, lb := relativeLuminance(a), relativeLuminance(b)
	if la < lb {
		la, lb = lb, la
	}
	return (la + 0.05) / (lb + 0.05)
}

func relativeLuminance(c ui.Color) float64 {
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
	color := ui.Hex(value)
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
	path string
	dark func() bool
	mode string // "system", "light", "dark"

	mu           sync.RWMutex
	current      ThemeState
	onChange     func()
	pollInterval time.Duration
}

// NewThemeManager loads the theme at path; a broken file falls back to the
// baseline so the window always opens.
func NewThemeManager(path string, dark func() bool, mode string) *ThemeManager {
	m := &ThemeManager{path: path, dark: dark, mode: mode, pollInterval: themePollInterval}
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

// SetDark follows the system appearance; it reloads the matching table.
func (m *ThemeManager) SetDark(dark bool) {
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
	if m.dark == nil {
		return false
	}
	return m.dark()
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
	dark := m.darkNow()
	p, err := LoadTheme(m.path, dark)
	if err != nil {
		if initial {
			p = BaselinePalette(dark)
		} else {
			return false
		}
	}
	uiTheme := registerTheme(p)
	bakeIcons(p.Dark)
	m.mu.Lock()
	changed := initial || m.current.Palette != p
	m.current = ThemeState{Palette: p, UI: uiTheme, Path: m.path}
	cb := m.onChange
	m.mu.Unlock()
	if changed && cb != nil {
		cb()
	}
	return changed
}

// Watch polls the theme file's mtime and size; fsnotify is not a stdlib
// dependency, so a two-second poll is the portable fallback.
var themePollInterval = 2 * time.Second

func (m *ThemeManager) Watch(ctx context.Context) {
	// A change between NewThemeManager and the first poll is still caught:
	// reload once before recording the baseline mtime.
	m.reload(false)
	var lastMod time.Time
	var lastSize int64
	var lastExists bool
	if info, err := os.Stat(m.path); err == nil {
		lastMod, lastSize, lastExists = info.ModTime(), info.Size(), true
	}
	interval := m.pollInterval
	if interval <= 0 {
		interval = themePollInterval
	}
	ticker := time.NewTicker(interval)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			info, err := os.Stat(m.path)
			exists := err == nil
			mod, size := time.Time{}, int64(0)
			if exists {
				mod, size = info.ModTime(), info.Size()
			}
			if exists == lastExists && mod.Equal(lastMod) && size == lastSize {
				continue
			}
			lastExists, lastMod, lastSize = exists, mod, size
			m.reload(false)
		}
	}
}
