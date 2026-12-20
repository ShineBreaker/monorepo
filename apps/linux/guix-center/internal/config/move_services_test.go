// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const moveRepo = "testdata/move-services"

func serviceInstances(t *testing.T, m *Model, id string) []string {
	t.Helper()
	c, err := m.Collection(id)
	if err != nil {
		t.Fatal(err)
	}
	out := make([]string, 0, len(c.Services))
	for _, service := range c.Services {
		out = append(out, ServiceInstanceName(service))
	}
	return out
}

func configData(t *testing.T, m *Model, file string) string {
	t.Helper()
	f := m.Files[file]
	if f == nil {
		t.Fatalf("缺少文件 %s", file)
	}
	return string(f.Data)
}

// TestMoveServicesAcrossFiles moves an entry to another define and adds
// the target define to the environment's services reference.
func TestMoveServicesAcrossFiles(t *testing.T) {
	m := mustLoad(t, moveRepo)
	changes, err := m.MoveServices([]ServiceRef{{CollectionID: "modules/services/guix/web.scm#%web-services", Index: 0}},
		"modules/services/guix/network.scm", "%network-services")
	if err != nil {
		t.Fatal(err)
	}
	after := loadAfterChanges(t, moveRepo, changes)
	if got := serviceInstances(t, after, "modules/services/guix/web.scm#%web-services"); equalStrings(got, []string{"alpha", "beta"}) {
		t.Errorf("source still has alpha: %v", got)
	}
	if got := serviceInstances(t, after, "modules/services/guix/network.scm#%network-services"); !equalStrings(got, []string{"existing", "alpha"}) {
		t.Errorf("target instances = %v, want [existing alpha]", got)
	}
	if got := configData(t, after, "config.scm"); strings.Count(got, "%network-services") != 1 {
		t.Errorf("environment reference count:\n%s", got)
	}

	// A second move into the same target must not add the reference twice.
	changes, err = after.MoveServices([]ServiceRef{{CollectionID: "modules/services/guix/web.scm#%web-services", Index: 0}},
		"modules/services/guix/network.scm", "%network-services")
	if err != nil {
		t.Fatal(err)
	}
	for _, change := range changes {
		if err := os.WriteFile(filepath.Join(after.Repo.Root, filepath.FromSlash(change.File)), change.New, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	after = mustLoad(t, after.Repo.Root)
	if got := configData(t, after, "config.scm"); strings.Count(got, "%network-services") != 1 {
		t.Errorf("environment reference duplicated:\n%s", got)
	}
}

// TestMoveServicesSameFile moves between two defines in one file.
func TestMoveServicesSameFile(t *testing.T) {
	m := mustLoad(t, moveRepo)
	changes, err := m.MoveServices([]ServiceRef{{CollectionID: "modules/services/guix/web.scm#%same-file-services", Index: 0}},
		"modules/services/guix/web.scm", "%web-services")
	if err != nil {
		t.Fatal(err)
	}
	after := loadAfterChanges(t, moveRepo, changes)
	if got := serviceInstances(t, after, "modules/services/guix/web.scm#%same-file-services"); len(got) != 0 {
		t.Errorf("source = %v", got)
	}
	if got := serviceInstances(t, after, "modules/services/guix/web.scm#%web-services"); !equalStrings(got, []string{"alpha", "beta", "gamma"}) {
		t.Errorf("target = %v", got)
	}
}

// TestMoveServicesNewCollection creates the target define in an existing
// file that has none.
func TestMoveServicesNewCollection(t *testing.T) {
	m := mustLoad(t, moveRepo)
	changes, err := m.MoveServices([]ServiceRef{{CollectionID: "modules/services/guix/web.scm#%web-services", Index: 1}},
		"modules/services/guix/empty.scm", "%empty-services")
	if err != nil {
		t.Fatal(err)
	}
	after := loadAfterChanges(t, moveRepo, changes)
	if got := serviceInstances(t, after, "modules/services/guix/empty.scm#%empty-services"); !equalStrings(got, []string{"beta"}) {
		t.Errorf("new target = %v", got)
	}
	if got := configData(t, after, "config.scm"); strings.Count(got, "%empty-services") != 1 {
		t.Errorf("environment reference missing:\n%s", got)
	}
}

// TestMoveServicesRejects keeps unmovable sources and invalid targets out.
func TestMoveServicesRejects(t *testing.T) {
	m := mustLoad(t, moveRepo)
	if _, err := m.MoveServices(nil, "modules/services/guix/network.scm", "%network-services"); err == nil {
		t.Error("empty selection should fail")
	}
	if _, err := m.MoveServices([]ServiceRef{{CollectionID: "modules/services/guix/web.scm#%web-services", Index: 9}},
		"modules/services/guix/network.scm", "%network-services"); err == nil {
		t.Error("out-of-range entry should fail")
	}
	if _, err := m.MoveServices([]ServiceRef{{CollectionID: "modules/services/guix/web.scm#%web-services", Index: 0}},
		"modules/services/guix/network.scm", "%network-services"); err != nil {
		t.Fatal(err)
	}
}

// TestServiceFilesTrackOrigin pins the origin file used by the interface's
// file-domain classification: an entry merged through a symbol reference
// keeps the file that defines it, not the environment file that lists the
// reference.
func TestServiceFilesTrackOrigin(t *testing.T) {
	m := mustLoad(t, moveRepo)
	c, err := m.Collection("config.scm#%system/services")
	if err != nil {
		t.Fatal(err)
	}
	for i := range c.Services {
		if ServiceInstanceName(c.Services[i]) != "alpha" {
			continue
		}
		if i >= len(c.ServiceFiles) || c.ServiceFiles[i] != "modules/services/guix/web.scm" {
			t.Fatalf("alpha origin = %v, want web.scm", c.ServiceFiles)
		}
		return
	}
	t.Fatal("alpha not found in the environment collection")
}
