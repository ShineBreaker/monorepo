// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"errors"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// scaffoldRepo writes a repository with one package collection and one
// service collection, both in the guix channel, and no descriptor.
func scaffoldRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(load "modules/packages/guix/desktop.scm")
(load "modules/services/guix/web.scm")

(define %system
  (operating-system
   (host-name "scaffold")
   (packages (append %desktop-packages))
   (services (append %web-services))))

%system
`)
	writeTestFile(t, filepath.Join(dir, "modules/packages/guix/desktop.scm"), `;;; 桌面软件包。
(define %desktop-packages (specifications->packages '()))
`)
	writeTestFile(t, filepath.Join(dir, "modules/services/guix/web.scm"), `;;; Web 服务。
(use-modules (gnu services web))
(define %web-services (list))
`)
	return dir
}

func TestScaffoldDescriptors(t *testing.T) {
	dir := scaffoldRepo(t)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := ScaffoldDescriptors(repo)
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 2 {
		t.Fatalf("changes = %d, want 2: %+v", len(changes), changes)
	}
	byFile := make(map[string]Change, len(changes))
	for _, c := range changes {
		byFile[c.File] = c
		if c.Old != nil {
			t.Errorf("%s: 骨架应只新建文件", c.File)
		}
		checkValidChange(t, c)
	}
	desktop, ok := byFile["guix-center/modules/guix/desktop/module.scm"]
	if !ok {
		t.Fatalf("缺少桌面骨架: %+v", byFile)
	}
	for _, want := range []string{
		"(id 'guix-desktop)",
		`(title (zh-CN "桌面软件包。"))`,
		`(packages (file "modules/packages/guix/desktop.scm") (define '%desktop-packages))`,
		"(actions (list))",
		"(status (list))",
	} {
		if !strings.Contains(string(desktop.New), want) {
			t.Errorf("桌面骨架缺少 %q:\n%s", want, desktop.New)
		}
	}
	if desktop.Source != "modules/packages/guix/desktop.scm#%desktop-packages" {
		t.Errorf("Source = %q", desktop.Source)
	}
	web, ok := byFile["guix-center/modules/guix/web/module.scm"]
	if !ok {
		t.Fatalf("缺少 Web 骨架: %+v", byFile)
	}
	if !strings.Contains(string(web.New), `(services (file "modules/services/guix/web.scm") (define '%web-services))`) {
		t.Errorf("Web 骨架:\n%s", web.New)
	}
	if err := Write(repo, changes, nil); err != nil {
		t.Fatal(err)
	}

	// The generated descriptors load and describe the collections.
	reopened, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	if reopened.DescriptorDir != "guix-center/modules" {
		t.Fatalf("DescriptorDir = %q", reopened.DescriptorDir)
	}
	m, err := Load(reopened)
	if err != nil {
		t.Fatal(err)
	}
	if len(m.Issues) != 0 {
		t.Errorf("issues = %+v", m.Issues)
	}
	if len(m.Modules) != 2 {
		t.Fatalf("modules = %+v", m.Modules)
	}
	for id, want := range map[string]string{
		"modules/packages/guix/desktop.scm#%desktop-packages": "guix-desktop",
		"modules/services/guix/web.scm#%web-services":         "guix-web",
	} {
		i := m.collectionIndex(id)
		if i < 0 {
			t.Errorf("缺少集合 %q", id)
			continue
		}
		if got := m.Collections[i].Descriptor; got != want {
			t.Errorf("%s 的描述 = %q, want %q", id, got, want)
		}
	}

	// A second run changes nothing.
	again, err := ScaffoldDescriptors(reopened)
	if err != nil {
		t.Fatal(err)
	}
	if len(again) != 0 {
		t.Fatalf("第二次生成 changes = %+v", again)
	}
}

func TestScaffoldKeepsExistingDescriptor(t *testing.T) {
	dir := scaffoldRepo(t)
	existing := filepath.Join(dir, "guix-center/modules/guix/desktop/module.scm")
	writeTestFile(t, existing, `(guix-center-module (id 'mine))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := ScaffoldDescriptors(repo)
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 || changes[0].File != "guix-center/modules/guix/web/module.scm" {
		t.Fatalf("changes = %+v", changes)
	}
}

func TestScaffoldWithoutModules(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), "(define %system (operating-system))\n")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := ScaffoldDescriptors(repo); err == nil {
		t.Fatal("没有 modules 目录时应返回错误")
	} else if !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("err = %v, want ErrNotFound", err)
	}
	if _, err := ScaffoldDescriptors(nil); err == nil {
		t.Fatal("nil 仓库应返回错误")
	}
}

// TestScaffoldNestedAndFlatPlacement checks the two layouts the path
// derivation produces: modules/packages/<channel>/<category>.scm becomes
// two levels, modules/<area>/<category>.scm one.
func TestScaffoldNestedAndFlatPlacement(t *testing.T) {
	tests := []struct {
		file    string
		want    string
		id      string
		cat     string
		channel string
	}{
		{"modules/packages/rosenthal/games.scm", "guix-center/modules/rosenthal/games/module.scm", "rosenthal-games", "games", "rosenthal"},
		{"modules/services/guix/ssh.scm", "guix-center/modules/guix/ssh/module.scm", "guix-ssh", "ssh", "guix"},
		{"modules/system/kernel.scm", "guix-center/modules/system/kernel/module.scm", "system-kernel", "kernel", "system"},
		{"modules/local.scm", "guix-center/modules/local/module.scm", "local", "local", ""},
	}
	for _, tc := range tests {
		channel, category, ok := scaffoldLocation(tc.file, "modules")
		if !ok || channel != tc.channel || category != tc.cat {
			t.Errorf("%s: channel=%q category=%q ok=%v", tc.file, channel, category, ok)
			continue
		}
		g := scaffoldGroup{channel: channel, category: category}
		if got := scaffoldID(g); got != tc.id {
			t.Errorf("%s: id = %q, want %q", tc.file, got, tc.id)
		}
		if got := scaffoldDescriptorPath(g); got != tc.want {
			t.Errorf("%s: path = %q, want %q", tc.file, got, tc.want)
		}
	}
}

// TestScaffoldDescriptorNestedLoad checks that a descriptor two levels
// down (channel/category) is read, not only the one-level layout.
func TestScaffoldDescriptorNestedLoad(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(load "modules/packages/guix/desktop.scm")
(define %system
  (operating-system
   (host-name "nested-descriptor")
   (packages (append %desktop-packages))))
%system
`)
	writeTestFile(t, filepath.Join(dir, "modules/packages/guix/desktop.scm"),
		";;; 桌面。\n(define %desktop-packages (specifications->packages '()))\n")
	writeTestFile(t, filepath.Join(dir, "guix-center/modules/guix/desktop/module.scm"), `(guix-center-module
 (id 'mine)
 (collections
  (list (packages (file "modules/packages/guix/desktop.scm")
                  (define '%desktop-packages)))))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	if len(m.Modules) != 1 || m.Modules[0].ID != "mine" {
		t.Fatalf("modules = %+v", m.Modules)
	}
	i := m.collectionIndex("modules/packages/guix/desktop.scm#%desktop-packages")
	if i < 0 || m.Collections[i].Descriptor != "mine" {
		t.Fatalf("collection descriptor = %+v", m.Collections)
	}
}

// TestScaffoldGroupsCollectionsOfOneFile checks that the collections of
// one file share one descriptor, each as its own entry of (list …).
func TestScaffoldGroupsCollectionsOfOneFile(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(load "modules/packages/guix/desktop.scm")
(define %system
  (operating-system
   (host-name "grouped")
   (packages (append %desktop-packages %terminal-packages))))
%system
`)
	writeTestFile(t, filepath.Join(dir, "modules/packages/guix/desktop.scm"), `;;; 桌面软件包。
(define %desktop-packages (specifications->packages '()))

;;; 终端工具。
(define %terminal-packages (specifications->packages '()))
`)
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := ScaffoldDescriptors(repo)
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 || changes[0].File != "guix-center/modules/guix/desktop/module.scm" {
		t.Fatalf("changes = %+v", changes)
	}
	got := string(changes[0].New)
	want := `(guix-center-module
 (id 'guix-desktop)
 (title (zh-CN "桌面软件包。"))
 (collections
  (list (packages (file "modules/packages/guix/desktop.scm") (define '%desktop-packages))
        (packages (file "modules/packages/guix/desktop.scm") (define '%terminal-packages))))
 (actions (list))
 (status (list)))
`
	if got != want {
		t.Fatalf("骨架不符\n--- got ---\n%s\n--- want ---\n%s", got, want)
	}
	checkValidChange(t, changes[0])
	if err := Write(repo, changes, nil); err != nil {
		t.Fatal(err)
	}
	reopened, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(reopened)
	if err != nil {
		t.Fatal(err)
	}
	if len(m.Issues) != 0 {
		t.Errorf("issues = %+v", m.Issues)
	}
	for _, id := range []string{
		"modules/packages/guix/desktop.scm#%desktop-packages",
		"modules/packages/guix/desktop.scm#%terminal-packages",
	} {
		i := m.collectionIndex(id)
		if i < 0 || m.Collections[i].Descriptor != "guix-desktop" {
			t.Errorf("%s: %+v", id, m.Collections)
		}
	}
}
