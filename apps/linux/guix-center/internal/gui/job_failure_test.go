// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/buildtree"
)

// failedJobSource 提供一个作业，测试在事件之间改它的状态。
type failedJobSource struct {
	fakeSource
	job JobLine
}

func (s *failedJobSource) Jobs() []JobLine { return []JobLine{s.job} }

// TestJobFailureBanner 构建失败的作业在面板顶部点名失败的派生物、它的
// Guix 构建日志（原因在那份日志里）与作业自己的完整输出；「复制日志
// 路径」把构建日志路径放进剪贴板；没有失败的作业不出横幅。
func TestJobFailureBanner(t *testing.T) {
	var copied string
	old := copyText
	copyText = func(text string) error { copied = text; return nil }
	t.Cleanup(func() { copyText = old })

	const buildLog = "/var/log/guix/drvs/6a/nkh12-antigravity-2.42.0.drv.gz"
	const jobLog = "/home/u/.cache/guix-center/jobs/20261219-175017.612-5555fbfa.log"
	src := &failedJobSource{job: JobLine{
		ID: "job-1", Title: "重建系统", State: "failed", Detail: "! 构建失败: 构建退出码 1", LogPath: jobLog,
		Tree: &buildtree.Snapshot{Nodes: map[string]buildtree.NodeView{
			"a": {Name: "antigravity-2.42.0-6194469217894400", Status: buildtree.Failed, LogFile: buildLog},
			"b": {Name: "zig-0.15.0-2876.0978566", Status: buildtree.Done},
		}},
	}}
	s := New(src)
	tt := ui.NewTester(s.View, 1208, 900)
	tt.Frame()
	for _, want := range []string{"构建失败", "antigravity-2.42.0 6194469217894400", buildLog, jobLog, "查看详细"} {
		if !tt.HasText(want) {
			t.Errorf("失败横幅缺少 %q: %q", want, tt.Texts())
		}
	}
	if err := tt.Click("复制日志路径"); err != nil {
		t.Fatalf("click copy: %v", err)
	}
	if copied != buildLog {
		t.Errorf("copied %q, want the build log path", copied)
	}

	// 没有构建树的失败作业：错误本身作标题，复制的是作业日志的路径。
	src.job.Tree = nil
	s.OnEvent(app.Event{Kind: app.SnapshotReady})
	tt.Frame()
	if !tt.HasText("构建失败: 构建退出码 1") {
		t.Errorf("横幅没有报出错误: %q", tt.Texts())
	}
	copied = ""
	if err := tt.Click("复制日志路径"); err != nil {
		t.Fatalf("click copy: %v", err)
	}
	if copied != jobLog {
		t.Errorf("copied %q, want the job log path", copied)
	}

	// 没有失败的作业不出横幅。
	src.job.State, src.job.Detail = "done", ""
	s.OnEvent(app.Event{Kind: app.SnapshotReady})
	tt.Frame()
	if tt.HasText(buildLog) || tt.HasText(jobLog) {
		t.Errorf("成功的作业出了失败横幅: %q", tt.Texts())
	}
}

// TestJobFailureReopensPanel 最新的作业失败时面板拉回来并展开，保持在图形化
// 视图（不强制切入原始终端日志）；用户可点击「查看详细」再看日志。别的作业
// 结束、或作业没有失败，都不动面板。
func TestJobFailureReopensPanel(t *testing.T) {
	src := &failedJobSource{job: JobLine{ID: "job-1", Title: "重建系统", State: "running"}}
	s := New(src)
	s.jobOpen.Set(false)
	s.jobTab.Set("")

	src.job.State = "failed"
	s.OnEvent(app.Event{Kind: app.JobDone, ID: "job-1", Err: errors.New("构建退出码 1")})
	if !s.jobOpen.Peek() || s.jobTab.Peek() == "log" {
		t.Errorf("failed job: open %v tab %q, want open on graphical view", s.jobOpen.Peek(), s.jobTab.Peek())
	}

	s.jobOpen.Set(false)
	s.OnEvent(app.Event{Kind: app.JobDone, ID: "job-0", Err: errors.New("部署基线快照失败")})
	if s.jobOpen.Peek() {
		t.Error("another job's event reopened the panel")
	}
	src.job.State = "done"
	s.OnEvent(app.Event{Kind: app.JobDone, ID: "job-1"})
	if s.jobOpen.Peek() {
		t.Error("a job that ended well reopened the panel")
	}
}
