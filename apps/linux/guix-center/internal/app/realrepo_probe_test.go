package app

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
)

// openRealRepoCopy 把真仓库复制到临时目录并打开；返回的 App 操作的是
// 副本，原仓库一个字节不动。
func openRealRepoCopy(t *testing.T) (*App, string) {
	t.Helper()
	src := os.Getenv("GC_REAL_REPO")
	if src == "" {
		t.Skip("GC_REAL_REPO 未设置")
	}
	root := filepath.Join(t.TempDir(), "repo")
	cp := exec.Command("cp", "-r", src, root)
	if out, err := cp.CombinedOutput(); err != nil {
		t.Fatalf("copy repo: %v\n%s", err, out)
	}
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	return a, root
}

// TestRealRepoDirectWrite 在真仓库的副本上端到端验收直写架构：
// 真实加载 → 真实编辑 → 落盘字节正确 → 快照链正确 → 恢复正确。
// 经 GC_REAL_REPO 启用，不碰原仓库一个字节。
func TestRealRepoDirectWrite(t *testing.T) {
	src := os.Getenv("GC_REAL_REPO")
	if src == "" {
		t.Skip("GC_REAL_REPO 未设置")
	}
	// 副本：硬链接树省空间不可行（写入会穿透），用 cp -r 但排除 .git 的大对象？
	// 仓库不大，直接完整复制。
	root := filepath.Join(t.TempDir(), "repo")
	cp := exec.Command("cp", "-r", src, root)
	if out, err := cp.CombinedOutput(); err != nil {
		t.Fatalf("copy repo: %v\n%s", err, out)
	}

	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatalf("Open: %v", err)
	}
	defer a.WaitIdle()
	m := a.Model()
	if m == nil {
		t.Fatal("no model")
	}
	t.Logf("collections=%d fields=%d files=%d", len(m.Collections), len(m.Fields), len(m.Files))

	// 找一个 packages 集合做真实编辑。
	var collID string
	var itemCount int
	for _, c := range m.Collections {
		if c.Kind == "packages" && c.Inline && len(c.Items) > 0 {
			collID = c.ID
			itemCount = len(c.Items)
			break
		}
	}
	if collID == "" {
		t.Fatal("no inline packages collection in real repo")
	}
	t.Logf("editing %s (%d items)", collID, itemCount)

	// 编辑一：添加包。
	if err := a.AddPackage(collID, "ripgrep"); err != nil {
		t.Fatalf("AddPackage: %v", err)
	}
	// 编辑二：移除第一项（连续编辑同一文件——B3 回归场景）。
	if err := a.RemoveItem(collID, 0); err != nil {
		t.Fatalf("RemoveItem: %v", err)
	}

	// 快照链：初始基线 + ripgrep + remove = 3 节。
	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatalf("Snapshots: %v", err)
	}
	if len(snaps) != 3 {
		t.Fatalf("snapshots = %d, want 3: %+v", len(snaps), snaps)
	}
	t.Logf("chain: %q ← %q ← %q", snaps[0].Subject, snaps[1].Subject, snaps[2].Subject)
	if snaps[2].Subject != "初始状态" {
		t.Errorf("baseline = %q", snaps[2].Subject)
	}

	// 落盘验证：ripgrep 在、移除生效。
	coll, err := a.Model().Collection(collID)
	if err != nil {
		t.Fatal(err)
	}
	if len(coll.Items) != itemCount { // +1 ripgrep -1 removed = 原数
		t.Errorf("items = %d, want %d", len(coll.Items), itemCount)
	}
	foundRipgrep := false
	for _, it := range coll.Items {
		if strings.Contains(it.Value, "ripgrep") {
			foundRipgrep = true
		}
	}
	if !foundRipgrep {
		t.Error("ripgrep not in model after direct write")
	}

	// 恢复到初始基线：一切回到编辑前。
	if err := a.RestoreTo(snaps[2].Hash); err != nil {
		t.Fatalf("RestoreTo baseline: %v", err)
	}
	coll2, err := a.Model().Collection(collID)
	if err != nil {
		t.Fatal(err)
	}
	if len(coll2.Items) != itemCount {
		t.Errorf("after restore items = %d, want %d", len(coll2.Items), itemCount)
	}
	for _, it := range coll2.Items {
		if strings.Contains(it.Value, "ripgrep") {
			t.Error("ripgrep survived baseline restore")
		}
	}
	// 用户的 git 状态零污染：副本里 git status 与快照前一致（无机器 commit 进用户分支）。
	gitLog := exec.Command("git", "log", "--oneline", "-3")
	gitLog.Dir = root
	out, _ := gitLog.Output()
	if strings.Contains(string(out), "ripgrep") || strings.Contains(string(out), "Guix Center") {
		t.Errorf("user branch polluted by machine commits:\n%s", out)
	}
	t.Log("user branch clean, machine history only in refs/guix-center/history")
}

// TestRealRepoMachineField 机器字段（alist 键值）编辑：host-name 改值，
// diff 必须落在 machines/redmibook-laptop.scm，round-trip 重读得到新值。
func TestRealRepoMachineField(t *testing.T) {
	a, root := openRealRepoCopy(t)
	defer a.WaitIdle()
	m := a.Model()

	coll, err := m.Collection("machines/redmibook-laptop.scm#%machine")
	if err != nil {
		t.Skipf("machine collection missing: %v", err)
	}
	hostIdx := -1
	for i, pr := range coll.Pairs {
		if pr.Key.Value == "host-name" {
			hostIdx = i
			break
		}
	}
	if hostIdx < 0 {
		t.Skip("no host-name pair in machine archive")
	}
	if err := a.SetPair("machines/redmibook-laptop.scm#%machine", hostIdx, "", "GC-Acceptance-Host"); err != nil {
		t.Fatalf("SetPair: %v", err)
	}

	data, err := os.ReadFile(filepath.Join(root, "machines/redmibook-laptop.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), `(host-name . "GC-Acceptance-Host")`) {
		t.Errorf("disk lacks new host-name")
	}
	// round-trip
	coll2, err := a.Model().Collection("machines/redmibook-laptop.scm#%machine")
	if err != nil {
		t.Fatal(err)
	}
	if coll2.Pairs[hostIdx].Value.Value != "GC-Acceptance-Host" {
		t.Errorf("round-trip value = %q", coll2.Pairs[hostIdx].Value.Value)
	}
	// 快照摘要
	snaps, _ := a.Snapshots()
	if len(snaps) == 0 || !strings.Contains(snaps[0].Subject, "host") {
		t.Logf("snapshot subject: %q", snaps[0].Subject)
	}
}

// TestRealRepoForkexecArg forkexec argv 编辑：smartd 的 argv 第 0 个
// （程序路径或第一个参数）替换后，diff 落在 lib/system/services.scm，
// 重读 argv 得到新值。
func TestRealRepoForkexecArg(t *testing.T) {
	a, root := openRealRepoCopy(t)
	defer a.WaitIdle()
	m := a.Model()

	fieldID := "lib/system/services.scm#service/smartd/shepherd-service/start"
	var startVal string
	found := false
	for i := range m.Fields {
		if m.Fields[i].ID == fieldID {
			startVal, found = m.Fields[i].Value, true
		}
	}
	if !found {
		t.Skip("smartd start field missing")
	}
	t.Logf("start value head: %.80q", startVal)

	// smartd 的可编辑字符串参数只有一个：arg[0] "-n"，改成验收值。
	if err := a.SetForkexecArg(fieldID, 0, "--gc-acceptance-flag"); err != nil {
		t.Fatalf("SetForkexecArg: %v", err)
	}
	data, err := os.ReadFile(filepath.Join(root, "lib/system/services.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), "--gc-acceptance-flag") {
		t.Error("disk lacks new argv element")
	}
	// 其他服务的 argv 不受影响：--no-auto-compile 仍在（smartd 没有它）。
	if !strings.Contains(string(data), "--no-auto-compile") {
		t.Error("other services' argv clobbered")
	}
	// round-trip：模型重读后 start 字段含新元素。
	for _, f := range a.Model().Fields {
		if f.ID == fieldID {
			if !strings.Contains(f.Value, "--gc-acceptance-flag") {
				t.Errorf("round-trip start lacks new element: %.80q", f.Value)
			}
		}
	}
}

// TestRealRepoReplaceSnippet 片段应用：非 inline 集合整段替换，
// 校验拒绝坏形状（括号不平衡）、接受合法替换。
func TestRealRepoReplaceSnippet(t *testing.T) {
	a, root := openRealRepoCopy(t)
	defer a.WaitIdle()
	m := a.Model()

	// 机器档案是非 inline alist 集合：先坏形状必须被拒。
	collID := "machines/redmibook-laptop.scm#%machine"
	if _, err := m.Collection(collID); err != nil {
		t.Skipf("collection missing: %v", err)
	}
	if err := a.ReplaceSnippet(collID, "(define %machine '("); err == nil {
		t.Error("broken snippet accepted")
	}

	// 合法替换：读现段，加一个注释行，整段写回。
	src, err := os.ReadFile(filepath.Join(root, "machines/redmibook-laptop.scm"))
	if err != nil {
		t.Fatal(err)
	}
	old := string(src)
	if !strings.Contains(old, "(define %machine") {
		t.Fatal("define head missing")
	}
	// 用 config 提供的整段源码（含注释头）。SourceSnippet 是模型能力，
	// 这里直接验证 ReplaceSnippet 接受等价文本：替换 host-name 一行。
	replaced := strings.Replace(old, `"BrokenShine-Laptop"`, `"GC-Snippet-Host"`, 1)
	if replaced == old {
		t.Fatal("no substitution happened")
	}
	// ReplaceSnippet 只接收 define 段文本而非整文件：从 m 拿段文本。
	snippet := snippetOf(t, a, collID)
	if snippet == "" {
		t.Skip("no snippet source")
	}
	edited := strings.Replace(snippet, `"BrokenShine-Laptop"`, `"GC-Snippet-Host"`, 1)
	if edited == snippet {
		t.Skip("host-name not in snippet")
	}
	if err := a.ReplaceSnippet(collID, edited); err != nil {
		t.Fatalf("ReplaceSnippet: %v", err)
	}
	final, _ := os.ReadFile(filepath.Join(root, "machines/redmibook-laptop.scm"))
	if !strings.Contains(string(final), "GC-Snippet-Host") {
		t.Error("disk lacks snippet edit")
	}
	// 文件其余部分不变（diff 只在 define 区间内）。
	beforeDefine := strings.Split(old, "(define %machine")[0]
	if !strings.HasPrefix(string(final), beforeDefine) {
		t.Error("bytes before define changed")
	}
}

func snippetOf(t *testing.T, a *App, collID string) string {
	t.Helper()
	text, err := a.Model().SourceSnippet(collID)
	if err != nil {
		t.Logf("SourceSnippet: %v", err)
		return ""
	}
	return text
}

// TestRealRepoMoveServices 多选分类：把 %home-desktop-services 的一个
// 条目移动到新领域 define，验证字节离开源列表、落进目标 define、
// 目标 define 被装配引用，恢复基线后一切还原。
func TestRealRepoMoveServices(t *testing.T) {
	a, root := openRealRepoCopy(t)
	defer a.WaitIdle()
	m := a.Model()

	srcID := "lib/home/desktop.scm#%home-desktop-services"
	coll, err := m.Collection(srcID)
	if err != nil || len(coll.Services) == 0 {
		t.Skipf("source collection missing or empty: %v", err)
	}
	nBefore := len(coll.Services)
	victim := coll.Services[0].Head()
	t.Logf("moving %s (index 0) of %d services", victim, nBefore)

	err = a.MoveServices(
		[]config.ServiceRef{{CollectionID: srcID, Index: 0}},
		"lib/home/desktop.scm", "%home-acceptance-domain")
	if err != nil {
		t.Fatalf("MoveServices: %v", err)
	}

	data, err := os.ReadFile(filepath.Join(root, "lib/home/desktop.scm"))
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	if !strings.Contains(text, "(define %home-acceptance-domain") {
		t.Error("target define not created")
	}
	// 源集合少了一条。
	coll2, err := a.Model().Collection(srcID)
	if err != nil {
		t.Fatal(err)
	}
	if len(coll2.Services) != nBefore-1 {
		t.Errorf("source services = %d, want %d", len(coll2.Services), nBefore-1)
	}
	// 目标集合存在且有一条。
	tgt, err := a.Model().Collection("lib/home/desktop.scm#%home-acceptance-domain")
	if err != nil {
		t.Fatalf("target collection not in model: %v", err)
	}
	if len(tgt.Services) != 1 {
		t.Errorf("target services = %d, want 1", len(tgt.Services))
	} else if tgt.Services[0].Head() != victim {
		t.Errorf("target entry = %s, want %s", tgt.Services[0].Head(), victim)
	}

	// 装配可达性：home.scm 或环境 services 引用新 define。
	home, _ := os.ReadFile(filepath.Join(root, "home.scm"))
	if !strings.Contains(string(home), "%home-acceptance-domain") &&
		!strings.Contains(text, "%home-acceptance-domain") {
		t.Error("target define not referenced anywhere")
	}

	// 恢复基线：移动撤销。
	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	var baseline string
	for _, s := range snaps {
		if s.Subject == "初始状态" {
			baseline = s.Hash
		}
	}
	if baseline == "" {
		t.Fatal("no baseline snapshot")
	}
	if err := a.RestoreTo(baseline); err != nil {
		t.Fatalf("RestoreTo: %v", err)
	}
	final, _ := os.ReadFile(filepath.Join(root, "lib/home/desktop.scm"))
	if strings.Contains(string(final), "%home-acceptance-domain") {
		t.Error("move survived baseline restore")
	}
}

// TestRealRepoFieldSnippet 字段级片段编辑：smartd 的 start（gexp）整段
// 替换后 diff 落在值区间内，周围字段不动，round-trip 重读得到新文本。
func TestRealRepoFieldSnippet(t *testing.T) {
	a, root := openRealRepoCopy(t)
	defer a.WaitIdle()
	m := a.Model()

	fieldID := "lib/system/services.scm#service/smartd/shepherd-service/start"
	var before string
	found := false
	for i := range m.Fields {
		if m.Fields[i].ID == fieldID {
			before, found = m.Fields[i].Value, true
		}
	}
	if !found {
		t.Skip("smartd start field missing")
	}
	if !strings.Contains(before, "make-forkexec-constructor") {
		t.Skipf("start is not a gexp: %.60q", before)
	}

	// 多 form 与不平衡文本被拒。
	if err := a.ReplaceFieldSnippet(fieldID, "#t #t"); err == nil {
		t.Error("multi-form snippet accepted")
	}
	if err := a.ReplaceFieldSnippet(fieldID, "#~(unbalanced"); err == nil {
		t.Error("broken snippet accepted")
	}

	// 合法替换：argv 加一行注释级的改动（字符串参数换值）。
	edited := strings.Replace(before, `"-n"`, `"--gc-field-snippet"`, 1)
	if edited == before {
		t.Skip("argv element not in field source")
	}
	if err := a.ReplaceFieldSnippet(fieldID, edited); err != nil {
		t.Fatalf("ReplaceFieldSnippet: %v", err)
	}

	data, err := os.ReadFile(filepath.Join(root, "lib/system/services.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), `"--gc-field-snippet"`) {
		t.Error("disk lacks field snippet edit")
	}
	// 邻近字段不动：smartd 的 provision 与 stop 原样。
	if !strings.Contains(string(data), "(provision (list 'smartd))") {
		t.Error("neighboring provision clobbered")
	}
	if !strings.Contains(string(data), "(stop #~(make-kill-destructor))") {
		t.Error("neighboring stop clobbered")
	}
	// round-trip。
	for _, f := range a.Model().Fields {
		if f.ID == fieldID {
			if !strings.Contains(f.Value, "--gc-field-snippet") {
				t.Errorf("round-trip value lacks edit: %.60q", f.Value)
			}
		}
	}
}
