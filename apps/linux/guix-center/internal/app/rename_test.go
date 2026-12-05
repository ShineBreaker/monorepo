// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestRenameDefineWritesAndDropsStaged pins the whole-file write rule: a
// rename writes immediately, like MoveServices, and drops the staged edits
// of the files it rewrites. A staged edit of another file survives.
func TestRenameDefineWritesAndDropsStaged(t *testing.T) {
	root := writeFixture(t)
	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	if err := a.AddService("modules/services/base.scm#%services-base", "gnu services web", "nginx-service-type", false); err != nil {
		t.Fatalf("AddService: %v", err)
	}
	if err := a.AddPackage("modules/packages/base.scm#%packages-base", "ripgrep"); err != nil {
		t.Fatalf("AddPackage: %v", err)
	}
	report, err := a.RenameDefine("modules/services/base.scm", "%services-base", "%services-renamed")
	if err != nil {
		t.Fatalf("RenameDefine: %v", err)
	}
	if len(report.Changes) == 0 {
		t.Fatal("rename made no changes")
	}
	// The rename wrote the file; the staged service edit for it is gone.
	data, err := os.ReadFile(filepath.Join(root, "modules/services/base.scm"))
	if err != nil {
		t.Fatal(err)
	}
	text := string(data)
	if !strings.Contains(text, "(define %services-renamed") {
		t.Errorf("rename not written to disk:\n%s", text)
	}
	if strings.Contains(text, "(define %services-base") {
		t.Errorf("old define still on disk:\n%s", text)
	}
	if strings.Contains(text, "nginx-service-type") {
		t.Errorf("staged service edit was written instead of dropped:\n%s", text)
	}
	staged := a.Staged()
	if len(staged) != 1 || staged[0].File != "modules/packages/base.scm" {
		t.Fatalf("staged = %+v, want only the package edit", staged)
	}
	if m := a.Model(); m == nil {
		t.Fatal("no model after rename")
	} else if _, err := m.Collection("modules/services/base.scm#%services-renamed"); err != nil {
		t.Errorf("model not reloaded with the new define: %v", err)
	}
}
