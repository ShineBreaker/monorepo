// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package cli

import (
	"bytes"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/buildtree"
)

func testPlan() *buildtree.Plan {
	root := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system.drv"
	a := "/gnu/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-bash.drv"
	b := "/gnu/store/cccccccccccccccccccccccccccccccc-guix.drv"
	return &buildtree.Plan{
		Roots: []string{root},
		Nodes: map[string]*buildtree.Node{
			root: {ID: root, Name: "system", Inputs: []string{a, b}},
			a:    {ID: a, Name: "bash", Outputs: []string{"/gnu/store/" + "dddddddddddddddddddddddddddddddd" + "-bash"}},
			b:    {ID: b, Name: "guix", Outputs: []string{"/gnu/store/" + "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee" + "-guix"}},
		},
		Items: map[string]string{
			"/gnu/store/" + "dddddddddddddddddddddddddddddddd" + "-bash": a,
			"/gnu/store/" + "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee" + "-guix": b,
		},
	}
}

func TestRenderTerminalTree(t *testing.T) {
	plan := testPlan()
	tr := buildtree.NewTracker(plan)
	tr.Apply(buildtree.Event{Event: "build-started", DRV: plan.Roots[0]})
	tr.Apply(buildtree.Event{Event: "state", Builds: []buildtree.StateBuild{{DRV: plan.Roots[0], Phase: "build", Percent: 40}}})
	tr.Apply(buildtree.Event{Event: "download-started", Item: "/gnu/store/" + "dddddddddddddddddddddddddddddddd" + "-bash", Size: 1000, Transferred: 250})
	lines := renderTerminalTree(tr.Snapshot(), nil, false, 80, 24)
	joined := strings.Join(lines, "\n")
	if !strings.Contains(joined, "构建树") || !strings.Contains(joined, "system") || !strings.Contains(joined, "bash") {
		t.Fatalf("tree lines missing content:\n%s", joined)
	}
	if !strings.Contains(joined, "40%") || !strings.Contains(joined, "build") {
		t.Fatalf("progress detail missing:\n%s", joined)
	}
	if !strings.Contains(joined, "下载") {
		t.Fatalf("download detail missing:\n%s", joined)
	}
	for _, line := range lines {
		if displayWidthVisible(line) > 80 {
			t.Errorf("line wider than 80: %d %q", displayWidthVisible(line), line)
		}
	}
	// 折叠覆盖：根折叠后只剩根一行（加头部）。
	lines = renderTerminalTree(tr.Snapshot(), map[string]bool{plan.Roots[0]: false}, false, 80, 24)
	if len(lines) != 2 {
		t.Fatalf("collapsed root lines = %d: %v", len(lines), lines)
	}
	// 窄终端也不得让行超宽。
	lines = renderTerminalTree(tr.Snapshot(), nil, true, 40, 5)
	if len(lines) > 5 {
		t.Fatalf("window height exceeded: %d", len(lines))
	}
	for _, line := range lines {
		if displayWidthVisible(line) > 40 {
			t.Errorf("line wider than 40: %d %q", displayWidthVisible(line), line)
		}
	}
}

func TestTreeTerminalLiveRedraw(t *testing.T) {
	plan := testPlan()
	tr := buildtree.NewTracker(plan)
	tr.Apply(buildtree.Event{Event: "build-started", DRV: plan.Roots[0]})
	snap := tr.Snapshot()
	var buf bytes.Buffer
	term := newTreeTerminal(&buf, "always")
	term.OnTree("job-1", snap)
	if !term.active || !strings.Contains(buf.String(), "\x1b[?25l") {
		t.Fatalf("live start missing: %q", buf.String())
	}
	before := buf.Len()
	term.Write([]byte("求值输出行\n部分进度"))
	term.Write([]byte("\r\x1b[K进度完成\n"))
	if buf.Len() == before {
		t.Fatal("write produced no output")
	}
	out := buf.String()
	if !strings.Contains(out, "求值输出行") || !strings.Contains(out, "进度完成") {
		t.Fatalf("log lines missing:\n%s", out)
	}
	term.OnDone("job-1")
	out = buf.String()
	if !strings.Contains(out, "\x1b[?25h") {
		t.Fatalf("cursor restore missing:\n%q", out)
	}
	if term.active {
		t.Fatal("terminal still active after done")
	}
	// done 之后的写入直通，不再重绘。
	n := buf.Len()
	term.Write([]byte("后续行\n"))
	if !strings.HasSuffix(buf.String(), "后续行\n") || buf.Len() != n+len("后续行\n") {
		t.Fatalf("pass-through after done failed: %q", buf.String()[n:])
	}
}

func TestTreeTerminalNeverPassesThrough(t *testing.T) {
	var buf bytes.Buffer
	term := newTreeTerminal(&buf, "never")
	term.OnTree("j", buildtree.NewTracker(testPlan()).Snapshot())
	term.Write([]byte("hello\n"))
	term.OnDone("j")
	if buf.String() != "hello\n" {
		t.Fatalf("never mode should pass through, got %q", buf.String())
	}
}
