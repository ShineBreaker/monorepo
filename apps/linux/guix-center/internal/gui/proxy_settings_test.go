// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
)

func TestSettingsProxyInputWritesBack(t *testing.T) {
	src := newSettingsFake()
	sh := New(src)
	sh.gitInitDismissed.Set(true)
	sh.Navigate("/settings")
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()
	if err := tt.Click("高级部署选项"); err != nil {
		t.Fatalf("expand advanced deploy options: %v", err)
	}
	tt.Frame()

	var field ui.AccessInfo
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField && info.Placeholder == "http://127.0.0.1:7890" {
			field = info
			break
		}
	}
	if field.Bounds.W == 0 {
		t.Fatalf("proxy input not found; texts=%v", tt.Texts())
	}
	tt.ClickAt(field.Bounds.Center())
	tt.Frame()
	tt.Type("127.0.0.1:7890")
	tt.Frame()
	if got := src.settings.Proxy; got != "127.0.0.1:7890" {
		t.Fatalf("Proxy = %q, want 127.0.0.1:7890", got)
	}
}
