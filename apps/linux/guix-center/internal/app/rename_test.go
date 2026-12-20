// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestRenameDefineWritesAndKeepsEdits pins the direct-write rule: earlier
// edits are already on the disk when a rename lands, so the rename keeps
// them. nginx-service-type was added before the rename and survives it.
func TestRenameDefineWritesAndKeepsEdits(t *testing.T) {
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
	if !strings.Contains(text, "nginx-service-type") {
		t.Errorf("earlier edit lost by the rename:\n%s", text)
	}
	pkgs, err := os.ReadFile(filepath.Join(root, "modules/packages/base.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(pkgs), "ripgrep") {
		t.Errorf("package edit missing:\n%s", pkgs)
	}
	if m := a.Model(); m == nil {
		t.Fatal("no model after rename")
	} else if _, err := m.Collection("modules/services/base.scm#%services-renamed"); err != nil {
		t.Errorf("model not reloaded with the new define: %v", err)
	}
}
