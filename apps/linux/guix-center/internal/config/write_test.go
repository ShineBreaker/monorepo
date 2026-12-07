// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

func copyRepo(t *testing.T, src string) string {
	t.Helper()
	dst := t.TempDir()
	if err := os.CopyFS(dst, os.DirFS(src)); err != nil {
		t.Fatal(err)
	}
	return dst
}

func expectedHashes(m *Model) map[string][32]byte {
	out := make(map[string][32]byte, len(m.Files))
	for path, file := range m.Files {
		out[path] = file.SHA256
	}
	return out
}

func TestWrite(t *testing.T) {
	dir := copyRepo(t, "testdata/repo")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddPackage(desktopID, "emacs")
	if err != nil {
		t.Fatal(err)
	}
	if err := Write(repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(filepath.Join(dir, "modules/packages/guix/desktop.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != string(changes[0].New) {
		t.Errorf("写入内容不一致")
	}
	m2, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	c, err := m2.Collection(desktopID)
	if err != nil {
		t.Fatal(err)
	}
	found := false
	for _, item := range c.Items {
		if item.Value == "emacs" {
			found = true
		}
	}
	if !found {
		t.Errorf("写入后没有 emacs: %+v", c.Items)
	}
}

func TestWriteNewFiles(t *testing.T) {
	dir := copyRepo(t, "testdata/no-base")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.EnsureBaseCollections()
	if err != nil {
		t.Fatal(err)
	}
	if err := Write(repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	for _, path := range []string{
		"modules/packages/guix/system.scm",
		"modules/services/guix/system.scm",
		"modules/packages/guix/home.scm",
		"modules/services/guix/home.scm",
	} {
		info, err := os.Stat(filepath.Join(dir, path))
		if err != nil {
			t.Fatalf("%s: %v", path, err)
		}
		if info.Mode().Perm() != 0o600 {
			t.Errorf("%s mode = %o", path, info.Mode().Perm())
		}
	}
	m2, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	for _, layer := range []Layer{System, Home} {
		for _, kind := range []Kind{Packages, Services} {
			if !m2.baseExists(layer, kind) {
				t.Errorf("写入后 %s/%s 基础集合不存在", layer, kind)
			}
		}
	}
}

func TestReread(t *testing.T) {
	dir := copyRepo(t, "testdata/repo")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddPackage(desktopID, "emacs")
	if err != nil {
		t.Fatal(err)
	}
	if err := Write(repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	if err := m.Reread("modules/packages/guix/desktop.scm"); err != nil {
		t.Fatal(err)
	}
	c, err := m.Collection(desktopID)
	if err != nil {
		t.Fatal(err)
	}
	found := false
	for _, item := range c.Items {
		if item.Value == "emacs" {
			found = true
		}
	}
	if !found {
		t.Errorf("Reread 后没有 emacs: %+v", c.Items)
	}
}

func TestWriteRejectsExternalChange(t *testing.T) {
	dir := copyRepo(t, "testdata/repo")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	changes, err := m.AddPackage(desktopID, "emacs")
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(dir, "modules/packages/guix/desktop.scm")
	external := append(append([]byte(nil), m.Files["modules/packages/guix/desktop.scm"].Data...), []byte(";; external\n")...)
	if err := os.WriteFile(path, external, 0o644); err != nil {
		t.Fatal(err)
	}
	err = Write(repo, changes, expectedHashes(m))
	if !errors.Is(err, errs.ErrChangedExternally) {
		t.Fatalf("err = %v", err)
	}
	got, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if string(got) != string(external) {
		t.Error("冲突时不应落盘")
	}
}

func TestWriteRejectsUnbalanced(t *testing.T) {
	dir := copyRepo(t, "testdata/repo")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	path := "modules/packages/guix/desktop.scm"
	change := Change{
		File: path,
		Old:  m.Files[path].Data,
		New:  []byte("(define %x (list \"a\")\n"),
	}
	err = Write(repo, []Change{change}, expectedHashes(m))
	if !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("err = %v", err)
	}
	data, err := os.ReadFile(filepath.Join(dir, path))
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != string(change.Old) {
		t.Error("拒绝时不应落盘")
	}
}

func TestWriteRejectsOutsidePath(t *testing.T) {
	dir := copyRepo(t, "testdata/repo")
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	change := Change{File: "../outside.scm", New: []byte("(define x 1)\n")}
	if err := Write(repo, []Change{change}, nil); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("err = %v", err)
	}
	if _, err := os.Stat(filepath.Join(filepath.Dir(dir), "outside.scm")); err == nil {
		t.Error("不应写出仓库")
	}
}

func TestWritePreservesExistingPermissionsAndPreflightsBatch(t *testing.T) {
	root := t.TempDir()
	repo := &Repo{Root: root}
	path := filepath.Join(root, "host.scm")
	if err := os.WriteFile(path, []byte("(old)"), 0o644); err != nil {
		t.Fatal(err)
	}
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	change := Change{File: "host.scm", Old: []byte("(old)"), New: []byte("(new)")}
	if err := os.Mkdir(filepath.Join(root, "occupied"), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := Write(repo, []Change{change, {File: "occupied", New: []byte("x")}}, nil); err == nil {
		t.Fatal("expected invalid destination")
	}
	if got, err := os.ReadFile(path); err != nil || string(got) != "(old)" {
		t.Fatalf("after preflight: %q, %v", got, err)
	}
	if err := Write(repo, []Change{change}, nil); err != nil {
		t.Fatal(err)
	}
	after, err := os.Stat(path)
	if err != nil || after.Mode().Perm() != info.Mode().Perm() {
		t.Fatalf("after replace: %v, %v", after, err)
	}
}
