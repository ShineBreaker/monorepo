// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strings"
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

func TestJobPanelGraphicalChannelsHidesTerminalUntilDetails(t *testing.T) {
	sh := New(fakeSource{})
	sh.job.Set(seedPreviewJob("更新频道", "channels", ""))
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 1100, 420)
	tt.Frame()

	for _, want := range []string{
		"更新频道",
		"正在并行同步 4 个频道（已完成 3/4）…",
		"同步频道源码",
		"构建频道环境",
		"锁定频道版本",
		"bluebox",
		"49b4aab5",
		"guix",
		"拉取最新提交",
		"详细",
	} {
		if !tt.HasText(want) {
			t.Fatalf("graphical channels panel missing %q: %v", want, tt.Texts())
		}
	}
	joined := strings.Join(tt.Texts(), "\n")
	for _, forbidden := range []string{"Updating channel", "https://git.guix.gnu.org", "→"} {
		if strings.Contains(joined, forbidden) {
			t.Fatalf("graphical channels panel leaked raw terminal text %q:\n%s", forbidden, joined)
		}
	}
	if sh.logs != nil {
		t.Fatal("log view should remain unmounted until user clicks 详细")
	}

	if err := tt.Click("详细"); err != nil {
		t.Fatalf("click 详细: %v", err)
	}
	tt.Frame()
	if sh.jobTab.Peek() != "log" || sh.logs == nil {
		t.Fatalf("expected log view after clicking 详细: tab=%q logs=%v", sh.jobTab.Peek(), sh.logs)
	}
	if !tt.HasText("收起详细") || !tt.HasText("返回图形视图") {
		t.Fatalf("detail log toolbar missing: %v", tt.Texts())
	}

	if err := tt.Click("返回图形视图"); err != nil {
		t.Fatalf("click 返回图形视图: %v", err)
	}
	tt.Frame()
	if sh.jobTab.Peek() != "" {
		t.Fatalf("expected graphical view after 返回图形视图, got tab=%q", sh.jobTab.Peek())
	}
	if untracked := tt.Untracked(); len(untracked) > 0 {
		t.Errorf("untracked signal reads: %v", untracked)
	}
	if static := tt.StaticEffects(); len(static) > 0 {
		t.Errorf("static effects: %v", static)
	}
}

func TestJobPanelTreeActiveFilterAndPackageSplit(t *testing.T) {
	sh := New(fakeSource{})
	sh.job.Set(seedPreviewJob("重建系统", "tree", ""))
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 1100, 480)
	tt.Frame()

	// 包名与版本号已拆分，阶段名已译为中文。
	for _, want := range []string{"linux-libre", "6.12.4", "构建中 64% · 编译", "firefox", "134.0", "下载 72%", "ripgrep"} {
		if !tt.HasText(want) {
			t.Fatalf("upgraded build tree missing %q: %v", want, tt.Texts())
		}
	}

	// 切换到「仅看活动」后，已完成的 ripgrep 隐藏，正在构建与下载的项保留。
	if err := tt.Click("仅看活动"); err != nil {
		t.Fatalf("click 仅看活动: %v", err)
	}
	tt.Frame()
	if tt.HasText("ripgrep") {
		t.Fatalf("completed node ripgrep should be hidden in 仅看活动 mode: %v", tt.Texts())
	}
	if !tt.HasText("linux-libre") || !tt.HasText("firefox") {
		t.Fatalf("active nodes missing in 仅看活动 mode: %v", tt.Texts())
	}

	// 切回「全部」恢复完整树。
	if err := tt.Click("全部"); err != nil {
		t.Fatalf("click 全部: %v", err)
	}
	tt.Frame()
	if !tt.HasText("ripgrep") {
		t.Fatalf("completed node ripgrep missing after returning to 全部: %v", tt.Texts())
	}
}

func TestJobPanelFailureBannerOpensDetailsOnDemand(t *testing.T) {
	sh := New(fakeSource{})
	sh.job.Set(seedPreviewJob("重建系统", "failed", ""))
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
			sh.jobPanel()
		})
	}, 1100, 520)
	tt.Frame()

	if sh.jobTab.Peek() == "log" || sh.logs != nil {
		t.Fatal("failed job should stay in graphical view until user requests details")
	}
	if err := tt.Click("查看详细"); err != nil {
		t.Fatalf("click 查看详细: %v", err)
	}
	tt.Frame()
	if sh.jobTab.Peek() != "log" || sh.logs == nil {
		t.Fatalf("clicking 查看详细 did not open log view: tab=%q logs=%v", sh.jobTab.Peek(), sh.logs)
	}
}

func TestHumanJobDetailFiltersRawTerminalText(t *testing.T) {
	got := humanJobDetail(nil, []string{
		"── check 结束 (退出码 0, 0 秒)",
		"! Updating channel 'guix' from Git repository at 'https://git.guix.gnu.org/guix.git'...",
	}, "running")
	if strings.Contains(got, "Updating channel") || strings.Contains(got, "check 结束") {
		t.Fatalf("humanJobDetail leaked raw terminal output: %q", got)
	}
}
