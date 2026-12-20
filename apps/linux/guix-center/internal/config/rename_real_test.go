// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestRealRepoRenameFirmware is the W35f regression on the real config:
// the rename must skip the unrelated broken example file, rewrite the
// kernel descriptor's (define 'sym) entry, and reload with no dangling
// issue.
func TestRealRepoRenameFirmware(t *testing.T) {
	m := realRepoModel(t)
	report, err := m.RenameDefineReport("lib/system/kernel.scm", "%system-firmware", "%system-firmware-review")
	if err != nil {
		t.Fatal(err)
	}
	skipped := false
	for _, skip := range report.Skipped {
		if strings.HasSuffix(skip.File, ".agents/skills/guix-skills/examples/bare-bones.scm") {
			skipped = true
			if skip.Reason == "" {
				t.Error("skipped file has no reason")
			}
		}
	}
	if !skipped {
		t.Errorf("坏示例文件没有出现在 Skipped 里: %+v", report.Skipped)
	}
	changed := map[string]bool{}
	descriptor := ""
	for _, change := range report.Changes {
		changed[change.File] = true
		if change.File == "guix-center/modules/kernel/module.scm" {
			descriptor = string(change.New)
		}
	}
	for _, file := range []string{"config.scm", "lib/system/kernel.scm", "guix-center/modules/kernel/module.scm"} {
		if !changed[file] {
			t.Errorf("rename 没有改 %s: %v", file, changed)
		}
	}
	if !strings.Contains(descriptor, "(define '%system-firmware-review)") || strings.Contains(descriptor, "(define '%system-firmware)") {
		t.Errorf("说明书 define 条目没有改名:\n%s", descriptor)
	}

	copyRoot := copyRenameRepo(t, m, report.Changes)
	after := mustLoad(t, copyRoot)
	if _, err := after.Collection("lib/system/kernel.scm#%system-firmware-review"); err != nil {
		t.Errorf("新集合缺失: %v", err)
	}
	renamed, err := after.Collection("lib/system/kernel.scm#%system-firmware-review")
	if err != nil {
		t.Fatal(err)
	}
	if renamed.Descriptor != "kernel" {
		t.Errorf("descriptor = %q, want kernel", renamed.Descriptor)
	}
	if _, err := after.Collection("lib/system/kernel.scm#%system-firmware"); err == nil {
		t.Error("旧集合仍然存在")
	}
	if node := after.Resolve("config.scm", "%system-firmware"); node != nil {
		t.Error("旧符号仍可解析")
	}
	if node := after.Resolve("config.scm", "%system-firmware-review"); node == nil {
		t.Error("新符号不可解析")
	}
	for _, issue := range after.Issues {
		t.Errorf("reload issue: %s: %s", issue.File, issue.Message)
	}
}

// copyRenameRepo writes the model's loaded files and the descriptor files
// into a temp directory, then applies the rename changes. It is enough for
// Open and Load: the load chain, machine archive and descriptors are the
// model's files.
func copyRenameRepo(t *testing.T, m *Model, changes []Change) string {
	t.Helper()
	dir := t.TempDir()
	write := func(rel string, data []byte) {
		abs := filepath.Join(dir, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(abs), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(abs, data, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	for rel, f := range m.Files {
		write(rel, f.Data)
	}
	if m.Repo.DescriptorDir != "" {
		root := m.Repo.Abs(m.Repo.DescriptorDir)
		err := filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
			if err != nil || d.IsDir() {
				return err
			}
			rel, err := filepath.Rel(m.Repo.Root, path)
			if err != nil {
				return err
			}
			data, err := os.ReadFile(path)
			if err != nil {
				return err
			}
			write(filepath.ToSlash(rel), data)
			return nil
		})
		if err != nil {
			t.Fatal(err)
		}
	}
	for _, change := range changes {
		write(change.File, change.New)
	}
	return dir
}
