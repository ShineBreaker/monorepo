// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/guixdoc"
	"github.com/shinebreaker/guix-center/locales"
)

// TestInteractiveAuditAllPages 模拟真实用户逐页点击所有关键控件，验证导航、状态横条、
// 命令面板、部署页签与弹窗、软件搜索/详情/卡片边界、服务勾选与文档抽屉、系统开关、
// 文件切换与 Git 弹窗、文档中心检索/双语切换、以及设置页开关全部响应正常。
func TestInteractiveAuditAllPages(t *testing.T) {
	sh := New(fakeSource{})
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	// 1. 侧栏逐项点击导航
	navTargets := []struct {
		label string
		want  string
	}{
		{locales.NavSoftware(), "/config/software"},
		{locales.NavServices(), "/config/services"},
		{locales.NavSystem(), "/config/system"},
		{locales.NavNetwork(), "/config/network"},
		{locales.NavDesktop(), "/config/desktop"},
		{locales.NavFiles(), "/config/files"},
		{"Guix 手册", "/docs"},
		{locales.NavSettings(), "/settings"},
		{locales.NavDeploy(), "/deploy"},
	}
	for _, tc := range navTargets {
		if err := tt.Click(tc.label); err != nil {
			t.Fatalf("sidebar click %q: %v", tc.label, err)
		}
		tt.Frame()
		if got := sh.router.Path(); got != tc.want {
			t.Fatalf("after clicking %q, route = %q, want %q", tc.label, got, tc.want)
		}
	}

	// 2. 部署页上下文引导跳转与顶栏手册抽屉开关（顶栏不再堆砌彩色状态胶囊）
	if err := tt.Click("前往频道页"); err != nil {
		t.Fatalf("click drift banner CTA: %v", err)
	}
	tt.Frame()
	if got := sh.router.Path(); got != "/deploy/channels" {
		t.Fatalf("drift banner route = %q, want /deploy/channels", got)
	}
	sh.Navigate("/deploy")
	tt.Frame()
	if err := tt.Click("查看完整差异"); err != nil {
		t.Fatalf("click pending preview diff link: %v", err)
	}
	tt.Frame()
	if got := sh.router.Path(); got != "/config/files" {
		t.Fatalf("pending diff route = %q, want /config/files", got)
	}
	if err := tt.Click("手册"); err != nil {
		t.Fatalf("click statusbar manual button: %v", err)
	}
	tt.Frame()
	if !sh.docs.drawerOpen.Get() {
		t.Fatal("statusbar 手册 button did not open doc drawer")
	}
	if err := tt.Click("关闭"); err != nil {
		t.Fatalf("click drawer close: %v", err)
	}
	tt.Frame()
	if sh.docs.drawerOpen.Get() {
		t.Fatal("drawer close button did not close doc drawer")
	}

	// 3. 全局命令面板打开与关闭
	if err := tt.Click("搜索…"); err != nil {
		t.Fatalf("click sidebar search trigger: %v", err)
	}
	tt.Frame()
	if !sh.palette.Open.Get() {
		t.Fatal("clicking sidebar search did not open command palette")
	}
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if sh.palette.Open.Get() {
		t.Fatal("Escape did not close command palette")
	}

	// 4. 部署页：页签切换 + 应用确认框 + 历史/维护弹窗
	sh.Navigate("/deploy")
	tt.Frame()
	if err := tt.Click(locales.ActionApply()); err != nil {
		t.Fatalf("click apply button: %v", err)
	}
	tt.Frame()
	if !sh.deploy.applyOpen.Get() {
		t.Fatal("apply dialog did not open")
	}
	if err := tt.Click(locales.ActionCancel()); err != nil {
		t.Fatalf("cancel apply dialog: %v", err)
	}
	tt.Frame()
	if sh.deploy.applyOpen.Get() {
		t.Fatal("apply dialog did not close on cancel")
	}
	if err := tt.Click(locales.TabHistory()); err != nil {
		t.Fatalf("click history tab: %v", err)
	}
	tt.Frame()
	if sh.router.Path() != "/deploy/history" {
		t.Fatalf("history tab route = %q", sh.router.Path())
	}
	if err := tt.Click(locales.TabMaintenance()); err != nil {
		t.Fatalf("click maintenance tab: %v", err)
	}
	tt.Frame()
	if err := tt.Click(locales.ActionFormatAll()); err != nil {
		t.Fatalf("click format all: %v", err)
	}
	tt.Frame()
	if !sh.formatAllOpen.Get() {
		t.Fatal("formatAll dialog did not open")
	}
	sh.formatAllOpen.Set(false)
	tt.Frame()

	// 5. 软件页：包卡片布局边界、目录搜索、「详情」「代码片段」弹窗
	sh.Navigate("/config/software")
	tt.Frame()
	if r, ok := tt.Find("font-awesome"); !ok || r.W <= 0 || r.H <= 0 {
		t.Fatalf("software package card missing or zero-sized: ok=%v rect=%+v", ok, r)
	}
	sh.config.softwareQuery.Set("ripgrep")
	tt.Frame()
	if !tt.HasText("ripgrep") {
		t.Fatal("software catalog search did not render ripgrep result")
	}
	sh.config.softwareQuery.Set("")
	tt.Frame()
	if err := tt.Click(locales.ActionDetails()); err != nil {
		t.Fatalf("click package details: %v", err)
	}
	tt.Frame()
	if !sh.config.detailOpen.Get() {
		t.Fatal("package details dialog did not open")
	}
	sh.config.detailOpen.Set(false)
	tt.Frame()
	if err := tt.Click(locales.ActionViewSnippet()); err != nil {
		t.Fatalf("click software snippet: %v", err)
	}
	tt.Frame()
	if !sh.config.snippetOpen.Get() {
		t.Fatal("snippet dialog did not open")
	}
	if sh.config.snippetText == "" {
		t.Fatal("snippet dialog opened with empty Scheme text")
	}
	sh.config.snippetOpen.Set(false)
	tt.Frame()

	// 6. 服务页：点击「配置」展开参数 + 点击服务「文档」精确打开右侧抽屉
	sh.Navigate("/config/services")
	tt.Frame()
	if err := tt.Click(locales.ActionConfigure()); err != nil {
		t.Fatalf("click configure openssh-service-type: %v", err)
	}
	tt.Frame()
	if !tt.HasText("password-authentication?") {
		t.Fatal("expanding openssh-service-type did not show service fields")
	}
	if err := tt.Click("文档"); err != nil {
		t.Fatalf("click service doc button: %v", err)
	}
	tt.Frame()
	if sh.docs.lib.Available() {
		if !sh.docs.drawerOpen.Get() {
			t.Fatal("service 文档 button did not open drawer")
		}
		if sh.docs.current.Anchor != "openssh-service-type" {
			t.Errorf("service doc anchor = %q, want openssh-service-type", sh.docs.current.Anchor)
		}
	}
	sh.docs.drawerOpen.Set(false)
	tt.Frame()

	// 7. 系统页：点击字段旁「文档」精确打开 operating-system 参考的 host-name
	sh.Navigate("/config/system")
	tt.Frame()
	if err := tt.Click("文档"); err != nil {
		t.Fatalf("click field doc button: %v", err)
	}
	tt.Frame()
	if sh.docs.lib.Available() {
		if !sh.docs.drawerOpen.Get() {
			t.Fatal("field 文档 button did not open drawer")
		}
		if sh.docs.current.Anchor != "host-name" {
			t.Errorf("field doc anchor = %q, want host-name", sh.docs.current.Anchor)
		}
	}
	sh.docs.drawerOpen.Set(false)
	tt.Frame()

	// 8. 文件页：点击 Git 变更行显示 diff，点击源码文件显示带行号代码
	sh.Navigate("/config/files")
	tt.Frame()
	if err := tt.Click("modules/services/guix/ssh.scm"); err != nil {
		t.Fatalf("click git changed file: %v", err)
	}
	tt.Frame()
	if sh.git.selectedPath != "modules/services/guix/ssh.scm" {
		t.Fatalf("selected git path = %q", sh.git.selectedPath)
	}
	if err := tt.Click("config.scm"); err != nil {
		t.Fatalf("click browsable file config.scm: %v", err)
	}
	tt.Frame()
	if sh.config.codePath != "config.scm" || sh.config.code == nil {
		t.Fatalf("file viewer did not load config.scm: path=%q code=%v", sh.config.codePath, sh.config.code != nil)
	}

	// 9. 文档页：点「新手路线」回到 Top，再测试新手卡片、后退、手册切换、双语切换
	sh.Navigate("/docs")
	tt.Frame()
	if sh.docs.lib.Available() {
		if err := tt.Click("新手路线"); err != nil {
			t.Fatalf("click 新手路线: %v", err)
		}
		tt.Frame()
		if err := tt.Click("核心概念"); err != nil {
			t.Fatalf("click quick guide 核心概念: %v", err)
		}
		tt.Frame()
		if sh.docs.current.Node == "Top" {
			t.Fatal("clicking 核心概念 did not navigate away from Top")
		}
		if err := tt.Click("后退"); err != nil {
			t.Fatalf("click docs back: %v", err)
		}
		tt.Frame()
		if sh.docs.current.Node != "Top" {
			t.Fatalf("after back, node = %q, want Top", sh.docs.current.Node)
		}
		if sh.docs.lib.HasManual(guixdoc.ManualCookbook, guixdoc.LangZhCN) || sh.docs.lib.HasManual(guixdoc.ManualCookbook, guixdoc.LangEn) {
			if err := tt.Click("实用食谱"); err != nil {
				t.Fatalf("click cookbook pill: %v", err)
			}
			tt.Frame()
			if sh.docs.manual.Get() != guixdoc.ManualCookbook {
				t.Fatalf("manual = %q, want guix-cookbook", sh.docs.manual.Get())
			}
		}
		if sh.docs.lib.HasManual(sh.docs.manual.Get(), guixdoc.LangEn) {
			if err := tt.Click("切换 English"); err != nil {
				t.Fatalf("click switch english: %v", err)
			}
			tt.Frame()
			if sh.docs.lang.Get() != guixdoc.LangEn {
				t.Fatalf("lang = %q, want en", sh.docs.lang.Get())
			}
		}
		// 全文检索：输入 openssh-service-type 验证命中列表渲染
		sh.docs.query.Set("openssh-service-type")
		tt.Frame()
		if !tt.HasText("openssh-service-type") {
			t.Fatal("docs search did not render openssh-service-type hit")
		}
		sh.docs.query.Set("")
		tt.Frame()
	}

	// 10. 设置页：开关交互无 panic 且文案完整
	sh.Navigate("/settings")
	tt.Frame()
	if !tt.HasText(locales.SectionRepo()) || !tt.HasText(locales.SectionAppearance()) {
		t.Fatalf("settings page missing expected sections: %v", tt.Texts())
	}
	if !tt.HasText("已关闭") {
		t.Fatal("settings page missing bool status text 已关闭")
	}
}
