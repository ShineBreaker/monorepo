// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"testing"
)

// 默认设置带三组部署旗标；本机专属的 --no-kexec 不在任何默认值里。
func TestDefaultSettingsFlags(t *testing.T) {
	d := defaultSettings()
	cases := []struct{ step, got, want string }{
		{"system", d.SystemFlags, DefaultSystemFlags},
		{"build", d.BuildFlags, DefaultBuildFlags},
		{"home", d.HomeFlags, DefaultHomeFlags},
	}
	for _, tc := range cases {
		if tc.got != tc.want {
			t.Errorf("%s 默认旗标 = %q, want %q", tc.step, tc.got, tc.want)
		}
		if slices.Contains(strings.Fields(tc.got), "--no-kexec") {
			t.Errorf("%s 默认旗标含 --no-kexec: %q", tc.step, tc.got)
		}
	}
}

// writeSettings 把一份设置文件放进测试专用的 XDG_CONFIG_HOME。
func writeSettings(t *testing.T, body string) {
	t.Helper()
	dir := filepath.Join(os.Getenv("XDG_CONFIG_HOME"), "guix-center")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "settings.json"), []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
}

// 设置文件里旗标缺键或写成空字符串时回落默认，非空值原样保留。
func TestLoadSettingsFlagFallback(t *testing.T) {
	cases := []struct {
		name string
		body string
		want [3]string
	}{
		{"missing keys", `{}`, [3]string{DefaultSystemFlags, DefaultBuildFlags, DefaultHomeFlags}},
		{"empty strings", `{"SystemFlags":"","BuildFlags":"","HomeFlags":""}`, [3]string{DefaultSystemFlags, DefaultBuildFlags, DefaultHomeFlags}},
		{"spaces", `{"SystemFlags":"   ","BuildFlags":" \t ","HomeFlags":"  "}`, [3]string{DefaultSystemFlags, DefaultBuildFlags, DefaultHomeFlags}},
		{"tab", `{"SystemFlags":"\t","BuildFlags":"\t\t","HomeFlags":"\t"}`, [3]string{DefaultSystemFlags, DefaultBuildFlags, DefaultHomeFlags}},
		{"explicit values", `{"SystemFlags":"--no-kexec","BuildFlags":"--no-build","HomeFlags":"--no-substitutes"}`, [3]string{"--no-kexec", "--no-build", "--no-substitutes"}},
		{"partial", `{"BuildFlags":"--no-build"}`, [3]string{DefaultSystemFlags, "--no-build", DefaultHomeFlags}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_CONFIG_HOME", t.TempDir())
			writeSettings(t, tc.body)
			s := New().Settings()
			got := [3]string{s.SystemFlags, s.BuildFlags, s.HomeFlags}
			if got != tc.want {
				t.Errorf("flags = %q, want %q", got, tc.want)
			}
		})
	}
}

// 构造计划时空字符串回落默认，非空值保留。
func TestPlanFlagFallback(t *testing.T) {
	cases := []struct {
		name string
		in   Settings
		want [3][]string
	}{
		{
			"empty",
			Settings{},
			[3][]string{strings.Fields(DefaultSystemFlags), strings.Fields(DefaultBuildFlags), strings.Fields(DefaultHomeFlags)},
		},
		{
			"whitespace",
			Settings{SystemFlags: "   ", BuildFlags: "\t", HomeFlags: " \t "},
			[3][]string{strings.Fields(DefaultSystemFlags), strings.Fields(DefaultBuildFlags), strings.Fields(DefaultHomeFlags)},
		},
		{
			"explicit",
			Settings{SystemFlags: "--no-kexec --fallback", BuildFlags: "--no-build", HomeFlags: "  --allow-downgrades  "},
			[3][]string{{"--no-kexec", "--fallback"}, {"--no-build"}, {"--allow-downgrades"}},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("XDG_CONFIG_HOME", t.TempDir())
			a := New()
			a.mu.Lock()
			a.settings = tc.in
			a.mu.Unlock()
			plan := a.Plan()
			got := [3][]string{plan.SystemFlags, plan.BuildFlags, plan.HomeFlags}
			for i := range got {
				if !slices.Equal(got[i], tc.want[i]) {
					t.Errorf("step %d flags = %q, want %q", i, got[i], tc.want[i])
				}
			}
		})
	}
}

func TestSettingsPersistIndependentEdits(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	a := New()
	edits := []func(Settings) Settings{
		func(s Settings) Settings { s.KeepGenerations = 0; return s },
		func(s Settings) Settings { s.Appearance = "dark"; s.AutoFormat = true; return s },
		func(s Settings) Settings { s.PostActions = [][]string{{"post"}}; return s },
	}
	var group sync.WaitGroup
	for _, edit := range edits {
		group.Go(func() {
			if err := a.UpdateSettings(edit); err != nil {
				t.Error(err)
			}
		})
	}
	group.Wait()
	for _, reader := range []*App{a, New()} {
		s := reader.Settings()
		if s.KeepGenerations != 0 || s.Appearance != "dark" || !s.AutoFormat || len(s.PostActions) != 1 {
			t.Fatalf("settings: %+v", s)
		}
		s.PostActions[0][0] = "changed"
		if reader.Settings().PostActions[0][0] != "post" {
			t.Fatal("shared settings slice")
		}
	}
}
