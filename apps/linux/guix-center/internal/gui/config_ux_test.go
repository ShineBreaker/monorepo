// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strings"
	"testing"
	"time"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/locales"
)

// emptySearchSource 的本地索引搜不到任何结果，用于空结果态的验收。
type emptySearchSource struct{ fakeSource }

func (emptySearchSource) Search(kind, query string) []CatalogResult { return nil }

// manyFieldsSource 给 openssh 条目造 8 个字段：2 个已写入配置，6 个只来自
// schema 默认值，用于展开区渐进式披露的验收。
type manyFieldsSource struct{ fakeSource }

func (manyFieldsSource) ServiceFields(collID string, index int) []Field {
	fields := make([]Field, 0, 8)
	for i := 0; i < 8; i++ {
		fields = append(fields, Field{
			ID:    "fake/field-" + itoa(i),
			Title: "ux-field-" + itoa(i),
			Kind:  "int",
			Value: itoa(i),
			IsSet: i < 2,
		})
	}
	return fields
}

// emptyNetworkSource 的网络域没有字段也没有服务集合，用于可行动空态的验收。
type emptyNetworkSource struct{ fakeSource }

func (emptyNetworkSource) Fields(group string) []Field { return nil }
func (emptyNetworkSource) Collections() []Collection   { return nil }

// noPackageCollsSource 的软件页没有任何集合，用于全页空态的验收。
type noPackageCollsSource struct{ fakeSource }

func (noPackageCollsSource) Collections() []Collection { return nil }

// manyPackageCollsSource 给软件页两段长包清单：首段 40 项、尾段 1 项，
// 用于验收网格高度按真实列数而非单列估算展开。
type manyPackageCollsSource struct{ fakeSource }

func (manyPackageCollsSource) Collections() []Collection {
	items := make([]Item, 0, 40)
	for i := 0; i < 40; i++ {
		items = append(items, Item{Index: i, Text: "pkg-" + itoa(i)})
	}
	return []Collection{
		{ID: "first", Title: "首个包", Kind: "packages", Layer: "home", Count: len(items), Groups: []ItemGroup{{Items: items}}},
		{ID: "last", Title: "末尾包", Kind: "packages", Layer: "home", Count: 1, Groups: []ItemGroup{{Items: []Item{{Index: 0, Text: "tail-pkg"}}}}},
	}
}

// TestOptimisticRemovalHidesPackageCard 钉住乐观移除：标记后同一帧内卡片从
// 网格消失，写入失败回滚标记后立即恢复。
func TestOptimisticRemovalHidesPackageCard(t *testing.T) {
	sh := New(fakeSource{})
	var grid Collection
	for _, col := range (fakeSource{}).Collections() {
		if col.ID == "terminal" {
			grid = col
		}
	}
	if grid.ID == "" {
		t.Fatal("fixture lost the terminal collection")
	}
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.packageGrid(grid)
		})
	}, 940, 400)
	tt.Frame()
	if !tt.HasText("kitty") {
		t.Fatalf("kitty should render before removal: %v", tt.Texts())
	}
	sh.optimistic.markRemoved("terminal#0")
	tt.Frame()
	if tt.HasText("kitty") {
		t.Fatalf("kitty should hide while optimistically removed: %v", tt.Texts())
	}
	if !tt.HasText("ripgrep") {
		t.Fatalf("other cards must stay visible: %v", tt.Texts())
	}
	sh.optimistic.unmarkRemoved("terminal#0")
	tt.Frame()
	if !tt.HasText("kitty") {
		t.Fatalf("kitty should return after the mark rolls back: %v", tt.Texts())
	}
}

// TestOptimisticRemovalHidesServiceRow 钉住服务行的乐观移除即时隐藏。
func TestOptimisticRemovalHidesServiceRow(t *testing.T) {
	sh := New(fakeSource{})
	var col Collection
	for _, c := range (fakeSource{}).Collections() {
		if c.ID == "user-desktop" {
			col = c
		}
	}
	if col.ID == "" {
		t.Fatal("fixture lost the user-desktop collection")
	}
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.itemList(col, "services")
		})
	}, 940, 400)
	tt.Frame()
	if !tt.HasText("home-fcitx5-service-type") {
		t.Fatalf("service row should render before removal: %v", tt.Texts())
	}
	sh.optimistic.markRemoved("user-desktop#0")
	tt.Frame()
	if tt.HasText("home-fcitx5-service-type") {
		t.Fatalf("service row should hide while optimistically removed: %v", tt.Texts())
	}
	if !tt.HasText("home-kdeconnect-service-type") {
		t.Fatalf("other rows must stay visible: %v", tt.Texts())
	}
}

// TestSearchEmptyShowsOnlineCTA 钉住可行动空结果态：本地索引没有命中且未
// 联网时，空态给出「联网搜索」直达按钮与「清空搜索」次选。
func TestSearchEmptyShowsOnlineCTA(t *testing.T) {
	sh := New(emptySearchSource{})
	sh.config.softwareQuery.Set("doesnotexist")
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.catalogResults("packages")
		})
	}, 940, 400)
	tt.Frame()
	if !tt.HasText("未找到匹配的软件包") {
		t.Fatalf("empty state title missing: %v", tt.Texts())
	}
	if !tt.HasText("联网搜索「doesnotexist」") {
		t.Fatalf("online search CTA missing: %v", tt.Texts())
	}
	if !tt.HasText("清空搜索") {
		t.Fatalf("clear search action missing: %v", tt.Texts())
	}
	if !tt.HasText("本地索引找到 0 项") {
		t.Fatalf("hit count line missing: %v", tt.Texts())
	}
}

// TestSearchEmptyAfterOnlineShowsClearPrimary 钉住联网仍为空时的退化空态：
// 主按钮变成「清空搜索」，不再指向已经查过的联网搜索。
func TestSearchEmptyAfterOnlineShowsClearPrimary(t *testing.T) {
	sh := New(emptySearchSource{})
	sh.config.onlineSubmitted = map[string]string{"packages": "nothing"}
	sh.config.onlineResults = map[string][]CatalogResult{"packages": nil}
	sh.config.onlineErr = map[string]error{}
	sh.config.softwareQuery.Set("nothing")
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.catalogResults("packages")
		})
	}, 940, 400)
	tt.Frame()
	if tt.HasText("联网搜索「nothing」") {
		t.Fatalf("already-searched empty state must not point at the network again: %v", tt.Texts())
	}
	if !tt.HasText("清空搜索") {
		t.Fatalf("clear search primary action missing: %v", tt.Texts())
	}
}

// TestOptimisticAddedShowsPill 钉住乐观添加：刚点过添加的行当帧换成
// 「已添加」胶囊，不重复接受点击。
func TestOptimisticAddedShowsPill(t *testing.T) {
	sh := New(fakeSource{})
	sh.config.softwareQuery.Set("bat")
	sh.optimistic.markAdded("packages", "bat")
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.catalogResults("packages")
		})
	}, 940, 400)
	tt.Frame()
	if !tt.HasText("已添加") {
		t.Fatalf("optimistically added pill missing: %v", tt.Texts())
	}
}

// TestServiceExpansionProgressiveDisclosure 钉住渐进式披露：字段超过 6 个且
// 已自定义与默认值并存时，默认只列已自定义，切到「全部参数」后全部出现。
func TestServiceExpansionProgressiveDisclosure(t *testing.T) {
	sh := New(manyFieldsSource{})
	var col Collection
	for _, c := range (fakeSource{}).Collections() {
		if c.ID == "ssh" {
			col = c
		}
	}
	if col.ID == "" {
		t.Fatal("fixture lost the ssh collection")
	}
	sh.config.expandedService = "ssh#0"
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.itemList(col, "services")
		})
	}, 940, 900)
	tt.Frame()
	if !tt.HasText("已自定义 (2)") {
		t.Fatalf("filter bar missing: %v", tt.Texts())
	}
	if !tt.HasText("全部参数 (8)") {
		t.Fatalf("all-fields toggle missing: %v", tt.Texts())
	}
	if !tt.HasText("ux-field-0") {
		t.Fatalf("customized field should be visible by default: %v", tt.Texts())
	}
	if tt.HasText("ux-field-2") {
		t.Fatalf("default-valued field must be hidden in the compact view: %v", tt.Texts())
	}
	sh.config.showAllFields("ssh#0").Set(true)
	tt.Frame()
	if !tt.HasText("ux-field-2") || !tt.HasText("ux-field-7") {
		t.Fatalf("all fields should render after switching: %v", tt.Texts())
	}
}

// TestServiceExpansionNoFilterWhenFewFields 钉住不增加多余操作：字段不超过
// 6 个时没有切换条，直接全量显示。
func TestServiceExpansionNoFilterWhenFewFields(t *testing.T) {
	sh := New(fakeSource{})
	var col Collection
	for _, c := range (fakeSource{}).Collections() {
		if c.ID == "ssh" {
			col = c
		}
	}
	sh.config.expandedService = "ssh#0"
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.itemList(col, "services")
		})
	}, 940, 900)
	tt.Frame()
	if tt.HasText("全部参数 (2)") {
		t.Fatalf("few fields must not grow a filter bar: %v", tt.Texts())
	}
	if !tt.HasText("password-authentication?") {
		t.Fatalf("schema fields should render: %v", tt.Texts())
	}
}

// TestBatchBarCollapsesByDefault 钉住紧凑批量条：默认只留主栏一行，归类
// 目标选择器收进次级披露区；展开、预设目标与空选中的退化态自动展开。
func TestBatchBarCollapsesByDefault(t *testing.T) {
	build := func(sh *Shell) *ui.Tester {
		return ui.NewTester(func() {
			ui.Column().Style(s.Width(900)).Children(func() {
				sh.selectionOverlay()
			})
		}, 940, 300)
	}
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh.setRowSelected("ssh#0", true)
	tt := build(sh)
	if !tt.HasText("归类到…") {
		t.Fatalf("collapsed bar missing classify toggle: %v", tt.Texts())
	}
	if tt.HasText(locales.BatchClassifyGo()) {
		t.Fatalf("collapsed bar must hide the classify execute button: %v", tt.Texts())
	}
	if !tt.HasText(locales.BatchRemove(itoa(1))) {
		t.Fatalf("collapsed bar missing remove action: %v", tt.Texts())
	}

	// 手动展开后出现目标选择区与执行按钮。
	sh2 := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh2.setRowSelected("ssh#0", true)
	sh2.config.classifyExpanded.Set(true)
	tt2 := build(sh2)
	if !tt2.HasText(locales.BatchClassifyGo()) {
		t.Fatalf("expanded bar missing classify execute button: %v", tt2.Texts())
	}
	if !tt2.HasText("收起") {
		t.Fatalf("expanded bar missing collapse affordance: %v", tt2.Texts())
	}

	// 预设归类目标（命令面板的新领域入口）自动展开披露区。
	sh3 := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh3.setRowSelected("ssh#0", true)
	targets := sh3.classifyTargets()
	if len(targets) > 1 {
		sh3.config.classifyTarget.Set(targets[1])
	}
	tt3 := build(sh3)
	if !tt3.HasText(locales.BatchClassifyGo()) {
		t.Fatalf("preset target must auto-expand the disclosure: %v", tt3.Texts())
	}
}

// TestDomainPageActionableEmpty 钉住领域页的可行动空态：空的领域页给出
// 「前往服务页添加」与「查看官方手册」两条出路，点击前者导航到服务页。
func TestDomainPageActionableEmpty(t *testing.T) {
	sh := New(emptyNetworkSource{})
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(1000)).Children(func() {
			sh.pageFields("network")
		})
	}, 1040, 700)
	tt.Frame()
	if !tt.HasText("前往服务页添加") {
		t.Fatalf("empty domain page missing services CTA: %v", tt.Texts())
	}
	if !tt.HasText("查看官方手册") {
		t.Fatalf("empty domain page missing manual CTA: %v", tt.Texts())
	}
	if err := tt.Click("前往服务页添加"); err != nil {
		t.Fatalf("click services CTA: %v", err)
	}
	tt.Frame()
	if got := sh.router.Path(); got != "/config/services" {
		t.Fatalf("services CTA route = %q, want /config/services", got)
	}
}

// TestSoftwarePageActionableEmpty 钉住软件页无集合时的全页空态：提示可以
// 通过上方搜索添加首个软件包，并给出软件包手册入口。
func TestSoftwarePageActionableEmpty(t *testing.T) {
	sh := New(noPackageCollsSource{})
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(1000)).Children(func() {
			sh.pageSoftware()
		})
	}, 1040, 700)
	tt.Frame()
	found := false
	for _, x := range tt.Texts() {
		if strings.Contains(x, "上方搜索添加第一个软件包") {
			found = true
		}
	}
	if !found {
		t.Fatalf("software empty state hint missing: %v", tt.Texts())
	}
}

// TestCollectionCountPill 钉住集合头部的计数胶囊。
func TestCollectionCountPill(t *testing.T) {
	sh := New(fakeSource{})
	var col Collection
	for _, c := range (fakeSource{}).Collections() {
		if c.ID == "terminal" {
			col = c
		}
	}
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.collectionCard(col, "packages")
		})
	}, 940, 500)
	tt.Frame()
	if !tt.HasText("4 项") {
		t.Fatalf("collection count pill missing: %v", tt.Texts())
	}
}

// TestPackageGridHeightFollowsRealColumns 钉住软件页网格高度按真实列数
// 展开：视口外的后续版块紧随卡片网格尾部，不因虚拟滚动按单列估算撑出
// 数千像素的空白。
func TestPackageGridHeightFollowsRealColumns(t *testing.T) {
	src := manyPackageCollsSource{}
	sh := New(src)
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(1000)).Children(func() {
			sh.pageSoftware()
		})
	}, 1040, 700)
	tt.Frame()
	first, ok := tt.Find("首个包")
	if !ok {
		t.Fatalf("first collection title missing: %v", tt.Texts())
	}
	last, ok := tt.Find("末尾包")
	if !ok {
		t.Fatalf("last collection title missing: %v", tt.Texts())
	}
	// 40 个包在 1000 宽下分 3 列，共 14 行；网格加版块间距远小于单列
	// 估算出的 40 行高度。
	if gap := last.Y - first.Y; gap > 2200 {
		t.Fatalf("collection gap = %.1f, want compact flow without single-column estimate", gap)
	}
}

// findSearchField 返回软件或服务页搜索输入框的无障碍信息；没有时零值。
func findSearchField(tt *ui.Tester, placeholder string) ui.AccessInfo {
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField && strings.Contains(info.Placeholder, placeholder) {
			return info
		}
	}
	return ui.AccessInfo{}
}

// TestCatalogSearchPinnedWhileScrolling 钉住软件与服务页的搜索框在页面滚动
// 时固定在顶部：输入框边界保持不动，而下方集合内容确实随滚动上移。
func TestCatalogSearchPinnedWhileScrolling(t *testing.T) {
	for _, tc := range []struct {
		name        string
		route       string
		placeholder string
		content     string
		height      float32
	}{
		{"software", "/config/software", "输入名称或关键词", "终端工具", 700},
		{"services", "/config/services", "搜索服务名称或关键词", "桌面常驻服务", 360},
	} {
		t.Run(tc.name, func(t *testing.T) {
			sh := New(fakeSource{})
			sh.Navigate(tc.route)
			tt := ui.NewTester(sh.View, 1280, tc.height)
			tt.Frame()
			before := findSearchField(tt, tc.placeholder)
			if before.Bounds.W == 0 {
				t.Fatalf("search field missing on %s", tc.route)
			}
			rowBefore, ok := tt.Find(tc.content)
			if !ok {
				t.Fatalf("collection %q missing on %s", tc.content, tc.route)
			}
			// 首次滚动使 Sticky 悬浮胶囊贴顶（Y 从页眉下方移至顶部）。
			tt.Scroll(ui.Point{X: 700, Y: tc.height - 100}, 0, 100)
			tt.Frame()
			stuck1 := findSearchField(tt, tc.placeholder)
			if stuck1.Bounds.Y >= before.Bounds.Y {
				t.Fatalf("sticky search did not rise to top: before=%+v stuck1=%+v", before.Bounds, stuck1.Bounds)
			}
			rowMid, _ := tt.Find(tc.content)
			// 继续向下滚动：胶囊必须严格钉住不动，而集合内容继续上移。
			tt.Scroll(ui.Point{X: 700, Y: tc.height - 100}, 0, 80)
			tt.Frame()
			stuck2 := findSearchField(tt, tc.placeholder)
			if stuck2.Bounds != stuck1.Bounds {
				t.Fatalf("sticky search field moved after sticking: stuck1=%+v stuck2=%+v", stuck1.Bounds, stuck2.Bounds)
			}
			rowAfter, _ := tt.Find(tc.content)
			if rowAfter.Y >= rowMid.Y || rowAfter.Y >= rowBefore.Y {
				t.Fatalf("collection %q did not scroll under sticky capsule: before=%+v mid=%+v after=%+v", tc.content, rowBefore, rowMid, rowAfter)
			}
		})
	}
}

// TestCatalogQueryChangeScrollsToTop 钉住搜索栏常驻后的配合行为：向下滚动
// 查看集合后再改查询词，结果卡片位于滚动区顶部，必须滚回顶部才能看见。
func TestCatalogQueryChangeScrollsToTop(t *testing.T) {
	sh := New(fakeSource{})
	sh.Navigate("/config/software")
	tt := ui.NewTester(sh.View, 1280, 700)
	tt.Frame()
	// 向下滚动到集合区。
	tt.Scroll(ui.Point{X: 700, Y: 600}, 0, 250)
	tt.Frame()
	before, ok := tt.Find("桌面应用")
	if !ok || before.Y >= 300 {
		t.Fatalf("collection did not scroll before query change: ok=%v rect=%+v", ok, before)
	}
	sh.config.softwareQuery.Set("ripgrep")
	tt.Frame()
	if !tt.HasText("ripgrep") {
		t.Fatalf("search results missing: %v", tt.Texts())
	}
	field := findSearchField(tt, "输入名称或关键词")
	result, ok := tt.Find("本地索引找到 3 项")
	if !ok {
		t.Fatalf("result count line missing after query change: %v", tt.Texts())
	}
	if result.Y < field.Bounds.Y+field.Bounds.H {
		t.Fatalf("result line overlaps floating search capsule: field=%+v result=%+v", field.Bounds, result)
	}
	// 背景集合不应被重置回顶部。
	after, ok := tt.Find("桌面应用")
	if ok && after.Y > before.Y+4 {
		t.Fatalf("background collection jumped back to top: before=%+v after=%+v", before, after)
	}
	// 聚焦搜索框后按 Esc 清空查询。
	tt.ClickAt(field.Bounds.Center())
	tt.Frame()
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if got := sh.config.softwareQuery.Peek(); got != "" {
		t.Fatalf("Esc did not clear softwareQuery: got %q", got)
	}
	if result.Y > field.Bounds.Y+field.Bounds.H+120 {
		t.Fatalf("result line did not scroll to top after query change: field=%+v result=%+v", field.Bounds, result)
	}
}

type catalogAddActions struct{ Actions }

type catalogAddSource struct {
	fakeSource
	catalogAddActions
	added []string
}

var _ Actions = (*catalogAddSource)(nil)

func (c *catalogAddSource) AddCatalogItem(kind config.Kind, target config.LandingOption, r CatalogResult) error {
	c.added = append(c.added, r.Name)
	return nil
}

// TestCatalogFloatingResultClickWorks 验证 Sticky + Absolute + PassThrough
// 一体化搜索壳展开后，结果行内的动作按钮在静息与滚动态均能准确命中并触发乐观添加。
func TestCatalogFloatingResultClickWorks(t *testing.T) {
	for _, scrollY := range []float32{0, 140} {
		t.Run("scroll_"+itoa(int(scrollY)), func(t *testing.T) {
			src := &catalogAddSource{}
			sh := New(src)
			sh.config.softwareFocus = "terminal"
			sh.Navigate("/config/software")
			tt := ui.NewTester(sh.View, 1280, 700)
			tt.Frame()
			if scrollY > 0 {
				tt.Scroll(ui.Point{X: 700, Y: 550}, 0, scrollY)
				tt.Frame()
				for i := 0; i < 80 && tt.Animating(); i++ {
					tt.Advance(16 * time.Millisecond)
				}
			}
			sh.config.softwareQuery.Set("bat")
			tt.Frame()
			for i := 0; i < 80 && tt.Animating(); i++ {
				tt.Advance(16 * time.Millisecond)
			}
			if err := tt.Click(locales.ActionAdd()); err != nil {
				t.Fatalf("click add inside floating search shell: %v", err)
			}
			tt.Frame()
			if len(src.added) != 1 || src.added[0] != "bat" {
				t.Fatalf("AddCatalogItem calls = %v, want [bat]", src.added)
			}
			if !tt.HasText("已添加") {
				t.Fatalf("clicking add inside floating search shell did not mark optimistic added: %v", tt.Texts())
			}
		})
	}
}
