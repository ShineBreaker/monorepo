package app

import (
	"context"
	"errors"
	"github.com/shinebreaker/guix-center/internal/errs"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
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

	if err := a.RestoreTo("HEAD"); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("expected snapshot chain selection, got %v", err)
	}
	unchanged, err := a.Snapshots()
	if err != nil || len(unchanged) != len(snaps) {
		t.Fatalf("unexpected history after rejected selection: %v, %v", unchanged, err)
	}
	// 恢复到 ripgrep 快照：bat 消失，ripgrep 在。
	if err := a.RestoreTo(snaps[1].Hash[:12]); err != nil {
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

// TestRestoreProtectsExternalEdits 是 F1 裁决的验收：恢复写入前的严格
// 基线把外部（编辑器）手改补进历史链，手改内容沿链可找回；链端即盘上
// 状态时恢复不产生冗余基线条目。
func TestRestoreProtectsExternalEdits(t *testing.T) {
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
	pkgFile := filepath.Join(root, "modules/packages/base.scm")

	if err := a.AddPackage(collID, "ripgrep"); err != nil {
		t.Fatal(err)
	}
	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	baseline := snaps[len(snaps)-1]

	// 外部手改：绕过 App 直接写盘，模拟 Emacs 编辑。
	external := strings.Replace(string(mustRead(t, pkgFile)), `"ripgrep"`, `"ripgrep" ;; 手改标记`, 1)
	if err := os.WriteFile(pkgFile, []byte(external), 0o644); err != nil {
		t.Fatal(err)
	}

	// 恢复到基线：手改被覆盖，但必须先入链。
	if err := a.RestoreTo(baseline.Hash); err != nil {
		t.Fatalf("RestoreTo baseline: %v", err)
	}
	data := mustRead(t, pkgFile)
	if strings.Contains(string(data), "手改标记") {
		t.Error("手改标记不该在恢复后的文件里")
	}
	snaps2, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	var protect *deploy.Commit
	for i := range snaps2 {
		if snaps2[i].Subject == "外部改动" {
			protect = &snaps2[i]
			break
		}
	}
	if protect == nil {
		t.Fatalf("缺外部改动基线快照: %+v", snaps2)
	}
	// 基线快照里手改标记完整可读。
	ctx := context.Background()
	g := deploy.Git{Dir: root}
	blob, err := g.HistoryFile(ctx, protect.Hash, "modules/packages/base.scm")
	if err != nil {
		t.Fatalf("读取基线快照: %v", err)
	}
	if !strings.Contains(string(blob), "手改标记") {
		t.Errorf("基线快照丢了手改:\n%s", blob)
	}
	// 恢复到基线快照本身：手改状态可重建。
	if err := a.RestoreTo(protect.Hash); err != nil {
		t.Fatalf("RestoreTo protect point: %v", err)
	}
	if !strings.Contains(string(mustRead(t, pkgFile)), "手改标记") {
		t.Error("手改状态沿链不可重建")
	}

	// 链端即盘上状态时连续恢复：无新增「外部改动」条目。
	before, _ := a.Snapshots()
	if err := a.RestoreTo(baseline.Hash); err != nil {
		t.Fatal(err)
	}
	after, _ := a.Snapshots()
	count := 0
	for _, s := range after {
		if s.Subject == "外部改动" {
			count++
		}
	}
	if count != 1 {
		t.Errorf("外部改动条目 = %d, want 1（before=%d after=%d）", count, len(before), len(after))
	}
}

func mustRead(t *testing.T, path string) []byte {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

// TestRestoreToKeepsExecutable：快照里的脚本是 100755，恢复后仍是可执行的，
// 包括脚本被删掉之后按快照重建的情形。
func TestRestoreToKeepsExecutable(t *testing.T) {
	a, root := openFixture(t)
	script := "files/scripts/demo.sh"
	path := filepath.Join(root, script)
	v1 := []byte("#!/bin/sh\necho v1\n")
	if err := a.WriteRepoFile(script, v1, [32]byte{}, WriteFileOptions{Create: true, Executable: true, Summary: "新建脚本"}); err != nil {
		t.Fatalf("新建脚本: %v", err)
	}
	snaps, err := a.Snapshots()
	if err != nil || len(snaps) != 2 {
		t.Fatalf("快照链 = %+v, %v", snaps, err)
	}
	created, baseline := snaps[0].Hash, snaps[1].Hash
	content, err := a.ReadRepoFile(script)
	if err != nil {
		t.Fatal(err)
	}
	if err := a.WriteRepoFile(script, []byte("#!/bin/sh\necho v2\n"), content.SHA256, WriteFileOptions{Summary: "改脚本"}); err != nil {
		t.Fatalf("改脚本: %v", err)
	}

	checkDisk := func(want []byte, wantPerm os.FileMode) {
		t.Helper()
		info, err := os.Stat(path)
		if err != nil {
			t.Fatalf("stat %s: %v", script, err)
		}
		if perm := info.Mode().Perm(); perm != wantPerm {
			t.Errorf("权限 = %o, want %o", perm, wantPerm)
		}
		data, err := os.ReadFile(path)
		if err != nil || string(data) != string(want) {
			t.Errorf("内容 = %q, %v", data, err)
		}
	}

	// 文件还在盘上：恢复到 v1，权限位沿用工作树现状。
	if err := a.RestoreTo(created); err != nil {
		t.Fatalf("RestoreTo 新建点: %v", err)
	}
	checkDisk(v1, 0o755)

	// 恢复脚本还不存在的基线：文件被删。
	if err := a.RestoreTo(baseline); err != nil {
		t.Fatalf("RestoreTo 基线: %v", err)
	}
	if _, err := os.Stat(path); !errors.Is(err, os.ErrNotExist) {
		t.Errorf("基线恢复应删掉脚本: %v", err)
	}

	// 再恢复回新建点：按快照记录的 100755 重建，执行位不丢。
	if err := a.RestoreTo(created); err != nil {
		t.Fatalf("RestoreTo 重建: %v", err)
	}
	checkDisk(v1, 0o755)
}

// TestRestoreKeepsUntrackedExternalFile：只被当前模型加载、从未进入任何
// 快照的外部新文件，在恢复到旧快照时保留；链顶追踪过的文件仍按恢复语义删除。
func TestRestoreKeepsUntrackedExternalFile(t *testing.T) {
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
	if err := a.AddPackage(collID, "ripgrep"); err != nil {
		t.Fatal(err)
	}
	snaps, err := a.Snapshots()
	if err != nil || len(snaps) != 2 {
		t.Fatalf("快照链 = %+v, %v", snaps, err)
	}
	target := snaps[1].Hash // 初始状态：早于外部新文件

	// 外部编辑：入口加载一个新文件，新文件从未进入快照链。
	extra := "modules/packages/extra.scm"
	extraPath := filepath.Join(root, extra)
	if err := os.WriteFile(extraPath, []byte(`(define-module (packages extra))
(define %extra '())
`), 0o644); err != nil {
		t.Fatal(err)
	}
	entry := filepath.Join(root, "config.scm")
	data, err := os.ReadFile(entry)
	if err != nil {
		t.Fatal(err)
	}
	edited := strings.Replace(string(data), `(load "modules/packages/base.scm")`, `(load "modules/packages/base.scm")`+"\n"+`(load "modules/packages/extra.scm")`, 1)
	if err := os.WriteFile(entry, []byte(edited), 0o644); err != nil {
		t.Fatal(err)
	}
	a.rereadAll()
	if _, ok := a.Model().Files[extra]; !ok {
		t.Fatal("外部新文件未被模型加载，无法验证保留语义")
	}

	if err := a.RestoreTo(target); err != nil {
		t.Fatalf("RestoreTo: %v", err)
	}
	if _, err := os.Stat(extraPath); err != nil {
		t.Fatalf("恢复旧快照不应删除从未入链的外部新文件: %v", err)
	}
}
