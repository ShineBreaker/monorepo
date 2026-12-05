package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
)

// TestBaselineAndRestore 是基线与恢复的端到端验收：首个编辑前有初始
// 基线，编辑逐点入链，恢复到任意一点后文件内容逐字节回到那一版，
// 恢复本身也入链，可以再恢复回来。
func TestBaselineAndRestore(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "packages" && c.Inline {
			collID = c.ID
		}
	}
	if collID == "" {
		t.Fatal("no collection")
	}
	pkgFile := filepath.Join(root, "modules/packages/base.scm")
	original, err := os.ReadFile(pkgFile)
	if err != nil {
		t.Fatal(err)
	}

	if err := a.AddPackage(collID, "ripgrep"); err != nil {
		t.Fatal(err)
	}
	if err := a.AddPackage(collID, "bat"); err != nil {
		t.Fatal(err)
	}

	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatalf("Snapshots: %v", err)
	}
	// 链：bat 快照、ripgrep 快照、初始基线，从新到旧。
	if len(snaps) != 3 {
		t.Fatalf("snapshots = %d, want 3: %+v", len(snaps), snaps)
	}
	if snaps[2].Subject != "初始状态" {
		t.Errorf("oldest snapshot = %q, want 初始状态", snaps[2].Subject)
	}

	// 恢复到 ripgrep 快照：bat 消失，ripgrep 在。
	if err := a.RestoreTo(snaps[1].Hash); err != nil {
		t.Fatalf("RestoreTo ripgrep point: %v", err)
	}
	data, _ := os.ReadFile(pkgFile)
	if !strings.Contains(string(data), "ripgrep") {
		t.Error("ripgrep missing after restore")
	}
	if strings.Contains(string(data), `"bat"`) {
		t.Error("bat survived restore to the ripgrep point")
	}

	// 恢复本身入链：链变四节，顶点指名恢复。
	snaps2, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	if len(snaps2) != 4 {
		t.Fatalf("snapshots after restore = %d, want 4", len(snaps2))
	}
	if !strings.HasPrefix(snaps2[0].Subject, "恢复到") {
		t.Errorf("restore snapshot subject = %q", snaps2[0].Subject)
	}

	// 恢复到初始基线：文件逐字节回到编辑前。
	if err := a.RestoreTo(snaps[2].Hash); err != nil {
		t.Fatalf("RestoreTo baseline: %v", err)
	}
	data, _ = os.ReadFile(pkgFile)
	if string(data) != string(original) {
		t.Errorf("baseline restore differs from the original bytes:\n%s", data)
	}

	// 再恢复回 bat 点：undo 的 undo 成立。
	snaps3, _ := a.Snapshots()
	var batPoint string
	for _, sn := range snaps3 {
		if strings.Contains(sn.Subject, "bat") {
			batPoint = sn.Hash
			break
		}
	}
	if batPoint == "" {
		t.Fatal("bat snapshot lost from the chain")
	}
	if err := a.RestoreTo(batPoint); err != nil {
		t.Fatalf("restore back: %v", err)
	}
	data, _ = os.ReadFile(pkgFile)
	if !strings.Contains(string(data), `"bat"`) {
		t.Error("bat missing after restoring back")
	}
}

// TestRestoreDeletesNewerFiles 验收删除语义：目标快照之后创建的文件
// 在恢复时被删掉，且能再恢复回来。
func TestRestoreDeletesNewerFiles(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	m := a.Model()
	var collID string
	for _, c := range m.Collections {
		if c.Kind == "packages" && c.Inline {
			collID = c.ID
		}
	}
	if err := a.AddPackage(collID, "ripgrep"); err != nil {
		t.Fatal(err)
	}
	snaps, _ := a.Snapshots()
	before := snaps[0].Hash // ripgrep 快照顶点

	// CreateCollection 会建一个模型管理的新文件，用它验删除语义。
	newFile := filepath.Join(root, "modules/packages/guix/extra.scm")
	if _, err := a.CreateCollection(config.System, config.Packages, "guix", "extra", "额外", "gnu packages base"); err != nil {
		t.Fatalf("CreateCollection: %v", err)
	}
	if _, err := os.Stat(newFile); err != nil {
		t.Fatalf("collection file not created: %v", err)
	}

	if err := a.RestoreTo(before); err != nil {
		t.Fatalf("RestoreTo: %v", err)
	}
	if _, err := os.Stat(newFile); !os.IsNotExist(err) {
		t.Errorf("extra.scm should be deleted by restore, stat err = %v", err)
	}
	// ripgrep 时代的文件内容原样在。
	data, _ := os.ReadFile(filepath.Join(root, "modules/packages/base.scm"))
	if !strings.Contains(string(data), "ripgrep") {
		t.Error("ripgrep missing after restore")
	}
}
