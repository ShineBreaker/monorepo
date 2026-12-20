// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"testing"

	"github.com/shinebreaker/guix-center/internal/deploy"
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
