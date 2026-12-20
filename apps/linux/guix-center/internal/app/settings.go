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
// The edit runs under the App lock and only operates on its settings argument.
func (a *App) UpdateSettings(edit func(Settings) Settings) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	s := edit(a.settings.clone())
	path := settingsPath()
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	data, err := json.MarshalIndent(s, "", "  ")
	if err != nil {
		return err
	}
	if err := atomicfile.WriteFile(path, data, 0o600); err != nil {
		return err
	}
	a.settings = s.clone()
	if a.priv != nil {
		a.priv.Mode = priv.Mode(s.Elevation)
		if a.priv.Mode == "" {
			a.priv.Mode = priv.Auto
		}
	}
	return nil
}
