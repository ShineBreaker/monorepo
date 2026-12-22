// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/locales"
)

func dialogPanelBounds(t *testing.T, tt *ui.Tester) ui.Rect {
	t.Helper()
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleDialog && info.Bounds.W > 0 && info.Bounds.H > 0 {
			return info.Bounds
		}
	}
	t.Fatalf("RoleDialog not found; access=%d texts=%v", len(tt.AccessAll()), tt.Texts())
	return ui.Rect{}
}

func findDialogButton(t *testing.T, tt *ui.Tester, label string) ui.Rect {
	t.Helper()
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleButton && info.Name == label && info.Bounds.W > 0 && info.Bounds.H > 0 {
			return info.Bounds
		}
	}
	t.Fatalf("RoleButton %q not found; texts=%v", label, tt.Texts())
	return ui.Rect{}
}

func assertInsideRect(t *testing.T, name string, r, box ui.Rect) {
	t.Helper()
	const eps = 1.5
	if r.X < box.X-eps || r.Y < box.Y-eps || r.X+r.W > box.X+box.W+eps || r.Y+r.H > box.Y+box.H+eps {
		t.Fatalf("%s rect %+v overflows container %+v", name, r, box)
	}
}

func assertRectInViewport(t *testing.T, name string, r ui.Rect, viewW, viewH float32) {
	t.Helper()
	margin := float32(pagePadding) - 1
	if r.X < margin || r.Y < margin || r.X+r.W > viewW-margin || r.Y+r.H > viewH-margin {
		t.Fatalf("%s rect %+v violates viewport %.0fx%.0f margins %.0f", name, r, viewW, viewH, margin)
	}
}

func TestDefinePeekDialogLayoutAndFluidExpansion(t *testing.T) {
	const wideSnippet = `;; 守护进程配置
;; 基于默认配置注入频道、并发与代理等机密相关选项。
(define (%system-guix-configuration config)
  (guix-configuration (inherit config)
    (channels guix-channels)
    (guix (guix-for-channels guix-channels))
    (extra-options (list (string-append "--cores="
                                        (number->string (machine-ref 'guix-cores)))
                         (string-append "--max-jobs="
                                        (number->string (machine-ref 'guix-max-jobs)))
                         "--gc-keep-outputs=no"))
    ;; 首次装机时代理未就绪则置 #f，否则 substitute 全部失败
    (http-proxy (machine-ref 'guix-http-proxy))
    (discover? #f)
    (tmpdir "/var/tmp")))`

	newPeekShell := func(name, snippet string) *Shell {
		sh := New(fakeSource{})
		sh.peek.symbol = config.SymbolInfo{
			Name:    name,
			Kind:    config.SymbolProcedure,
			File:    "lib/system/substitutes.scm",
			Line:    37,
			EndLine: 49,
			Snippet: snippet,
		}
		sh.peek.refs = []config.SymbolRef{
			{File: "lib/system/desktop.scm", Line: 39, Context: "%system-desktop-modifications"},
		}
		sh.peek.ed = nil
		sh.peek.err.Set("")
		sh.peek.open.Set(true)
		return sh
	}

	var widths = map[string]float32{}
	for _, vp := range []struct {
		name string
		w, h float32
	}{
		{"900x640", 900, 640},
		{"1280x860", 1280, 860},
		{"1600x960", 1600, 960},
	} {
		sh := newPeekShell("%system-guix-configuration", wideSnippet)
		tt := ui.NewTester(sh.definePeekDialog, vp.w, vp.h)
		tt.Frame()
		panel := dialogPanelBounds(t, tt)
		assertRectInViewport(t, vp.name+" panel", panel, vp.w, vp.h)
		widths[vp.name] = panel.W

		titleRect, ok := tt.Find("%system-guix-configuration")
		if !ok {
			t.Fatalf("%s: title missing; texts=%v", vp.name, tt.Texts())
		}
		if titleRect.H >= 32 {
			t.Fatalf("%s: title wrapped to multiple lines: %+v", vp.name, titleRect)
		}
		assertInsideRect(t, vp.name+" title", titleRect, panel)

		for _, btnLabel := range []string{"在文件页定位", locales.ActionCancel(), "就地保存"} {
			r := findDialogButton(t, tt, btnLabel)
			assertInsideRect(t, vp.name+" button "+btnLabel, r, panel)
			if r.Y <= titleRect.Y+200 {
				t.Fatalf("%s: button %q expected in bottom footer, got Y=%.1f (title Y=%.1f)", vp.name, btnLabel, r.Y, titleRect.Y)
			}
		}
	}

	if widths["1280x860"] <= 1000 {
		t.Fatalf("1280x860 wide peek dialog did not expand past 1000px: got %.1f", widths["1280x860"])
	}
	if widths["900x640"] > 853 {
		t.Fatalf("900x640 peek dialog did not shrink inside 900-48: got %.1f", widths["900x640"])
	}

	// Short 1-line symbol stays sleek and strictly narrower than wide snippet.
	shortSh := newPeekShell("%demo-timeout", "(define %demo-timeout 30)")
	shortTT := ui.NewTester(shortSh.definePeekDialog, 1280, 860)
	shortTT.Frame()
	shortPanel := dialogPanelBounds(t, shortTT)
	if shortPanel.W >= widths["1280x860"] {
		t.Fatalf("short peek dialog (%.1f) should be narrower than wide peek dialog (%.1f)", shortPanel.W, widths["1280x860"])
	}
	if shortPanel.W > 760 {
		t.Fatalf("short peek dialog too wide: got %.1f", shortPanel.W)
	}

	// Extra-wide 125-column snippet expands further on 1600x960 than 1280x860.
	extraWide := "(define %very-long-config (list \"" + strings.Repeat("a", 95) + "\"))\n"
	ew1280 := newPeekShell("%very-long-config", extraWide)
	tt1280 := ui.NewTester(ew1280.definePeekDialog, 1280, 860)
	tt1280.Frame()
	p1280 := dialogPanelBounds(t, tt1280)

	ew1600 := newPeekShell("%very-long-config", extraWide)
	tt1600 := ui.NewTester(ew1600.definePeekDialog, 1600, 960)
	tt1600.Frame()
	p1600 := dialogPanelBounds(t, tt1600)

	if p1280.W > 1233 {
		t.Fatalf("extra-wide 1280x860 panel exceeded viewport margin: %.1f", p1280.W)
	}
	if p1600.W <= 1250 || p1600.W <= p1280.W {
		t.Fatalf("extra-wide dialog did not expand on 1600x960: p1280=%.1f p1600=%.1f", p1280.W, p1600.W)
	}
}

func TestPlainFileDialogLayoutAndFluidExpansion(t *testing.T) {
	wideText := "key = \"" + strings.Repeat("long-configuration-value-", 4) + "\"\nport = 8080\n"
	newPlainShell := func(text string) *Shell {
		sh := New(fakeSource{})
		sh.peek.plainRef = config.AssetRef{
			Name:       "very-long-application-settings-override.conf",
			SourceFile: "lib/system/services/desktop-extra.scm",
			Line:       42,
			InlineText: text,
		}
		sh.peek.plainEd = nil
		sh.peek.plainErr.Set("")
		sh.peek.plainOpen.Set(true)
		return sh
	}

	var widths = map[string]float32{}
	for _, vp := range []struct {
		name string
		w, h float32
	}{
		{"900x640", 900, 640},
		{"1280x860", 1280, 860},
	} {
		sh := newPlainShell(wideText)
		tt := ui.NewTester(sh.plainFileDialog, vp.w, vp.h)
		tt.Frame()
		panel := dialogPanelBounds(t, tt)
		assertRectInViewport(t, vp.name+" plain panel", panel, vp.w, vp.h)
		widths[vp.name] = panel.W

		titleRect, ok := tt.Find("内嵌文件：very-long-application-settings-override.conf")
		if !ok {
			t.Fatalf("%s: plain title missing; texts=%v", vp.name, tt.Texts())
		}
		if titleRect.H >= 32 {
			t.Fatalf("%s: plain title wrapped: %+v", vp.name, titleRect)
		}
		assertInsideRect(t, vp.name+" plain title", titleRect, panel)

		for _, label := range []string{"在文件页定位", locales.ActionCancel(), "保存正文"} {
			r := findDialogButton(t, tt, label)
			assertInsideRect(t, vp.name+" plain button "+label, r, panel)
			if r.Y <= titleRect.Y+200 {
				t.Fatalf("%s: plain button %q expected in footer, got Y=%.1f", vp.name, label, r.Y)
			}
		}
	}
	if widths["1280x860"] <= widths["900x640"] {
		t.Fatalf("plainFileDialog did not expand: 900=%.1f 1280=%.1f", widths["900x640"], widths["1280x860"])
	}
	shortSh := newPlainShell("port = 80\n")
	shortTT := ui.NewTester(shortSh.plainFileDialog, 1280, 860)
	shortTT.Frame()
	if got := dialogPanelBounds(t, shortTT).W; got >= widths["1280x860"] {
		t.Fatalf("short plainFileDialog (%.1f) should be narrower than wide (%.1f)", got, widths["1280x860"])
	}
}

func TestSnippetDialogLayoutAndFluidExpansion(t *testing.T) {
	wideSnippet := "(define-public %very-wide-service-configuration-collection\n" +
		"  (list (service example-service-type (example-configuration (extra-flags \"" + strings.Repeat("flag-", 14) + "\")))))\n"
	longTitle := "非常长的集合标题：%very-wide-service-configuration-collection"

	var widths = map[string]float32{}
	for _, vp := range []struct {
		name string
		w, h float32
	}{
		{"760x620", 760, 620},
		{"1280x860", 1280, 860},
	} {
		sh := New(fakeSource{})
		sh.config.snippetTitle = longTitle
		sh.config.snippetText = wideSnippet
		sh.config.snippetEd = nil
		sh.config.snippetErr.Set("")
		sh.config.snippetOpen.Set(true)
		tt := ui.NewTester(sh.snippetDialog, vp.w, vp.h)
		tt.Frame()
		panel := dialogPanelBounds(t, tt)
		assertRectInViewport(t, vp.name+" snippet panel", panel, vp.w, vp.h)
		widths[vp.name] = panel.W

		titleRect, ok := tt.Find(longTitle)
		if !ok {
			t.Fatalf("%s: snippet title missing; texts=%v", vp.name, tt.Texts())
		}
		if titleRect.H >= 32 {
			t.Fatalf("%s: snippet title wrapped: %+v", vp.name, titleRect)
		}
		assertInsideRect(t, vp.name+" snippet title", titleRect, panel)

		for _, label := range []string{locales.ActionFormat(), locales.ActionCancel(), locales.ActionSnippetApply()} {
			r := findDialogButton(t, tt, label)
			assertInsideRect(t, vp.name+" snippet button "+label, r, panel)
			if r.Y <= titleRect.Y+200 {
				t.Fatalf("%s: snippet button %q expected in footer, got Y=%.1f", vp.name, label, r.Y)
			}
		}
	}
	if widths["1280x860"] <= 1000 {
		t.Fatalf("snippetDialog did not expand past 1000px on 1280x860: got %.1f", widths["1280x860"])
	}
}

func TestServiceWizardDialogFooterAndFluidExpansion(t *testing.T) {
	var widths = map[string]float32{}
	for _, vp := range []struct {
		name string
		w, h float32
	}{
		{"900x640", 900, 640},
		{"1440x900", 1440, 900},
	} {
		sh := New(fakeSource{})
		sh.openServiceWizard(config.SimpleFileMap, "home")
		tt := ui.NewTester(sh.serviceWizardDialog, vp.w, vp.h)
		tt.Frame()
		panel := dialogPanelBounds(t, tt)
		assertRectInViewport(t, vp.name+" wizard panel", panel, vp.w, vp.h)
		widths[vp.name] = panel.W

		titleRect, ok := tt.Find("添加自定义 / 扩展服务向导")
		if !ok {
			t.Fatalf("%s: wizard title missing", vp.name)
		}
		for _, label := range []string{locales.ActionCancel(), "创建并写入"} {
			r := findDialogButton(t, tt, label)
			assertInsideRect(t, vp.name+" wizard button "+label, r, panel)
			if r.Y <= titleRect.Y+200 {
				t.Fatalf("%s: wizard button %q expected in bottom footer, got Y=%.1f", vp.name, label, r.Y)
			}
		}
	}
	if widths["900x640"] > 853 {
		t.Fatalf("wizard 900x640 did not shrink inside viewport: %.1f", widths["900x640"])
	}
	if widths["1440x900"] < 1030 {
		t.Fatalf("wizard 1440x900 did not expand to max width: %.1f", widths["1440x900"])
	}
}

func TestInheritDecisionDialogLongBaseNoOverflow(t *testing.T) {
	const longBase = "%base-desktop-operating-system-configuration"
	sh := New(fakeSource{})
	sh.inherit.field = Field{
		ID:            "host#hostname",
		Title:         "hostname",
		Value:         "old-host",
		InheritedFrom: longBase,
	}
	sh.inherit.pendingValue = "new-host"
	sh.inherit.err.Set("")
	sh.inherit.open.Set(true)

	tt := ui.NewTester(sh.inheritDecisionDialog, 900, 640)
	tt.Frame()
	panel := dialogPanelBounds(t, tt)
	assertRectInViewport(t, "inherit panel", panel, 900, 640)

	for _, label := range []string{"查看基类定义", "取消", "修改基类 " + longBase, "仅在当前主机覆写"} {
		r := findDialogButton(t, tt, label)
		assertInsideRect(t, "inherit button "+label, r, panel)
	}
}

func TestStandardDialogShrinksOnNarrowViewport(t *testing.T) {
	open := ui.NewSignal(true)
	view := func() {
		confirmDialog(open,
			func() string { return "确认操作" },
			func() string {
				return "这是一段用于测试窄屏响应式收缩的确认说明文字，应当在视口内完整显示。"
			},
			"取消", "确认", false, nil,
		)
	}

	ttWide := ui.NewTester(view, 1000, 700)
	ttWide.Frame()
	widePanel := dialogPanelBounds(t, ttWide)
	assertRectInViewport(t, "wide confirm", widePanel, 1000, 700)
	if widePanel.W < 455 || widePanel.W > 465 {
		t.Fatalf("standard confirmDialog at 1000px should stay near 460px, got %.1f", widePanel.W)
	}

	ttNarrow := ui.NewTester(view, 400, 500)
	ttNarrow.Frame()
	narrowPanel := dialogPanelBounds(t, ttNarrow)
	assertRectInViewport(t, "narrow confirm", narrowPanel, 400, 500)
	if narrowPanel.W > 353 {
		t.Fatalf("standard confirmDialog at 400px should shrink inside 352px, got %.1f", narrowPanel.W)
	}
	for _, label := range []string{"取消", "确认"} {
		r := findDialogButton(t, ttNarrow, label)
		assertInsideRect(t, "narrow confirm button "+label, r, narrowPanel)
	}
}

func TestCodeDialogCloseWhileEditorFocusedDoesNotPanic(t *testing.T) {
	t.Run("definePeek_signal_and_escape", func(t *testing.T) {
		sh := New(fakeSource{})
		sh.peek.symbol = config.SymbolInfo{
			Name:    "%demo-focused",
			Kind:    config.SymbolVariable,
			File:    "config.scm",
			Line:    1,
			Snippet: "(define %demo-focused 1)",
		}
		sh.peek.open.Set(true)
		tt := ui.NewTester(sh.definePeekDialog, 1000, 720)
		tt.Frame()
		sh.peek.open.Set(false)
		tt.Frame()

		sh.peek.ed = nil
		sh.peek.open.Set(true)
		tt.Frame()
		tt.Key(0, ui.KeyEscape)
		tt.Frame()
		if sh.peek.open.Get() {
			t.Fatal("definePeekDialog should close on Escape")
		}
	})

	t.Run("plainFile_signal_and_escape", func(t *testing.T) {
		sh := New(fakeSource{})
		sh.peek.plainRef = config.AssetRef{
			Name:       "demo.conf",
			SourceFile: "config.scm",
			Line:       2,
			InlineText: "hello = 1\n",
		}
		sh.peek.plainOpen.Set(true)
		tt := ui.NewTester(sh.plainFileDialog, 1000, 720)
		tt.Frame()
		sh.peek.plainOpen.Set(false)
		tt.Frame()

		sh.peek.plainEd = nil
		sh.peek.plainOpen.Set(true)
		tt.Frame()
		tt.Key(0, ui.KeyEscape)
		tt.Frame()
		if sh.peek.plainOpen.Get() {
			t.Fatal("plainFileDialog should close on Escape")
		}
	})

	t.Run("snippet_signal_and_escape", func(t *testing.T) {
		sh := New(fakeSource{})
		sh.config.snippetTitle = "demo"
		sh.config.snippetText = "(define %demo 1)\n"
		sh.config.snippetOpen.Set(true)
		tt := ui.NewTester(sh.snippetDialog, 1000, 720)
		tt.Frame()
		sh.config.snippetOpen.Set(false)
		tt.Frame()

		sh.config.snippetEd = nil
		sh.config.snippetOpen.Set(true)
		tt.Frame()
		tt.Key(0, ui.KeyEscape)
		tt.Frame()
		if sh.config.snippetOpen.Get() {
			t.Fatal("snippetDialog should close on Escape")
		}
	})
}
