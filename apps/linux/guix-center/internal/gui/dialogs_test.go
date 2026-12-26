// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/locales"
)

// TestRenameConfirmInlineInSnippet 改名确认内联在代码片段对话框中展开，
// 不再叠加第二层模态弹窗，确认后关闭内联条且父对话框保持稳定。
func TestRenameConfirmInlineInSnippet(t *testing.T) {
	sh := New(fakeSource{})
	sh.config.snippetOpen.Set(true)
	sh.config.snippetTitle = "PAM 与账户服务"
	sh.config.snippetText = "(define-public %system-user-services\n  (list))\n"
	sh.config.renameOpen.Set(true)
	sh.config.renameOld = "%system-user-services"
	sh.config.renameNew.Set("%system-security-services")
	tt := ui.NewTester(sh.View, 1208, 900)
	tt.Frame()

	if !tt.HasText(locales.RenameTitle("%system-user-services", "%system-security-services")) {
		t.Fatalf("内联改名确认条未出现: %v", tt.Texts())
	}
	if err := tt.Click(locales.RenameConfirm()); err != nil {
		t.Fatalf("点击内联改名确认按钮失败: %v", err)
	}
	tt.Frame()
	if sh.config.renameOpen.Get() {
		t.Error("确认后内联改名确认条仍打开")
	}
	if !tt.HasText("PAM 与账户服务") {
		t.Error("确认后父片段对话框消失了")
	}
}
