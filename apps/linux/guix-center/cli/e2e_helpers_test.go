// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

package cli

import (
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"testing"
)

func gitLog(t *testing.T, repo, ref string) string {
	t.Helper()
	cmd := exec.Command("git", "log", "--format=%B", "-5", ref)
	cmd.Dir = repo
	cmd.Env = append(os.Environ(), "LC_ALL=C")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Logf("git log %s: %v\n%s", ref, err, out)
		return ""
	}
	return string(out)
}

func readRepoFile(t *testing.T, repo, rel string) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(repo, rel))
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func itoa(n int) string { return strconv.Itoa(n) }

func mkdirAll(path string) error {
	return os.MkdirAll(filepath.Dir(path), 0o755)
}

func writeFile(path, text string) error {
	return os.WriteFile(path, []byte(text), 0o644)
}

func chmodXImpl(path string) error {
	return os.Chmod(path, 0o755)
}
