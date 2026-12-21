// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/testenv"
)

// PipelineJob 的 Title 是界面历史里显示的作业名。它与 deploy.StepTitle
// 的流水线措辞不同（试运行对预演、预构建对构建、重建 Home 对应用 Home），
// 钉住这四个文案，避免再次被当作重复映射静默合并。
func TestPipelineJobTitles(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	a := New()
	cases := []struct {
		step deploy.Step
		want string
	}{
		{deploy.DryRun, "试运行"},
		{deploy.Build, "预构建"},
		{deploy.Home, "重建 Home"},
		{deploy.System, "重建系统"},
	}
	for _, tc := range cases {
		spec := a.PipelineJob(deploy.Plan{}, []deploy.Step{tc.step})
		if spec.Title != tc.want {
			t.Errorf("PipelineJob(%s).Title = %q, want %q", tc.step, spec.Title, tc.want)
		}
	}
}

// TestRefreshSnapshotHeadlessSkipsCollection：命令行以 headless 打开，
// 不启动后台机器状态采集；否则命令返回后假 guix 仍写 HOME，测试清理
// 临时目录时撞上仍在写文件的进程。
func TestRefreshSnapshotHeadlessSkipsCollection(t *testing.T) {
	e := testenv.New(t)
	a := New()
	if err := a.OpenHeadless(e.Repo); err != nil {
		t.Fatal(err)
	}
	a.RefreshSnapshot()
	a.WaitIdle()
	if e.Ran("list-generations") {
		t.Errorf("headless RefreshSnapshot must not collect machine state:\n%s", e.Log())
	}
	if a.Snapshot() != nil {
		t.Error("headless RefreshSnapshot stored a snapshot")
	}
}

// TestPipelineJobRescansSnapshotAfterHomeDeploy：窗口模式下 Home 部署
// 成功后重扫机器状态，待应用对比才能用上新世代的展开配置。
func TestPipelineJobRescansSnapshotAfterHomeDeploy(t *testing.T) {
	e := testenv.New(t)
	e.WriteHomeEntry()
	a := New()
	if err := a.Open(e.Repo); err != nil {
		t.Fatal(err)
	}
	a.WaitIdle()
	before := len(e.Log())
	spec := a.PipelineJob(a.Plan(), []deploy.Step{deploy.Check, deploy.Home})
	res := a.RunSync(context.Background(), spec)
	if res.Err != nil {
		t.Fatalf("home pipeline: %v", res.Err)
	}
	a.WaitIdle()
	after := e.Log()[before:]
	ri := strings.Index(after, "home reconfigure")
	if ri < 0 {
		t.Fatalf("no home reconfigure in log:\n%s", after)
	}
	if !strings.Contains(after[ri:], "list-generations") {
		t.Errorf("no state scan after home reconfigure:\n%s", after[ri:])
	}
}
