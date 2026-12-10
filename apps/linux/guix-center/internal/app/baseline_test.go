// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// initGitRepo 把 fixture 仓库变成 git 仓库并提交全部内容。
func initGitRepo(t *testing.T, root string) {
	t.Helper()
	run := func(args ...string) {
		t.Helper()
		if out, err := exec.Command("git", append([]string{"-C", root}, args...)...).CombinedOutput(); err != nil {
			t.Fatalf("git %v: %s %v", args, out, err)
		}
	}
	run("init", "-q", "--template=")
	for key, value := range map[string]string{"user.name": "test", "user.email": "t@example.invalid", "commit.gpgsign": "false", "core.hooksPath": "/dev/null"} {
		run("config", key, value)
	}
	run("add", "-A")
	run("commit", "-q", "-m", "base")
}

// TestPendingModularBaselineSeesModuleChanges 钉死本修复的核心：模块化
// 仓库的待应用对比必须看见模块改动。基线解析经提交扫描命中部署时的
// 提交，两侧都是展开产物。
func TestPendingModularBaselineSeesModuleChanges(t *testing.T) {
	root := writeFixture(t)
	initGitRepo(t, root)
	repo, err := config.Open(root)
	if err != nil {
		t.Fatal(err)
	}
	m, err := config.Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	// 世代保存的是部署时的原始入口（模块化）：字节与 HEAD 一致。
	rawEntry, err := os.ReadFile(m.Repo.Abs(m.Repo.Entry))
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	snap := &guixstate.Snapshot{SystemConfig: filepath.Join(dir, "configuration.scm")}
	writeFile(t, snap.SystemConfig, string(rawEntry))
	cache := &baselineCache{}

	// 无改动：基线展开与工作树展开相同，没有待应用差异。
	pending, err := pendingNow(m, snap, cache)
	if err != nil {
		t.Fatal(err)
	}
	if pending.System.Changed() {
		t.Fatalf("deployed state must not be pending:\n%.400s", pending.System.Unified(2))
	}

	// 改模块（不提交）：待应用差异必须出现，且两侧都是展开文本。
	writeFile(t, filepath.Join(root, "modules/packages/base.scm"), `;;; 基础软件
(define-module (packages base))

(define %packages-base
  (specifications->packages
    (list "git"
          "curl"
          "ripgrep")))
`)
	pending, err = pendingNow(m, snap, cache)
	if err != nil {
		t.Fatal(err)
	}
	if !pending.System.Changed() {
		t.Fatal("module edit must be pending")
	}
	if !strings.Contains(pending.System.New.Text, "ripgrep") {
		t.Fatalf("new side lacks module edit:\n%.300s", pending.System.New.Text)
	}
	if strings.Contains(pending.System.Old.Text, "ripgrep") {
		t.Fatal("baseline must not have the edit")
	}
	if !strings.Contains(pending.System.Old.Text, "git") {
		t.Fatal("baseline is not the expanded configuration")
	}
	// 统计意义：差异只在展开文本的模块区，不是入口级的假一致。
	diff := pending.System.Unified(1)
	if !strings.Contains(diff, "ripgrep") {
		t.Fatalf("unified diff lacks the module change:\n%s", diff)
	}
}

// TestPendingBaselineFallsBackWithoutGitHistory 没有 git 历史可解析时
// 退回入口级对比：Changed 为假，不产出模块噪音。
func TestPendingBaselineFallsBackWithoutGitHistory(t *testing.T) {
	root := writeFixture(t)
	initGitRepo(t, root)
	repo, err := config.Open(root)
	if err != nil {
		t.Fatal(err)
	}
	m, err := config.Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	rawEntry, err := os.ReadFile(m.Repo.Abs(m.Repo.Entry))
	if err != nil {
		t.Fatal(err)
	}
	// 伪造一个不在任何提交里的世代入口：尾部加一行注释。
	dir := t.TempDir()
	snap := &guixstate.Snapshot{SystemConfig: filepath.Join(dir, "configuration.scm")}
	writeFile(t, snap.SystemConfig, string(rawEntry)+"\n;; deployed outside git\n")
	pending, err := pendingNow(m, snap, &baselineCache{})
	if err != nil {
		t.Fatal(err)
	}
	// 工作树入口与世代只相差那行注释：入口级对比报 Changed，
	// 但绝不能冒出整树展开的数百条模块内容。
	if !pending.System.Changed() {
		t.Fatal("diverged entry should be changed at entry level")
	}
	if strings.Contains(pending.System.Unified(1), "%packages-base") {
		t.Fatal("fallback comparison leaked expanded module content")
	}
}
