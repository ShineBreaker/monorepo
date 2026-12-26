// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"bufio"
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/plugin"
)

// JobSpec 是一件准备好的工作：界面显示的标题、是否需要特权，以及
// 作业体。RunSync 同步跑它，start 把它交给界面。
type JobSpec struct {
	Title      string
	Privileged bool
	Run        func(context.Context, io.Writer) error
}

// RunSync 在调用方 goroutine 上把一个作业跑到结束，输出经 Output
// 流出。ctx 结束时取消作业：子进程组先收到 SIGINT，十秒后还在的
// 再收到 SIGTERM。它不弹密码框：特权作业的密码经 Notify 的
// PasswordNeeded 事件向调用方要，调用方用 AnswerPassword 回答。
func (a *App) RunSync(ctx context.Context, spec JobSpec) Result {
	return a.runSync(ctx, spec.Title, spec.Privileged, spec.Run)
}

// OpenHeadless 加载配置仓库但不做界面的后台工作：不采集机器状态、
// 不列文件、不算待应用差异、不刷新 Git 状态、不建频道索引、不扫描
// 插件，只发现插件。没有窗口的调用方用它，它跑的命令就不与这些
// 刷新抢频道检出；代价是只读视图是空的。
func (a *App) OpenHeadless(path string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	if path == "" {
		a.mu.Lock()
		path = a.settings.RepoPath
		a.mu.Unlock()
	}
	if path == "" {
		return errs.ErrNotFound
	}
	model, err := loadRepository(path)
	if err != nil {
		return err
	}
	a.mu.Lock()
	a.headless = true
	a.mu.Unlock()
	a.publish(model)
	a.mu.Lock()
	a.plugins = plugin.Discover(model.Repo.Root)
	a.mu.Unlock()
	return nil
}

// InitJob 是把系统配置安装到 mountpoint 的作业。制作作业时
// mountpoint 必须已经是挂载点：装进运行中系统的一个目录会往里面
// 写入一整套系统。助手会再检查目录存在，但不检查它仍是挂载点。
func (a *App) InitJob(mountpoint string) (JobSpec, error) {
	plan := a.Plan()
	if !isMountPoint(mountpoint) {
		return JobSpec{}, fmt.Errorf("%s 不是挂载点，已中止安装: %w", mountpoint, errs.ErrValidation)
	}
	return a.CommandJob("安装到 "+mountpoint, true, plan.Dir, plan.Timemachine("system", "init", plan.Entry, mountpoint))
}

// PullToLockJob 把用户的 guix profile 对齐到频道锁：`guix
// time-machine -C channel.lock -- pull --channels=channel.lock`。回滚
// 世代之后 profile 仍停在较新的频道，这个作业把它拉回锁定的版本。
func (a *App) PullToLockJob() (JobSpec, error) {
	plan := a.Plan()
	if plan.Lock == "" {
		return JobSpec{}, fmt.Errorf("仓库没有 channel.lock: %w", errs.ErrValidation)
	}
	return a.CommandJob("对齐到频道锁", false, plan.Dir,
		plan.Timemachine("pull", "--channels="+plan.Lock, "--allow-downgrades", "--fallback"))
}

// GarbageJob is guix gc; freeSpace like "20G" or "" for a full collection.
func (a *App) GarbageJob(freeSpace string) (JobSpec, error) {
	args := []string{"gc", "-C"}
	if freeSpace != "" {
		args = []string{"gc", "--free-space", freeSpace}
	}
	plan := a.Plan()
	spec, err := a.CommandJob("垃圾回收", true, plan.Dir, plan.Timemachine(args...))
	if err != nil {
		return JobSpec{}, err
	}
	inner := spec.Run
	spec.Run = func(ctx context.Context, out io.Writer) error {
		if jb, ok := jobFromWriter(out); ok {
			jb.initProgress(newJobProgress("gc", "正在准备垃圾回收…",
				stageDef("auth", "验证权限"),
				stageDef("scan", "扫描活动引用"),
				stageDef("sweep", "清理过期产物"),
			))
			jb.updateProgress(func(p *JobProgress) { p.startStage("auth", "正在验证管理员权限…") })
		}
		return inner(ctx, out)
	}
	return spec, nil
}

// LocateJob 更新用户的 locate 数据库；不需要特权。
func (a *App) LocateJob() JobSpec {
	spec, _ := a.CommandJob("更新 locate 数据库", false, "", []string{guixstate.GuixPath(), "locate", "--update"})
	inner := spec.Run
	spec.Run = func(ctx context.Context, out io.Writer) error {
		if jb, ok := jobFromWriter(out); ok {
			jb.initProgress(newJobProgress("locate", "正在更新文件检索数据库…",
				stageDef("locate", "扫描并写入索引"),
			))
			jb.updateProgress(func(p *JobProgress) { p.startStage("locate", "正在更新本地文件检索数据库…") })
		}
		return inner(ctx, out)
	}
	return spec
}

// PruneJobs 列出删除超出 KeepGenerations 的世代的作业：系统世代经
// 助手，Home 世代以用户身份。没有可删的世代时返回空。系统世代
// 与 Home 世代各自按保留数计算，当前世代与第 0 代永不列出。
func (a *App) PruneJobs(ctx context.Context) ([]JobSpec, error) {
	plan := a.Plan()
	if plan.KeepGenerations <= 0 {
		return nil, nil
	}
	system, err := guixstate.Generations(ctx, guixstate.System)
	if err != nil {
		return nil, fmt.Errorf("列出系统世代: %w", err)
	}
	home, err := guixstate.Generations(ctx, guixstate.Home)
	if err != nil {
		return nil, fmt.Errorf("列出 Home 世代: %w", err)
	}
	var jobs []JobSpec
	for _, prune := range []struct {
		title      string
		privileged bool
		argv       []string
	}{
		{"修剪系统世代", true, plan.PruneCommand(system)},
		{"修剪 Home 世代", false, plan.PruneHomeCommand(home)},
	} {
		if prune.argv == nil {
			continue
		}
		job, err := a.CommandJob(prune.title, prune.privileged, plan.Dir, prune.argv)
		if err != nil {
			return nil, err
		}
		jobs = append(jobs, job)
	}
	return jobs, nil
}

// RefreshLock 用锁里的 guix 解析 channelsFile，把结果写进仓库的频道
// 锁：`guix time-machine --channels=FILE -- describe --format=channels`。
// 它不改变用户的 profile。锁的内容没有变化时不写，返回 false。
// 写入与其他编辑走同一条路径：原子写、写前复核、进快照链。
func (a *App) RefreshLock(ctx context.Context, channelsFile string) (bool, error) {
	repo := a.Repo()
	if repo == nil {
		return false, errs.ErrNotFound
	}
	rel := repo.Lock
	if rel == "" {
		rel = "channel.lock"
	}
	old, err := os.ReadFile(repo.Abs(rel))
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return false, err
	}
	var changed bool
	res := a.runSync(ctx, "刷新频道锁", false, func(ctx context.Context, out io.Writer) error {
		runner := a.deployRunner(out, repo.Root)
		fresh, o, err := runner.Capture(ctx, "解析频道", repo.Root, []string{
			guixstate.GuixPath(), "time-machine", "--channels=" + channelsFile, "--", "describe", "--format=channels"})
		noteOutcome(out, o)
		if err != nil {
			return err
		}
		if bytes.Equal(fresh, old) {
			fmt.Fprintln(out, "频道锁没有变化")
			return nil
		}
		if _, err := guixstate.ParseChannelLock(fresh); err != nil {
			return fmt.Errorf("guix describe 的频道锁无效: %w", err)
		}
		m := a.Model()
		if m == nil {
			return errs.ErrNotFound
		}
		a.repoMu.Lock()
		defer a.repoMu.Unlock()
		if err := a.writeChanges(m, []config.Change{{File: rel, Old: old, New: fresh, Summary: "更新频道锁"}}); err != nil {
			return err
		}
		changed = true
		return nil
	})
	return changed, res.Err
}

// CommitLock 只把仓库的频道锁提交到当前分支，暂存区里其他路径的
// 内容留在暂存区。sign 为真时先试着签名提交，签名失败（无人值守
// 时没有 pinentry）就在 out 里说明并改为无签名提交；为假时直接无
// 签名。HEAD 没有指向分支，或 rebase、merge 等操作进行中时拒绝提交。
// 返回新提交的哈希；锁文件相对 HEAD 没有改动时不提交，返回空串。
func (a *App) CommitLock(ctx context.Context, out io.Writer, message string, sign bool) (string, error) {
	repo := a.Repo()
	if repo == nil {
		return "", errs.ErrNotFound
	}
	rel := repo.Lock
	if rel == "" {
		rel = "channel.lock"
	}
	g := deploy.Git{Dir: repo.Root}
	entries, err := g.Status(ctx)
	if err != nil {
		return "", err
	}
	dirty := false
	for _, entry := range entries {
		if entry.Path == rel {
			dirty = true
		}
	}
	if !dirty {
		return "", nil
	}
	if err := g.CommitState(ctx); err != nil {
		return "", err
	}
	hash, err := g.CommitPaths(ctx, []string{rel}, message, sign)
	if err == nil || !sign || ctx.Err() != nil {
		return hash, err
	}
	fmt.Fprintf(out, "[warn] 签名提交失败（%s），降级为无签名提交\n", strings.SplitN(err.Error(), "\n", 2)[0])
	return g.CommitPaths(ctx, []string{rel}, message, false)
}

// DeclaredPlugins 列出已发现的插件及其声明的动作，按发现顺序。
// 一个没有窗口的调用方据此列出可以运行的插件动作。
func (a *App) DeclaredPlugins() []plugin.Plugin {
	a.mu.Lock()
	defer a.mu.Unlock()
	return slices.Clone(a.plugins)
}

// isMountPoint 报告 path 是否是挂载点，读 /proc/self/mountinfo 的
// 挂载点一栏。
func isMountPoint(path string) bool {
	f, err := os.Open("/proc/self/mountinfo")
	if err != nil {
		return false
	}
	defer f.Close()
	sc := bufio.NewScanner(f)
	sc.Buffer(make([]byte, 0, 64<<10), 1<<20)
	for sc.Scan() {
		if fields := strings.Fields(sc.Text()); len(fields) > 4 && fields[4] == path {
			return true
		}
	}
	return false
}
