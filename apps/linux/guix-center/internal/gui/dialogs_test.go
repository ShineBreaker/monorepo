// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/locales"
)

// TestRenameDialogStacksOverSnippet 改名确认是从片段对话框里开出的下一层：
// 它必须画在片段之上，否则确认按钮被片段面板挡住，用户只能取消。
func TestRenameDialogStacksOverSnippet(t *testing.T) {
	sh := New(fakeSource{})
	sh.config.snippetOpen.Set(true)
	sh.config.snippetTitle = "PAM 与账户服务"
	sh.config.snippetText = "(define %system-user-services\n  (list))\n"
	sh.config.renameOpen.Set(true)
	sh.config.renameOld = "%system-user-services"
	sh.config.renameNew.Set("%system-security-services")
	tt := ui.NewTester(sh.View, 1208, 900)

	if err := tt.Click(locales.RenameConfirm()); err != nil {
		t.Fatalf("改名确认按钮被片段对话框盖住: %v", err)
	}
	tt.Frame()
	if sh.config.renameOpen.Get() {
		t.Error("确认后改名对话框仍打开")
	}
	// fakeSource 不实现 Actions，确认后不会执行仓库写入；这里钉住的是
	// 层级：点击必须命中确认按钮，父片段对话框仍留在下面。
	if !tt.HasText("PAM 与账户服务") {
		t.Error("确认后父片段对话框消失了")
	}
}
