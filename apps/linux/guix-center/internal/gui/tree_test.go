// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/buildtree"
)

func guiTreeSnapshot() *buildtree.Snapshot {
	root := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system.drv"
	a := "/gnu/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-bash.drv"
	b := "/gnu/store/cccccccccccccccccccccccccccccccc-guix.drv"
	plan := &buildtree.Plan{
		Roots: []string{root},
		Nodes: map[string]*buildtree.Node{
			root: {ID: root, Name: "system", Inputs: []string{a, b}},
			a:    {ID: a, Name: "bash", Outputs: []string{"/gnu/store/dddddddddddddddddddddddddddddddd-bash"}},
			b:    {ID: b, Name: "guix", Outputs: []string{"/gnu/store/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee-guix"}},
		},
		Items: map[string]string{
			"/gnu/store/dddddddddddddddddddddddddddddddd-bash": a,
			"/gnu/store/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee-guix": b,
		},
	}
	tr := buildtree.NewTracker(plan)
	tr.Apply(buildtree.Event{Event: "build-started", DRV: root})
	tr.Apply(buildtree.Event{Event: "state", Builds: []buildtree.StateBuild{{DRV: root, Phase: "build", Percent: 30}}})
	tr.Apply(buildtree.Event{Event: "download-started", Item: "/gnu/store/dddddddddddddddddddddddddddddddd-bash", Size: 2000, Transferred: 500})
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
