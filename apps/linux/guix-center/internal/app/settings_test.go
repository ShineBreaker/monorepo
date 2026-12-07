// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"sync"
	"testing"
)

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
