// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
)

// jobCountingSource 统计页面与作业面板各自读数据源的次数。
type jobCountingSource struct {
	fakeSource
	job       JobLine
	pageReads int
	jobReads  int
}

func (s *jobCountingSource) Fields(group string) []Field {
	s.pageReads++
	return s.fakeSource.Fields(group)
}

func (s *jobCountingSource) Jobs() []JobLine {
	s.jobReads++
	return []JobLine{s.job}
}

// TestJobLinesRefreshOnlyTheJobStrip 钉住 JobLines 的落点：作业输出只让
// 作业面板重算并跟上内容，页面不跟着重算；其余事件仍推进数据版本。
func TestJobLinesRefreshOnlyTheJobStrip(t *testing.T) {
	src := &jobCountingSource{job: JobLine{ID: "job-1", Title: "重建索引", State: "running", Detail: "扫描中"}}
	s := New(src)
	s.Navigate("/config/system")
	tt := ui.NewTester(s.View, 1208, 900)
	tt.Frame()
	if !tt.HasText("扫描中") {
		t.Fatalf("作业面板没有显示作业详情: %q", tt.Texts())
	}
	pages, strips := src.pageReads, src.jobReads
	src.job.Detail = "索引 50%"
	s.OnEvent(app.Event{Kind: app.JobLines})
	tt.Frame()
	if src.pageReads != pages {
		t.Fatalf("JobLines 让页面重算了：Fields 读取 %d → %d", pages, src.pageReads)
	}
	if src.jobReads == strips {
		t.Fatal("JobLines 没有让作业面板重算")
	}
	if !tt.HasText("索引 50%") {
		t.Fatalf("作业面板没有跟上输出: %q", tt.Texts())
	}
	s.OnEvent(app.Event{Kind: app.SnapshotReady})
	tt.Frame()
	if src.pageReads == pages {
		t.Fatal("SnapshotReady 没有让页面重算")
	}
}
