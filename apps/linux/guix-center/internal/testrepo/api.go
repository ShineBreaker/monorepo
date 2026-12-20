// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package testrepo supplies the opt-in configuration repository for integration tests.
package testrepo

import (
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

// Path names the real repository selected by the operator. Read-only model tests use it directly.
func Path(t testing.TB) string {
	t.Helper()
	src := os.Getenv("GC_REAL_REPO")
	if src == "" {
		t.Skip("GC_REAL_REPO 未设置")
	}
	path, err := filepath.Abs(src)
	if err != nil {
		t.Fatal(err)
	}
	return path
}

// Copy provides a private working tree, including uncommitted source bytes and
// edit history. Git metadata is cloned so linked worktrees retain private refs.
func Copy(t testing.TB) string {
	t.Helper()
	src := Path(t)
	dst := t.TempDir()
	entries, err := os.ReadDir(src)
	if err != nil {
		t.Fatal(err)
	}
	run := func(program string, args ...string) {
		t.Helper()
		cmd := exec.Command(program, args...)
		cmd.Env = append(os.Environ(), "LC_ALL=C")
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%s: %v: %s", program, err, out)
		}
	}
	var files []string
	for _, entry := range entries {
		if entry.Name() == ".git" {
			run("git", "clone", "--quiet", "--no-local", "--mirror", "--", src, filepath.Join(dst, ".git"))
			run("git", "-C", dst, "config", "--local", "core.bare", "false")
		} else {
			files = append(files, filepath.Join(src, entry.Name()))
		}
	}
	if len(files) > 0 {
		args := append([]string{"-R", "--"}, files...)
		run("cp", append(args, dst)...)
	}
	return dst
}
