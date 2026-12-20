// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package buildtree

import (
	"errors"
	"strings"
	"testing"
)

const (
	hA = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
	hB = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
	hC = "cccccccccccccccccccccccccccccccc"
	hD = "dddddddddddddddddddddddddddddddd"
)

func drvPath(name string) string { return "/gnu/store/" + hA + "-" + name + ".drv" }
func outPath(name string) string { return "/gnu/store/" + hB + "-" + name }

func drvText(outputs []string, inputs []string) string {
	var outParts []string
	for _, o := range outputs {
		outParts = append(outParts, `("out","`+o+`","","")`)
	}
	var inParts []string
	for _, in := range inputs {
		inParts = append(inParts, `("`+in+`",["out"])`)
	}
	return `Derive([` + strings.Join(outParts, ",") + `],[` + strings.Join(inParts, ",") + `],["/gnu/store/` + hC + `-builder"],"x86_64-linux","/gnu/store/` + hC + `-bash/bin/bash",["-c","echo hi"],[("LC_ALL","C")])`
}

func TestParseDrv(t *testing.T) {
	gotOut, gotIn, err := ParseDrv([]byte(drvText([]string{"a", "b"}, []string{"/gnu/store/x.drv", "/gnu/store/y.drv"})))
	if err != nil {
		t.Fatal(err)
	}
	if strings.Join(gotOut, ",") != "a,b" {
		t.Fatalf("outputs = %v", gotOut)
	}
	if strings.Join(gotIn, ",") != "/gnu/store/x.drv,/gnu/store/y.drv" {
		t.Fatalf("inputs = %v", gotIn)
	}
}

func TestParseDrvRealGuixFormat(t *testing.T) {
	text := `Derive([("out","/gnu/store/` + hB + `-foo","","")],[("/gnu/store/` + hA + `-bash.drv",["out"])],[],` +
		`"x86_64-linux","/bin/sh",[],[])`
	outs, ins, err := ParseDrv([]byte(text))
	if err != nil {
		t.Fatal(err)
	}
	if len(outs) != 1 || outs[0] != "/gnu/store/"+hB+"-foo" {
		t.Fatalf("outputs = %q", outs)
	}
	if len(ins) != 1 || ins[0] != "/gnu/store/"+hA+"-bash.drv" {
		t.Fatalf("inputs = %q", ins)
	}
}

func TestParseDrvEscapes(t *testing.T) {
	text := `Derive([("out",["/gnu/store/` + hB + `-a\"b"],"","")],[("/gnu/store/` + hA + `-x.drv",["out"])],` +
		`["/gnu/store/` + hC + `-builder"],"x86_64-linux","/bin/bash",["-c","printf \"hi\\\\n\""],[])`
	outs, ins, err := ParseDrv([]byte(text))
	if err != nil {
		t.Fatal(err)
	}
	if len(outs) != 1 || !strings.Contains(outs[0], `a"b`) {
		t.Fatalf("outputs = %q", outs)
	}
	if len(ins) != 1 || !strings.HasSuffix(ins[0], "-x.drv") {
		t.Fatalf("inputs = %q", ins)
	}
}

func TestParseDrvRejectsNonDerive(t *testing.T) {
	if _, _, err := ParseDrv([]byte("Nope([])")); err == nil {
		t.Fatal("want an error")
	}
	if _, _, err := ParseDrv([]byte(`Derive([],`)); err == nil {
		t.Fatal("want an error on truncated text")
	}
}

func TestLoadPlanPrunesPresentOutputs(t *testing.T) {
	root := drvPath("system")
	child := drvPath("child")
	leaf := drvPath("leaf")
	present := drvPath("present")
	missingOut := outPath("root")
	files := map[string]string{
		root:    drvText([]string{missingOut}, []string{child, present}),
		child:   drvText([]string{outPath("child")}, []string{leaf}),
		leaf:    drvText([]string{outPath("leaf")}, nil),
		present: drvText([]string{outPath("present")}, []string{drvPath("hidden")}),
	}
	exists := map[string]bool{outPath("present"): true}
	read := func(p string) ([]byte, error) {
		s, ok := files[p]
		if !ok {
			return nil, errors.New("missing " + p)
		}
		return []byte(s), nil
	}
	plan, err := loadPlan([]string{root}, read, func(p string) bool { return exists[p] })
	if err != nil {
		t.Fatal(err)
	}
	if len(plan.Nodes) != 3 {
		t.Fatalf("nodes = %d, want 3", len(plan.Nodes))
	}
	if plan.Nodes[root] == nil || plan.Nodes[child] == nil || plan.Nodes[leaf] == nil {
		t.Fatalf("missing nodes: %v", plan.Nodes)
	}
	if plan.Nodes[present] != nil {
		t.Fatal("present node should be pruned")
	}
	if got := plan.Nodes[root].Inputs; len(got) != 1 || got[0] != child {
		t.Fatalf("root inputs = %v, want only child", got)
	}
	if len(plan.Roots) != 1 || plan.Roots[0] != root {
		t.Fatalf("roots = %v", plan.Roots)
	}
	if plan.Items[missingOut] != root || plan.Items[outPath("leaf")] != leaf {
		t.Fatalf("items = %v", plan.Items)
	}
}

func TestLoadPlanNothingToDo(t *testing.T) {
	root := drvPath("system")
	files := map[string]string{root: drvText([]string{outPath("system")}, nil)}
	plan, err := loadPlan([]string{root}, func(p string) ([]byte, error) {
		return []byte(files[p]), nil
	}, func(p string) bool { return p == outPath("system") })
	if err != nil {
		t.Fatal(err)
	}
	if len(plan.Nodes) != 0 || len(plan.Roots) != 0 {
		t.Fatalf("plan should be empty: %+v", plan)
	}
}

func TestLoadPlanReadError(t *testing.T) {
	_, err := loadPlan([]string{drvPath("system")}, func(string) ([]byte, error) {
		return nil, errors.New("missing")
	}, func(string) bool { return false })
	if err == nil {
		t.Fatal("want an error when a root cannot be read")
	}
}

func TestDisplayName(t *testing.T) {
	if got := DisplayName("/gnu/store/" + hA + "-hello-2.12.drv"); got != "hello-2.12" {
		t.Fatalf("DisplayName = %q", got)
	}
	if got := DisplayName("/gnu/store/" + hA + "-hello-2.12"); got != "hello-2.12" {
		t.Fatalf("DisplayName item = %q", got)
	}
	if got := DisplayName("/tmp/no-hash"); got != "no-hash" {
		t.Fatalf("DisplayName short = %q", got)
	}
}

func TestTrackerBuildAndDownload(t *testing.T) {
	root := drvPath("system")
	download := drvPath("tarball")
	other := drvPath("other")
	files := map[string]string{
		root:     drvText([]string{outPath("system")}, []string{download, other}),
		download: drvText([]string{outPath("tarball")}, nil),
		other:    drvText([]string{outPath("other")}, nil),
	}
	plan, err := loadPlan([]string{root}, func(p string) ([]byte, error) {
		return []byte(files[p]), nil
	}, func(string) bool { return false })
	if err != nil {
		t.Fatal(err)
	}
	tr := NewTracker(plan)
	snap := tr.Snapshot()
	if snap.Summary.Total != 3 || snap.Summary.Pending != 3 {
		t.Fatalf("initial summary = %+v", snap.Summary)
	}
	if got := tr.Plan().Nodes[root].Inputs; len(got) != 2 {
		t.Fatalf("root inputs = %v", got)
	}

	if _, ok := tr.Apply(Event{Event: "build-started", DRV: root, System: "x86_64-linux", Log: "/var/log/x"}); !ok {
		t.Fatal("build-started should change the snapshot")
	}
	snap = tr.Snapshot()
	if snap.Nodes[root].Status != Building || snap.Nodes[root].LogFile == "" {
		t.Fatalf("root after start = %+v", snap.Nodes[root])
	}

	if _, ok := tr.Apply(Event{Event: "download-started", Item: outPath("tarball"), URI: "https://x", Size: 1000}); !ok {
		t.Fatal("download-started should change the snapshot")
	}
	tr.Apply(Event{Event: "state",
		Builds:    []StateBuild{{DRV: root, Phase: "build", Percent: 45}},
		Downloads: []StateDownload{{Item: outPath("tarball"), Size: 1000, Transferred: 250}},
	})
	snap = tr.Snapshot()
	if snap.Nodes[root].Percent != 45 || snap.Nodes[root].Phase != "build" {
		t.Fatalf("build progress = %+v", snap.Nodes[root])
	}
	dl := snap.Nodes[download]
	if dl.Status != Downloading || dl.Progress != 0.25 || dl.Transferred != 250 {
		t.Fatalf("download progress = %+v", dl)
	}
	if snap.Summary.Downloading != 1 || snap.Summary.Building != 1 || snap.Summary.Pending != 1 {
		t.Fatalf("summary = %+v", snap.Summary)
	}

	tr.Apply(Event{Event: "substituter-succeeded", Item: outPath("tarball")})
	tr.Apply(Event{Event: "build-succeeded", DRV: root})
	tr.Apply(Event{Event: "build-failed", DRV: other})
	if _, ok := tr.Apply(Event{Event: "substituter-succeeded", Item: outPath("nope")}); !ok {
		t.Fatal("unknown download item should become a synthetic node")
	}
	snap = tr.Snapshot()
	if snap.Nodes[download].Status != Done || snap.Nodes[root].Status != Done || snap.Nodes[other].Status != Failed {
		t.Fatalf("final statuses: %+v", snap.Nodes)
	}
	if !snap.Nodes[outPath("nope")].Synthetic {
		t.Fatal("unknown item should be synthetic")
	}
	if snap.Summary.Done != 3 || snap.Summary.Failed != 1 || snap.Summary.Total != 4 {
		t.Fatalf("summary = %+v", snap.Summary)
	}
	if got := snap.Roots; len(got) != 2 {
		t.Fatalf("roots = %v, want original plus synthetic", got)
	}
	finished := tr.Finish(nil)
	if !finished.Done || finished.Err != "" {
		t.Fatalf("finish = %+v", finished)
	}
	if failed := tr.Finish(errors.New("boom")); failed.Err != "boom" {
		t.Fatalf("finish error = %q", failed.Err)
	}
}

func TestRowsExpandActiveAndOverride(t *testing.T) {
	root := drvPath("system")
	a := drvPath("a")
	b := drvPath("b")
	leaf := drvPath("leaf")
	files := map[string]string{
		root: drvText([]string{outPath("system")}, []string{a, b}),
		a:    drvText([]string{outPath("a")}, []string{leaf}),
		b:    drvText([]string{outPath("b")}, nil),
		leaf: drvText([]string{outPath("leaf")}, nil),
	}
	plan, err := loadPlan([]string{root}, func(p string) ([]byte, error) { return []byte(files[p]), nil }, func(string) bool { return false })
	if err != nil {
		t.Fatal(err)
	}
	tr := NewTracker(plan)
	snap := tr.Snapshot()
	// 初始无活跃节点：根默认展开，a 无活跃则折叠。
	rows := Rows(snap, nil)
	if len(rows) != 3 {
		t.Fatalf("initial rows = %d: %+v", len(rows), rows)
	}
	if rows[0].Node.ID != root || !rows[0].Expanded || rows[1].Node.ID != a || rows[1].Expanded {
		t.Fatalf("initial rows = %+v", rows)
	}
	// a 中有活跃节点：整条活跃路径自动展开。
	tr.Apply(Event{Event: "build-started", DRV: leaf})
	snap = tr.Snapshot()
	rows = Rows(snap, nil)
	if len(rows) != 4 {
		t.Fatalf("active rows = %d: %+v", len(rows), rows)
	}
	if rows[0].Node.ID != root || rows[1].Node.ID != a || !rows[1].Expanded || rows[2].Node.ID != leaf {
		t.Fatalf("active rows = %+v", rows)
	}
	if idx := ActiveRow(rows); idx != 2 {
		t.Fatalf("active row = %d, want 2", idx)
	}
	// 手动折叠 a 覆盖自动展开。
	rows = Rows(snap, map[string]bool{a: false})
	if len(rows) != 3 {
		t.Fatalf("collapsed rows = %d: %+v", len(rows), rows)
	}
	// 手动展开 b 以外的一个折叠子树没有影响；根折叠只留根。
	rows = Rows(snap, map[string]bool{root: false})
	if len(rows) != 1 || rows[0].Node.ID != root {
		t.Fatalf("collapsed root = %+v", rows)
	}
}

// TestTrackerDownloadRetryResetsFailed 钉住固定输出派生重试的事件序列：
// build-failed 把节点置失败，下一趟 build-started / download-started 把
// 同一节点拉回进行中，成功事件收尾为完成。
func TestTrackerDownloadRetryResetsFailed(t *testing.T) {
	root := drvPath("tarball")
	files := map[string]string{root: drvText([]string{outPath("tarball")}, nil)}
	plan, err := loadPlan([]string{root}, func(p string) ([]byte, error) { return []byte(files[p]), nil }, func(string) bool { return false })
	if err != nil {
		t.Fatal(err)
	}
	tr := NewTracker(plan)
	tr.Apply(Event{Event: "build-started", DRV: root, System: "x86_64-linux", Log: "/var/log/x"})
	tr.Apply(Event{Event: "download-started", Item: outPath("tarball"), Size: 10})
	if st := tr.Snapshot().Nodes[root].Status; st != Downloading {
		t.Fatalf("fixed-output download status = %v, want downloading", st)
	}
	tr.Apply(Event{Event: "build-failed", DRV: root})
	if st := tr.Snapshot().Nodes[root].Status; st != Failed {
		t.Fatalf("failed status = %v, want failed", st)
	}
	tr.Apply(Event{Event: "build-started", DRV: root, System: "x86_64-linux", Log: "/var/log/x"})
	tr.Apply(Event{Event: "download-started", Item: outPath("tarball"), Size: 10})
	if st := tr.Snapshot().Nodes[root].Status; st != Downloading {
		t.Fatalf("retry download status = %v, want downloading", st)
	}
	tr.Apply(Event{Event: "download-succeeded", Item: outPath("tarball")})
	tr.Apply(Event{Event: "build-succeeded", DRV: root})
	if st := tr.Snapshot().Nodes[root].Status; st != Done {
		t.Fatalf("final status = %v, want done", st)
	}
}

// TestTrackerRestartResetsUnfinishedNodes 钉住自动重试前的树刷新：未完成
// 节点回到等待并清空上一趟的进度与错误，已完成节点保留，新事件从零开始。
func TestTrackerRestartResetsUnfinishedNodes(t *testing.T) {
	root := drvPath("system")
	child := drvPath("child")
	files := map[string]string{
		root:  drvText([]string{outPath("system")}, []string{child}),
		child: drvText([]string{outPath("child")}, nil),
	}
	plan, err := loadPlan([]string{root}, func(p string) ([]byte, error) { return []byte(files[p]), nil }, func(string) bool { return false })
	if err != nil {
		t.Fatal(err)
	}
	tr := NewTracker(plan)
	tr.Apply(Event{Event: "build-started", DRV: child})
	tr.Apply(Event{Event: "build-succeeded", DRV: child})
	tr.Apply(Event{Event: "build-started", DRV: root, System: "x86_64-linux", Log: "/var/log/root"})
	tr.Apply(Event{Event: "download-started", Item: outPath("system"), URI: "https://x", Size: 100})
	tr.Apply(Event{Event: "download-progress", Item: outPath("system"), URI: "https://x", Size: 100, Transferred: 50})
	tr.Apply(Event{Event: "state", Builds: []StateBuild{{DRV: root, Phase: "build", Percent: 40}}})
	tr.Apply(Event{Event: "build-failed", DRV: root})
	snap, changed := tr.Restart()
	if !changed {
		t.Fatal("Restart reported no change")
	}
	if snap.Summary.Done != 1 || snap.Summary.Pending != 1 || snap.Summary.Failed != 0 {
		t.Fatalf("summary after restart = %+v", snap.Summary)
	}
	if c := snap.Nodes[child]; c.Status != Done {
		t.Fatalf("done child after restart = %+v", c)
	}
	r := snap.Nodes[root]
	if r.Status != Pending || r.Percent != -1 || r.Progress != 0 || r.Size != 0 || r.Transferred != 0 || r.URI != "" || r.Phase != "" || r.Error != "" || r.System != "" || r.Host != "" {
		t.Fatalf("unfinished node retained previous state: %+v", r)
	}
	// 新一趟的下载进度从零重新累计。
	tr.Apply(Event{Event: "build-started", DRV: root, System: "x86_64-linux", Log: "/var/log/root"})
	tr.Apply(Event{Event: "download-started", Item: outPath("system"), URI: "https://x", Size: 100})
	tr.Apply(Event{Event: "download-progress", Item: outPath("system"), URI: "https://x", Size: 100, Transferred: 30})
	if n := tr.Snapshot().Nodes[root]; n.Status != Downloading || n.Progress != 0.3 {
		t.Fatalf("retry download state = %+v, want 30%%", n)
	}
}

// TestTrackerFailedNodeKeepsBuildLog 钉住失败节点的日志路径：daemon 在
// build-started 里报的路径去掉重复分隔符后留着，没报就是空而不是 ".";
// 运行器在 build-failed 里又报了路径时以它为准。
func TestTrackerFailedNodeKeepsBuildLog(t *testing.T) {
	cases := []struct {
		name, startLog, failLog, want string
	}{
		{"daemon 报的路径去掉重复分隔符", "/var/log/guix/drvs/6a//x.drv.gz", "", "/var/log/guix/drvs/6a/x.drv.gz"},
		{"daemon 没报路径", "", "", ""},
		{"失败事件补上路径", "", "/var/log/guix/drvs/6a/x.drv.gz", "/var/log/guix/drvs/6a/x.drv.gz"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			tr := NewTracker(nil)
			drv := drvPath("pkg")
			tr.Apply(Event{Event: "build-started", DRV: drv, Log: tc.startLog})
			snap, changed := tr.Apply(Event{Event: "build-failed", DRV: drv, Log: tc.failLog})
			if !changed {
				t.Fatal("build-failed should change the snapshot")
			}
			n, _ := snap.Node(drv)
			if n.Status != Failed || n.LogFile != tc.want {
				t.Fatalf("failed node = %+v, want status %s and log %q", n, Failed, tc.want)
			}
		})
	}
}
