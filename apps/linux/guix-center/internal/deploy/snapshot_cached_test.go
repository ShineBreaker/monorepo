// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

func initTestGitRepo(t testing.TB, dir string, sha256 bool) {
	t.Helper()
	args := []string{"init", "-q"}
	if sha256 {
		args = append(args, "--object-format=sha256")
	}
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("git %v: %s %v", args, out, err)
	}
}

func TestSnapshotCachedAndSpecialPaths(t *testing.T) {
	for _, tc := range []struct {
		name   string
		sha256 bool
	}{
		{"sha1", false},
		{"sha256", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			root := t.TempDir()
			initTestGitRepo(t, root, tc.sha256)
			rel := `配置 dir/a "b".scm`
			special := filepath.Join(root, filepath.FromSlash(rel))
			if err := os.MkdirAll(filepath.Dir(special), 0o755); err != nil {
				t.Fatal(err)
			}
			body1 := []byte("(define-module (test))\n")
			if err := os.WriteFile(special, body1, 0o644); err != nil {
				t.Fatal(err)
			}
			var cache SnapshotCache
			g := Git{Dir: root}
			ctx := t.Context()
			known := map[string]KnownFile{rel: {Data: body1}}
			tip1, err := g.EnsureBaselineCached(ctx, &cache, []string{rel}, known, "baseline")
			if err != nil || tip1 == "" {
				t.Fatalf("EnsureBaselineCached: tip=%q err=%v", tip1, err)
			}
			h1, err := g.HistoryCached(ctx, &cache)
			if err != nil || len(h1) == 0 {
				t.Fatalf("HistoryCached: len=%d err=%v", len(h1), err)
			}
			// 第二次无改动基线直接命中内存缓存（返回空串表示未新建提交）。
			tip2, err := g.EnsureBaselineCached(ctx, &cache, []string{rel}, known, "baseline")
			if err != nil || tip2 != "" {
				t.Fatalf("unchanged baseline: tip2=%q err=%v, want empty (no new commit)", tip2, err)
			}
			// 修改文件后单次 fast-import 快照入链。
			body2 := []byte("(define-module (test2))\n")
			if err := os.WriteFile(special, body2, 0o644); err != nil {
				t.Fatal(err)
			}
			known[rel] = KnownFile{Data: body2}
			hash, err := g.SnapshotCached(ctx, &cache, []string{rel}, known, "edit special")
			if err != nil || hash == "" {
				t.Fatalf("SnapshotCached: hash=%q err=%v", hash, err)
			}
			files, err := g.HistoryTreeFiles(ctx, hash)
			if err != nil {
				t.Fatalf("HistoryTreeFiles: %v", err)
			}
			if _, ok := files[rel]; !ok {
				t.Fatalf("special path missing from tree: %v", files)
			}
		})
	}
}

func BenchmarkSnapshotCached40Files(b *testing.B) {
	root := b.TempDir()
	initTestGitRepo(b, root, false)
	files := make([]string, 40)
	known := make(map[string]KnownFile, 40)
	for i := 0; i < 40; i++ {
		rel := fmt.Sprintf("lib/mod-%02d.scm", i)
		full := filepath.Join(root, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			b.Fatal(err)
		}
		data := []byte(fmt.Sprintf("(define-module (lib mod-%02d))\n", i))
		if err := os.WriteFile(full, data, 0o644); err != nil {
			b.Fatal(err)
		}
		files[i] = rel
		known[rel] = KnownFile{Data: data}
	}
	g := Git{Dir: root}
	ctx := b.Context()
	var cache SnapshotCache
	if _, err := g.EnsureBaselineCached(ctx, &cache, files, known, "init"); err != nil {
		b.Fatal(err)
	}
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		data := []byte(fmt.Sprintf("(define-module (lib mod-00)) ;; %d\n", i))
		known[files[0]] = KnownFile{Data: data}
		if err := os.WriteFile(filepath.Join(root, filepath.FromSlash(files[0])), data, 0o644); err != nil {
			b.Fatal(err)
		}
		if _, err := g.SnapshotCached(ctx, &cache, files, known, "edit"); err != nil {
			b.Fatal(err)
		}
	}
}

func BenchmarkEnsureBaselineCachedNoop(b *testing.B) {
	root := b.TempDir()
	initTestGitRepo(b, root, false)
	files := make([]string, 40)
	known := make(map[string]KnownFile, 40)
	for i := 0; i < 40; i++ {
		rel := fmt.Sprintf("lib/mod-%02d.scm", i)
		full := filepath.Join(root, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			b.Fatal(err)
		}
		data := []byte(fmt.Sprintf("(define-module (lib mod-%02d))\n", i))
		if err := os.WriteFile(full, data, 0o644); err != nil {
			b.Fatal(err)
		}
		files[i] = rel
		known[rel] = KnownFile{Data: data}
	}
	g := Git{Dir: root}
	ctx := b.Context()
	var cache SnapshotCache
	if _, err := g.EnsureBaselineCached(ctx, &cache, files, known, "init"); err != nil {
		b.Fatal(err)
	}
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		if _, err := g.EnsureBaselineCached(ctx, &cache, files, known, "noop"); err != nil {
			b.Fatal(err)
		}
	}
}
