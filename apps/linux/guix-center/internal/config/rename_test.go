// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"strings"
	"testing"
)

// TestRenameDefine rewrites the define and every resolved reference across
// files, leaves a let-bound shadow alone, and leaves comment prose alone.
func TestRenameDefine(t *testing.T) {
	m := mustLoad(t, "testdata/rename")
	changes, err := m.RenameDefine("modules/system/web.scm", "%web-services", "%frontend-services")
	if err != nil {
		t.Fatal(err)
	}
	after := loadAfterChanges(t, "testdata/rename", changes)

	if _, err := after.Collection("modules/system/web.scm#%web-services"); err == nil {
		t.Error("old collection still exists")
	}
	if _, err := after.Collection("modules/system/web.scm#%frontend-services"); err != nil {
		t.Errorf("new collection missing: %v", err)
	}
	assembly := string(after.Files["modules/system/assembly.scm"].Data)
	if !strings.Contains(assembly, "(append %frontend-services %other-services)") {
		t.Errorf("assembly reference not renamed:\n%s", assembly)
	}
	if !strings.Contains(assembly, "(let ((%web-services %other-services))") || !strings.Contains(assembly, "\n    %web-services)") {
		t.Errorf("let-bound shadow was rewritten:\n%s", assembly)
	}
	config := string(after.Files["config.scm"].Data)
	if !strings.Contains(config, "(append %frontend-services %other-services)") {
		t.Errorf("environment reference not renamed:\n%s", config)
	}
	if !strings.Contains(string(after.Files["modules/system/web.scm"].Data), "旧名") {
		t.Error("comment was rewritten")
	}
	unused := false
	for _, change := range changes {
		if change.File == "unused.scm" {
			unused = true
			if !strings.Contains(string(change.New), "%frontend-services") {
				t.Errorf("unloaded reference not renamed:\n%s", change.New)
			}
		}
	}
	if !unused {
		t.Error("unloaded .scm file was not scanned")
	}
	foundSummary := false
	for _, change := range changes {
		if strings.Contains(change.Summary, "注释提及 1 处未改") {
			foundSummary = true
		}
	}
	if !foundSummary {
		t.Errorf("no change reports the comment mention: %+v", changes)
	}
}

// TestRenameDefineRejectsCollision keeps a rename from making two defines
// share a name.
func TestRenameDefineRejectsCollision(t *testing.T) {
	m := mustLoad(t, "testdata/rename")
	if _, err := m.RenameDefine("modules/system/web.scm", "%web-services", "%other-services"); err == nil {
		t.Error("rename onto an existing define should fail")
	}
	if _, err := m.RenameDefine("modules/system/web.scm", "%missing", "%x"); err == nil {
		t.Error("rename of a missing define should fail")
	}
}
