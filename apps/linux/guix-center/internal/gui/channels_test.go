package gui

import (
	"errors"
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/locales"
)

// renderChannelsTab 渲染频道页一帧并返回 tester。
func renderChannelsTab(t *testing.T, sh *Shell) *ui.Tester {
	t.Helper()
	sh.Navigate("/deploy/channels")
	tr := ui.NewTester(sh.View, 1208, 900)
	tr.Frame()
	return tr
}

// TestChannelsTabToolbar 频道页工具栏：更新、锁定与刷新缓存都在，
// 未勾选时保持清爽无冗长提示（勾选后按需显示已选计数）。
func TestChannelsTabToolbar(t *testing.T) {
	sh := New(fakeSource{})
	tr := renderChannelsTab(t, sh)
	for _, want := range []string{locales.ActionPull(), locales.ActionLockChannels(), locales.ActionRefreshCache()} {
		if !tr.HasText(want) {
			t.Fatalf("toolbar lacks %q; texts: %q", want, tr.Texts()[:12])
		}
	}
	if tr.HasText(locales.BatchSelectedHint("1")) {
		t.Errorf("unchecked toolbar should not show selection count")
	}
}

// TestChannelsTabRows 每个频道一行：勾选框与行内更新按钮都在；
// 已锁定和未声明的频道不能勾选。
func TestChannelsTabRows(t *testing.T) {
	sh := New(fakeSource{})
	tr := renderChannelsTab(t, sh)
	for _, name := range []string{"guix", "bluebox", "nonguix"} {
		if !tr.HasText(name) {
			t.Fatalf("channel row %q missing", name)
		}
	}
	// 行内更新按钮每行一个，禁用态也渲染灰掉的文本；锁定的 jeans 与
	// 未声明的 rosenthal 的禁用由接线测试覆盖。表格区从「操作」列头
	// 开始，五行五个刷新。
	texts := tr.Texts()
	at := -1
	for i, text := range texts {
		if text == locales.ColActions() {
			at = i
		}
	}
	if at < 0 {
		t.Fatalf("actions column missing; texts: %q", texts)
	}
	count := 0
	for _, text := range texts[at:] {
		if text == locales.ActionRefresh() {
			count++
		}
	}
	if count != 5 {
		t.Errorf("row refresh buttons = %d, want 5; texts: %q", count, texts)
	}
}

// TestChannelSelectionHint 勾选后工具栏按需显示已选计数，
// 取消勾选后自动收起。
func TestChannelSelectionHint(t *testing.T) {
	sh := New(fakeSource{})
	tr := renderChannelsTab(t, sh)
	if err := tr.Click("bluebox"); err != nil {
		t.Fatalf("click checkbox: %v", err)
	}
	tr.Frame()
	if !tr.HasText(locales.BatchSelectedHint("1")) {
		texts := tr.Texts()
		t.Fatalf("selected hint missing; sample: %q", texts)
	}
	if err := tr.Click("bluebox"); err != nil {
		t.Fatalf("uncheck: %v", err)
	}
	tr.Frame()
	if tr.HasText(locales.BatchSelectedHint("1")) {
		t.Errorf("selection hint should disappear after unchecking")
	}
}

// TestChannelPullSelection 勾选频道的批量更新把名字传给数据源：
// fake 源没有实现 Actions，壳层退回假作业；这里直接验证状态层的勾选语义。
func TestChannelPullSelection(t *testing.T) {
	sh := New(fakeSource{})
	sh.deploy.toggleChannel("bluebox")
	sh.deploy.toggleChannel("guix")
	if len(sh.deploy.chanSel) != 2 {
		t.Fatalf("chanSel = %v", sh.deploy.chanSel)
	}
	sh.deploy.toggleChannel("bluebox")
	if len(sh.deploy.chanSel) != 1 || sh.deploy.chanSel[0] != "guix" {
		t.Fatalf("after untoggle chanSel = %v", sh.deploy.chanSel)
	}
}

// TestChannelSelectionPrunedOnSnapshot 快照刷新后消失的频道从勾选里修剪，
// 还在的保留。
func TestChannelSelectionPrunedOnSnapshot(t *testing.T) {
	sh := New(fakeSource{})
	sh.deploy.chanSel = []string{"guix", "vanished"}
	sh.OnEvent(app.Event{Kind: app.SnapshotReady})
	if len(sh.deploy.chanSel) != 1 || sh.deploy.chanSel[0] != "guix" {
		t.Fatalf("chanSel after prune = %v", sh.deploy.chanSel)
	}
	if sig := sh.deploy.chanCheck("vanished"); sig.Peek() {
		t.Error("vanished channel still checked in its signal")
	}
}

// recordingActions 嵌完整的 AppSource（真 app，不开仓库），覆写
// PullChannels 与 RefreshIndexesJob 记录真实入参。嵌一层再加自己的
// 方法没有歧义：深度 0 的方法赢过深度 1 的。
type recordingActions struct {
	AppSource
	pullNames  []string
	pullCalls  int
	indexCalls int
	pullErr    error
}

func (r *recordingActions) PullChannels(names ...string) (string, error) {
	r.pullCalls++
	r.pullNames = append([]string(nil), names...)
	return "job-1", r.pullErr
}

func (r *recordingActions) RefreshIndexesJob() (string, error) {
	r.indexCalls++
	return "job-2", nil
}

// TestRefreshChannelWiring 行内刷新只更新这一个频道。
func TestRefreshChannelWiring(t *testing.T) {
	src := &recordingActions{AppSource: AppSource{App: app.New()}}
	sh := New(src)
	sh.refreshChannel("bluebox")
	if src.pullCalls != 1 || len(src.pullNames) != 1 || src.pullNames[0] != "bluebox" {
		t.Fatalf("pull calls = %d names = %v", src.pullCalls, src.pullNames)
	}
}

// TestPullWiringSelection 勾选的频道进 PullChannels；什么都不勾是全量。
func TestPullWiringSelection(t *testing.T) {
	src := &recordingActions{AppSource: AppSource{App: app.New()}}
	sh := New(src)
	sh.pull()
	if src.pullCalls != 1 || len(src.pullNames) != 0 {
		t.Fatalf("unchecked pull names = %v, want empty", src.pullNames)
	}
	sh.deploy.chanSel = []string{"guix", "nonguix"}
	sh.pull()
	if len(src.pullNames) != 2 || src.pullNames[0] != "guix" || src.pullNames[1] != "nonguix" {
		t.Fatalf("checked pull names = %v", src.pullNames)
	}
}

// TestRefreshIndexCacheWiring 缓存刷新按钮调用 RefreshIndexesJob；
// 同步校验错误上事件横幅。
func TestRefreshIndexCacheWiring(t *testing.T) {
	src := &recordingActions{AppSource: AppSource{App: app.New()}}
	sh := New(src)
	sh.refreshIndexCache()
	if src.indexCalls != 1 {
		t.Fatalf("index refresh calls = %d", src.indexCalls)
	}
	src.pullErr = errTest
	sh.refreshChannel("jeans")
	if sh.eventErr.Peek() == "" {
		t.Error("validation error should reach the event banner")
	}
}

// TestRefreshCacheDisabledHint 重建期间「刷新缓存」禁用，悬停提示说明
// 正在重建；空闲时没有提示。
func TestRefreshCacheDisabledHint(t *testing.T) {
	building := true
	src := uxDeploySource{indexBuilding: func() bool { return building }}
	sh := New(src)
	tr := renderChannelsTab(t, sh)
	if got, ok := buttonDescription(tr, locales.ActionRefreshCache()); !ok || got != locales.RefreshCacheBuildingHint() {
		t.Errorf("building tooltip = %q (%v), want %q", got, ok, locales.RefreshCacheBuildingHint())
	}
	if !buttonDisabled(tr, locales.ActionRefreshCache()) {
		t.Error("refresh cache button should be disabled while rebuilding")
	}
	building = false
	sh.OnEvent(app.Event{Kind: app.SnapshotReady})
	tr.Frame()
	if got, ok := buttonDescription(tr, locales.ActionRefreshCache()); !ok || got != "" {
		t.Errorf("idle tooltip = %q (%v), want empty", got, ok)
	}
	if buttonDisabled(tr, locales.ActionRefreshCache()) {
		t.Error("refresh cache button should be enabled once idle")
	}
}

// buttonDisabled 报告名字恰为 name 的按钮当前是否禁用。
func buttonDisabled(tr *ui.Tester, name string) bool {
	for _, info := range tr.AccessAll() {
		if info.Role == ui.RoleButton && info.Name == name {
			return info.Disabled
		}
	}
	return false
}

var errTest = errors.New("测试错误")
