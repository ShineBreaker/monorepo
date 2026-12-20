// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"bytes"
	"compress/gzip"
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/internal/exec"
)

const (
	testHashA = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
	testHashB = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
)

func TestDerivationArgv(t *testing.T) {
	cases := []struct {
		argv []string
		want []string
		ok   bool
	}{
		{[]string{"/g", "system", "build", "/repo/config.scm", "--fallback"}, []string{"/g", "system", "build", "--derivation", "/repo/config.scm", "--fallback"}, true},
		{[]string{"/g", "time-machine", "-C", "/l", "--", "system", "build", "/repo/config.scm"}, []string{"/g", "time-machine", "-C", "/l", "--", "system", "build", "--derivation", "/repo/config.scm"}, true},
		{[]string{"/g", "system", "reconfigure", "/repo/config.scm"}, nil, false},
		{[]string{"/g", "home", "build", "/repo/home.scm"}, nil, false},
	}
	for _, tc := range cases {
		got, ok := derivationArgv(tc.argv)
		if ok != tc.ok || !equalStrings(got, tc.want) {
			t.Errorf("derivationArgv(%v) = %v,%v want %v,%v", tc.argv, got, ok, tc.want, tc.ok)
		}
	}
}

func TestTreeArgvHome(t *testing.T) {
	got, activate, ok := treeArgv([]string{"/g", "time-machine", "-C", "/l", "--", "home", "reconfigure", "/repo/home.scm", "--fallback"})
	want := []string{"/g", "time-machine", "-C", "/l", "--", "home", "build", "--derivation", "/repo/home.scm", "--fallback"}
	if !ok || !activate || !equalStrings(got, want) {
		t.Fatalf("treeArgv(home) = %v, %v, %v; want %v, true, true", got, activate, ok, want)
	}
	if _, activate, ok := treeArgv([]string{"/g", "home", "build", "/repo/home.scm"}); ok || activate {
		t.Fatal("home build without reconfigure should not be a tree command")
	}
}

func TestParseDerivations(t *testing.T) {
	out := "noise\n/gnu/store/" + testHashA + "-system.drv\n/gnu/store/" + testHashA + "-system.drv  \nother /gnu/store/" + testHashB + "-extra.drv\n"
	got := parseDerivations([]byte(out))
	if len(got) != 2 || got[0] != "/gnu/store/"+testHashA+"-system.drv" || got[1] != "/gnu/store/"+testHashB+"-extra.drv" {
		t.Fatalf("parseDerivations = %v", got)
	}
	if none := parseDerivations([]byte("nothing here")); len(none) != 0 {
		t.Fatalf("parseDerivations(noise) = %v", none)
	}
}

func TestBuildTreeEnv(t *testing.T) {
	argv := []string{"/g", "system", "build", "/c.scm", "--fallback", "--no-substitutes", "--no-offload", "-K", "--keep-going", "-c", "4", "--max-jobs=2", "--timeout", "60", "--max-silent-time=30", "--rounds=2", "--substitute-urls=https://a.example", "--allow-downgrades"}
	env := buildTreeEnv(argv)
	want := map[string]string{
		"GC_TREE_FALLBACK":        "1",
		"GC_TREE_NO_SUBSTITUTES":  "1",
		"GC_TREE_NO_OFFLOAD":      "1",
		"GC_TREE_KEEP_FAILED":     "1",
		"GC_TREE_KEEP_GOING":      "1",
		"GC_TREE_CORES":           "4",
		"GC_TREE_MAX_JOBS":        "2",
		"GC_TREE_TIMEOUT":         "60",
		"GC_TREE_MAX_SILENT_TIME": "30",
		"GC_TREE_ROUNDS":          "2",
		"GC_TREE_SUBSTITUTE_URLS": "https://a.example",
	}
	got := map[string]string{}
	for _, kv := range env {
		k, v, _ := strings.Cut(kv, "=")
		got[k] = v
	}
	for k, v := range want {
		if got[k] != v {
			t.Errorf("%s = %q, want %q", k, got[k], v)
		}
	}
	for k := range got {
		if _, ok := want[k]; ok {
			continue
		}
		// 求值旗标不该被当成构建选项。
		if k == "GC_TREE_ALLOW_DOWNGRADES" {
			t.Errorf("unexpected env %s", k)
		}
	}
	if len(got) != len(want) {
		t.Errorf("env = %v, want %v", got, want)
	}
}

func TestRunBuildTreeEvents(t *testing.T) {
	dir := t.TempDir()
	rootDrv := filepath.Join(dir, "root.drv")
	childDrv := filepath.Join(dir, "child.drv")
	write := func(path, data string) {
		t.Helper()
		if err := os.WriteFile(path, []byte(data), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write(childDrv, `Derive([("out",["/gnu/store/`+testHashB+`-child"],"","")],[],[],""`+
		`,"x86_64-linux","/bin/sh",[],[])`)
	write(rootDrv, `Derive([("out",["/gnu/store/`+testHashA+`-root"],"","")],[("`+childDrv+`",["out"])],[],`+
		`"x86_64-linux","/bin/sh",[],[])`)
	guix := filepath.Join(dir, "guix")
	script := `#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in
    time-machine) shift ;;
    -C) shift 2 ;;
    --) shift; break ;;
    *) break ;;
  esac
done
case "$1" in
  system)
    if [ "$2" = "build" ]; then
      case " $* " in
        *" --derivation "*) echo "` + rootDrv + `"; exit 0 ;;
        *) echo "plain build ran"; exit 0 ;;
      esac
    fi
    ;;
  repl)
    if [ -n "$GC_TREE_FALLBACK" ]; then
      echo "{\"event\":\"build-started\",\"drv\":\"$GC_TREE_DRVS\",\"system\":\"x86_64-linux\",\"log\":\"/tmp/log\",\"pid\":7}"
      echo "{\"event\":\"build-succeeded\",\"drv\":\"$GC_TREE_DRVS\"}"
    fi
    exit 0 ;;
esac
exit 0
`
	if err := os.WriteFile(guix, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	var mu sync.Mutex
	var snaps []*buildtree.Snapshot
	var buf bytes.Buffer
	adapter := NewRunner(&exec.Runner{}, nil).Output(&buf)
	adapter.Tree = func(s *buildtree.Snapshot) {
		mu.Lock()
		snaps = append(snaps, s)
		mu.Unlock()
	}
	argv := []string{guix, "time-machine", "-C", filepath.Join(dir, "lock"), "--", "system", "build", filepath.Join(dir, "config.scm"), "--fallback"}
	out, err := adapter.RunBuildTree(context.Background(), "构建", dir, argv)
	if err != nil || out.ExitCode != 0 {
		t.Fatalf("RunBuildTree = %+v, %v", out, err)
	}
	if strings.Contains(buf.String(), "plain build ran") {
		t.Fatalf("tree path fell back to plain build:\n%s", buf.String())
	}
	if !strings.Contains(buf.String(), "构建 root") || !strings.Contains(buf.String(), "✓ 完成 root") {
		t.Fatalf("event lines missing:\n%s", buf.String())
	}
	mu.Lock()
	defer mu.Unlock()
	if len(snaps) < 3 {
		t.Fatalf("snapshots = %d, want placeholder + plan + final", len(snaps))
	}
	if placeholder := snaps[0]; placeholder.Done || placeholder.Summary.Total != 0 {
		t.Fatalf("placeholder snapshot = done %v total %d, want an empty evaluating state", placeholder.Done, placeholder.Summary.Total)
	}
	first := snaps[1]
	if first.Summary.Total != 2 || first.Summary.Pending != 2 {
		t.Fatalf("initial snapshot = %+v", first.Summary)
	}
	last := snaps[len(snaps)-1]
	if !last.Done || last.Nodes[rootDrv].Status != buildtree.Done {
		t.Fatalf("final snapshot = done %v nodes %+v", last.Done, last.Nodes)
	}
	if last.Nodes[childDrv].Status != buildtree.Pending {
		t.Fatalf("child status = %v", last.Nodes[childDrv].Status)
	}
}

func TestRunBuildTreeFallsBackWithoutDerivation(t *testing.T) {
	dir := t.TempDir()
	guix := filepath.Join(dir, "guix")
	logPath := filepath.Join(dir, "calls.log")
	script := `#!/bin/sh
echo "$*" >> "` + logPath + `"
exit 0
`
	if err := os.WriteFile(guix, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	var buf bytes.Buffer
	adapter := NewRunner(&exec.Runner{}, nil).Output(&buf)
	out, err := adapter.RunBuildTree(context.Background(), "构建", dir,
		[]string{guix, "system", "build", filepath.Join(dir, "config.scm")})
	if err != nil || out.ExitCode != 0 {
		t.Fatalf("RunBuildTree = %+v, %v", out, err)
	}
	data, err := os.ReadFile(logPath)
	if err != nil {
		t.Fatal(err)
	}
	lines := strings.Split(strings.TrimSpace(string(data)), "\n")
	if len(lines) < 2 {
		t.Fatalf("expected eval then plain build, got:\n%s", data)
	}
	if !strings.Contains(lines[0], "system build --derivation") {
		t.Errorf("first call = %q, want evaluation with --derivation", lines[0])
	}
	if strings.Contains(lines[len(lines)-1], "--derivation") {
		t.Errorf("last call = %q, want plain build fallback", lines[len(lines)-1])
	}
}

func equalStrings(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func TestRunBuildTreeHomeActivatesAfterBuild(t *testing.T) {
	dir := t.TempDir()
	rootDrv := filepath.Join(dir, "home.drv")
	write := func(path, data string) {
		t.Helper()
		if err := os.WriteFile(path, []byte(data), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write(rootDrv, `Derive([("out",["/gnu/store/`+testHashA+`-home"],"","")],[],[],"x86_64-linux","/bin/sh",[],[])`)
	guix := filepath.Join(dir, "guix")
	logPath := filepath.Join(dir, "calls.log")
	script := `#!/bin/sh
echo "$*" >> "` + logPath + `"
case "$1" in
  home)
    if [ "$2" = "build" ]; then
      case " $* " in
        *" --derivation "*) echo "` + rootDrv + `"; exit 0 ;;
      esac
    fi
    if [ "$2" = "reconfigure" ]; then echo "激活完成"; exit 0; fi
    ;;
  repl)
    echo "{\"event\":\"build-started\",\"drv\":\"$GC_TREE_DRVS\",\"system\":\"x86_64-linux\",\"log\":\"/tmp/log\",\"pid\":1}"
    echo "{\"event\":\"build-succeeded\",\"drv\":\"$GC_TREE_DRVS\"}"
    exit 0 ;;
esac
exit 0
`
	if err := os.WriteFile(guix, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	var buf bytes.Buffer
	adapter := NewRunner(&exec.Runner{}, nil).Output(&buf)
	out, err := adapter.RunBuildTree(context.Background(), "应用 Home", dir,
		[]string{guix, "home", "reconfigure", filepath.Join(dir, "home.scm")})
	if err != nil || out.ExitCode != 0 {
		t.Fatalf("RunBuildTree(home) = %+v, %v", out, err)
	}
	if !strings.Contains(buf.String(), "激活完成") {
		t.Fatalf("activation output missing:\n%s", buf.String())
	}
	data, _ := os.ReadFile(logPath)
	lines := strings.Split(strings.TrimSpace(string(data)), "\n")
	if len(lines) != 3 {
		t.Fatalf("calls = %v, want eval, repl, reconfigure", lines)
	}
	if !strings.Contains(lines[0], "home build --derivation") ||
		!strings.HasPrefix(lines[1], "repl ") ||
		!strings.Contains(lines[2], "home reconfigure") {
		t.Fatalf("call order = %v", lines)
	}
}

// writeGzipText 写一份 gzip 压缩的构建日志，模拟 /var/log/guix/drvs 的 .gz。
func writeGzipText(t *testing.T, path, text string) {
	t.Helper()
	f, err := os.Create(path)
	if err != nil {
		t.Fatal(err)
	}
	gz := gzip.NewWriter(f)
	if _, err := gz.Write([]byte(text)); err != nil {
		t.Fatal(err)
	}
	if err := gz.Close(); err != nil {
		t.Fatal(err)
	}
	if err := f.Close(); err != nil {
		t.Fatal(err)
	}
}

// treeRetryGuix 写一个只走构建树路径的假 guix：求值打印 rootDrv，前
// failUntil 次 repl 运行以 build-failed 退出 1，其后以 build-succeeded
// 退出 0；失败节点的 log 指到 logPath。
func treeRetryGuix(t *testing.T, dir, rootDrv, logPath string, failUntil int) string {
	t.Helper()
	runsPath := filepath.Join(dir, "runs")
	guix := filepath.Join(dir, "guix")
	script := `#!/bin/sh
case "$1" in
  system)
    if [ "$2" = "build" ]; then
      case " $* " in
        *" --derivation "*) echo "` + rootDrv + `"; exit 0 ;;
        *) echo "plain build ran"; exit 0 ;;
      esac
    fi
    ;;
  repl)
    n=0
    [ -f "` + runsPath + `" ] && n=$(cat "` + runsPath + `")
    n=$((n+1))
    echo "$n" > "` + runsPath + `"
    if [ "$n" -le ` + strconv.Itoa(failUntil) + ` ]; then
      echo '{"event":"build-started","drv":"'$GC_TREE_DRVS'","system":"x86_64-linux","log":"` + logPath + `","pid":7}'
      echo '{"event":"build-failed","drv":"'$GC_TREE_DRVS'"}'
      exit 1
    fi
    echo '{"event":"build-started","drv":"'$GC_TREE_DRVS'","system":"x86_64-linux","log":"` + logPath + `","pid":7}'
    echo '{"event":"build-succeeded","drv":"'$GC_TREE_DRVS'"}'
    exit 0 ;;
esac
exit 0
`
	if err := os.WriteFile(guix, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	return guix
}

func treeRetryRuns(t *testing.T, dir string) int {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(dir, "runs"))
	if err != nil {
		return 0
	}
	n, err := strconv.Atoi(strings.TrimSpace(string(data)))
	if err != nil {
		t.Fatal(err)
	}
	return n
}

// TestRunBuildTreeRetriesNetworkFailure 钉住构建树路径共享网络重试预算：
// 构造期下载故障的原因写在失败节点的构建日志里（daemon/substitute 侧，
// 命令输出中没有），按 guixstate 的网络印记判定，重试次数来自 Retries。
func TestRunBuildTreeRetriesNetworkFailure(t *testing.T) {
	const netLog = "failed to download \"/gnu/store/abc-x\" from \"https://example.com/x\"\n"
	const buildLog = "error: unbound variable\n"
	cases := []struct {
		name      string
		log       string
		failUntil int
		retries   int
		wantRuns  int
		wantOK    bool
	}{
		{"网络故障重试后成功", netLog, 1, 2, 2, true},
		{"预算耗尽后停止", netLog, 9, 2, 3, false},
		{"确定性构建失败不重试", buildLog, 9, 5, 1, false},
		{"预算为0不重试", netLog, 9, 0, 1, false},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			dir := t.TempDir()
			rootDrv := filepath.Join(dir, "root.drv")
			drv := `Derive([("out",["/gnu/store/` + testHashA + `-root"],"","")],[],[],"x86_64-linux","/bin/sh",[],[])`
			if err := os.WriteFile(rootDrv, []byte(drv), 0o644); err != nil {
				t.Fatal(err)
			}
			logPath := filepath.Join(dir, "root.drv.gz")
			writeGzipText(t, logPath, tc.log)
			guix := treeRetryGuix(t, dir, rootDrv, logPath, tc.failUntil)
			var buf bytes.Buffer
			var last *buildtree.Snapshot
			var rootStates []buildtree.Status
			adapter := NewRunner(&exec.Runner{}, nil).Output(&buf)
			adapter.Retries = tc.retries
			adapter.Backoff = func(int) time.Duration { return 0 }
			adapter.Tree = func(s *buildtree.Snapshot) {
				last = s
				if n, ok := s.Nodes[rootDrv]; ok {
					rootStates = append(rootStates, n.Status)
				}
			}
			out, err := adapter.RunBuildTree(context.Background(), "构建", dir,
				[]string{guix, "system", "build", filepath.Join(dir, "config.scm")})
			if tc.wantOK {
				if err != nil || out.ExitCode != 0 {
					t.Fatalf("RunBuildTree = %+v, %v, want success\n%s", out, err, buf.String())
				}
			} else if err == nil {
				t.Fatalf("RunBuildTree = %+v, want failure", out)
			}
			if got := treeRetryRuns(t, dir); got != tc.wantRuns {
				t.Fatalf("repl runs = %d, want %d\nlog:\n%s", got, tc.wantRuns, buf.String())
			}
			if tc.wantRuns > 1 && !strings.Contains(buf.String(), "次重试 构建") {
				t.Fatalf("retry notice missing\nlog:\n%s", buf.String())
			}
			if tc.wantRuns > 1 {
				reset := false
				for i := 1; i < len(rootStates); i++ {
					if rootStates[i-1] == buildtree.Failed && rootStates[i] == buildtree.Pending {
						reset = true
					}
				}
				if !reset {
					t.Fatalf("retry did not reset the tree state: %v", rootStates)
				}
			}
			if tc.wantOK {
				if last == nil || !last.Done || last.Summary.Failed != 0 || last.Nodes[rootDrv].Status != buildtree.Done {
					t.Fatalf("final snapshot = %+v", last)
				}
			}
			if strings.Contains(buf.String(), "plain build ran") {
				t.Fatalf("retry fell back to plain build\nlog:\n%s", buf.String())
			}
		})
	}
}

// TestRunBuildTreeFailureReportsBuildLog 钉住构建失败时说的两句话：构建
// 日志的路径（原因只在那份日志里，guix 自己失败时也报它）与日志尾部
// 的报错行；尾部只取末尾若干行，更早的行留在文件里。
func TestRunBuildTreeFailureReportsBuildLog(t *testing.T) {
	dir := t.TempDir()
	rootDrv := filepath.Join(dir, "root.drv")
	drv := `Derive([("out",["/gnu/store/` + testHashA + `-root"],"","")],[],[],"x86_64-linux","/bin/sh",[],[])`
	if err := os.WriteFile(rootDrv, []byte(drv), 0o644); err != nil {
		t.Fatal(err)
	}
	var text strings.Builder
	for i := 1; i <= buildLogReportLines; i++ {
		fmt.Fprintf(&text, "log line %d\n", i)
	}
	text.WriteString("In procedure canonicalize-path: No such file or directory\n")
	logPath := filepath.Join(dir, "root.drv.gz")
	writeGzipText(t, logPath, text.String())
	guix := treeRetryGuix(t, dir, rootDrv, logPath, 9)
	var buf bytes.Buffer
	adapter := NewRunner(&exec.Runner{}, nil).Output(&buf)
	if _, err := adapter.RunBuildTree(context.Background(), "构建", dir,
		[]string{guix, "system", "build", filepath.Join(dir, "config.scm")}); err == nil {
		t.Fatalf("RunBuildTree succeeded, want the failed build\n%s", buf.String())
	}
	got := buf.String()
	for _, want := range []string{
		"✗ 失败 root\n",
		"  构建日志：" + logPath + "\n",
		"  │ log line 2\n",
		"  │ In procedure canonicalize-path: No such file or directory\n",
	} {
		if !strings.Contains(got, want) {
			t.Errorf("job log lacks %q:\n%s", want, got)
		}
	}
	if strings.Contains(got, "  │ log line 1\n") {
		t.Errorf("job log shows lines beyond the last %d:\n%s", buildLogReportLines, got)
	}
}

// TestBuildLogTailReadsPastSixteenMegabytes 钉住大日志的尾部是真的尾部：
// 报错在文件末尾，读到一半就停会报出不相关的行。
func TestBuildLogTailReadsPastSixteenMegabytes(t *testing.T) {
	path := filepath.Join(t.TempDir(), "big.drv.gz")
	var text strings.Builder
	for len(text.String()) <= 16<<20 {
		text.WriteString("filler line that compresses very well\n")
	}
	text.WriteString("error: the real failure at the end\n")
	writeGzipText(t, path, text.String())
	lines := buildLogTailLines(path)
	if last := lines[len(lines)-1]; last != "error: the real failure at the end" {
		t.Fatalf("last reported line = %q, want the failure at the end of the log", last)
	}
}
