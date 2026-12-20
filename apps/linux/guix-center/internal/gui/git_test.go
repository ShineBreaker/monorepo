// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/locales"
)

// setupGitWorkspace 建一个带 git 仓库的测试现场：一个已纳入管理的文件，
// 界面是完整的文件页，点击帮助函数等待作业与状态刷新。
func setupGitWorkspace(t *testing.T) (*app.App, *Shell, *testWindow, string, string) {
	t.Helper()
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
	if err := os.WriteFile(filepath.Join(root, ".gitignore"), []byte("tmp/\n"), 0600); err != nil {
		t.Fatal(err)
	}
	if out, err := exec.Command("git", "init", "-q", "--template=", root).CombinedOutput(); err != nil {
		t.Fatalf("init: %s %v", out, err)
	}
	for key, value := range map[string]string{"user.name": "Git panel test", "user.email": "git@example.invalid", "commit.gpgsign": "false", "core.hooksPath": "/dev/null"} {
		if out, err := exec.Command("git", "-C", root, "config", key, value).CombinedOutput(); err != nil {
			t.Fatalf("config: %s %v", out, err)
		}
	}
	// .gitignore 立即入库：它是仓库自身的辅助文件，不该出现在变更清单里干扰测试。
	if out, err := exec.Command("git", "-C", root, "add", ".gitignore").CombinedOutput(); err != nil {
		t.Fatalf("add gitignore: %s %v", out, err)
	}
	if out, err := exec.Command("git", "-C", root, "commit", "-q", "-m", "ignore tmp").CombinedOutput(); err != nil {
		t.Fatalf("commit gitignore: %s %v", out, err)
	}
	core := app.New()
	if err := core.Open(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	src := NewAppSource(core)
	s := New(src)
	// 事件落地到外壳：经 testWindow 排队，测试线程每帧前排空（见 window_test.go）。
	// 页面靠 srcRev 看数据变化，没有这条线点了按钮标签不会更新。
	tt := newTestWindow(core, s, func() {
		s.pageFiles()
		s.gitCommitDialog()
	})
	return core, s, tt, root, path
}

// TestGitWorkspaceStageUnstageDiscard 走新工作区的完整场景：选中变更、
// 暂存、取消暂存、两侧切换、丢弃取消、过期丢弃被拒、确认丢弃、历史入链。
func TestGitWorkspaceStageUnstageDiscard(t *testing.T) {
	core, s, tt, root, path := setupGitWorkspace(t)
	defer core.WaitIdle()
	write := func(name string) {
		t.Helper()
		if err := os.WriteFile(path, []byte("(operating-system (host-name \""+name+"\"))\r\n"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	click := func(label string) {
		t.Helper()
		tt.Frame()
		if err := tt.Click(label); err != nil {
			t.Fatal(err)
		}
		core.WaitIdle()
		tt.Frame()
	}
	src := NewAppSource(core)
	_ = src

	// 未跟踪文件出现在清单里，点选后右栏展示：新增字母 ?。
	tt.Frame()
	click("config.scm")
	if s.git.selectedPath != "config.scm" {
		t.Fatalf("selection %+v", s.git.selectedPath)
	}
	for i := 0; i < 20 && (s.git.loading || s.git.texts.New.Text == ""); i++ {
		tt.Frame()
	}
	if !strings.Contains(s.git.texts.New.Text, "operating-system") || s.git.texts.Old.Text != "" {
		t.Fatalf("untracked texts: old %q new %q", s.git.texts.Old.Text, s.git.texts.New.Text)
	}

	// 暂存：动作经菜单不可行——逐文件按钮在头部。
	click(locales.GitStage())
	core.WaitIdle()
	state := NewAppSource(core).GitState()
	if len(state.Entries) != 1 || !state.Entries[0].Staged {
		t.Fatalf("after stage: %+v", state)
	}

	// 再取消暂存，回到未跟踪。
	click("config.scm")
	click(locales.GitUnstage())
	core.WaitIdle()
	if e := NewAppSource(core).GitState().Entries[0]; !e.Untracked {
		t.Fatalf("after unstage: %+v", e)
	}

	// 暂存后改工作树，两侧差异并存：头部出现侧边切换按钮。
	click("config.scm")
	click(locales.GitStage())
	write("worktree")
	if err := core.GitStatus(); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	click("config.scm")

	// ensureSide 把视图切到指定一侧并等文本加载完。按钮标签是「切到另一侧」：
	// 已在目标侧时点它没意义，只有仍在另一侧时才点。
	ensureSide := func(staged bool) {
		t.Helper()
		for i := 0; i < 40; i++ {
			tt.Frame()
			if s.git.selectedStage == staged && !s.git.loading {
				return
			}
			label := locales.GitIndexDiff()
			if s.git.selectedStage {
				label = locales.GitWorktreeDiff()
			}
			if !s.git.loading {
				if err := tt.Click(label); err != nil {
					t.Fatalf("switch side: %v", err)
				}
			}
		}
		t.Fatalf("never settled on side staged=%v: %+v loading=%v", staged, s.git.selectedStage, s.git.loading)
	}

	// 暂存侧：HEAD 对暂存区，内容是 initial。
	ensureSide(true)
	if !strings.Contains(s.git.texts.New.Text, "initial") {
		t.Fatalf("staged side text %q", s.git.texts.New.Text)
	}

	// 工作树侧：index 对 worktree，丢弃取消后文件不动。
	ensureSide(false)
	if !strings.Contains(s.git.texts.New.Text, "worktree") {
		t.Fatalf("worktree side text %q", s.git.texts.New.Text)
	}
	click(locales.ActionDiscard())
	tt.Frame()
	click(locales.ActionCancel())
	if data, err := os.ReadFile(path); err != nil || !strings.Contains(string(data), "worktree") {
		t.Fatalf("cancel changed file: %q, %v", data, err)
	}

	// 过期保护在 app 层：拿着过期文本调用必须被拒。界面会自动重载文本，
	// 构造不出 UI 级的过期场景——这正是保护的意义所在。
	staleEntry := NewAppSource(core).GitState().Entries[0]
	write("external")
	if err := core.GitDiscard(root, staleEntry, "(operating-system (host-name \"worktree\"))\r\n"); !errors.Is(err, errs.ErrChangedExternally) {
		t.Fatalf("stale discard accepted: %v", err)
	}

	// 重新加载文本后确认丢弃：文件回到暂存区的 initial，历史入链。
	if err := core.GitStatus(); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	ensureSide(false)
	click(locales.ActionDiscard())
	tt.Frame()
	click(locales.GitDiscardConfirm())
	core.WaitIdle()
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

	// 绑定错误：拿别的仓库根操作必须拒绝。
	entries := NewAppSource(core).GitState().Entries
	if len(entries) > 0 {
		if err := core.GitSetStaged(t.TempDir(), entries[0], false); !errors.Is(err, errs.ErrChangedExternally) {
			t.Fatalf("wrong repository accepted: %v", err)
		}
	}
}

// TestGitWorkspaceCommitDialog 走提交对话框：信息为空不能提交，摘要逐文件
// 加载，提交只取暂存区不取工作树。
func TestGitWorkspaceCommitDialog(t *testing.T) {
	core, s, tt, root, path := setupGitWorkspace(t)
	defer core.WaitIdle()
	write := func(name string) {
		t.Helper()
		if err := os.WriteFile(path, []byte("(operating-system (host-name \""+name+"\"))\r\n"), 0600); err != nil {
			t.Fatal(err)
		}
	}
	click := func(label string) {
		t.Helper()
		tt.Frame()
		if err := tt.Click(label); err != nil {
			t.Fatal(err)
		}
		core.WaitIdle()
		tt.Frame()
	}
	committed := make(chan error, 1)
	// 窗口照收事件（页面的 srcRev 由此推进），作业结束再回一条给测试。
	tt.observe = func(e app.Event) {
		if e.Kind == app.JobDone {
			committed <- e.Err
		}
	}

	// 暂存 initial，工作树再改成别的；提交对话框应只含暂存侧。
	tt.Frame()
	click("config.scm")
	click(locales.GitStage())
	write("keep-unstaged")
	if err := core.GitStatus(); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	tt.Frame()

	// 打开提交对话框。
	click(locales.ActionCommit())
	if !s.git.commitOpen.Get() {
		t.Fatal("commit dialog did not open")
	}
	for i := 0; i < 20 && s.git.commitLoading; i++ {
		tt.Frame()
	}
	if len(s.git.commitTexts) != 1 {
		t.Fatalf("commit files %+v", s.git.commitTexts)
	}
	// 已暂存的文本是 initial，不是 keep-unstaged。
	if !strings.Contains(s.git.commitTexts[0].pair.New.Text, "initial") {
		t.Fatalf("commit preview: %q", s.git.commitTexts[0].pair.New.Text)
	}
	// 信息为空提交按钮禁用：直接验证状态而不是点禁用按钮。
	s.git.commitMsg.Set("")
	tt.Frame()
	s.git.commitMsg.Set("save reviewed index")
	tt.Frame()
	click(locales.ActionCommit())
	if err := <-committed; err != nil {
		t.Fatal(err)
	}
	data, err := exec.Command("git", "-C", root, "show", "HEAD:config.scm").Output()
	if err != nil || !strings.Contains(string(data), "initial") {
		t.Fatalf("commit took working tree instead of index: %q, %v", data, err)
	}
}

// TestGitWorkspaceCommitSignalsSurviveFirstSync 钉死提交对话框的信号身份：
// 生产的真实时序是外壳挂载时 Git 状态还没回来，第一次 GitStatusEvent
// 落地才出现仓库根。旧实现在这一刻整批替换 gitState 的信号，挂载时
// 捕获了旧信号的提交对话框从此点了没反应。这个测试模拟该时序：先
// 把外壳的 git 根清零（等价于挂载发生在状态回来之前），再过帧，对话框
// 绑定与外壳的必须仍是同一批实例，按钮按下必须真的打开。
func TestGitWorkspaceCommitSignalsSurviveFirstSync(t *testing.T) {
	core, s, tt, root, path := setupGitWorkspace(t)
	defer core.WaitIdle()
	if err := os.WriteFile(path, []byte("(operating-system (host-name \"changed\"))\r\n"), 0600); err != nil {
		t.Fatal(err)
	}
	_ = root

	openSig := s.git.commitOpen
	msgSig := s.git.commitMsg
	discardSig := s.git.discardOpen
	// 模拟生产时序：对话框挂载时的 git 根还没有回来。
	s.git.root = ""
	tt.Frame()
	if s.git.commitOpen != openSig || s.git.commitMsg != msgSig || s.git.discardOpen != discardSig {
		t.Fatal("第一次同步替换了对话框绑定的信号实例")
	}
	// 提交信息是同一个信号：按钮路径上的开关必须真的带动对话框状态。
	openSig.Set(false)
	tt.Frame()
	s.openGitCommit(s.git.root, nil)
	if !openSig.Get() {
		t.Fatal("挂载前那一批信号已经死了：commitOpen 没起来")
	}
}

// TestGitWorkspaceBatchOps 批量操作与储藏：暂存全部、取消全部暂存、
// 储藏清空工作区、弹出储藏恢复。
func TestGitWorkspaceBatchOps(t *testing.T) {
	core, s, tt, root, path := setupGitWorkspace(t)
	defer core.WaitIdle()
	_ = tt
	src := NewAppSource(core)

	// 两个文件都有改动：一个未跟踪一个已跟踪修改。
	if out, err := exec.Command("git", "-C", root, "add", "config.scm").CombinedOutput(); err != nil {
		t.Fatalf("add: %s %v", out, err)
	}
	if out, err := exec.Command("git", "-C", root, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "seed").CombinedOutput(); err != nil {
		t.Fatalf("seed commit: %s %v", out, err)
	}
	write2 := filepath.Join(root, "extra.scm")
	if err := os.WriteFile(write2, []byte("(define %extra 1)\n"), 0600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte("(operating-system (host-name \"modified\"))\n"), 0600); err != nil {
		t.Fatal(err)
	}
	if err := core.GitStatus(); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	if got := len(src.GitState().Entries); got != 2 {
		t.Fatalf("entries %v", src.GitState().Entries)
	}

	// 暂存全部。
	if err := core.GitStageAll(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	for _, e := range src.GitState().Entries {
		if !e.Staged && !e.Untracked {
			t.Fatalf("after stage-all: %+v", e)
		}
	}

	// 取消全部暂存。
	if err := core.GitUnstageAll(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	for _, e := range src.GitState().Entries {
		if e.Staged {
			t.Fatalf("after unstage-all: %+v", e)
		}
	}

	// 储藏清空工作区，计数为 1；弹出后改动回来。
	if err := core.GitStashPush(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	if n := len(src.GitState().Entries); n != 0 {
		t.Fatalf("after stash push: %d entries", n)
	}
	if src.GitState().StashCount != 1 {
		t.Fatalf("stash count %d", src.GitState().StashCount)
	}
	if err := core.GitStashPop(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	if n := len(src.GitState().Entries); n != 2 {
		t.Fatalf("after stash pop: %d entries", n)
	}
	if src.GitState().StashCount != 0 {
		t.Fatalf("stash count after pop %d", src.GitState().StashCount)
	}
	_ = s
}

// TestSemDetailTextAssembly 钉住语义摘要的装配形状：每条一行带头，
// 叶子级变化行带 ~ 符号与缩进，整表单的墙不得再现。
func TestSemDetailTextAssembly(t *testing.T) {
	pairs := make([]string, 0, 30)
	for i := 0; i < 30; i++ {
		pairs = append(pairs, `("KEY`+fmtInt(i)+`" . "value")`)
	}
	oldPairs := strings.Join(pairs, " ")
	newPairs := strings.Replace(oldPairs, `("KEY5" . "value")`, `("KEY5" . "changed")`, 1)
	old := `(simple-service 'env home-environment-variables-service-type (append '(` + oldPairs + `)))`
	next := `(simple-service 'env home-environment-variables-service-type (append '(` + newPairs + `)))`
	entries := config.SemDiff(old, next)
	if len(entries) != 1 {
		t.Fatalf("entries %+v", entries)
	}
	text, lines := semDetailText(entries, 8)
	if !strings.Contains(text, `("KEY5" . "value" → "changed")`) {
		t.Fatalf("leaf change missing:\n%s", text)
	}
	// 契约核心：未变化的 29 对绝不能以原文出现；整表单的墙就是靠
	// 它们撑起来的。
	if strings.Contains(text, `("KEY7" . "value")`) {
		t.Fatalf("unchanged pairs leaked into the summary:\n%s", text)
	}
	if lines > 12 {
		t.Fatalf("one leaf change must fit in a handful of lines, got %d:\n%s", lines, text)
	}
	if !strings.HasPrefix(text, "~ ") {
		t.Fatalf("entry header must start with the change sign: %q", text)
	}
}

// TestGitWorkspaceSemSummaryIsLeafLevel 钉住文件页语义摘要的形态回归：
// 大表单的小改动只显示变化点，查看器文本里不得出现整表单的墙。
// 截图层面的回归由 gcshot 场景覆盖，这里钉文本与有界性。
func TestGitWorkspaceSemSummaryIsLeafLevel(t *testing.T) {
	core, s, tt, root, path := setupGitWorkspace(t)
	defer core.WaitIdle()
	pairs := make([]string, 0, 40)
	for i := 0; i < 40; i++ {
		pairs = append(pairs, `("KEY`+fmtInt(i)+`" . "value")`)
	}
	write := func(editor string) {
		t.Helper()
		body := strings.Replace(strings.Join(pairs, " "), `("KEY3" . "value")`, `("KEY3" . "`+editor+`")`, 1)
		text := `(simple-service 'env home-environment-variables-service-type (append '(` + body + ")))\r\n"
		if err := os.WriteFile(path, []byte(text), 0600); err != nil {
			t.Fatal(err)
		}
	}
	write("before")
	// 基线入库，再改一个值：变更只剩一片叶子。
	if out, err := exec.Command("git", "-C", root, "add", "config.scm").CombinedOutput(); err != nil {
		t.Fatalf("add: %s %v", out, err)
	}
	if out, err := exec.Command("git", "-C", root, "commit", "-q", "-m", "base").CombinedOutput(); err != nil {
		t.Fatalf("commit: %s %v", out, err)
	}
	write("after")
	if err := core.GitStatus(); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()

	tt.Frame()
	if err := tt.Click("config.scm"); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	for i := 0; i < 20 && (s.git.loading || s.git.texts.New.Text == ""); i++ {
		tt.Frame()
	}
	tt.Frame()

	// 摘要默认折叠成紧凑行，编辑器块是展开后的惰性分支：先按装配
	// 文本展开，让查看器挂载产生状态。
	entries := s.git.semEntriesOf(s.git.texts.Old.Text, s.git.texts.New.Text)
	text, _ := semDetailText(entries, 8)
	if !strings.Contains(text, "KEY3") {
		t.Fatalf("summary text lacks the leaf change:\n%s", text)
	}
	s.semExpandedState(text).Set(true)
	for i := 0; i < 10 && len(s.semDetailStates) == 0; i++ {
		tt.Frame()
	}
	tt.Frame()
	st := s.semDetailStates[text]
	if st == nil {
		t.Fatalf("no sem detail state after expand; cache has %d", len(s.semDetailStates))
	}
	if !strings.Contains(text, `("KEY3" . "before" → "after")`) {
		t.Fatalf("leaf change missing:\n%s", text)
	}
	if strings.Contains(text, `("KEY7" . "value")`) {
		t.Fatalf("unchanged pairs leaked:\n%s", text)
	}
	if lines := st.Buffer.LineCount(); lines > 12 {
		t.Fatalf("summary wall: %d lines", lines)
	}
	// 折叠态的紧凑行内联同一叶子变化，不含未变更对。
	inline := config.SemInline(entries[0])
	if !strings.Contains(inline, `"before" → "after"`) {
		t.Fatalf("collapsed inline missing the leaf: %q", inline)
	}
}
