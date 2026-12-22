// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"strings"
	"testing"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/locales"
)

func TestButtonHoverAndPressAnimatesAndSettles(t *testing.T) {
	clicks := 0
	tt := ui.NewTester(func() {
		ui.Box().Style(style.Padding(20)).Children(func() {
			tonalButton("操作").OnClick(func() { clicks++ })
		})
	}, 240, 120)
	r, ok := tt.Find("操作")
	if !ok {
		t.Fatal("button missing")
	}
	center := ui.Point{X: r.X + r.W/2, Y: r.Y + r.H/2}
	tt.MoveTo(center)
	if !tt.Animating() {
		t.Fatal("hovering tonalButton should start spring animation")
	}
	for i := 0; i < 60 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	if tt.Animating() || tt.FrameRequested() {
		t.Fatalf("hover animation did not settle: animating=%v frameRequested=%v", tt.Animating(), tt.FrameRequested())
	}

	tt.ClickAt(center)
	if clicks != 1 {
		t.Fatalf("clicks = %d, want 1", clicks)
	}
	for i := 0; i < 60 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	if tt.Animating() || tt.FrameRequested() {
		t.Fatalf("press animation did not settle: animating=%v frameRequested=%v", tt.Animating(), tt.FrameRequested())
	}
}

func TestStyleDialogAnimatesOpenAndClose(t *testing.T) {
	open := ui.NewSignal(false)
	tt := ui.NewTester(func() {
		ui.Box().Style(style.Width(600), style.Height(400)).Children(func() {
			tonalButton("打开框").OnClick(func() { open.Set(true) })
			ui.DialogBase(open, func(backdrop, panel ui.Element) {
				styleDialog(backdrop, panel, 360)
				ui.Text("弹窗内容")
				textButton("关闭框").OnClick(func() { open.Set(false) })
			})
		})
	}, 600, 400)

	if err := tt.Click("打开框"); err != nil {
		t.Fatalf("click open: %v", err)
	}
	tt.Frame()
	if !tt.HasText("弹窗内容") {
		t.Fatal("dialog content missing after open")
	}
	if !tt.Animating() {
		t.Fatal("dialog open should start spring animation")
	}
	for i := 0; i < 80 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	if tt.Animating() {
		t.Fatal("dialog open animation did not settle")
	}

	if err := tt.Click("关闭框"); err != nil {
		t.Fatalf("click close: %v", err)
	}
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("dialog close should start exit transition")
	}
	for i := 0; i < 40 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	tt.Frame()
	if tt.Animating() || tt.HasText("弹窗内容") {
		t.Fatalf("dialog did not finish closing: animating=%v hasText=%v", tt.Animating(), tt.HasText("弹窗内容"))
	}
}

func TestServiceExpansionAnimatesAndShowsFields(t *testing.T) {
	sh := New(fakeSource{})
	var col Collection
	for _, c := range (fakeSource{}).Collections() {
		if c.Kind == "services" && c.ID == "ssh" {
			col = c
			break
		}
	}
	if col.ID == "" {
		t.Fatal("fixture lost service collection")
	}
	tt := ui.NewTester(func() {
		ui.Column().Style(style.Width(900), style.Background(fillCanvas)).Children(func() {
			sh.collectionCard(col, "services")
			ui.Text("SENTINEL_BELOW")
		})
	}, 940, 700)
	tt.Frame()
	before, ok := tt.Find("SENTINEL_BELOW")
	if !ok {
		t.Fatal("sentinel missing before expansion")
	}
	if err := tt.Click("配置"); err != nil {
		t.Fatalf("click 配置: %v", err)
	}
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("service expansion and segment radius morph should animate")
	}
	// 首帧 Enter(Collapse(true)) 尚未展开完，下方哨兵位移小于最终展开高度。
	startRect, ok := tt.Find("SENTINEL_BELOW")
	if !ok {
		t.Fatal("sentinel missing at expansion start")
	}
	for i := 0; i < 80 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	if tt.Animating() {
		t.Fatal("service expansion animation did not settle")
	}
	endRect, ok := tt.Find("SENTINEL_BELOW")
	if !ok {
		t.Fatal("sentinel missing after expansion")
	}
	if endRect.Y <= startRect.Y+20 || endRect.Y <= before.Y+20 {
		t.Fatalf("expansion did not animate height growth: before=%.1f start=%.1f end=%.1f", before.Y, startRect.Y, endRect.Y)
	}

	// 再次点击「配置」收起，应播放退场折叠动画并恢复原位。
	if err := tt.Click("配置"); err != nil {
		t.Fatalf("click 配置 to collapse: %v", err)
	}
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("collapsing service expansion should animate")
	}
	for i := 0; i < 80 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	tt.Frame()
	if tt.Animating() {
		t.Fatal("service collapse animation did not settle")
	}
	collapsedRect, ok := tt.Find("SENTINEL_BELOW")
	if !ok {
		t.Fatal("sentinel missing after collapse")
	}
	if collapsedRect.Y > before.Y+2 || collapsedRect.Y < before.Y-2 {
		t.Fatalf("sentinel did not return to collapsed position: before=%.1f after=%.1f", before.Y, collapsedRect.Y)
	}
}

func TestSelectionOverlayAnimates(t *testing.T) {
	sh := New(fakeSource{})
	sh.Navigate("/config/services")
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	sh.setRowSelected("ssh#0", true)
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("selecting a service row should animate the bottom selection overlay")
	}
	for i := 0; i < 80 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	if tt.Animating() {
		t.Fatal("selection overlay enter animation did not settle")
	}
}

func TestPackageCollectionRendersCardGridAndCount(t *testing.T) {
	sh := New(fakeSource{})
	var col Collection
	for _, c := range (fakeSource{}).Collections() {
		if c.ID == "terminal" {
			col = c
		}
	}
	if col.ID == "" {
		t.Fatal("fixture lost terminal collection")
	}
	tt := ui.NewTester(func() {
		ui.Column().Style(style.Width(900), style.Background(fillCanvas)).Children(func() {
			sh.collectionCard(col, "packages")
		})
	}, 940, 500)
	tt.Frame()
	if !tt.HasText("4 项") || !tt.HasText("kitty") || !tt.HasText("ripgrep") {
		t.Fatalf("package grid missing expected items: %v", tt.Texts())
	}
	// 多列卡片网格下 kitty 与其相邻卡片应并排落在同一行（Y 坐标近似相等，X 明显错开）。
	rk, ok1 := tt.Find("kitty")
	rr, ok2 := tt.Find("ripgrep")
	if !ok1 || !ok2 {
		t.Fatalf("missing package rects: kitty=%v ripgrep=%v", ok1, ok2)
	}
	if rr.X <= rk.X || (rr.Y-rk.Y) > 10 || (rk.Y-rr.Y) > 10 {
		t.Fatalf("expected multi-column package card grid, got kitty=%+v ripgrep=%+v", rk, rr)
	}
}

func TestValueSelectOpensAnimatedPopup(t *testing.T) {
	selected := ui.NewSignal("浅色")
	changes := 0
	tt := ui.NewTester(func() {
		ui.Box().Style(style.Padding(20)).Children(func() {
			valueSelect(selected, []string{"浅色", "深色", "跟随系统"}).OnChange(func() {
				changes++
			})
		})
	}, 360, 260)
	tt.Frame()
	if err := tt.Click("浅色"); err != nil {
		t.Fatalf("click select trigger: %v", err)
	}
	tt.Frame()
	if !tt.HasText("深色") {
		t.Fatalf("select popup option missing: %v", tt.Texts())
	}
	if !tt.Animating() {
		t.Fatal("opening valueSelect should animate popup and chevron")
	}
	for i := 0; i < 60 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	if err := tt.Click("深色"); err != nil {
		t.Fatalf("click select option: %v", err)
	}
	tt.Frame()
	if got := selected.Get(); got != "深色" || changes != 1 {
		t.Fatalf("after choosing option: selected=%q changes=%d, want 深色 / 1", got, changes)
	}
}

func TestPopoverMenuUsesStyleMenu(t *testing.T) {
	clicked := 0
	tt := ui.NewTester(func() {
		ui.Box().Style(style.Padding(20)).Children(func() {
			ui.PopoverMenuButton("⋯", func(m *ui.Menu) {
				styleMenu(m)
				m.Item("暂存全部").OnClick(func() { clicked++ })
				m.Separator()
				m.Item("取消暂存")
			})
		})
	}, 360, 260)
	tt.Frame()
	if err := tt.Click("⋯"); err != nil {
		t.Fatalf("click menu trigger: %v", err)
	}
	tt.Frame()
	if !tt.HasText("暂存全部") {
		t.Fatalf("menu item missing: %v", tt.Texts())
	}
	if !tt.Animating() {
		t.Fatal("opening styled popover menu should start menu animation")
	}
	for i := 0; i < 60 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	if err := tt.Click("暂存全部"); err != nil {
		t.Fatalf("click menu item: %v", err)
	}
	tt.Frame()
	if clicked != 1 {
		t.Fatalf("clicked = %d, want 1", clicked)
	}
}

func TestToastViewportRendersAnimatedMD3EToast(t *testing.T) {
	sh := New(fakeSource{})
	cornerClicks := 0
	tt := ui.NewTester(func() {
		sh.ctx = ui.Current()
		sh.setupToastViewport()
		ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Justify(style.End), style.Padding(16)).Children(func() {
			tonalButton("角落按钮").Style(style.AlignSelf(style.Start)).OnClick(func() { cornerClicks++ })
		})
	}, 720, 320)
	tt.Frame()

	sh.toastInfo("已暂存", "a.scm")
	sh.toastInfo("已暂存", "b.scm")
	tt.Frame()
	if !tt.HasText("已暂存") || !tt.HasText("b.scm") {
		t.Fatalf("coalesced toast missing expected text: %v", tt.Texts())
	}
	if !tt.Animating() {
		t.Fatal("toast appearance should start spring animation")
	}
	closes := 0
	for _, tx := range tt.Texts() {
		if tx == "关闭" {
			closes++
		}
	}
	if closes != 1 || tt.HasText("a.scm") {
		t.Fatalf("duplicate title toasts did not coalesce by ID: closes=%d texts=%v", closes, tt.Texts())
	}

	if err := tt.Click("角落按钮"); err != nil {
		t.Fatalf("click outside toast blocked: %v", err)
	}
	if cornerClicks != 1 {
		t.Fatalf("cornerClicks = %d, want 1", cornerClicks)
	}

	sh.toastError("保存失败", "权限不足")
	tt.Frame()
	if !tt.HasText("保存失败") || !tt.HasText("权限不足") {
		t.Fatalf("error toast missing: %v", tt.Texts())
	}
}

func TestSemSummaryExpandAnimates(t *testing.T) {
	sh := New(fakeSource{})
	entries := []config.SemEntry{
		{Kind: config.SemService, Key: "openssh", Change: config.SemAdded},
		{Kind: config.SemService, Key: "nginx", Change: config.SemChanged, Old: "(port 80)", New: "(port 443)"},
		{Kind: config.SemPackage, Key: "git", Change: config.SemAdded},
		{Kind: config.SemConfig, Key: "host-name", Change: config.SemChanged, Old: `"old"`, New: `"new"`},
	}
	tt := ui.NewTester(func() {
		ui.Column().Style(style.Width(720), style.Padding(16)).Children(func() {
			sh.semSummaryLines(entries, 2, nil)
			ui.Text("SEM_SENTINEL")
		})
	}, 760, 540)
	tt.Frame()
	before, ok := tt.Find("SEM_SENTINEL")
	if !ok {
		t.Fatal("sentinel missing before expand")
	}
	if err := tt.Click(locales.SemExpand()); err != nil {
		t.Fatalf("click expand: %v", err)
	}
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("semSummaryLines expand should animate")
	}
	for i := 0; i < 80 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	after, ok := tt.Find("SEM_SENTINEL")
	if !ok || after.Y <= before.Y+40 {
		t.Fatalf("semSummaryLines did not grow after expand: before=%.1f after=%.1f ok=%v", before.Y, after.Y, ok)
	}

	if err := tt.Click(locales.SemCollapse()); err != nil {
		t.Fatalf("click collapse: %v", err)
	}
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("semSummaryLines collapse should animate")
	}
	for i := 0; i < 80 && tt.Animating(); i++ {
		tt.Advance(16 * time.Millisecond)
	}
	collapsed, ok := tt.Find("SEM_SENTINEL")
	if !ok || collapsed.Y > before.Y+2 || collapsed.Y < before.Y-2 {
		t.Fatalf("sentinel did not return to collapsed Y: before=%.1f collapsed=%.1f", before.Y, collapsed.Y)
	}
}

func TestDeployTabSwitchKeepsHeaderMounted(t *testing.T) {
	sh := New(fakeSource{})
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()
	headerRect, ok := tt.Find(locales.NavDeploy())
	if !ok {
		t.Fatal("deploy header missing on initial mount")
	}
	tabs := []struct {
		label string
		path  string
	}{
		{locales.TabHistory(), "/deploy/history"},
		{locales.TabChannels(), "/deploy/channels"},
		{locales.TabMaintenance(), "/deploy/maintenance"},
		{locales.TabName("current"), "/deploy"},
	}
	for _, tc := range tabs {
		if err := tt.Click(tc.label); err != nil {
			t.Fatalf("click tab %q: %v", tc.label, err)
		}
		tt.Frame()
		if got := sh.router.Path(); got != tc.path {
			t.Fatalf("route = %q, want %q", got, tc.path)
		}
		r, ok := tt.Find(locales.NavDeploy())
		if !ok || r.X != headerRect.X || r.Y != headerRect.Y {
			t.Fatalf("deploy header moved or disappeared on tab %q: got=%+v ok=%v want=%+v", tc.label, r, ok, headerRect)
		}
	}
}

func TestDiffSeparatorRenderAndExpand(t *testing.T) {
	var oldB, newB strings.Builder
	for i := 1; i <= 70; i++ {
		fmt.Fprintf(&oldB, "(line-%02d)\n", i)
		if i == 5 {
			newB.WriteString("(line-05-changed)\n")
		} else {
			fmt.Fprintf(&newB, "(line-%02d)\n", i)
		}
	}
	st := diffStateFor(oldB.String(), newB.String())
	tt := ui.NewTester(func() {
		editor.DiffView(st).Style(style.Width(style.Fill), style.Height(style.Fill))
	}, 800, 420)
	tt.Frame()

	var sepLabel string
	for _, tx := range tt.Texts() {
		if strings.Contains(tx, "行未修改") {
			sepLabel = tx
			break
		}
	}
	if sepLabel == "" {
		t.Fatalf("custom DiffSeparator label missing; texts=%v", tt.Texts())
	}
	if err := tt.Click(sepLabel); err != nil {
		t.Fatalf("click separator %q: %v", sepLabel, err)
	}
	tt.Frame()
	for _, tx := range tt.Texts() {
		if strings.Contains(tx, "行未修改") {
			t.Fatalf("clicking custom separator did not expand all hidden lines; texts=%v", tt.Texts())
		}
	}
}

func TestMotionWithin250msCeiling(t *testing.T) {
	const ceiling = 250 * time.Millisecond
	checks := map[string]time.Duration{
		"motionFastEffects":    motionFastEffects.Spring.Duration,
		"motionDefaultEffects": motionDefaultEffects.Spring.Duration,
		"motionFastSpatial":    motionFastSpatial.Spring.Duration,
		"motionDefaultSpatial": motionDefaultSpatial.Spring.Duration,
		"motionPage":           motionPage.Spring.Duration,
		"trButton":             trButton.Animation.Spring.Duration,
		"trExpand":             trExpand.Animation.Spring.Duration,
		"trExpand.Exit":        trExpand.ExitDuration,
		"trDialog.Exit":        trDialog.ExitDuration,
		"trSearchShell":        trSearchShell.Animation.Spring.Duration,
		"trSearchControl":      trSearchControl.Animation.Spring.Duration,
		"trSearchControl.Exit": trSearchControl.ExitDuration,
		"trSearchResults":      trSearchResults.Animation.Spring.Duration,
		"trSearchResults.Exit": trSearchResults.ExitDuration,
	}
	for name, d := range checks {
		if d > ceiling {
			t.Errorf("%s duration = %v, exceeds ceiling %v", name, d, ceiling)
		}
	}
}

func TestCatalogSearchAnimatesElevationAndResults(t *testing.T) {
	sh := New(fakeSource{})
	sh.Navigate("/config/software")
	tt := ui.NewTester(sh.View, 1280, 700)
	tt.Frame()

	settle := func(label string) {
		t.Helper()
		for i := 0; i < 80 && tt.Animating(); i++ {
			tt.Advance(16 * time.Millisecond)
		}
		if tt.Animating() {
			t.Fatalf("%s animation did not settle", label)
		}
	}

	// 1. 滚动抬升触发阴影/底色/描边过渡。
	tt.Scroll(ui.Point{X: 700, Y: 500}, 0, 120)
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("scrolling past threshold should animate floating search shell")
	}
	settle("scroll elevation")

	// 2. 聚焦触发主色描边与图标变色动画。
	field := findSearchField(tt, "输入名称或关键词")
	if field.Bounds.W == 0 {
		t.Fatal("search field missing")
	}
	tt.ClickAt(field.Bounds.Center())
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("focusing search field should animate shell and icon")
	}
	settle("focus")

	// 3. 输入查询触发一体化形变（28->20）与结果折叠展开动画。
	sh.config.softwareQuery.Set("ripgrep")
	tt.Frame()
	if !tt.Animating() {
		t.Fatal("entering query should animate morphing search shell and results")
	}
	settle("expand results")

	// 4. Esc 清空触发结果收起与胶囊复原动画。
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if got := sh.config.softwareQuery.Peek(); got != "" {
		t.Fatalf("Esc did not clear query: %q", got)
	}
	if !tt.Animating() {
		t.Fatal("clearing query via Esc should animate collapse and shell reset")
	}
	settle("collapse results")
}
