// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"context"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// git runs a git command in dir with a fixed environment, for the test's
// own setup and checks.
func git(t *testing.T, dir string, args ...string) string {
	t.Helper()
	cmd := exec.Command("git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "LC_ALL=C", "GIT_CONFIG_NOSYSTEM=1", "GIT_TERMINAL_PROMPT=0")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("git %s: %v\n%s", strings.Join(args, " "), err, out)
	}
	return string(out)
}

// testRepo is a repository with one commit and a Git value over it. The
// identity is local, so the test does not read the user's configuration.
func testRepo(t *testing.T) (Git, string) {
	t.Helper()
	dir := t.TempDir()
	git(t, dir, "init", "-q", "-b", "main")
	git(t, dir, "config", "user.name", "测试")
	git(t, dir, "config", "user.email", "test@example.invalid")
	git(t, dir, "config", "commit.gpgsign", "false")
	git(t, dir, "config", "tag.gpgsign", "false")
	git(t, dir, "config", "core.hooksPath", filepath.Join(dir, ".hooks"))
	return Git{Dir: dir}, dir
}

func writeFile(t *testing.T, path, text string) {
	t.Helper()
	if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
		t.Fatal(err)
	}
}

func statusOf(t *testing.T, g Git) map[string]GitStatusEntry {
	t.Helper()
	entries, err := g.Status(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	byPath := make(map[string]GitStatusEntry, len(entries))
	for _, entry := range entries {
		if _, ok := byPath[entry.Path]; ok {
			t.Fatalf("path %q listed twice: %+v", entry.Path, entries)
		}
		byPath[entry.Path] = entry
	}
	return byPath
}

func TestGitHeadWithoutCommits(t *testing.T) {
	g, dir := testRepo(t)
	if head := headHash(g, context.Background()); head != "" {
		t.Fatalf("Head = %q, want the empty string before the first commit", head)
	}
	if commits, err := g.Log(context.Background(), 10); err != nil || len(commits) != 0 {
		t.Fatalf("Log = %v, %v, want no commits and no error", commits, err)
	}
	writeFile(t, filepath.Join(dir, "config.scm"), "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	hash, err := g.Commit(context.Background(), "feat: 初始提交")
	if err != nil {
		t.Fatal(err)
	}
	// 夹具仓库的对象格式跟随 git init 的默认值（CI 上是 SHA-256），两种长度都合法。
	if (len(hash) != 40 && len(hash) != 64) || strings.Trim(hash, "0123456789abcdef") != "" {
		t.Fatalf("hash = %q, want 40 or 64 hexadecimal characters", hash)
	}
	if head := headHash(g, context.Background()); head != hash {
		t.Fatalf("Head = %q, want %q", head, hash)
	}
}

func TestGitStatusAndStage(t *testing.T) {
	g, dir := testRepo(t)
	path := filepath.Join(dir, "config.scm")
	writeFile(t, path, "(define %system 1)\n")
	entries := statusOf(t, g)
	entry, ok := entries["config.scm"]
	if !ok || !entry.Untracked || entry.Staged || entry.Unstaged {
		t.Fatalf("entry = %+v, want untracked and nothing else", entry)
	}
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	entry = statusOf(t, g)["config.scm"]
	if !entry.Staged || entry.Untracked || entry.Unstaged {
		t.Fatalf("entry = %+v, want staged only", entry)
	}
	pair, err := g.ChangeTexts(context.Background(), entry, true)
	if err != nil {
		t.Fatal(err)
	}
	if pair.Old.Text != "" || pair.New.Text != "(define %system 1)\n" {
		t.Fatalf("staged texts = %+v, want the whole file new", pair)
	}
	if err := g.Unstage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	entry = statusOf(t, g)["config.scm"]
	if !entry.Untracked || entry.Staged {
		t.Fatalf("entry = %+v, want untracked again", entry)
	}
	if err := g.StageAll(context.Background()); err != nil {
		t.Fatal(err)
	}
	if entry := statusOf(t, g)["config.scm"]; !entry.Staged {
		t.Fatalf("StageAll: %+v, want staged", entry)
	}
	if err := g.UnstageAll(context.Background()); err != nil {
		t.Fatal(err)
	}
	if entry := statusOf(t, g)["config.scm"]; !entry.Untracked {
		t.Fatalf("UnstageAll on an unborn branch: %+v, want untracked", entry)
	}
}

func TestGitCommitAndLog(t *testing.T) {
	g, dir := testRepo(t)
	writeFile(t, filepath.Join(dir, "config.scm"), "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	before := time.Now().Add(-time.Minute)
	// Quotes, a dollar sign, a backtick and a line starting with "-" go
	// in through stdin and must come back unchanged.
	message := "feat: 添加 \"引号\" $HOME `cmd`\n\n- 一行以减号开头的正文\n"
	hash, err := g.Commit(context.Background(), message)
	if err != nil {
		t.Fatal(err)
	}
	stored := git(t, dir, "cat-file", "commit", hash)
	if i := strings.Index(stored, "\n\n"); i >= 0 {
		stored = stored[i+2:]
	}
	if stored != message {
		t.Fatalf("stored message = %q, want it verbatim %q", stored, message)
	}
	commits, err := g.Log(context.Background(), 10)
	if err != nil {
		t.Fatal(err)
	}
	if len(commits) != 1 {
		t.Fatalf("Log = %+v, want one commit", commits)
	}
	if commits[0].Hash != hash {
		t.Errorf("log hash = %q, want %q", commits[0].Hash, hash)
	}
	if commits[0].Subject != "feat: 添加 \"引号\" $HOME `cmd`" {
		t.Errorf("subject = %q", commits[0].Subject)
	}
	if commits[0].When.Before(before) || commits[0].When.After(time.Now().Add(time.Minute)) {
		t.Errorf("when = %v, want the author time", commits[0].When)
	}
	if commits, err := g.Log(context.Background(), 0); err != nil || len(commits) != 0 {
		t.Fatalf("Log(0) = %v, %v, want none", commits, err)
	}
	writeFile(t, filepath.Join(dir, "second.scm"), "(define %system 2)\n")
	if err := g.Stage(context.Background(), "second.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "fix: 第二代\n"); err != nil {
		t.Fatal(err)
	}
	commits, err = g.Log(context.Background(), -1)
	if err != nil {
		t.Fatal(err)
	}
	if len(commits) != 2 || commits[0].Subject != "fix: 第二代" || commits[1].Subject != "feat: 添加 \"引号\" $HOME `cmd`" {
		t.Fatalf("Log(-1) = %+v, want newest first", commits)
	}
}

func TestGitShow(t *testing.T) {
	g, dir := testRepo(t)
	writeFile(t, filepath.Join(dir, "config.scm"), "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	hash, err := g.Commit(context.Background(), "feat: 初始提交")
	if err != nil {
		t.Fatal(err)
	}
	shown, err := g.Show(context.Background(), hash)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(shown, "feat: 初始提交") || !strings.Contains(shown, "+(define %system 1)") {
		t.Fatalf("show = %q, want the message and the added line", shown)
	}
}

func TestGitDiffStagedAndUnstaged(t *testing.T) {
	g, dir := testRepo(t)
	path := filepath.Join(dir, "config.scm")
	writeFile(t, path, "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "feat: 初始提交"); err != nil {
		t.Fatal(err)
	}
	writeFile(t, path, "(define %system 2)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	writeFile(t, path, "(define %system 3)\n")
	entry := statusOf(t, g)["config.scm"]
	if !entry.Staged || !entry.Unstaged || entry.Untracked || entry.Deleted {
		t.Fatalf("entry = %+v, want staged and unstaged", entry)
	}
	staged, err := g.ChangeTexts(context.Background(), entry, true)
	if err != nil {
		t.Fatal(err)
	}
	if staged.Old.Text != "(define %system 1)\n" || staged.New.Text != "(define %system 2)\n" {
		t.Fatalf("staged texts = %+v, want HEAD against the index", staged)
	}
	unstaged, err := g.ChangeTexts(context.Background(), entry, false)
	if err != nil {
		t.Fatal(err)
	}
	if unstaged.Old.Text != "(define %system 2)\n" || unstaged.New.Text != "(define %system 3)\n" {
		t.Fatalf("unstaged texts = %+v, want the index against the working tree", unstaged)
	}
}

func TestGitDiscard(t *testing.T) {
	g, dir := testRepo(t)
	path := filepath.Join(dir, "config.scm")
	writeFile(t, path, "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "feat: 初始提交"); err != nil {
		t.Fatal(err)
	}
	writeFile(t, path, "(define %system 2)\n")
	if err := g.Discard(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != "(define %system 1)\n" {
		t.Fatalf("file = %q, want the committed content back", data)
	}
	if entries := statusOf(t, g); len(entries) != 0 {
		t.Fatalf("status = %+v, want a clean tree", entries)
	}
}

func TestGitDeletedPath(t *testing.T) {
	g, dir := testRepo(t)
	path := filepath.Join(dir, "config.scm")
	writeFile(t, path, "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "feat: 初始提交"); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(path); err != nil {
		t.Fatal(err)
	}
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	entry := statusOf(t, g)["config.scm"]
	if !entry.Deleted || !entry.Staged {
		t.Fatalf("entry = %+v, want a staged deletion", entry)
	}
	if err := g.Unstage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	entry = statusOf(t, g)["config.scm"]
	if !entry.Deleted || !entry.Unstaged || entry.Staged {
		t.Fatalf("entry = %+v, want an unstaged deletion", entry)
	}
	if err := g.Discard(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(path); err != nil {
		t.Fatalf("discard did not restore the deleted file: %v", err)
	}
}

func TestGitRename(t *testing.T) {
	g, dir := testRepo(t)
	writeFile(t, filepath.Join(dir, "old.scm"), "(define %system 1)\n")
	if err := g.Stage(context.Background(), "old.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "feat: 初始提交"); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(filepath.Join(dir, "old.scm"), filepath.Join(dir, "new.scm")); err != nil {
		t.Fatal(err)
	}
	if err := g.Stage(context.Background(), "old.scm", "new.scm"); err != nil {
		t.Fatal(err)
	}
	entries := statusOf(t, g)
	entry, ok := entries["new.scm"]
	if !ok || !entry.Staged {
		t.Fatalf("entries = %+v, want the new path staged and the old one left out", entries)
	}
	pair, err := g.ChangeTexts(t.Context(), entry, true)
	if err != nil || pair.Old.Path != "old.scm" || pair.New.Path != "new.scm" || pair.Old.Text != "(define %system 1)\n" || pair.New.Text != pair.Old.Text {
		t.Fatalf("rename texts %+v, err %v", pair, err)
	}
	if err := g.Unstage(t.Context(), entry.Paths(true)...); err != nil {
		t.Fatal(err)
	}
	if after := statusOf(t, g); after["old.scm"].Staged || !after["new.scm"].Untracked {
		t.Fatalf("partial unstage of rename: %+v", after)
	}
	if _, ok := entries["old.scm"]; ok {
		t.Fatalf("entries = %+v, want the rename's old path left out", entries)
	}
}

func TestGitCommandFails(t *testing.T) {
	g, _ := testRepo(t)
	if err := g.Stage(context.Background(), "no-such-file.scm"); err == nil {
		t.Fatal("staging a missing path: want an error")
	}
	if _, err := g.Show(context.Background(), "0000000000000000000000000000000000000000"); err == nil {
		t.Fatal("showing an unknown commit: want an error")
	}
	if _, err := g.Log(context.Background(), -1); err != nil {
		t.Fatalf("Log on a repository without commits: %v", err)
	}
}

func TestBranchStatus(t *testing.T) {
	g, dir := testRepo(t)
	git(t, dir, "switch", "-c", "fixture")
	writeFile(t, filepath.Join(dir, "new-file"), "new")
	branch, entries, err := g.BranchStatus(context.Background())
	if err != nil || branch != "fixture" || len(entries) != 1 || entries[0].Path != "new-file" {
		t.Fatalf("branch=%q entries=%v err=%v", branch, entries, err)
	}
}

func TestGitStatusPathsAreLiteral(t *testing.T) {
	g, dir := testRepo(t)
	ctx := t.Context()
	name := "*.scm"
	for _, path := range []string{name, "other.scm"} {
		writeFile(t, filepath.Join(dir, path), "original\n")
	}
	untracked := statusOf(t, g)[name]
	if pair, err := g.ChangeTexts(ctx, untracked, false); err != nil || pair.Old.Text != "" || pair.New.Text != "original\n" {
		t.Fatalf("untracked texts %+v, err %v", pair, err)
	}
	if err := g.Stage(ctx, name); err != nil {
		t.Fatal(err)
	}
	if other := statusOf(t, g)["other.scm"]; !other.Untracked {
		t.Fatalf("stage selected another file: %+v", other)
	}
	if err := g.Stage(ctx, "other.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(ctx, "baseline"); err != nil {
		t.Fatal(err)
	}
	for _, path := range []string{name, "other.scm"} {
		writeFile(t, filepath.Join(dir, path), "changed\n")
	}
	entry := statusOf(t, g)[name]
	if pair, err := g.ChangeTexts(ctx, entry, false); err != nil || pair.Old.Text != "original\n" || pair.New.Text != "changed\n" {
		t.Fatalf("unstaged texts %+v, err %v", pair, err)
	}
	if err := g.Discard(ctx, name); err != nil {
		t.Fatal(err)
	}
	if !statusOf(t, g)["other.scm"].Unstaged {
		t.Fatal("discard restored another path")
	}
}

func TestGitLineCounts(t *testing.T) {
	g, dir := testRepo(t)
	path := filepath.Join(dir, "config.scm")
	writeFile(t, path, "(define %system 1)\n(define %other 2)\n(define %third 3)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "feat: 初始提交"); err != nil {
		t.Fatal(err)
	}
	writeFile(t, path, "(define %system 1)\n(define %third 3)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	writeFile(t, path, "(define %system 1)\n(define %third 3)\n(define %new 4)\n")
	entry := statusOf(t, g)["config.scm"]
	if entry.StagedAdds != 0 || entry.StagedDels != 1 {
		t.Fatalf("staged counts = %+v, want 0+1-", entry)
	}
	if entry.WtAdds != 1 || entry.WtDels != 0 {
		t.Fatalf("worktree counts = %+v, want 1+0-", entry)
	}
}

func TestGitChangeTextsDeletionAndAddition(t *testing.T) {
	g, dir := testRepo(t)
	path := filepath.Join(dir, "config.scm")
	writeFile(t, path, "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "feat: 初始提交"); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(path); err != nil {
		t.Fatal(err)
	}
	entry := statusOf(t, g)["config.scm"]
	if !entry.Unstaged || !entry.Deleted {
		t.Fatalf("entry = %+v, want an unstaged deletion", entry)
	}
	pair, err := g.ChangeTexts(context.Background(), entry, false)
	if err != nil {
		t.Fatal(err)
	}
	if pair.Old.Text != "(define %system 1)\n" || pair.New.Text != "" {
		t.Fatalf("deletion texts = %+v, want the whole file old", pair)
	}
}

func TestGitStash(t *testing.T) {
	g, dir := testRepo(t)
	path := filepath.Join(dir, "config.scm")
	writeFile(t, path, "(define %system 1)\n")
	if err := g.Stage(context.Background(), "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(context.Background(), "feat: 初始提交"); err != nil {
		t.Fatal(err)
	}
	if n, err := g.StashCount(context.Background()); err != nil || n != 0 {
		t.Fatalf("StashCount = %d, %v, want 0", n, err)
	}
	writeFile(t, path, "(define %system 2)\n")
	writeFile(t, filepath.Join(dir, "untracked.scm"), "(define %new 1)\n")
	if err := g.StashPush(context.Background()); err != nil {
		t.Fatal(err)
	}
	if entries := statusOf(t, g); len(entries) != 0 {
		t.Fatalf("after StashPush: %+v, want a clean tree", entries)
	}
	if n, err := g.StashCount(context.Background()); err != nil || n != 1 {
		t.Fatalf("StashCount = %d, %v, want 1", n, err)
	}
	if err := g.StashPop(context.Background()); err != nil {
		t.Fatal(err)
	}
	entries := statusOf(t, g)
	if !entries["config.scm"].Unstaged || !entries["untracked.scm"].Untracked {
		t.Fatalf("after StashPop: %+v, want both changes back", entries)
	}
	if n, err := g.StashCount(context.Background()); err != nil || n != 0 {
		t.Fatalf("StashCount = %d, %v, want the entry dropped", n, err)
	}
}

// CommitPaths takes the named paths alone: what the user had staged for
// other paths stays in the index, and the commit holds nothing of it.
func TestGitCommitPathsLeavesOtherStagedChanges(t *testing.T) {
	g, dir := testRepo(t)
	ctx := context.Background()
	writeFile(t, filepath.Join(dir, "channel.lock"), "lock 1\n")
	writeFile(t, filepath.Join(dir, "config.scm"), "config 1\n")
	if err := g.Stage(ctx, "channel.lock", "config.scm"); err != nil {
		t.Fatal(err)
	}
	if _, err := g.Commit(ctx, "init\n"); err != nil {
		t.Fatal(err)
	}
	// The user staged config.scm and is not done with it.
	writeFile(t, filepath.Join(dir, "config.scm"), "config 2\n")
	if err := g.Stage(ctx, "config.scm"); err != nil {
		t.Fatal(err)
	}
	writeFile(t, filepath.Join(dir, "channel.lock"), "lock 2\n")

	if _, err := g.CommitPaths(ctx, []string{"channel.lock"}, "build(channel.lock): bump\n", false); err != nil {
		t.Fatal(err)
	}
	if held := git(t, dir, "show", "--name-only", "--format=", "HEAD"); strings.TrimSpace(held) != "channel.lock" {
		t.Fatalf("the commit holds %q, want channel.lock alone", held)
	}
	if staged := git(t, dir, "diff", "--cached", "--name-only"); strings.TrimSpace(staged) != "config.scm" {
		t.Fatalf("still staged: %q, want config.scm", staged)
	}
}

// sign asks for a signature and fails without a usable key; without it
// the commit is made unsigned even where the repository signs every
// commit, which is what an unattended run needs.
func TestGitCommitPathsSign(t *testing.T) {
	g, dir := testRepo(t)
	ctx := context.Background()
	writeFile(t, filepath.Join(dir, "channel.lock"), "lock 1\n")
	git(t, dir, "add", "channel.lock")
	git(t, dir, "commit", "-q", "-m", "init")
	git(t, dir, "config", "user.signingkey", "0000000000000000000000000000000000000000")
	git(t, dir, "config", "commit.gpgsign", "true")
	git(t, dir, "config", "gpg.program", filepath.Join(dir, "no-such-gpg"))
	writeFile(t, filepath.Join(dir, "channel.lock"), "lock 2\n")

	if _, err := g.CommitPaths(ctx, []string{"channel.lock"}, "signed\n", true); err == nil {
		t.Fatal("sign = true without a usable key: want the signing failure")
	}
	if _, err := g.CommitPaths(ctx, []string{"channel.lock"}, "unsigned\n", false); err != nil {
		t.Fatalf("sign = false where the repository signs: %v", err)
	}
	if latest := git(t, dir, "log", "-1", "--format=%G? %s"); !strings.HasPrefix(latest, "N ") {
		t.Fatalf("latest commit = %q, want an unsigned one", strings.TrimSpace(latest))
	}
}

func TestGitCommitState(t *testing.T) {
	g, dir := testRepo(t)
	ctx := context.Background()
	writeFile(t, filepath.Join(dir, "config.scm"), "base\n")
	git(t, dir, "add", "config.scm")
	git(t, dir, "commit", "-q", "-m", "init")
	if err := g.CommitState(ctx); err != nil {
		t.Fatalf("on a branch: %v", err)
	}

	git(t, dir, "checkout", "-q", "--detach")
	if err := g.CommitState(ctx); err == nil || !strings.Contains(err.Error(), "detached") {
		t.Fatalf("detached HEAD: %v, want a refusal naming it", err)
	}

	// Two branches changing the same line cannot be rebased: git stops
	// with a conflict and leaves the operation in progress.
	git(t, dir, "checkout", "-q", "-b", "topic", "main")
	writeFile(t, filepath.Join(dir, "config.scm"), "topic\n")
	git(t, dir, "commit", "-q", "-am", "topic")
	git(t, dir, "checkout", "-q", "main")
	writeFile(t, filepath.Join(dir, "config.scm"), "main\n")
	git(t, dir, "commit", "-q", "-am", "main")
	rebase := exec.Command("git", "rebase", "topic")
	rebase.Dir = dir
	if err := rebase.Run(); err == nil {
		t.Fatal("the rebase applied: the conflict is what leaves it in progress")
	}
	if err := g.CommitState(ctx); err == nil || !strings.Contains(err.Error(), "rebase") {
		t.Fatalf("rebase in progress: %v, want a refusal naming it", err)
	}
}

// Init 用 deploy 的 gitEnv 白名单启动 git：调用方环境里的 GIT_DIR 不会
// 把仓库初始化到别处，目标目录得到自己的 .git。
func TestGitInitIgnoresGITDir(t *testing.T) {
	target := t.TempDir()
	other := t.TempDir()
	t.Setenv("GIT_DIR", filepath.Join(other, "elsewhere.git"))
	if err := (Git{Dir: target}).Init(context.Background()); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(target, ".git")); err != nil {
		t.Errorf("目标目录没有 .git: %v", err)
	}
	if _, err := os.Stat(filepath.Join(other, "elsewhere.git")); !os.IsNotExist(err) {
		t.Errorf("GIT_DIR 泄漏进 Init: %v", err)
	}
}
