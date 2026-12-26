// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"errors"
	"strings"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/internal/deploy"
)

func TestJobProgressDeployStagesAndBuildTree(t *testing.T) {
	p := newJobProgress("deploy", "准备重建系统", deployStagesFor(true, []deploy.Step{
		deploy.Check, deploy.Build, deploy.System,
	})...)
	if len(p.Stages) != 4 {
		t.Fatalf("stages = %d, want 4", len(p.Stages))
	}
	if p.Percent >= 0 {
		t.Fatalf("initial percent = %v, want indeterminate (<0)", p.Percent)
	}

	p.startStage("auth", "正在验证管理员权限…")
	p.finishStage("auth", StageDone, "已通过", 200*time.Millisecond)
	p.startStage("check", "正在检查配置…")
	p.finishStage("check", StageDone, "<1s", 100*time.Millisecond)
	p.startStage("build", "正在预构建…")

	// 2 of 4 stages done → 0.5
	if p.Percent < 0.49 || p.Percent > 0.51 {
		t.Fatalf("percent after 2/4 stages = %v, want ~0.5", p.Percent)
	}

	root := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system.drv"
	pkg := "/gnu/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-bash-5.1.drv"
	plan := &buildtree.Plan{
		Roots: []string{root},
		Nodes: map[string]*buildtree.Node{
			root: {ID: root, Name: "system", Inputs: []string{pkg}},
			pkg:  {ID: pkg, Name: "bash-5.1"},
		},
		Items: map[string]string{},
	}
	tr := buildtree.NewTracker(plan)
	tr.Apply(buildtree.Event{Event: "build-started", DRV: pkg})
	tr.Apply(buildtree.Event{Event: "build-succeeded", DRV: pkg})
	tr.Apply(buildtree.Event{Event: "build-started", DRV: root})
	tr.Apply(buildtree.Event{Event: "state", Builds: []buildtree.StateBuild{{DRV: root, Phase: "build", Percent: 50}}})
	p.applyTree(tr.Snapshot())

	if p.Metric != "已完成 1 / 2" {
		t.Fatalf("metric = %q, want 已完成 1 / 2", p.Metric)
	}
	// build stage is 75% done → (2 + 0.75) / 4 = 0.6875
	if p.Percent < 0.68 || p.Percent > 0.70 {
		t.Fatalf("percent with buildtree = %v, want ~0.6875", p.Percent)
	}

	p.finishJob("done", nil)
	if p.Percent != 1.0 {
		t.Fatalf("done percent = %v, want 1.0", p.Percent)
	}
	for _, st := range p.Stages {
		if st.Status != StageDone {
			t.Fatalf("stage %s status = %v, want Done", st.ID, st.Status)
		}
	}
}

func TestJobProgressIngestGuixTerminalLines(t *testing.T) {
	p := newJobProgress("channels", "准备更新频道",
		stageDef("resolve", "同步频道源码"),
		stageDef("pull-build", "构建频道环境"),
	)
	p.startStage("resolve", "正在同步频道…")

	p.ingestLine("! Updating channel 'guix' from Git repository at 'https://git.guix.gnu.org/guix.git'...")
	p.ingestLine("! Updating channel 'bluebox' from Git repository at 'https://codeberg.org/lapislazuli/bluebox'...")

	if len(p.Items) != 2 {
		t.Fatalf("channel items = %d, want 2", len(p.Items))
	}
	if p.Items[0].Label != "guix" || p.Items[0].Status != StageDone || p.Items[0].Meta != "git.guix.gnu.org" {
		t.Fatalf("guix item = %+v", p.Items[0])
	}
	if p.Items[1].Label != "bluebox" || p.Items[1].Status != StageRunning || p.Items[1].Meta != "codeberg.org" {
		t.Fatalf("bluebox item = %+v", p.Items[1])
	}
	if strings.Contains(p.Summary, "Updating channel") || strings.Contains(p.Summary, "!") {
		t.Fatalf("summary leaked terminal text: %q", p.Summary)
	}

	p.ingestLine("Authenticating channel 'bluebox', commits 1 to 5...")
	if p.Items[1].Detail != "验证提交签名" {
		t.Fatalf("auth detail = %q, want 验证提交签名", p.Items[1].Detail)
	}

	p.ingestLine("Building from these channels:")
	if p.Items[1].Status != StageDone {
		t.Fatalf("bluebox should be marked done after Building from these channels")
	}
	if p.Stages[1].Status != StageRunning {
		t.Fatalf("pull-build stage should become running")
	}

	p.ingestLine("substituting /gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-guix-package-1.0...")
	p.ingestLine("guix-package-1.0  4.2MiB   1.5MiB/s 00:02 [########] 62.5%")
	foundDL := false
	for _, it := range p.Items {
		if it.Kind == "download" && it.Label == "guix-package-1.0" {
			foundDL = true
			if it.Progress < 0.62 || it.Progress > 0.63 {
				t.Fatalf("download progress = %v, want 0.625", it.Progress)
			}
		}
	}
	if !foundDL {
		t.Fatalf("download item not parsed: %+v", p.Items)
	}
}

func TestJobProgressGCAndFailure(t *testing.T) {
	p := newJobProgress("gc", "正在准备垃圾回收…",
		stageDef("auth", "验证权限"),
		stageDef("scan", "扫描活动引用"),
		stageDef("sweep", "清理过期产物"),
	)
	p.ingestLine("finding garbage collector roots...")
	if p.Stages[1].Status != StageRunning {
		t.Fatalf("scan stage not running: %+v", p.Stages)
	}
	p.ingestLine("deleting garbage...")
	if p.Stages[2].Status != StageRunning {
		t.Fatalf("sweep stage not running: %+v", p.Stages)
	}
	p.ingestLine("deleting '/gnu/store/aaaa-foo'")
	p.ingestLine("deleting '/gnu/store/bbbb-bar'")
	if p.Metric != "已清理 2 项" {
		t.Fatalf("gc metric = %q, want 已清理 2 项", p.Metric)
	}
	p.ingestLine("1.45 GiB freed")
	if p.Metric != "已释放 1.45 GiB" {
		t.Fatalf("freed metric = %q, want 已释放 1.45 GiB", p.Metric)
	}

	clone := p.Clone()
	p.finishJob("failed", errors.New("! 磁盘权限不足\n更多细节"))
	if p.ErrorMsg != "磁盘权限不足" {
		t.Fatalf("error msg = %q, want 磁盘权限不足", p.ErrorMsg)
	}
	if clone.ErrorMsg != "" {
		t.Fatalf("clone mutated: %q", clone.ErrorMsg)
	}
}
