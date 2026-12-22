// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
)

func buildModularRepo40(tb testing.TB) string {
	tb.Helper()
	root := tb.TempDir()
	cmd := exec.Command("git", "init", "-q")
	cmd.Dir = root
	if out, err := cmd.CombinedOutput(); err != nil {
		tb.Fatalf("git init: %s %v", out, err)
	}
	libDir := filepath.Join(root, "lib")
	if err := os.MkdirAll(libDir, 0o755); err != nil {
		tb.Fatal(err)
	}
	var loads string
	var refs string
	for i := 0; i < 40; i++ {
		name := fmt.Sprintf("mod-%02d", i)
		loads += fmt.Sprintf("(load \"lib/%s.scm\")\n", name)
		refs += fmt.Sprintf(" %%%s-packages", name)
		content := fmt.Sprintf("(define-module (lib %s))\n(define-public %%%s-packages\n  (specifications->packages (list \"coreutils\" \"git\" \"ripgrep\")))\n", name, name)
		if err := os.WriteFile(filepath.Join(libDir, name+".scm"), []byte(content), 0o644); err != nil {
			tb.Fatal(err)
		}
	}
	cfg := fmt.Sprintf("(use-modules (gnu))\n%s(define %%system\n  (operating-system\n    (host-name \"bench-host\")\n    (timezone \"UTC\")\n    (locale \"en_US.utf8\")\n    (packages (append%s %%base-packages))))\n", loads, refs)
	if err := os.WriteFile(filepath.Join(root, "config.scm"), []byte(cfg), 0o644); err != nil {
		tb.Fatal(err)
	}
	return root
}

func BenchmarkSingleEdit40Files(b *testing.B) {
	root := buildModularRepo40(b)
	a := New()
	if err := a.Open(root); err != nil {
		b.Fatal(err)
	}
	m := a.Model()
	if m == nil || len(m.Collections) == 0 {
		b.Fatal("no collections loaded")
	}
	targetID := m.Collections[0].ID
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		if err := a.AddCatalogItem(config.Packages, config.LandingOption{CollectionID: targetID}, "", "jq", false); err != nil {
			b.Fatal(err)
		}
		cur := a.Model()
		idx := -1
		for _, c := range cur.Collections {
			if c.ID != targetID {
				continue
			}
			for j, it := range c.Items {
				if it.Value == "jq" {
					idx = j
					break
				}
			}
		}
		if idx < 0 {
			b.Fatal("added package jq not found")
		}
		if err := a.RemoveItem(targetID, idx); err != nil {
			b.Fatal(err)
		}
	}
}

func TestBatchRemoveItemsAtomic(t *testing.T) {
	root := buildModularRepo40(t)
	a := New()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	col := a.Model().Collections[0]
	before := len(col.Items)
	if err := a.RemoveItems([]ItemTarget{
		{CollectionID: col.ID, Index: 0},
		{CollectionID: col.ID, Index: 1},
	}); err != nil {
		t.Fatalf("RemoveItems: %v", err)
	}
	var after int
	for _, c := range a.Model().Collections {
		if c.ID == col.ID {
			after = len(c.Items)
			break
		}
	}
	if after != before-2 {
		t.Fatalf("count after batch remove = %d, want %d", after, before-2)
	}
}
