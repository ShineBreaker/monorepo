package guixstate

import (
	"os"
	"path/filepath"
	"testing"
)

func TestResolveGuixPath(t *testing.T) {
	dir := t.TempDir()
	current := filepath.Join(dir, "guix")
	if err := os.WriteFile(current, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	look := func(string) (string, error) { return "/usr/bin/guix", nil }
	if got := resolveGuixPath(current, look); got != current {
		t.Errorf("current = %q", got)
	}
	if err := os.Chmod(current, 0o644); err != nil {
		t.Fatal(err)
	}
	if got := resolveGuixPath(current, look); got != "/usr/bin/guix" {
		t.Errorf("fallback = %q", got)
	}
	if got := resolveGuixPath("", look); got != "/usr/bin/guix" {
		t.Errorf("empty current = %q", got)
	}
	if got := resolveGuixPath("", func(string) (string, error) { return "", os.ErrNotExist }); got != "" {
		t.Errorf("missing = %q", got)
	}
}
