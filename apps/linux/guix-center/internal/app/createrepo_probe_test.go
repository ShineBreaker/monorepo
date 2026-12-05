package app

import (
	"os"
	"path/filepath"
	"testing"
)

func TestCreateRepoEndToEnd(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "configs")
	a := New()
	if err := a.CreateRepo(dir); err != nil {
		t.Fatalf("create: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "config.scm")); err != nil {
		t.Fatalf("config.scm missing: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dir, ".git")); err != nil {
		t.Fatalf("git not initialized: %v", err)
	}
	a.WaitIdle()
	if a.Model() == nil {
		t.Fatalf("model not loaded after create")
	}
	t.Logf("model files: %d", len(a.Model().Files))
}
