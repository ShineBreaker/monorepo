// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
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

// TestDescriptorScriptsAndSecrets covers the scripts and secrets
// declaration slots: field parsing, path validation and the in-place probe
// that fills Exists, Executable and Present. It never reads a secret.
func TestDescriptorScriptsAndSecrets(t *testing.T) {
	dir := t.TempDir()
	home := t.TempDir()
	oldHome := userHomeDir
	t.Cleanup(func() { userHomeDir = oldHome })
	userHomeDir = func() (string, error) { return home, nil }

	writeTestFile(t, filepath.Join(dir, "files/scripts/run.sh"), "#!/bin/sh\n")
	if err := os.Chmod(filepath.Join(dir, "files/scripts/run.sh"), 0o755); err != nil {
		t.Fatal(err)
	}
	writeTestFile(t, filepath.Join(dir, "files/scripts/plain.sh"), "#!/bin/sh\n")
	writeTestFile(t, filepath.Join(dir, "files/secrets/wifi-trust.age"), "ciphertext")
	writeTestFile(t, filepath.Join(home, ".local/share/keys/age"), "AGE-SECRET-KEY")
	absKey := filepath.Join(t.TempDir(), "abs.key")
	writeTestFile(t, absKey, "secret")
	absMissing := filepath.Join(t.TempDir(), "missing.key")

	content := fmt.Sprintf(`(guix-center-module
	 (id 'wifi)
	 (scripts
	  (list
	   (script (id 'nm-dispatcher)
	           (title (zh-CN "可信 WiFi 分发脚本") (en "Trusted WiFi Dispatcher"))
	           (path "files/scripts/run.sh")
	           (doc (zh-CN "派发器")))
	   (script (path "./files/scripts/plain.sh"))
	   (script (id 'missing) (path "files/scripts/missing.sh"))
	   (script (id 'escape) (path "../outside.sh"))
	   (script (id 'absolute) (path "/etc/passwd"))))
	 (secrets
	  (list
	   (secret (id 'wifi-trust) (path "files/secrets/wifi-trust.age") (kind 'ciphertext))
	   (secret (id 'missing-cipher) (path "files/secrets/missing.age") (kind 'ciphertext))
	   (secret (id 'age-key) (path "~/.local/share/keys/age") (kind 'key))
	   (secret (id 'missing-key) (path "~/.local/share/keys/nope") (kind 'key))
	   (secret (id 'abs) (path %q) (kind 'sops))
	   (secret (id 'abs-missing) (path %q))
	   (secret (id 'no-path) (title (zh-CN "无路径")))
	   (secret (id 'bad-kind) (path "files/secrets/wifi-trust.age") (kind 'magic))
	   (secret (id 'unknown-field) (path "files/secrets/wifi-trust.age") (bogus "x")))))
	`, absKey, absMissing)
	writeTestFile(t, filepath.Join(dir, "guix-center/modules/wifi/module.scm"), content)

	descriptors, issues, err := loadDescriptorFiles(dir)
	if err != nil {
		t.Fatal(err)
	}
	if len(descriptors) != 1 {
		t.Fatalf("descriptors = %d", len(descriptors))
	}
	d := descriptors[0]

	scripts := []struct {
		id         string
		exists     bool
		executable bool
	}{
		{"nm-dispatcher", true, true},
		{"plain.sh", true, false},
		{"missing", false, false},
	}
	if len(d.Module.Scripts) != len(scripts) {
		t.Fatalf("scripts = %+v", d.Module.Scripts)
	}
	for i, want := range scripts {
		got := d.Module.Scripts[i]
		if got.ID != want.id || got.Exists != want.exists || got.Executable != want.executable {
			t.Errorf("script %d = %+v, want %+v", i, got, want)
		}
	}
	if d.Module.Scripts[0].Title["zh-CN"] != "可信 WiFi 分发脚本" || d.Module.Scripts[0].Doc["zh-CN"] != "派发器" {
		t.Errorf("script text = %+v", d.Module.Scripts[0])
	}

	secrets := []struct {
		id      string
		kind    string
		present bool
	}{
		{"wifi-trust", "ciphertext", true},
		{"missing-cipher", "ciphertext", false},
		{"age-key", "key", true},
		{"missing-key", "key", false},
		{"abs", "sops", true},
		{"abs-missing", "", false},
		{"bad-kind", "", true},
		{"unknown-field", "", true},
	}
	if len(d.Module.Secrets) != len(secrets) {
		t.Fatalf("secrets = %+v", d.Module.Secrets)
	}
	for i, want := range secrets {
		got := d.Module.Secrets[i]
		if got.ID != want.id || got.Kind != want.kind || got.Present != want.present {
			t.Errorf("secret %d = %+v, want %+v", i, got, want)
		}
	}

	wantIssues := []string{"在仓库之外", "绝对路径", "缺少 path", "无法识别的密钥类型", "无法识别的密钥材料字段"}
	if len(issues) != len(wantIssues) {
		t.Fatalf("issues = %+v", issues)
	}
	for _, want := range wantIssues {
		found := false
		for _, issue := range issues {
			if strings.Contains(issue.Message, want) {
				found = true
			}
		}
		if !found {
			t.Errorf("缺少告警 %q: %+v", want, issues)
		}
	}
}

// TestDescriptorScriptsQuotedList keeps the quoted data list form working
// alongside (list …).
func TestDescriptorScriptsQuotedList(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "run.sh"), "#!/bin/sh\n")
	writeTestFile(t, filepath.Join(dir, "m/module.scm"), `(guix-center-module
	 (id 'x)
	 (scripts '((script (id 'run) (path "run.sh"))))
	 (secrets '((secret (id 'cipher) (path "c.age")))))`)

	descriptors, issues, err := loadDescriptorFiles(dir)
	if err != nil {
		t.Fatal(err)
	}
	if len(issues) != 0 {
		t.Fatalf("issues = %+v", issues)
	}
	if len(descriptors) != 1 {
		t.Fatalf("descriptors = %d", len(descriptors))
	}
	d := descriptors[0]
	if len(d.Module.Scripts) != 1 || d.Module.Scripts[0].ID != "run" || !d.Module.Scripts[0].Exists || d.Module.Scripts[0].Executable {
		t.Errorf("scripts = %+v", d.Module.Scripts)
	}
	if len(d.Module.Secrets) != 1 || d.Module.Secrets[0].ID != "cipher" || d.Module.Secrets[0].Present {
		t.Errorf("secrets = %+v", d.Module.Secrets)
	}
}
