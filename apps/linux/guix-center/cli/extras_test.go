// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package cli

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/testenv"
)

func TestE2EInfoJSON(t *testing.T) {
	e := testenv.New(t)
	code, out, errOut := e2e(t, e, "info", "--json")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	var got struct {
		RepoPath string `json:"repo"`
		System   []struct {
			Number  int  `json:"number"`
			Current bool `json:"current"`
		} `json:"system"`
		Channels []struct {
			Name string `json:"name"`
		} `json:"channels"`
	}
	if err := json.Unmarshal([]byte(out), &got); err != nil {
		t.Fatalf("info --json is not JSON: %v\n%s", err, out)
	}
	if got.RepoPath != e.Repo {
		t.Errorf("repo = %q, want %q", got.RepoPath, e.Repo)
	}
	if len(got.System) == 0 {
		t.Errorf("system generations missing: %s", out)
	}
}

func TestE2EInfoText(t *testing.T) {
	e := testenv.New(t)
	code, out, errOut := e2e(t, e, "info")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	for _, want := range []string{"配置仓库:", "系统", "Home"} {
		if !strings.Contains(out, want) {
			t.Errorf("info missing %q:\n%s", want, out)
		}
	}
}

func TestE2ERollbackDryRun(t *testing.T) {
	e := testenv.New(t)
	code, out, errOut := e2e(t, e, "rollback", "system", "7", "--dry-run")
	if code != 0 {
		t.Fatalf("exit %d: %s", code, errOut)
	}
	if !strings.Contains(out, "system switch-generation 7") {
		t.Errorf("dry-run output missing switch-generation:\n%s", out)
	}
	if !strings.HasPrefix(strings.TrimSpace(out), "#") && !strings.Contains(out, "# [") {
		t.Errorf("system rollback should be marked privileged:\n%s", out)
	}
	if e.Ran("switch-generation") {
		t.Errorf("dry-run must not run switch-generation:\n%s", e.Log())
	}
	code, out, errOut = e2e(t, e, "rollback", "home", "3", "--dry-run")
	if code != 0 {
		t.Fatalf("home rollback exit %d: %s", code, errOut)
	}
	if !strings.Contains(out, "home switch-generation 3") {
		t.Errorf("home rollback output:\n%s", out)
	}
	if strings.Contains(out, "# [") {
		t.Errorf("home rollback must not be privileged:\n%s", out)
	}
}

func TestE2EAskDeclined(t *testing.T) {
	e := testenv.New(t)
	old := confirmTTY
	confirmTTY = func(string) (bool, error) { return false, nil }
	t.Cleanup(func() { confirmTTY = old })
	code, out, errOut := e2e(t, e, "prebuild", "--ask", "--no-tree")
	if code != 0 {
		t.Fatalf("declined ask should exit 0, got %d: %s", code, errOut)
	}
	if !strings.Contains(out, "已取消") {
		t.Errorf("missing cancel notice:\n%s", out)
	}
	if e.Ran("system build") {
		t.Errorf("declined ask must not build:\n%s", e.Log())
	}
}

func TestE2EAskAccepted(t *testing.T) {
	e := testenv.New(t)
	old := confirmTTY
	confirmTTY = func(string) (bool, error) { return true, nil }
	t.Cleanup(func() { confirmTTY = old })
	code, out, errOut := e2e(t, e, "prebuild", "--ask", "--no-tree")
	if code != 0 {
		t.Fatalf("exit %d: %s\nstdout: %s", code, errOut, out)
	}
	if !e.Ran("system build") {
		t.Errorf("accepted ask should run build:\n%s", e.Log())
	}
}
