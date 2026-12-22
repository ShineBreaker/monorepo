// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// settingsPath is where the user's preferences live.
func settingsPath() string {
	base, err := os.UserConfigDir()
	if err != nil {
		base = "."
	}
	return filepath.Join(base, "guix-center", "settings.json")
}

func defaultSettings() Settings {
	return Settings{
		Elevation:       string(priv.Auto),
		KeepGenerations: 20,
		SystemFlags:     DefaultSystemFlags,
		BuildFlags:      DefaultBuildFlags,
		HomeFlags:       DefaultHomeFlags,
		Language:        "zh-CN",
		NetworkRetries:  5,
	}
}

// withDefaults turns an empty or whitespace-only flag group into its
// default. The settings file may carry "" or blanks for a group, and an
// App built before any settings loaded has them all empty; callers get the
// effective values either way, and a non-empty value stays as written
// (leading and trailing whitespace included).
func (s Settings) withDefaults() Settings {
	if s.Elevation == "" {
		s.Elevation = string(priv.Auto)
	}
	if strings.TrimSpace(s.SystemFlags) == "" {
		s.SystemFlags = DefaultSystemFlags
	}
	if strings.TrimSpace(s.BuildFlags) == "" {
		s.BuildFlags = DefaultBuildFlags
	}
	if strings.TrimSpace(s.HomeFlags) == "" {
		s.HomeFlags = DefaultHomeFlags
	}
	return s
}

func (a *App) loadSettings() {
	data, err := os.ReadFile(settingsPath())
	if err != nil {
		return
	}
	s := defaultSettings()
	if err := json.Unmarshal(data, &s); err == nil {
		a.settings = s.withDefaults()
	}
}

func (s Settings) clone() Settings {
	s.PostActions = slices.Clone(s.PostActions)
	for i, argv := range s.PostActions {
		s.PostActions[i] = slices.Clone(argv)
	}
	return s
}

// Settings returns a detached copy of the active preferences.
func (a *App) Settings() Settings {
	a.mu.Lock()
	defer a.mu.Unlock()
	return a.settings.clone()
}

// UpdateSettings persists the edited preferences and publishes them together.
// Disk I/O runs outside App.mu under settingsWriteMu so UI reads and background
// refreshes are never blocked by fsync.
func (a *App) UpdateSettings(edit func(Settings) Settings) error {
	s, seq, err := a.applySettingsMemory(edit)
	if err != nil {
		return err
	}
	return a.persistSettings(s, seq)
}

// UpdateSettingsAsync updates in-memory settings and emits SettingsUpdated
// immediately, persisting settings.json off-thread while coalescing superseded
// writes. WaitIdle waits for persistence to finish.
func (a *App) UpdateSettingsAsync(edit func(Settings) Settings, onErr func(error)) {
	s, seq, err := a.applySettingsMemory(edit)
	if err != nil {
		if onErr != nil {
			onErr(err)
		}
		return
	}
	a.wg.Go(func() {
		if err := a.persistSettings(s, seq); err != nil && onErr != nil {
			onErr(err)
		}
	})
}

func (a *App) applySettingsMemory(edit func(Settings) Settings) (Settings, uint64, error) {
	a.mu.Lock()
	s := edit(a.settings.clone())
	a.settingsSeq++
	seq := a.settingsSeq
	a.settings = s.clone()
	if a.priv != nil {
		a.priv.Mode = priv.Mode(s.Elevation)
		if a.priv.Mode == "" {
			a.priv.Mode = priv.Auto
		}
	}
	a.mu.Unlock()
	a.emit(Event{Kind: SettingsUpdated})
	return s, seq, nil
}

func (a *App) persistSettings(s Settings, seq uint64) error {
	a.settingsWriteMu.Lock()
	defer a.settingsWriteMu.Unlock()
	a.mu.Lock()
	stale := seq < a.settingsSeq
	a.mu.Unlock()
	if stale {
		return nil
	}
	path := settingsPath()
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	data, err := json.MarshalIndent(s, "", "  ")
	if err != nil {
		return err
	}
	return atomicfile.WriteFile(path, data, 0o600)
}
