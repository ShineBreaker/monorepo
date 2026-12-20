// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"context"
	"os/exec"
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
)

// TestJobOutputStormKeepsWindowAlive 走生产链路：真实命令的密集输出经
// Notify 回到窗口线程，每个事件各排空一次，页面样式只在出帧时回收。
// JobLines 不限频时两百万行输出让整页重算上万次，样式表超过 MyGo 的
// 4M 上限后 panic；限频后作业结束的 JobDone 仍让面板显示最终内容。
func TestJobOutputStormKeepsWindowAlive(t *testing.T) {
	if _, err := exec.LookPath("seq"); err != nil {
		t.Skip("seq not installed")
	}
	core := app.New()
	s := New(NewAppSource(core))
	s.Navigate("/config/system")
	tt := ui.NewTester(s.View, 1208, 900)
	tt.Frame()
	// 与 main.go 一致：事件回到窗口线程落地，一个事件一次排空。
	core.Notify = func(e app.Event) { s.ctx.Post(func() { s.OnEvent(e) }) }
	spec, err := core.CommandJob("storm", false, "", []string{"seq", "1", "2000000"})
	if err != nil {
		t.Fatal(err)
	}
	done := make(chan app.Result, 1)
	go func() { done <- core.RunSync(context.Background(), spec) }()
	if r := <-done; r.Err != nil {
		t.Fatalf("storm job: %v", r.Err)
	}
	tt.Frame()
	job := s.currentJob()
	if job == nil || job.State != "done" {
		t.Fatalf("job after storm = %+v", job)
	}
	if last := job.Lines[len(job.Lines)-1]; last != "2000000" {
		t.Fatalf("面板末行 = %q，限频不得丢掉作业的最终输出", last)
	}
}
