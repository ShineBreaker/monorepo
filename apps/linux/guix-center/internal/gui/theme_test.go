// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"context"
	"os"
	"path/filepath"
	"sync"
	"testing"
	"time"

	s "github.com/egoist/mygo/style"
)

func TestBaselinePaletteAndMapping(t *testing.T) {
	light := BaselinePalette(false)
	if light.Primary != s.Hex("#495D92") || light.Surface != s.Hex("#FAF8FF") {
		t.Fatalf("light baseline = %+v", light)
	}
	dark := BaselinePalette(true)
	if !dark.Dark || dark.Surface != s.Hex("#121318") {
		t.Fatalf("dark baseline = %+v", dark)
	}
	th := light.UITheme()
	if th.Background != light.Surface || th.Surface != light.SurfaceContainer {
		t.Errorf("ui theme surface mapping = %+v", th)
	}
	if th.Border != light.Outline || th.Text != light.OnSurface || th.TextMuted != light.OnSurfaceVariant {
		t.Errorf("ui theme text/border mapping = %+v", th)
	}
	if th.Accent != light.Primary || th.AccentText != light.OnPrimary {
		t.Errorf("ui theme accent mapping = %+v", th)
	}
}

func TestLoadThemePartialFallsBack(t *testing.T) {
	path := filepath.Join(t.TempDir(), "theme.json")
	if err := os.WriteFile(path, []byte(`{"light":{"primary":"#112233","surface":"#AABBCC"}}`), 0o644); err != nil {
		t.Fatal(err)
	}
	p, err := LoadTheme(path, false)
	if err != nil {
		t.Fatal(err)
	}
	if p.Primary != s.Hex("#112233") || p.Surface != s.Hex("#AABBCC") {
		t.Errorf("overrides not applied: %+v", p)
	}
	if p.Secondary != BaselinePalette(false).Secondary {
		t.Errorf("missing role not filled from baseline: %+v", p)
	}
	if p.Dark {
		t.Error("light load marked dark")
	}
}

func TestLoadThemeBadColor(t *testing.T) {
	path := filepath.Join(t.TempDir(), "theme.json")
	if err := os.WriteFile(path, []byte(`{"light":{"primary":"not-a-color"}}`), 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := LoadTheme(path, false); err == nil {
		t.Fatal("bad color accepted")
	}
}

func TestThemeManagerKeepsLastGood(t *testing.T) {
	path := filepath.Join(t.TempDir(), "theme.json")
	writeTheme(t, path, `{"light":{"primary":"#112233"}}`)
	m := NewThemeManager(path, func() bool { return false }, "system")
	if got := m.Current().Palette.Primary; got != s.Hex("#112233") {
		t.Fatalf("initial primary = %v", got)
	}
	writeTheme(t, path, `{broken`)
	if m.Reload() {
		t.Fatal("bad reload reported a change")
	}
	if got := m.Current().Palette.Primary; got != s.Hex("#112233") {
		t.Fatalf("bad reload replaced the good palette: %v", got)
	}
	writeTheme(t, path, `{"light":{"primary":"#445566"}}`)
	if !m.Reload() {
		t.Fatal("good reload reported no change")
	}
	if got := m.Current().Palette.Primary; got != s.Hex("#445566") {
		t.Fatalf("reload primary = %v", got)
	}
}

func TestThemeManagerWatch(t *testing.T) {
	path := filepath.Join(t.TempDir(), "theme.json")
	m := NewThemeManager(path, func() bool { return false }, "system")
	m.pollInterval = 10 * time.Millisecond
	changed := make(chan struct{}, 1)
	m.OnChange(func() { changed <- struct{}{} })
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	go m.Watch(ctx)
	writeTheme(t, path, `{"light":{"primary":"#778899"}}`)
	select {
	case <-changed:
		if got := m.Current().Palette.Primary; got != s.Hex("#778899") {
			t.Fatalf("watch primary = %v", got)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("theme watcher did not report the change")
	}
}

func writeTheme(t *testing.T, path, body string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(body), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestThemeManagerFollowsDark(t *testing.T) {
	path := filepath.Join(t.TempDir(), "theme.json")
	dark := false
	m := NewThemeManager(path, func() bool { return dark }, "system")
	if m.Current().Palette.Dark {
		t.Fatal("light source loaded a dark palette")
	}
	dark = true
	m.SetDark(true)
	if !m.Current().Palette.Dark || m.Current().UI.Dark == false {
		t.Fatal("dark source did not reload the dark table")
	}
	if m.Current().Palette.Surface != BaselinePalette(true).Surface {
		t.Errorf("dark surface = %v", m.Current().Palette.Surface)
	}
}

func TestLoadThemeReadableContainerPairs(t *testing.T) {
	path := filepath.Join(t.TempDir(), "theme.json")
	if err := os.WriteFile(path, []byte(`{"light":{"tertiary_container":"#101010","error_container":"#F0F0F0"}}`), 0o644); err != nil {
		t.Fatal(err)
	}
	p, err := LoadTheme(path, false)
	if err != nil {
		t.Fatal(err)
	}
	for name, pair := range map[string][2]s.Color{
		"tertiary": {p.TertiaryContainer, p.OnTertiaryContainer},
		"error":    {p.ErrorContainer, p.OnErrorContainer},
	} {
		if got := contrastRatio(pair[0], pair[1]); got < 4.5 {
			t.Errorf("%s contrast = %.2f, want >= 4.5", name, got)
		}
	}
}

func TestPaletteWCAGContrast(t *testing.T) {
	for _, dark := range []bool{false, true} {
		p := BaselinePalette(dark)
		mode := "light"
		if dark {
			mode = "dark"
		}
		textPairs := map[string][2]s.Color{
			"primary":            {p.Primary, p.OnPrimary},
			"primaryContainer":   {p.PrimaryContainer, p.OnPrimaryContainer},
			"secondary":          {p.Secondary, p.OnSecondary},
			"secondaryContainer": {p.SecondaryContainer, p.OnSecondaryContainer},
			"success":            {p.Success, p.OnSuccess},
			"successContainer":   {p.SuccessContainer, p.OnSuccessContainer},
			"warning":            {p.Warning, p.OnWarning},
			"warningContainer":   {p.WarningContainer, p.OnWarningContainer},
			"error":              {p.Error, p.OnError},
			"errorContainer":     {p.ErrorContainer, p.OnErrorContainer},
			"surface":            {p.Surface, p.OnSurface},
			"surfaceVariant":     {p.Surface, p.OnSurfaceVariant},
		}
		for name, pair := range textPairs {
			if got := contrastRatio(pair[0], pair[1]); got < 4.5 {
				t.Errorf("%s %s contrast = %.2f, want >= 4.5", mode, name, got)
			}
		}
		if got := contrastRatio(p.Surface, p.Outline); got < 3.0 {
			t.Errorf("%s outline contrast = %.2f, want >= 3.0", mode, got)
		}
	}
}

func TestThemeManagerConcurrentNoDeadlock(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "theme.json")
	if err := os.WriteFile(path, []byte(`{"light":{"primary":"#335588"}}`), 0o644); err != nil {
		t.Fatal(err)
	}
	m := NewThemeManager(path, func() bool { return false }, "system")
	ctx, cancel := context.WithTimeout(t.Context(), 500*time.Millisecond)
	defer cancel()
	var wg sync.WaitGroup
	wg.Add(3)
	go func() {
		defer wg.Done()
		m.Watch(ctx)
	}()
	go func() {
		defer wg.Done()
		for i := 0; i < 100; i++ {
			m.SetDark(i%2 == 0)
			_ = m.Current()
		}
	}()
	go func() {
		defer wg.Done()
		for i := 0; i < 50; i++ {
			m.SetMode("light")
			m.SetMode("dark")
			m.SetMode("system")
		}
	}()
	done := make(chan struct{})
	go func() {
		wg.Wait()
		close(done)
	}()
	select {
	case <-done:
	case <-time.After(2 * time.Second):
		t.Fatal("ThemeManager deadlocked under concurrent Watch/SetDark/SetMode")
	}
}
