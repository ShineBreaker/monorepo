// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"strings"
	"testing"
	"time"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/buildtree"
)

func guiTreeSnapshot() *buildtree.Snapshot {
	return guiTreeSnapshotWith(30, 500)
}

// guiTreeSnapshotWith 生成可调进度的快照：system 构建中 rootPercent，
// bash 下载进度按 transferred/2000 计算。
func guiTreeSnapshotWith(rootPercent int, transferred int64) *buildtree.Snapshot {
	root := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system.drv"
	a := "/gnu/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-bash.drv"
	b := "/gnu/store/cccccccccccccccccccccccccccccccc-guix.drv"
	bashOut := "/gnu/store/dddddddddddddddddddddddddddddddd-bash"
	plan := &buildtree.Plan{
		Roots: []string{root},
		Nodes: map[string]*buildtree.Node{
			root: {ID: root, Name: "system", Inputs: []string{a, b}},
			a:    {ID: a, Name: "bash", Outputs: []string{bashOut}},
			b:    {ID: b, Name: "guix", Outputs: []string{"/gnu/store/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee-guix"}},
		},
		Items: map[string]string{
			bashOut: a,
			"/gnu/store/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee-guix": b,
		},
	}
	tr := buildtree.NewTracker(plan)
	tr.Apply(buildtree.Event{Event: "build-started", DRV: root})
	tr.Apply(buildtree.Event{Event: "state", Builds: []buildtree.StateBuild{{DRV: root, Phase: "build", Percent: rootPercent}}})
	tr.Apply(buildtree.Event{Event: "download-started", Item: bashOut, Size: 2000})
	tr.Apply(buildtree.Event{Event: "state", Downloads: []buildtree.StateDownload{{Item: bashOut, Size: 2000, Transferred: transferred}}})
	return tr.Snapshot()
}

func TestJobPanelRendersBuildTree(t *testing.T) {
	sh := New(fakeSource{})
	snap := guiTreeSnapshot()
	sh.job.Set(&JobLine{ID: "j-tree", Title: "构建", State: "running", Tree: snap})
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 900, 420)
	for _, want := range []string{"构建树", "日志", "bash", "system"} {
		if !tt.HasText(want) {
			t.Fatalf("tree panel missing %q: %v", want, tt.Texts())
		}
	}
	out := strings.Join(tt.Texts(), "\n")
	if !strings.Contains(out, "构建中") || !strings.Contains(out, "下载") {
		t.Fatalf("tree panel missing status text:\n%s", out)
	}
	if sh.jobTab.Peek() != "" {
		t.Fatalf("default tab = %q, want empty (tree by default)", sh.jobTab.Peek())
	}
	// 切到日志页仍然渲染作业面板，不崩。
	sh.jobTab.Set("log")
	tt.Frame()
	// 折叠根节点后行内容变少，状态覆盖表工作。
	sh.jobTab.Set("tree")
	sh.treeOverrides = map[string]bool{snap.Roots[0]: false}
	sh.treeRev.Update(func(n int) int { return n + 1 })
	tt.Frame()
	if !tt.HasText("system") {
		t.Fatalf("collapsed root row missing: %v", tt.Texts())
	}
}

func TestTreeSummary(t *testing.T) {
	snap := guiTreeSnapshot()
	got := treeSummary(snap)
	if !strings.Contains(got, "构建中 1") || !strings.Contains(got, "下载 1") || !strings.Contains(got, "等待 1") {
		t.Fatalf("summary = %q", got)
	}
	if d := treeRowDetail(buildtree.NodeView{Status: buildtree.Building, Percent: 40, Phase: "build"}); d != "构建中 40% · build" {
		t.Fatalf("detail = %q", d)
	}
	if d := treeRowDetail(buildtree.NodeView{Status: buildtree.Downloading, Size: 100, Progress: 0.5}); d != "下载 50%" {
		t.Fatalf("download detail = %q", d)
	}
}

// treeTestSource 把作业放在数据源里，模拟真实 App 发布树快照的路径：
// 快照写回作业后 OnEvent 推 srcRev，面板从数据源读到新树。
type treeTestSource struct {
	fakeSource
	job *JobLine
}

func (s *treeTestSource) Jobs() []JobLine {
	if s.job == nil {
		return nil
	}
	return []JobLine{*s.job}
}

func (s *treeTestSource) Cancel(string) {}

// guiTreeManySnapshot 生成一棵根加 n 个叶子的树，用于滚动与快照刷新测试。
// done 为真时根节点已完成，让同一次刷新同时带回状态与摘要变化。
func guiTreeManySnapshot(n int, done bool) *buildtree.Snapshot {
	root := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system.drv"
	plan := &buildtree.Plan{
		Roots: []string{root},
		Nodes: map[string]*buildtree.Node{root: {ID: root, Name: "system"}},
		Items: map[string]string{},
	}
	for i := 0; i < n; i++ {
		name := fmt.Sprintf("pkg-%02d", i)
		id := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-" + name + ".drv"
		out := "/gnu/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-" + name
		plan.Nodes[root].Inputs = append(plan.Nodes[root].Inputs, id)
		plan.Nodes[id] = &buildtree.Node{ID: id, Name: name, Outputs: []string{out}}
		plan.Items[out] = id
	}
	tr := buildtree.NewTracker(plan)
	if done {
		tr.Apply(buildtree.Event{Event: "build-started", DRV: root})
		tr.Apply(buildtree.Event{Event: "build-succeeded", DRV: root})
	}
	return tr.Snapshot()
}

// visibleTreeRows 返回当前实际显示在视口内的树行名字与边界。
func visibleTreeRows(tt *ui.Tester) map[string]ui.Rect {
	out := map[string]ui.Rect{}
	for _, a := range tt.AccessAll() {
		if a.Role == ui.RoleListItem && a.Name != "" && a.Bounds.W > 0 && a.Bounds.H > 0 {
			out[a.Name] = a.Bounds
		}
	}
	return out
}

// TestJobTreeKeepsScrollAcrossSnapshots 钉住构建树的挂载身份：树快照
// 事件只更新行内容，不重建列表；用户滚到中段后连发多次快照仍留在原位，
// 不会滚回顶、也不会因行重建重复播放入场与悬停动效。
func TestJobTreeKeepsScrollAcrossSnapshots(t *testing.T) {
	src := &treeTestSource{job: &JobLine{ID: "j-tree", Title: "构建", State: "running", Tree: guiTreeManySnapshot(40, false)}}
	sh := New(src)
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 900, 520)
	var list ui.AccessInfo
	for _, a := range tt.AccessAll() {
		if a.Role == ui.RoleList {
			list = a
			break
		}
	}
	if list.Bounds.W == 0 || list.Bounds.H == 0 {
		t.Fatalf("tree list not found in access tree")
	}
	p := ui.Point{X: list.Bounds.X + list.Bounds.W/2, Y: list.Bounds.Y + list.Bounds.H/2}
	tt.Scroll(p, 0, 200)
	if rows := visibleTreeRows(tt); rows["system"].H > 0 {
		t.Fatalf("scroll did not move the tree list: rows = %+v", rows)
	}
	if rows := visibleTreeRows(tt); rows["pkg-10"].H == 0 {
		t.Fatalf("scrolled tree should show pkg-10: rows = %+v", rows)
	}
	for i := 0; i < 5; i++ {
		src.job.Tree = guiTreeManySnapshot(40, i == 4)
		sh.OnEvent(app.Event{Kind: app.JobTree, ID: "j-tree", Tree: src.job.Tree})
		tt.Frame()
	}
	rows := visibleTreeRows(tt)
	if rows["system"].H > 0 {
		t.Fatalf("tree snapshot event reset the list scroll to top: rows = %+v", rows)
	}
	if rows["pkg-10"].H == 0 {
		t.Fatalf("tree snapshot event lost the scrolled viewport: rows = %+v", rows)
	}
	if !tt.HasText("完成 1") {
		t.Fatalf("tree summary did not follow the new snapshot: %q", tt.Texts())
	}
}

// TestTreeListRowsStableAcrossProgress 钉住进度刷新不改行 item：节点百分比
// 与下载进度变化时 treeListRow 保持不变，ui.List 保留行与悬停动画；最新进度
// 由行内文本绑定读取 treeRowDetail 更新。
func TestTreeListRowsStableAcrossProgress(t *testing.T) {
	root := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system.drv"
	a := "/gnu/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-bash.drv"
	bashOut := "/gnu/store/dddddddddddddddddddddddddddddddd-bash"
	plan := &buildtree.Plan{
		Roots: []string{root},
		Nodes: map[string]*buildtree.Node{
			root: {ID: root, Name: "system", Inputs: []string{a}},
			a:    {ID: a, Name: "bash", Outputs: []string{bashOut}},
		},
		Items: map[string]string{bashOut: a},
	}
	tr := buildtree.NewTracker(plan)
	tr.Apply(buildtree.Event{Event: "build-started", DRV: root})
	tr.Apply(buildtree.Event{Event: "download-started", Item: bashOut, Size: 1000, Transferred: 100})
	first := treeListRows(tr.Snapshot(), nil)
	tr.Apply(buildtree.Event{Event: "state",
		Builds:    []buildtree.StateBuild{{DRV: root, Phase: "build", Percent: 10}},
		Downloads: []buildtree.StateDownload{{Item: bashOut, Size: 1000, Transferred: 200}},
	})
	tr.Apply(buildtree.Event{Event: "state",
		Builds:    []buildtree.StateBuild{{DRV: root, Phase: "build", Percent: 90}},
		Downloads: []buildtree.StateDownload{{Item: bashOut, Size: 1000, Transferred: 900}},
	})
	second := treeListRows(tr.Snapshot(), nil)
	if len(first) != len(second) {
		t.Fatalf("rows = %d, want %d", len(second), len(first))
	}
	for i := range first {
		if first[i] != second[i] {
			t.Fatalf("row %d changed with progress: %+v -> %+v", i, first[i], second[i])
		}
	}
	snap := tr.Snapshot()
	if d := treeRowDetail(snap.Nodes[root]); d != "构建中 90% · build" {
		t.Fatalf("live detail = %q", d)
	}
	if d := treeRowDetail(snap.Nodes[a]); d != "下载 90%" {
		t.Fatalf("live download detail = %q", d)
	}
}

// TestJobTreeDetailFollowsProgress 验证行内进度文本随快照更新，不靠重建行。
func TestJobTreeDetailFollowsProgress(t *testing.T) {
	src := &treeTestSource{job: &JobLine{ID: "j-tree", Title: "构建", State: "running", Tree: guiTreeSnapshotWith(30, 500)}}
	sh := New(src)
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 900, 420)
	if !tt.HasText("构建中 30% · build") || !tt.HasText("下载 25%") {
		t.Fatalf("initial tree details missing: %q", tt.Texts())
	}
	src.job.Tree = guiTreeSnapshotWith(80, 1600)
	sh.OnEvent(app.Event{Kind: app.JobTree, ID: "j-tree", Tree: src.job.Tree})
	tt.Frame()
	if !tt.HasText("构建中 80% · build") || !tt.HasText("下载 80%") {
		t.Fatalf("tree details did not follow progress: %q", tt.Texts())
	}
	if tt.HasText("下载 25%") {
		t.Fatalf("stale download percentage kept: %q", tt.Texts())
	}
}

// TestJobHeaderFollowsState 验证头部内容、页签与操作按钮随作业绑定刷新，
// 而不是整块重建；日志行的连续到来只更新详情与树内容。
func TestJobHeaderFollowsState(t *testing.T) {
	src := &treeTestSource{job: &JobLine{ID: "job-tree", Title: "重建系统", State: "running", Detail: "第一行"}}
	sh := New(src)
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 900, 320)
	if !tt.HasText("第一行") || !tt.HasText("取消") {
		t.Fatalf("running header missing title/detail/cancel: %q", tt.Texts())
	}
	src.job.Detail = "第二行"
	sh.OnEvent(app.Event{Kind: app.JobLines})
	tt.Frame()
	if !tt.HasText("第二行") || tt.HasText("第一行") {
		t.Fatalf("header detail did not follow JobLines: %q", tt.Texts())
	}
	src.job.Tree = guiTreeSnapshot()
	src.job.Detail = ""
	sh.OnEvent(app.Event{Kind: app.JobTree, ID: "job-tree", Tree: src.job.Tree})
	tt.Frame()
	if !tt.HasText("构建树") || !tt.HasText("日志") || tt.HasText("第二行") {
		t.Fatalf("tree tabs did not appear or detail stayed: %q", tt.Texts())
	}
	if err := tt.Click("日志"); err != nil {
		t.Fatalf("click log tab: %v", err)
	}
	tt.Frame()
	if sh.jobTab.Peek() != "log" {
		t.Fatalf("jobTab = %q, want log", sh.jobTab.Peek())
	}
	src.job.State = "done"
	sh.OnEvent(app.Event{Kind: app.JobDone})
	tt.Frame()
	if !tt.HasText("关闭") || tt.HasText("取消") {
		t.Fatalf("finished header actions wrong: %q", tt.Texts())
	}
}

// treeIconPixels 取一行左侧图标区域的像素，用于断言工作态图标真的在动。
func treeIconPixels(tt *ui.Tester, row ui.Rect) string {
	img := tt.Image()
	x0, x1 := int(row.X)+8, int(row.X)+80
	y0, y1 := int(row.Y)+6, int(row.Y)+26
	buf := make([]byte, 0, (x1-x0)*(y1-y0)*4)
	for y := y0; y < y1; y++ {
		for x := x0; x < x1; x++ {
			r, g, b, a := img.At(x, y).RGBA()
			buf = append(buf, byte(r>>8), byte(g>>8), byte(b>>8), byte(a>>8))
		}
	}
	return string(buf)
}

// TestTreeWorkingIconsAnimate 钉住构建中与下载中的状态图标在执行帧时钟下
// 持续动起来：旋转的加载图标与上下轻浮的下载图标在 300ms 后画面均变化。
func TestTreeWorkingIconsAnimate(t *testing.T) {
	sh := New(fakeSource{})
	sh.job.Set(&JobLine{ID: "j-tree", Title: "构建", State: "running", Tree: guiTreeSnapshot()})
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 900, 420)
	rows := visibleTreeRows(tt)
	for _, name := range []string{"system", "bash"} {
		if rows[name].W == 0 {
			t.Fatalf("row %q not visible: %+v", name, rows)
		}
	}
	before := map[string]string{}
	for _, name := range []string{"system", "bash"} {
		before[name] = treeIconPixels(tt, rows[name])
	}
	tt.Advance(300 * time.Millisecond)
	after := visibleTreeRows(tt)
	for _, name := range []string{"system", "bash"} {
		if got := treeIconPixels(tt, after[name]); got == before[name] {
			t.Errorf("working icon %q did not animate", name)
		}
	}
}
