// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
)

// TestMoveServicesWritesAndReloads pins the GUI action contract: the move is
// written immediately, the model is reloaded, and the target define is in
// the new model.
func TestMoveServicesWritesAndReloads(t *testing.T) {
	dir := t.TempDir()
	src := filepath.Join("..", "config", "testdata", "move-services")
	err := filepath.WalkDir(src, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		dst := filepath.Join(dir, rel)
		if d.IsDir() {
			return os.MkdirAll(dst, 0o755)
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		return os.WriteFile(dst, data, 0o644)
	})
	if err != nil {
		t.Fatal(err)
	}
	a := New()
	// Open 会异步跑内核枚举等工作，它们往仓库里写索引；不等到空闲，
	// t.TempDir 的清理会碰上还在写的文件（CI 上表现为 directory not empty）。
	defer a.WaitIdle()
	if err := a.Open(dir); err != nil {
		t.Fatal(err)
	}
	m := a.Model()
	var web *config.Collection
	for i := range m.Collections {
		if m.Collections[i].Define == "%web-services" {
			web = &m.Collections[i]
			break
		}
	}
	if web == nil || len(web.Services) == 0 {
		t.Fatal("web collection not loaded")
	}
	if err := a.MoveServices([]config.ServiceRef{{CollectionID: web.ID, Index: 0}}, "modules/services/guix/network.scm", "%network-services"); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(filepath.Join(dir, "modules/services/guix/network.scm"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(data), "%network-services") {
		t.Fatalf("target define not written:\n%s", data)
	}
	reloaded := a.Model()
	found := false
	for i := range reloaded.Collections {
		if reloaded.Collections[i].Define == "%network-services" && len(reloaded.Collections[i].Services) == 2 {
			found = true
		}
	}
	if !found {
		t.Fatal("reloaded model lacks the moved service")
	}
}
