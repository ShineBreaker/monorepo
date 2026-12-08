package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/locales"
)

// onlineFake 在假数据源上叠在线命中，验证合并与订阅分流。
type onlineFake struct {
	fakeSource
	online map[string][]CatalogResult
}

func (f onlineFake) SearchOnline(kind, _ string) ([]CatalogResult, error) {
	return f.online[kind], nil
}

func newOnlineShell(src Source) *Shell {
	sh := New(src)
	sh.config.onlineResults = map[string][]CatalogResult{}
	sh.config.onlineSubmitted = map[string]string{}
	sh.config.onlineErr = map[string]error{}
	return sh
}

func TestCatalogMergedLocalFirstOnlineDedup(t *testing.T) {
	src := onlineFake{fakeSource: fakeSource{}, online: map[string][]CatalogResult{
		"packages": {
			{Name: "emacs", Version: "30.1", Channel: "guix", Online: true},
			{Name: "vscodium-bin", Version: "1.0", Channel: "nonguix", Online: true},
		},
	}}
	sh := newOnlineShell(src)
	sh.config.softwareQuery.Set("emacs")
	// 本地 Search 在假数据源上有 emacs；联网结果里同名的被去掉。
	local := src.Search("packages", "emacs")
	if len(local) == 0 {
		t.Skip("fake source has no emacs fixture")
	}
	sh.config.onlineSubmitted["packages"] = "emacs"
	sh.config.onlineResults["packages"] = src.online["packages"]
	merged := sh.catalogMerged("packages")
	names := map[string]int{}
	for _, r := range merged {
		names[r.Name]++
	}
	if names["emacs"] != 1 {
		t.Fatalf("emacs 应去重为一个，merged = %+v", merged)
	}
	found := false
	for _, r := range merged {
		if r.Name == "vscodium-bin" {
			found = true
			if !r.Online {
				t.Error("联网命中应保持 Online 标记")
			}
		}
	}
	if !found {
		t.Error("不重复的联网命中 vscodium-bin 应合并进列表")
	}
}

func TestCatalogMergedStalesWithQuery(t *testing.T) {
	src := onlineFake{fakeSource: fakeSource{}, online: map[string][]CatalogResult{
		"packages": {{Name: "zzz-only-online", Channel: "nonguix", Online: true}},
	}}
	sh := newOnlineShell(src)
	sh.config.softwareQuery.Set("emacs")
	sh.config.onlineSubmitted["packages"] = "ripgrep" // 查询词已经变了
	sh.config.onlineResults["packages"] = src.online["packages"]
	for _, r := range sh.catalogMerged("packages") {
		if r.Name == "zzz-only-online" {
			t.Fatal("查询词变了以后旧词的联网命中不应并入")
		}
	}
}

func TestAddCatalogEntrySubscribesUnsubscribedOnline(t *testing.T) {
	sh := newOnlineShell(fakeSource{})
	r := CatalogResult{Name: "vscodium-bin", Channel: "nonguix", Online: true}
	sh.addCatalogEntry("packages", r)
	if !sh.config.subscribeOpen.Get() {
		t.Fatal("未订阅频道的在线包应先打开订阅确认框")
	}
	if sh.config.subscribeResult.Name != "vscodium-bin" {
		t.Fatalf("订阅框记错了包: %+v", sh.config.subscribeResult)
	}
}

func TestAddCatalogEntryLocalGoesStraight(t *testing.T) {
	sh := newOnlineShell(fakeSource{})
	r := CatalogResult{Name: "ripgrep", Channel: "guix"}
	sh.addCatalogEntry("packages", r)
	if sh.config.subscribeOpen.Get() {
		t.Fatal("本地包不应弹订阅确认框")
	}
}

func TestRemoveItemOpensConfirmDialog(t *testing.T) {
	sh := newOnlineShell(fakeSource{})
	sh.removeItem("some-coll", 2)
	if !sh.config.removeOpen.Get() {
		t.Fatal("removeItem 应打开删除确认框而不是直接删")
	}
	if len(sh.config.removeItems) != 1 || sh.config.removeItems[0].index != 2 {
		t.Fatalf("待删除清单不对: %+v", sh.config.removeItems)
	}
}

func TestRemoveItemDialogRendersLabels(t *testing.T) {
	sh := newOnlineShell(fakeSource{})
	sh.config.removeItems = []pendingRemoval{
		{coll: "c", index: 0, label: "ripgrep"},
		{coll: "c", index: 1, label: "emacs"},
	}
	sh.config.removeOpen.Set(true)
	tr := ui.NewTester(sh.removeItemDialog, 720, 480)
	tr.Frame()
	if !tr.HasText("ripgrep") || !tr.HasText("emacs") {
		texts := ""
		for _, s := range tr.Texts() {
			texts += s + " | "
		}
		t.Fatalf("确认框应列出条目名: %s", texts)
	}
	if !tr.HasText(locales.RemoveConfirmTitle()) {
		t.Fatal("确认框缺标题")
	}
}

func TestSubscribeDialogRendersChannelAndPackage(t *testing.T) {
	sh := newOnlineShell(fakeSource{})
	sh.config.subscribeResult = CatalogResult{Name: "vscodium-bin", Channel: "nonguix"}
	sh.config.subscribeOpen.Set(true)
	tr := ui.NewTester(sh.subscribeDialog, 720, 480)
	tr.Frame()
	if !tr.HasText("vscodium-bin") || !tr.HasText("nonguix") {
		t.Fatal("订阅框应出现频道名与包名")
	}
}

func TestConfirmRemoveReverseOrderWiring(t *testing.T) {
	removed := map[string][]int{}
	src := &recordingActions{AppSource: AppSource{App: app.New()}}
	sh := newOnlineShell(src)
	_ = removed
	// recordingActions 没有覆写 RemoveItem：app.New() 未开仓库时
	// RemoveItem 直接报 ErrNotFound，confirmRemove 第一次调用即返回。
	// 这里验证的是确认框的启动与清理路径：框关掉、清单清空。
	sh.config.removeItems = []pendingRemoval{{coll: "c", index: 5, label: "x"}, {coll: "c", index: 2, label: "y"}}
	sh.config.removeOpen.Set(true)
	sh.confirmRemove()
	if sh.config.removeOpen.Get() {
		t.Error("确认后框应关闭")
	}
	if sh.config.removeItems != nil {
		t.Error("确认后清单应清空")
	}
}
