// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/locales"
)

func TestGitPanelActsOnDisplayedFileAndIndex(t *testing.T) {
	t.Setenv("HOME", t.TempDir())
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	root := t.TempDir()
	path := filepath.Join(root, "config.scm")
	write := func(name string) {
		t.Helper()
		if err := os.WriteFile(path, []byte("(operating-system (host-name \""+name+"\"))\r\n"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	write("initial")
	if out, err := exec.Command("git", "init", "-q", "--template=", root).CombinedOutput(); err != nil {
		t.Fatalf("init: %s %v", out, err)
	}
	for key, value := range map[string]string{"user.name": "Git panel test", "user.email": "git@example.invalid", "commit.gpgsign": "false"} {
		if out, err := exec.Command("git", "-C", root, "config", key, value).CombinedOutput(); err != nil {
			t.Fatalf("config: %s %v", out, err)
		}
	}
	core := app.New()
	committed := make(chan error, 1)
	core.Notify = func(e app.Event) {
		if e.Kind == app.JobDone {
			committed <- e.Err
		}
	}
	defer core.WaitIdle()
	if err := core.Open(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	src := NewAppSource(core)
	s := &Shell{src: src}
	tt := ui.NewTester(func(c *ui.Context) {
		s.gitPanel(c, src.GitState())
		s.gitFileDialog(c)
	}, 900, 680)
	click := func(label string) {
		t.Helper()
		tt.Frame()
		if err := tt.Click(label); err != nil {
			t.Fatal(err)
		}
		core.WaitIdle()
	}
	click("config.scm")
	if f := s.deploy.gitFile; f == nil || f.patch == nil || !strings.Contains(f.patch.Buffer.String(), "+(operating-system") {
		t.Fatalf("untracked file preview: %+v", f)
	}
	click(locales.GitStage())
	state := src.GitState()
	if len(state.Entries) != 1 || !state.Entries[0].Staged {
		t.Fatalf("after stage: %+v", state)
	}
	click("config.scm")
	click(locales.GitUnstage())
	if e := src.GitState().Entries[0]; !e.Untracked {
		t.Fatalf("after unstage: %+v", e)
	}
	click("config.scm")
	click(locales.GitStage())
	write("worktree")
	if err := core.GitStatus(); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	click("config.scm")
	click(locales.GitIndexDiff())
	if f := s.deploy.gitFile; !f.staged || !strings.Contains(f.patch.Buffer.String(), "initial") {
		t.Fatalf("staged side %+v, patch %q", f, f.patch.Buffer.String())
	}
	click(locales.GitWorktreeDiff())
	click(locales.ActionDiscard())
	click(locales.ActionCancel())
	if data, err := os.ReadFile(path); err != nil || !strings.Contains(string(data), "worktree") {
		t.Fatalf("cancel changed file: %q, %v", data, err)
	}
	click(locales.ActionDiscard())
	write("external")
	click(locales.GitDiscardConfirm())
	if err := s.deploy.gitFile.err; !errors.Is(err, errs.ErrChangedExternally) {
		t.Fatalf("stale confirmation: %v", err)
	}
	click(locales.GitClose())
	click("config.scm")
	click(locales.ActionDiscard())
	click(locales.GitDiscardConfirm())
	if data, err := os.ReadFile(path); err != nil || !strings.Contains(string(data), "initial") {
		t.Fatalf("confirmed restore: %q, %v", data, err)
	}
	history, err := core.Snapshots()
	if err != nil || len(history) < 2 {
		t.Fatalf("discard history: %+v, %v", history, err)
	}
	g := deploy.Git{Dir: root}
	prior, err := g.HistoryFile(t.Context(), history[1].Hash, "config.scm")
	if err != nil || !strings.Contains(string(prior), "external") {
		t.Fatalf("discard baseline: %q, %v", prior, err)
	}
	if err := core.GitSetStaged(t.TempDir(), state.Entries[0], false); !errors.Is(err, errs.ErrChangedExternally) {
		t.Fatalf("wrong repository accepted: %v", err)
	}
	write("keep-unstaged")
	s.deploy.commitMsg = "save reviewed index"
	click(locales.ActionCommit())
	if jobs := core.Jobs(); len(jobs) != 1 {
		t.Fatalf("commit jobs = %d, want 1", len(jobs))
	}
	if err := <-committed; err != nil {
		t.Fatal(err)
	}
	data, err := exec.Command("git", "-C", root, "show", "HEAD:config.scm").Output()
	if err != nil || !strings.Contains(string(data), "initial") {
		t.Fatalf("commit took working tree instead of index: %q, %v", data, err)
	}
}
