// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/guixdoc"
)

func TestDocsRouteAndDrawer(t *testing.T) {
	sh := New(fakeSource{})
	sh.Navigate("/docs")
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()
	if !tt.HasText("Guix 手册") {
		t.Fatalf("/docs lacks title; texts=%v", tt.Texts())
	}

	// 若本机存在 Guix Info 手册，验证符号精确定位、右侧抽屉展开、双语切换与历史前进后退。
	if !sh.docs.lib.Available() {
		t.Skip("system Guix info manuals not present; skipping live doc drawer assertions")
	}
	sh.Navigate("/config/services")
	sh.OpenDocDrawer("openssh-service-type")
	tt2 := ui.NewTester(sh.View, 1280, 860)
	tt2.Frame()
	if !sh.docs.drawerOpen.Get() {
		t.Fatal("OpenDocDrawer did not open drawer")
	}
	if sh.docs.node == nil || sh.docs.node.Markdown == "" {
		t.Fatal("OpenDocDrawer did not load node markdown")
	}
	origLang := sh.docs.node.Lang
	otherLang := guixdoc.LangEn
	if origLang == guixdoc.LangEn {
		otherLang = guixdoc.LangZhCN
	}
	if sh.docs.lib.HasManual(sh.docs.node.Manual, otherLang) {
		sh.toggleDocLang()
		if sh.docs.node.Lang != otherLang {
			t.Errorf("toggleDocLang lang = %q, want %q", sh.docs.node.Lang, otherLang)
		}
		if !sh.docCanBack() {
			t.Error("history should allow going back after lang toggle")
		}
		sh.docBack()
		if sh.docs.node.Lang != origLang {
			t.Errorf("docBack lang = %q, want %q", sh.docs.node.Lang, origLang)
		}
		sh.docForward()
		if sh.docs.node.Lang != otherLang {
			t.Errorf("docForward lang = %q, want %q", sh.docs.node.Lang, otherLang)
		}
	}
}
