// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"os"
	"path/filepath"
	"testing"
)

func TestLoadDescriptors(t *testing.T) {
	modules, err := LoadDescriptors("testdata/repo/guix-center/modules")
	if err != nil {
		t.Fatal(err)
	}
	if len(modules) != 1 {
		t.Fatalf("modules = %d", len(modules))
	}
	m := modules[0]
	if m.ID != "software" || m.Group != "config" || m.Icon != "package" || m.Order != 10 || m.Help != "help.org" {
		t.Errorf("module = %+v", m)
	}
	if m.Title["zh-CN"] != "软件" || m.Title["en"] != "Software" {
		t.Errorf("title = %+v", m.Title)
	}
}

func TestDescriptorFullParse(t *testing.T) {
	descriptors, issues, err := loadDescriptorFiles("testdata/repo/guix-center/modules")
	if err != nil {
		t.Fatal(err)
	}
	if len(issues) != 0 {
		t.Errorf("issues = %+v", issues)
	}
	if len(descriptors) != 1 {
		t.Fatalf("descriptors = %d", len(descriptors))
	}
	d := descriptors[0]
	if d.AttachTo != "config" {
		t.Errorf("attach-to = %q", d.AttachTo)
	}
	if len(d.Collections) != 1 || !d.Collections[0].Default || d.Collections[0].Kind != Packages ||
		d.Collections[0].File != "modules/packages/guix/desktop.scm" || d.Collections[0].Define != "%desktop-packages" {
		t.Errorf("collections = %+v", d.Collections)
	}
	if len(d.Settings) != 4 {
		t.Fatalf("settings = %+v", d.Settings)
	}
	if len(d.Settings[1].Options) != 2 || d.Settings[1].Options[0] != "UTC" {
		t.Errorf("options = %+v", d.Settings[1].Options)
	}
	if len(d.Actions) != 1 {
		t.Fatalf("actions = %+v", d.Actions)
	}
	action := d.Actions[0]
	if action.ID != "restart-mihomo" || !action.Privileged || len(action.Command) != 5 ||
		action.Command[0] != "herd" || action.Confirm["zh-CN"] == "" {
		t.Errorf("action = %+v", action)
	}
	if len(d.Statuses) != 1 {
		t.Fatalf("statuses = %+v", d.Statuses)
	}
	status := d.Statuses[0]
	if status.ID != "trusted-ifaces" || !status.Privileged || len(status.Command) != 7 ||
		len(status.Parse) != 2 || status.Parse[0] != "json" {
		t.Errorf("status = %+v", status)
	}
}

func TestDescriptorUnknownKeyIsIssue(t *testing.T) {
	dir := t.TempDir()
	sub := filepath.Join(dir, "x")
	if err := os.MkdirAll(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(sub, "module.scm")
	content := `(guix-center-module
 (id 'x)
 (title (zh-CN "X"))
 (unknown-key "value"))`
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
	descriptors, issues, err := loadDescriptorFiles(dir)
	if err != nil {
		t.Fatal(err)
	}
	if len(descriptors) != 1 {
		t.Fatalf("descriptors = %d", len(descriptors))
	}
	if len(issues) != 1 {
		t.Fatalf("issues = %+v", issues)
	}
	if issues[0].Line == 0 || issues[0].Message == "" {
		t.Errorf("issue = %+v", issues[0])
	}
}

func TestDescriptorDeclaresNestedField(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "nested")
   (bootloader (bootloader-configuration
                (bootloader grub-efi-bootloader)))))
`)
	writeTestFile(t, filepath.Join(dir, "guix-center/modules/x/module.scm"), `(guix-center-module
 (id 'x)
 (settings
  (list (scalar (file "config.scm") (define '%system)
                (field 'bootloader 'bootloader-configuration 'bootloader)
                (title (zh-CN "引导器"))))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	id := "config.scm#define/%system/bootloader/bootloader-configuration/bootloader"
	i := m.fieldIndex(id)
	if i < 0 {
		t.Fatalf("缺少嵌套字段 %q: %+v", id, m.Fields)
	}
	if m.Fields[i].Title != "引导器" || m.Fields[i].Descriptor != "x" {
		t.Errorf("nested field = %+v", m.Fields[i])
	}
	if m.Fields[i].Value != "grub-efi-bootloader" {
		t.Errorf("nested field value = %q", m.Fields[i].Value)
	}
}

// TestDescriptorCollectionDomain reads the optional (domain '…) annotation
// and rejects an unknown domain as an issue.
func TestDescriptorCollectionDomain(t *testing.T) {
	dir := t.TempDir()
	sub := filepath.Join(dir, "machines")
	if err := os.MkdirAll(sub, 0o755); err != nil {
		t.Fatal(err)
	}
	writeTestFile(t, filepath.Join(sub, "module.scm"), `(guix-center-module
 (id 'machines)
 (attach-to 'config)
 (collections
  (list (services (file "modules/services/net.scm")
                  (define '%net-services)
                  (domain 'network)))))
`)
	descriptors, issues, err := loadDescriptorFiles(dir)
	if err != nil {
		t.Fatal(err)
	}
	if len(issues) != 0 {
		t.Fatalf("issues = %+v", issues)
	}
	if len(descriptors) != 1 || len(descriptors[0].Collections) != 1 {
		t.Fatalf("descriptors = %+v", descriptors)
	}
	if got := descriptors[0].Collections[0].Domain; got != "network" {
		t.Errorf("Domain = %q, want network", got)
	}

	writeTestFile(t, filepath.Join(sub, "module.scm"), `(guix-center-module
 (id 'machines)
 (attach-to 'config)
 (collections
  (list (services (file "modules/services/net.scm")
                  (define '%net-services)
                  (domain 'storage)))))
`)
	_, issues, err = loadDescriptorFiles(dir)
	if err != nil {
		t.Fatal(err)
	}
	if len(issues) == 0 {
		t.Error("unknown domain should be an issue")
	}
}

// TestDescriptorDomainApplied mounts the parsed domain on the collection.
func TestDescriptorDomainApplied(t *testing.T) {
	m := &Model{Collections: []Collection{{File: "modules/services/net.scm", Define: "%net-services", Kind: Services}}}
	d := &descriptor{
		Module: Module{ID: "net"},
		Collections: []descriptorCollection{{
			Kind: Services, File: "modules/services/net.scm", Define: "%net-services", Domain: "network",
		}},
	}
	applyDescriptorCollections(m, []*descriptor{d})
	if got := m.Collections[0].Domain; got != "network" {
		t.Errorf("Domain = %q, want network", got)
	}
	if got := m.Collections[0].Descriptor; got != "net" {
		t.Errorf("Descriptor = %q, want net", got)
	}
}

func TestDescriptorSourcesStayInRepository(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(define x 1)")
	module := filepath.Join(dir, "guix-center/modules")
	external := filepath.Join(t.TempDir(), "module.scm")
	writeTestFile(t, external, "(guix-center-module (id 'outside))")
	writeTestFile(t, filepath.Join(dir, "shared.scm"), "(guix-center-module (id 'inside))")
	for name, target := range map[string]string{"inside": "../../../shared.scm", "outside": external} {
		parent := filepath.Join(module, name)
		if err := os.MkdirAll(parent, 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.Symlink(target, filepath.Join(parent, "module.scm")); err != nil {
			t.Fatal(err)
		}
	}
	m := mustLoad(t, dir)
	if len(m.Modules) != 1 || m.Modules[0].ID != "inside" || len(m.Issues) != 1 || m.Issues[0].File != filepath.Join(module, "outside/module.scm") {
		t.Fatalf("modules %+v, issues %+v", m.Modules, m.Issues)
	}
}
