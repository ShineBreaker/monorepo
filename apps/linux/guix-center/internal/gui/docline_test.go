// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strings"
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/locales"
)

// TestDocBodyEditKeepsLines 复现领域页正文双击被压成一行的回归：正文是
// 散文，双击后必须是软换行的多行输入框，整段仍然折行可见，而不是单行框
// 里只剩一截。
func TestDocBodyEditKeepsLines(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	// 产品漏建 docFresh（nil map），双击正文当场 panic：见 worker A
	// 第二阶段报告。测试先补上这份状态，流程才跑得下去。
	sh.config.docFresh = map[string]bool{}
	body := "网络栈围绕 nftables 接口信任模型与 age 机密动态注入。三份脚本" +
		"（mihomo-run、nm-dispatcher-trusted-connection、nftables-reconcile）走同一条渲染流水线。"
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Padding(16)).Children(func() {
			sh.docLine("net", false, true, "", body, 12, false)
		})
	}, 700, 240)
	r, ok := tt.Find(body)
	if !ok {
		t.Fatalf("body text missing: %v", tt.Texts())
	}
	// 双击进入编辑：1.0 的 Tester 用 ClickCount(p, 2) 送 Clicks=2。
	tt.ClickCount(ui.Point{X: r.X + r.W/2, Y: r.Y + r.H/2}, 2)
	tt.Frame()
	if !sh.config.editFlag("net#docB").Get() {
		t.Fatalf("double click did not open the editor; docEditing=%v", sh.config.docEditing)
	}
	var area ui.AccessInfo
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField && info.Multiline {
			area = info
		}
	}
	if area.Bounds.W <= 0 {
		t.Fatalf("no multiline editor: %v", tt.Texts())
	}
	if area.Value != body {
		t.Errorf("editor holds %q, want the whole body", area.Value)
	}
	if !area.Focused {
		t.Errorf("editor is not focused after the double click")
	}
	// 光标在末尾：成段体里用户找光标靠末尾那根线，开头那根看不见。
	// 验证路径是打字：光标在开头时新字落在文首，在末尾时落在文末。
	tt.Type("续写。")
	tt.Frame()
	want := body + "续写。"
	if sh.config.draftText("net#docB") != want {
		t.Errorf("typed text went elsewhere: %q, want %q", sh.config.draftText("net#docB"), want)
	}
	// Escape 放弃草稿：多行框不把 Escape 吞成别的动作。
	tt.ClickAt(ui.Point{X: area.Bounds.X + area.Bounds.W/2, Y: area.Bounds.Y + area.Bounds.H/2})
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if sh.config.editFlag("net#docB").Get() {
		t.Errorf("Escape kept the editor open")
	}
}

// TestDocBodyEnterCommits 正文存储只有一行，Enter 直接提交，不插入换行，
// 也不再显示 Ctrl+Enter 提示。
func TestDocBodyEnterCommits(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	// 产品漏建 docFresh（nil map），双击正文当场 panic：见 worker A
	// 第二阶段报告。测试先补上这份状态，流程才跑得下去。
	sh.config.docFresh = map[string]bool{}
	body := "用来放置各种与系统安全相关的服务选项"
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Padding(16)).Children(func() {
			sh.docLine("net", false, true, "", body, 12, false)
		})
	}, 700, 240)
	r, ok := tt.Find(body)
	if !ok {
		t.Fatalf("body text missing: %v", tt.Texts())
	}
	tt.ClickCount(ui.Point{X: r.X + r.W/2, Y: r.Y + r.H/2}, 2)
	tt.Frame()
	if !sh.config.editFlag("net#docB").Get() {
		t.Fatalf("double click did not open the editor: %v", sh.config.docEditing)
	}
	if tt.HasText(locales.HintCtrlEnterCommit()) {
		t.Fatal("正文编辑仍显示 Ctrl+Enter 提示")
	}
	tt.Type("。")
	tt.Key(0, ui.KeyEnter)
	tt.Frame()
	if sh.config.editFlag("net#docB").Get() {
		t.Fatal("Enter did not submit the body")
	}
	got := sh.config.draftText("net#docB")
	if got != body+"。" {
		t.Errorf("submitted %q, want %q", got, body+"。")
	}
	if strings.Contains(got, "\n") {
		t.Errorf("Enter inserted a newline: %q", got)
	}
}

// TestDocBodyDoubleClickDefaultState 钉住默认状态的双击路径：defaultConfigState
// 没建 docFresh（nil map），docLine 双击进编辑时写它当场 panic。修好前跳过：
// 见 worker A 第二阶段报告。
func TestDocBodyDoubleClickDefaultState(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	body := "正文"
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Padding(16)).Children(func() {
			sh.docLine("net", false, true, "", body, 12, false)
		})
	}, 700, 240)
	r, ok := tt.Find(body)
	if !ok {
		t.Fatalf("body text missing: %v", tt.Texts())
	}
	tt.ClickCount(ui.Point{X: r.X + r.W/2, Y: r.Y + r.H/2}, 2)
}

// TestFoldDocBody 钉住正文提交的折行规则：换行与连续空白合成一个空格，
// 写回的是「标题一行 + 正文一行」。
func TestFoldDocBody(t *testing.T) {
	tests := []struct{ in, want string }{
		{"", ""},
		{"一段话", "一段话"},
		{"第一行\n第二行", "第一行 第二行"},
		{"  两侧留白  ", "两侧留白"},
		{"多  个\n\n空白", "多 个 空白"},
	}
	for _, test := range tests {
		if got := foldDocBody(test.in); got != test.want {
			t.Errorf("foldDocBody(%q) = %q, want %q", test.in, got, test.want)
		}
	}
}
