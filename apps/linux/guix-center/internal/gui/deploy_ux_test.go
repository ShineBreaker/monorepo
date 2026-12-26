// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/locales"
)

// uxDeploySource 在假数据源上叠部署页的边缘态：未部署的概览、更长的
// 快照链、锁定提交漂移的频道、可控的在线检索。没设的钩子沿用 fakeSource。
type uxDeploySource struct {
	fakeSource
	overview      func() Overview
	snapshots     func() ([]deploy.Commit, error)
	history       func() []HistoryRow
	channels      func() []ChannelRow
	find          func(string) ([]catalog.Channel, error)
	indexBuilding func() bool
}

func (u uxDeploySource) Overview() Overview {
	if u.overview != nil {
		return u.overview()
	}
	return u.fakeSource.Overview()
}

func (u uxDeploySource) Snapshots() ([]deploy.Commit, error) {
	if u.snapshots != nil {
		return u.snapshots()
	}
	return u.fakeSource.Snapshots()
}

func (u uxDeploySource) History(layer guixstate.Layer) []HistoryRow {
	if u.history != nil {
		return u.history()
	}
	return u.fakeSource.History(layer)
}

func (u uxDeploySource) Channels() []ChannelRow {
	if u.channels != nil {
		return u.channels()
	}
	return u.fakeSource.Channels()
}

func (u uxDeploySource) FindChannels(q string) ([]catalog.Channel, error) {
	if u.find != nil {
		return u.find(q)
	}
	return u.fakeSource.FindChannels(q)
}

func (u uxDeploySource) IndexesBuilding() bool {
	if u.indexBuilding != nil {
		return u.indexBuilding()
	}
	return u.fakeSource.IndexesBuilding()
}

// renderDeploy 渲染部署页某条路径一帧。
func renderDeploy(t *testing.T, sh *Shell, path string) *ui.Tester {
	t.Helper()
	sh.Navigate(path)
	tr := ui.NewTester(sh.View, 1208, 900)
	tr.Frame()
	return tr
}

// wantTexts 断言窗口显示每一项。
func wantTexts(t *testing.T, tr *ui.Tester, wants ...string) {
	t.Helper()
	for _, want := range wants {
		if !tr.HasText(want) {
			t.Errorf("missing %q; texts: %q", want, tr.Texts())
		}
	}
}

// clickButton 点击主内容区里名字以 label 开头的按钮：顶部页签与侧栏可能
// 有同名入口，按位置取最靠右的那个，确保点的是页面里的控件。
func clickButton(t *testing.T, tr *ui.Tester, label string) {
	t.Helper()
	var best ui.AccessInfo
	for _, info := range tr.AccessAll() {
		if info.Role == ui.RoleButton && strings.HasPrefix(info.Name, label) && info.Bounds.W > 0 && (best.Name == "" || info.Bounds.X > best.Bounds.X) {
			best = info
		}
	}
	if best.Name == "" {
		t.Fatalf("button %q not found", label)
	}
	tr.ClickAt(ui.Point{X: best.Bounds.X + best.Bounds.W/2, Y: best.Bounds.Y + best.Bounds.H/2})
}

// buttonDescription 返回名字恰为 name 的按钮的无障碍描述（Tooltip）。
func buttonDescription(tr *ui.Tester, name string) (string, bool) {
	for _, info := range tr.AccessAll() {
		if info.Role == ui.RoleButton && info.Name == name {
			return info.Description, true
		}
	}
	return "", false
}

// typeChannelQuery 走用户路径提交在线频道检索：点进查询框、打字、回车。
func typeChannelQuery(t *testing.T, tr *ui.Tester, q string) {
	t.Helper()
	for _, info := range tr.AccessAll() {
		if info.Role == ui.RoleTextField && strings.Contains(info.Placeholder, "频道名") {
			tr.ClickAt(ui.Point{X: info.Bounds.X + info.Bounds.W/2, Y: info.Bounds.Y + info.Bounds.H/2})
			tr.Type(q)
			tr.Key(0, ui.KeyEnter)
			tr.Frame()
			return
		}
	}
	t.Fatalf("channel query field not found")
}

// TestDeployOverviewZeroTime 没读到已部署世代时，Hero 卡不说「第 0 代」
// 也不显示 0001 年的时间。
func TestDeployOverviewZeroTime(t *testing.T) {
	sh := New(uxDeploySource{overview: func() Overview {
		ov := fakeSource{}.Overview()
		ov.SystemNumber, ov.SystemTime = 0, time.Time{}
		return ov
	}})
	tr := renderDeploy(t, sh, "/deploy")
	wantTexts(t, tr, "尚未部署系统世代", "尚未检测到已部署世代时间")
	if tr.HasText("0001-01-01") || tr.HasText("第 0 代") {
		t.Errorf("zero overview leaked placeholder values; texts: %q", tr.Texts())
	}
}

// TestDeployIntentBannerPriority 意图横条只出一条，频道锁漂移压过未提交
// 改动；两者都没有时给快捷意图行。
func TestDeployIntentBannerPriority(t *testing.T) {
	cases := []struct {
		name         string
		differs      bool
		pending      int
		uncommitted  int
		want, hidden string
	}{
		{"drift", true, 0, 1, "前往频道页", "去暂存并提交"},
		{"uncommitted", false, 0, 1, "去暂存并提交", "前往频道页"},
		{"clean", false, 0, 0, "添加软件", "去暂存并提交"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			sh := New(uxDeploySource{overview: func() Overview {
				ov := fakeSource{}.Overview()
				ov.GuixRevisionDiffers, ov.PendingCount, ov.Uncommitted = tc.differs, tc.pending, tc.uncommitted
				return ov
			}})
			tr := renderDeploy(t, sh, "/deploy")
			wantTexts(t, tr, tc.want)
			if tr.HasText(tc.hidden) {
				t.Errorf("banner %q should be hidden; texts: %q", tc.hidden, tr.Texts())
			}
		})
	}
}

// TestDeployPendingPreview 待应用时 Hero 卡内嵌语义摘要，完整差异跳文件页。
func TestDeployPendingPreview(t *testing.T) {
	sh := New(fakeSource{})
	tr := renderDeploy(t, sh, "/deploy")
	wantTexts(t, tr, "本次应用将更改", "查看完整差异")
	if err := tr.Click("查看完整差异"); err != nil {
		t.Fatalf("click: %v", err)
	}
	if got := sh.router.Path(); got != "/config/files" {
		t.Errorf("path = %q, want /config/files", got)
	}
}

// TestApplyHomeDialogExplainsEmbeddedHome 钉住内嵌 Home 的「仅应用 Home」
// 确认框：Home 随系统一起激活，没有单独的待应用对比，确认框说明这一点，
// 不冒充「没有变化」。
func TestApplyHomeDialogExplainsEmbeddedHome(t *testing.T) {
	root := t.TempDir()
	files := map[string]string{
		"config.scm": `(use-modules (gnu) (gnu services))
(load "home.scm")
(define %system-home-service
  (list (service guix-home-service-type (list (list "alice" %home)))))
(operating-system
 (host-name "h")
 (services (list %system-home-service)))
`,
		"home.scm": `(use-modules (gnu home))
(define %home (home-environment (packages (list "hello"))))
%home
`,
	}
	for name, text := range files {
		if err := os.WriteFile(filepath.Join(root, name), []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	src := &AppSource{App: openDemoApp(t, root)}
	if !src.EmbeddedHome() {
		t.Fatal("EmbeddedHome = false, want true for shared home.scm")
	}
	sh := New(src)
	tr := renderDeploy(t, sh, "/deploy")
	sh.openApply(true)
	tr.Frame()
	wantTexts(t, tr, locales.ApplyHomeEmbedded())
	if tr.HasText(locales.SemNoChanges()) {
		t.Errorf("内嵌的 Home 没有单独的对比，确认框不该说没有变化; texts: %q", tr.Texts())
	}
}

// TestDeployStatTilesNavigate 四张指标卡整卡可点，各去各的页面。
func TestDeployStatTilesNavigate(t *testing.T) {
	cases := []struct{ tile, path string }{
		{locales.TileChannels(), "/deploy/channels"},
		{locales.TileStore(), "/deploy/maintenance"},
		{locales.TileRepo(), "/config/files"},
		{locales.TileElevation(), "/settings"},
	}
	for _, tc := range cases {
		t.Run(tc.tile, func(t *testing.T) {
			sh := New(fakeSource{})
			tr := renderDeploy(t, sh, "/deploy")
			clickButton(t, tr, tc.tile)
			if got := sh.router.Path(); got != tc.path {
				t.Errorf("path after clicking %q = %q, want %q", tc.tile, got, tc.path)
			}
		})
	}
}

// TestEditHistoryCollapsesToFive 编辑历史默认只列最近 5 条，展开后全部可见
// 且可收起；fake 源不是 Git 仓库，恢复落到确认框。
func TestEditHistoryCollapsesToFive(t *testing.T) {
	snaps := make([]deploy.Commit, 8)
	for i := range snaps {
		snaps[i] = deploy.Commit{Hash: fmt.Sprintf("hash%d", i), Subject: fmt.Sprintf("编辑第 %d 次", i+1)}
	}
	sh := New(uxDeploySource{snapshots: func() ([]deploy.Commit, error) { return snaps, nil }})
	tr := renderDeploy(t, sh, "/deploy/history")
	wantTexts(t, tr, "编辑第 5 次", "展开全部 8 条快照")
	if tr.HasText("编辑第 6 次") {
		t.Errorf("6th snapshot should be folded; texts: %q", tr.Texts())
	}
	if err := tr.Click("展开全部 8 条快照"); err != nil {
		t.Fatalf("expand: %v", err)
	}
	tr.Frame()
	wantTexts(t, tr, "编辑第 8 次", "收起快照")
	if tr.HasText("展开全部") {
		t.Errorf("expand toggle should turn into collapse; texts: %q", tr.Texts())
	}
	if err := tr.Click("收起快照"); err != nil {
		t.Fatalf("collapse: %v", err)
	}
	tr.Frame()
	if tr.HasText("编辑第 6 次") || !tr.HasText("编辑第 5 次") {
		t.Errorf("collapse should show the latest five again; texts: %q", tr.Texts())
	}
	if err := tr.Click(locales.ActionRestore()); err != nil {
		t.Fatalf("restore: %v", err)
	}
	if !sh.deploy.restoreOpen.Get() || sh.deploy.restoreHash != snaps[0].Hash {
		t.Errorf("non-Git restore should open the confirm dialog for %q", snaps[0].Hash)
	}
}

// TestEditHistoryEmptyState 没有快照时说明每次编辑自动入链。
func TestEditHistoryEmptyState(t *testing.T) {
	sh := New(uxDeploySource{snapshots: func() ([]deploy.Commit, error) { return nil, nil }})
	tr := renderDeploy(t, sh, "/deploy/history")
	wantTexts(t, tr, locales.NoEditHistoryHint(), "可随时恢复到任意一版")
}

// TestHistoryEmptyState 没读到世代时给前往部署的出口。
func TestHistoryEmptyState(t *testing.T) {
	sh := New(uxDeploySource{history: func() []HistoryRow { return nil }})
	tr := renderDeploy(t, sh, "/deploy/history")
	wantTexts(t, tr, locales.NoGenerations(), "前往应用部署")
	if err := tr.Click("前往应用部署"); err != nil {
		t.Fatalf("click: %v", err)
	}
	if got := sh.router.Path(); got != "/deploy" {
		t.Errorf("path = %q, want /deploy", got)
	}
}

// TestGenerationSelectionHints 勾选提示跟着选中项变：0 个讲规则，当前代
// 讲不可回滚，1 个讲可回滚，2 个讲对比；禁用按钮的 Tooltip 说明激活条件。
func TestGenerationSelectionHints(t *testing.T) {
	sh := New(fakeSource{})
	tr := renderDeploy(t, sh, "/deploy/history")
	const none = "勾选 1 个历史世代可回滚，勾选 2 个世代可对比配置差异"
	wantTexts(t, tr, none)
	for name, want := range map[string]string{
		locales.ActionCompare():  "勾选 2 个世代后可对比配置与频道差异",
		locales.ActionRollback(): "勾选 1 个非当前运行的世代后可回滚",
	} {
		if got, ok := buttonDescription(tr, name); !ok || got != want {
			t.Errorf("%s tooltip = %q (%v), want %q", name, got, ok, want)
		}
	}
	if err := tr.Click("813"); err != nil {
		t.Fatalf("check current: %v", err)
	}
	tr.Frame()
	wantTexts(t, tr, "当前运行世代不可回滚，再勾选 1 个世代即可对比")
	if err := tr.Click("813"); err != nil {
		t.Fatalf("uncheck current: %v", err)
	}
	tr.Frame()
	if !tr.HasText(none) {
		t.Fatalf("hint should return to the rule; texts: %q", tr.Texts())
	}
	for _, n := range []string{"812", "811"} {
		if err := tr.Click(n); err != nil {
			t.Fatalf("check %s: %v", n, err)
		}
		tr.Frame()
	}
	wantTexts(t, tr, "已选世代 #812 与 #811：点击「对比」查看配置与频道差异")
	if err := tr.Click("811"); err != nil {
		t.Fatalf("uncheck 811: %v", err)
	}
	tr.Frame()
	wantTexts(t, tr, "已选世代 #812：可点击回滚，或再勾选 1 个世代对比")
}

// TestChannelDriftBanner 有频道的锁定提交与已部署提交不一致时，频道页顶部
// 出横条并给「锁定当前频道」；全部一致时不出现。
func TestChannelDriftBanner(t *testing.T) {
	drift := fakeSource{}.Channels()
	drift[0].Locked = "5cea8de"
	for _, tc := range []struct {
		name    string
		rows    []ChannelRow
		present bool
	}{
		{"drift", drift, true},
		{"aligned", nil, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			src := uxDeploySource{}
			if tc.rows != nil {
				src.channels = func() []ChannelRow { return tc.rows }
			}
			tr := renderDeploy(t, New(src), "/deploy/channels")
			if got := tr.HasText("频道锁与当前部署不一致"); got != tc.present {
				t.Errorf("banner present = %v, want %v; texts: %q", got, tc.present, tr.Texts())
			}
			if tc.present && !tr.HasText("锁定当前频道") {
				t.Errorf("drift banner lacks the lock action")
			}
		})
	}
}

// TestChannelSearchFailureRetry 检索失败给出原因与「重试」，重试再查一次。
func TestChannelSearchFailureRetry(t *testing.T) {
	calls := 0
	sh := New(uxDeploySource{find: func(string) ([]catalog.Channel, error) {
		calls++
		return nil, errors.New("网络不可达")
	}})
	tr := renderDeploy(t, sh, "/deploy/channels")
	typeChannelQuery(t, tr, "nonguix")
	if calls != 1 {
		t.Fatalf("search calls = %d, want 1", calls)
	}
	wantTexts(t, tr, "在线频道检索失败", "网络不可达")
	if err := tr.Click("重试"); err != nil {
		t.Fatalf("retry: %v", err)
	}
	if calls != 2 {
		t.Errorf("retry should search again, calls = %d", calls)
	}
}

// TestChannelSearchEmpty 无命中时给清空搜索的出口，清空后结果区收起。
func TestChannelSearchEmpty(t *testing.T) {
	sh := New(uxDeploySource{find: func(string) ([]catalog.Channel, error) { return nil, nil }})
	tr := renderDeploy(t, sh, "/deploy/channels")
	typeChannelQuery(t, tr, "zzz")
	wantTexts(t, tr, "未找到匹配的社区频道")
	if err := tr.Click("清空搜索"); err != nil {
		t.Fatalf("clear: %v", err)
	}
	tr.Frame()
	st := &sh.deploy.channels
	if st.query.Get() != "" || st.submitted != "" {
		t.Errorf("query/submitted = %q/%q after clear, want both empty", st.query.Get(), st.submitted)
	}
	if tr.HasText("未找到匹配的社区频道") {
		t.Errorf("empty state should go with the query; texts: %q", tr.Texts())
	}
}

// TestMaintenanceImpactNotes 三个维护动作简明说明影响范围、特权边界与可恢复性。
func TestMaintenanceImpactNotes(t *testing.T) {
	tr := renderDeploy(t, New(fakeSource{}), "/deploy/maintenance")
	wantTexts(t, tr,
		"回收不再被任何世代引用的构建产物（需要管理员认证）。",
		"删除早于 30 天的旧世代（不可回滚，需要管理员认证）。",
		"按规范格式化全部受管配置并自动留存快照，可随时恢复。",
	)
}
