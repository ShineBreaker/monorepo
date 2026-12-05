package app

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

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
