// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package bundle

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

func TestExpandGolden(t *testing.T) {
	entry := filepath.Join("testdata", "repo", "config.scm")
	got, err := Expand(Options{Entry: entry})
	if err != nil {
		t.Fatal(err)
	}
	if got.Loads != 2 {
		t.Errorf("Loads = %d, want 2", got.Loads)
	}
	wantFiles := []string{"config.scm", "modules/a.scm", "modules/sub/b.scm"}
	if len(got.Files) != len(wantFiles) {
		t.Fatalf("Files = %v", got.Files)
	}
	for i := range wantFiles {
		if got.Files[i] != wantFiles[i] {
			t.Errorf("Files[%d] = %q, want %q", i, got.Files[i], wantFiles[i])
		}
	}
	path := filepath.Join("testdata", "repo", "expanded.golden")
	if os.Getenv("UPDATE_GOLDEN") == "1" {
		if err := os.WriteFile(path, got.Bytes, 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	want, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got.Bytes, want) {
		t.Errorf("展开结果不同\n--- got ---\n%s\n--- want ---\n%s", got.Bytes, want)
	}
	if !bytes.Contains(got.Bytes, []byte(`;; (load "modules/never.scm")`)) {
		t.Error("被注释的 load 不应展开")
	}
}

func TestExpandCycle(t *testing.T) {
	_, err := Expand(Options{Entry: filepath.Join("testdata", "cycle", "entry.scm")})
	if !errors.Is(err, ErrLoadCycle) {
		t.Fatalf("err = %v, want ErrLoadCycle", err)
	}
}

func TestExpandMissing(t *testing.T) {
	_, err := Expand(Options{Entry: filepath.Join("testdata", "missing", "config.scm")})
	if !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("err = %v, want ErrNotFound", err)
	}
}

func TestExpandMaxDepth(t *testing.T) {
	dir := t.TempDir()
	write := func(name, content string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("entry.scm", `(load "a.scm")`)
	write("a.scm", `(load "b.scm")`)
	write("b.scm", `(define %b #t)`)
	if _, err := Expand(Options{Entry: filepath.Join(dir, "entry.scm"), MaxDepth: 1}); err == nil {
		t.Fatal("MaxDepth 1 应该失败")
	}
	if _, err := Expand(Options{Entry: filepath.Join(dir, "entry.scm"), MaxDepth: 2}); err != nil {
		t.Fatalf("MaxDepth 2: %v", err)
	}
}

func TestExpandIgnoresNonTopLevelLoads(t *testing.T) {
	dir := t.TempDir()
	entry := filepath.Join(dir, "config.scm")
	content := "(define %s \"(load \\\"missing.scm\\\")\")\n(define %nested (load \"also-missing.scm\"))\n"
	content += `#(load "vector.scm") (load "extra.scm" #t) (load "") (load (string-append "a" "b"))`
	if err := os.WriteFile(entry, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
	got, err := Expand(Options{Entry: entry})
	if err != nil {
		t.Fatal(err)
	}
	if string(got.Bytes) != content {
		t.Errorf("不应改变字节:\n%s", got.Bytes)
	}
	if got.Loads != 0 {
		t.Errorf("Loads = %d", got.Loads)
	}
}

func TestExpandRelativeToLoadingFile(t *testing.T) {
	dir := t.TempDir()
	files := map[string]string{
		"config.scm":  `(load "sub/a.scm")`,
		"sub/a.scm":   `(load "../other/b.scm")`,
		"other/b.scm": `(define %b #t)`,
	}
	for name, content := range files {
		path := filepath.Join(dir, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	got, err := Expand(Options{Entry: filepath.Join(dir, "config.scm")})
	if err != nil {
		t.Fatal(err)
	}
	if string(got.Bytes) != "(define %b #t)" {
		t.Errorf("bytes = %q", got.Bytes)
	}
	want := []string{"config.scm", "sub/a.scm", "other/b.scm"}
	if len(got.Files) != len(want) {
		t.Fatalf("Files = %v", got.Files)
	}
	for i := range want {
		if got.Files[i] != want[i] {
			t.Errorf("Files[%d] = %q, want %q", i, got.Files[i], want[i])
		}
	}
}

func TestDefaultDestination(t *testing.T) {
	entry := filepath.Join(t.TempDir(), "repo", "config.scm")
	dest := DefaultDestination(entry)
	if dest.Name != "config.scm" {
		t.Errorf("Name = %q", dest.Name)
	}
	want := filepath.Join(filepath.Dir(entry), "tmp")
	if dest.Dir != want {
		t.Errorf("Dir = %q, want %q", dest.Dir, want)
	}
}

func TestWrite(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "tmp")
	path, err := Write(dir, "config.scm", []byte("(define %x #t)\n"))
	if err != nil {
		t.Fatal(err)
	}
	if path != filepath.Join(dir, "config.scm") {
		t.Errorf("path = %q", path)
	}
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != "(define %x #t)\n" {
		t.Errorf("content = %q", data)
	}
	info, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm() != 0o600 {
		t.Errorf("mode = %o", info.Mode().Perm())
	}
	if _, err := Write(dir, "../escape.scm", nil); err == nil {
		t.Error("文件名含路径应失败")
	}
}

func TestWriteRequiresPreviewDirectory(t *testing.T) {
	dir := t.TempDir()
	alias := filepath.Join(dir, "tmp")
	if err := os.Symlink(t.TempDir(), alias); err != nil {
		t.Fatal(err)
	}
	if _, err := Write(alias, "home.scm", []byte("preview")); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Fatalf("preview directory alias: %v", err)
	}
}
