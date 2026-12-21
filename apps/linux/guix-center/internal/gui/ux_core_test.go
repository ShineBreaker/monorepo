// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/deploy"
)

// undoTestSource 模拟启用了 Git 快照链的数据源，用于验证「撤销优于确认」与乐观更新闭环。
type undoTestSource struct {
	AppSource
	gitBacked bool
	snaps     []deploy.Commit
	removed   []struct {
		coll string
		idx  int
	}
	restoredHash string
	removeErr    error
	restoreErr   error
}

func (u *undoTestSource) RepoIsGit() bool { return u.gitBacked }

func (u *undoTestSource) Snapshots() ([]deploy.Commit, error) { return u.snaps, nil }

func (u *undoTestSource) RemoveItem(coll string, i int) error {
	if u.removeErr != nil {
		return u.removeErr
	}
	u.removed = append(u.removed, struct {
		coll string
		idx  int
	}{coll, i})
	return nil
}

func (u *undoTestSource) RestoreTo(hash string) error {
	if u.restoreErr != nil {
		return u.restoreErr
	}
	u.restoredHash = hash
	return nil
}

func TestUndoFirstRemoveAndRestore(t *testing.T) {
	src := &undoTestSource{
		AppSource: AppSource{App: app.New()},
		gitBacked: true,
		snaps: []deploy.Commit{
			{Hash: "abcdef123456", When: time.Now(), Subject: "之前状态"},
		},
	}
	sh := New(src)
	sh.removeItems([]pendingRemoval{{coll: "pkg-coll", index: 3, label: "ripgrep"}})

	if sh.config.removeOpen.Get() {
		t.Fatal("Git 快照仓库下移除条目不应弹出阻塞确认框")
	}
	if len(src.removed) != 1 || src.removed[0].coll != "pkg-coll" || src.removed[0].idx != 3 {
		t.Fatalf("应直接执行移除，got %+v", src.removed)
	}
	if !sh.isOptimisticallyRemoved("pkg-coll", 3) {
		t.Fatal("移除后当帧应标记为乐观移除")
	}
	if !sh.canUndo() {
		t.Fatal("移除成功后应记录可撤销点")
	}
	if !sh.undoLast() {
		t.Fatal("undoLast 应成功执行")
	}
	if src.restoredHash != "abcdef123456" {
		t.Fatalf("撤销应恢复至编辑前快照 abcdef123456，got %q", src.restoredHash)
	}
	if sh.canUndo() {
		t.Fatal("撤销完成后应清空最近撤销记录")
	}

	// ModelLoaded 重载后应清空乐观覆盖表
	sh.OnEvent(app.Event{Kind: app.ModelLoaded})
	if sh.isOptimisticallyRemoved("pkg-coll", 3) {
		t.Fatal("ModelLoaded 后乐观移除标记应清空")
	}
}

func TestRecordUndoableTargetsPreEditState(t *testing.T) {
	old := deploy.Commit{Hash: "bcf24969", Subject: "添加软件包 gdb"}
	baseline := deploy.Commit{Hash: "49dd6f2e", Subject: "外部改动"}
	write1 := deploy.Commit{Hash: "c8ae3a65", Subject: "移除频道 jeans"}
	write2 := deploy.Commit{Hash: "d9bf4b76", Subject: "移除频道 bluebox"}
	initial := deploy.Commit{Hash: "e852a0af", Subject: "初始状态"}
	cases := []struct {
		name   string
		before []deploy.Commit
		after  []deploy.Commit
		want   string
	}{
		{"首次编辑取初始基线", nil, []deploy.Commit{write1, initial}, initial.Hash},
		{"外部改动后取外部改动基线", []deploy.Commit{old}, []deploy.Commit{write1, baseline, old}, baseline.Hash},
		{"无外部改动取编辑前顶端", []deploy.Commit{old}, []deploy.Commit{write1, old}, old.Hash},
		{"无新增快照取编辑前顶端", []deploy.Commit{old}, []deploy.Commit{old}, old.Hash},
		{"批量编辑取编辑前顶端", []deploy.Commit{old}, []deploy.Commit{write2, write1, old}, old.Hash},
		{"批量编辑前有外部改动取基线", []deploy.Commit{old}, []deploy.Commit{write2, write1, baseline, old}, baseline.Hash},
		{"写入快照缺失只剩基线", []deploy.Commit{old}, []deploy.Commit{baseline, old}, baseline.Hash},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			src := &undoTestSource{
				AppSource: AppSource{App: app.New()},
				gitBacked: true,
				snaps:     tc.before,
			}
			sh := New(src)
			if err := sh.recordUndoable("测试", func() error {
				src.snaps = tc.after
				return nil
			}); err != nil {
				t.Fatal(err)
			}
			if sh.lastUndo.PrevHash != tc.want {
				t.Fatalf("撤销点 = %q, want %q", sh.lastUndo.PrevHash, tc.want)
			}
		})
	}
}

func TestOptimisticRemoveRollbackOnError(t *testing.T) {
	src := &undoTestSource{
		AppSource: AppSource{App: app.New()},
		gitBacked: true,
		snaps:     []deploy.Commit{{Hash: "11112222", When: time.Now(), Subject: "base"}},
		removeErr: errors.New("磁盘只读"),
	}
	sh := New(src)
	sh.removeItems([]pendingRemoval{{coll: "pkg-coll", index: 1, label: "git"}})
	if sh.isOptimisticallyRemoved("pkg-coll", 1) {
		t.Fatal("移除失败后乐观标记必须回滚")
	}
	if sh.config.actionErr.Get() == "" {
		t.Fatal("移除失败后应通过 actionErr 横幅汇报错误")
	}
}

func TestNonGitRepoFallsBackToConfirmDialog(t *testing.T) {
	src := &undoTestSource{
		AppSource: AppSource{App: app.New()},
		gitBacked: false,
	}
	sh := New(src)
	sh.removeItems([]pendingRemoval{{coll: "pkg-coll", index: 0, label: "vim"}})
	if !sh.config.removeOpen.Get() {
		t.Fatal("非 Git 仓库无快照保护时应安全回退至确认对话框")
	}
}

func TestGlobalShortcutsAndCommandExecution(t *testing.T) {
	sh := New(fakeSource{})
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()

	// Ctrl+2 -> /config/software, Ctrl+3 -> /config/services, Alt+Left -> /config/software
	tt.Key(ui.Ctrl, ui.Key2)
	tt.Frame()
	if got := sh.router.Path(); got != "/config/software" {
		t.Fatalf("Ctrl+2 route = %q, want /config/software", got)
	}
	tt.Key(ui.Ctrl, ui.Key3)
	tt.Frame()
	if got := sh.router.Path(); got != "/config/services" {
		t.Fatalf("Ctrl+3 route = %q, want /config/services", got)
	}
	tt.Key(ui.Alt, ui.KeyLeft)
	tt.Frame()
	if got := sh.router.Path(); got != "/config/software" {
		t.Fatalf("Alt+Left route = %q, want /config/software", got)
	}

	// Ctrl+/ 打开快捷键速查表，Esc 关闭
	tt.Key(ui.Ctrl, ui.KeySlash)
	tt.Frame()
	if !sh.shortcutsOpen.Get() {
		t.Fatal("Ctrl+/ 未打开快捷键速查表")
	}
	if !tt.HasText("键盘快捷键") {
		t.Fatal("快捷键速查表未渲染标题")
	}
	tt.Key(0, ui.KeyEscape)
	tt.Frame()
	if sh.shortcutsOpen.Get() {
		t.Fatal("Esc 未关闭快捷键速查表")
	}

	// 命令面板可执行指令：cmd:apply 与 cmd:shortcuts
	sh.executeCommand("cmd:apply")
	tt.Frame()
	if !sh.deploy.applyOpen.Get() {
		t.Fatal("cmd:apply 未打开应用确认框")
	}
}

func TestMiddleEllipsisAndBreadcrumb(t *testing.T) {
	long := "/home/brokenshine/Projects/dotfiles/guix-system-configs"
	got := middleEllipsis(long, 26)
	if len([]rune(got)) > 26 {
		t.Fatalf("middleEllipsis 长度超出上限: %q (%d)", got, len([]rune(got)))
	}
	if got == long {
		t.Fatalf("长路径应被中间省略: %q", got)
	}
	sec, leaf := routeBreadcrumb("/deploy/channels")
	if sec == "" || leaf == "" {
		t.Fatalf("routeBreadcrumb(/deploy/channels) = (%q, %q)", sec, leaf)
	}
}

func TestJobPanelDismissAndReopen(t *testing.T) {
	sh := New(fakeSource{})
	sh.job.Set(&JobLine{ID: "job-99", Title: "GC", State: "done", Lines: []string{"freed 1.2 GiB"}})
	tt := ui.NewTester(sh.View, 1280, 860)
	tt.Frame()
	if sh.visibleJob() == nil {
		t.Fatal("已完成作业初始应可见")
	}
	sh.jobDismissedID.Set("job-99")
	tt.Frame()
	if sh.visibleJob() != nil {
		t.Fatal("关闭后同 ID 已完成作业应隐藏")
	}
	sh.toggleJobPanel()
	tt.Frame()
	if sh.visibleJob() == nil {
		t.Fatal("Ctrl+J 应能重新唤出已关闭的作业面板")
	}
}
