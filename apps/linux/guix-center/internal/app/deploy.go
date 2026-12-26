// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/bundle"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// runner builds the deploy adapter over the job runner and the privilege
// client, streaming lines into the job tracker.
func (a *App) deployRunner(out io.Writer, root string) *deploy.Adapter {
	a.mu.Lock()
	runner := a.runner
	var client *priv.Client
	if a.priv != nil {
		snapshot := *a.priv
		if a.PrivHelper != "" {
			snapshot.HelperPath = a.PrivHelper
		}
		if a.PrivSudo != "" {
			snapshot.SudoPath = a.PrivSudo
		}
		client = &snapshot
	}
	a.mu.Unlock()
	adapter := deploy.NewRunner(runner, client).Output(out)
	a.mu.Lock()
	adapter.Retries = a.settings.NetworkRetries
	// 代理一类的变量只进非特权命令：特权请求带着白名单之外的环境
	// 变量会被整个拒绝。设置页的代理地址覆盖继承的代理变量。
	adapter.UnprivilegedEnv = mergeJobEnv(a.settings.Proxy, a.JobEnv)
	a.mu.Unlock()
	if root != "" {
		adapter.Env = []string{"GUIX_CONFIG_ROOT=" + root}
	}
	// 登记到作业的适配器清单：收尾统一关特权会话，root 助手不留后台。
	if job, ok := out.(runningJob); ok {
		job.trackAdapter(adapter)
		// 构建树的快照写回这个作业：界面经 Jobs() 读取，命令行经
		// JobTree 事件即时渲染。
		adapter.Tree = job.setTree
	}
	return adapter
}

// checkStep is the pipeline's check: it parses the model, bundles the
// entry and balances the result. Its outcome carries the error.
func checkStep(plan deploy.Plan) deploy.Outcome {
	for _, entry := range []string{plan.Entry, plan.HomeEntry} {
		if entry != "" {
			if _, err := bundle.Expand(bundle.Options{Entry: entry}); err != nil {
				return deploy.Outcome{Step: deploy.Check, Err: err}
			}
		}
	}
	return deploy.Outcome{Step: deploy.Check}
}

// applySteps is the full "apply changes" pipeline. Home embedded in the
// system config is activated by system reconfigure, so a full apply skips
// the standalone Home step; an explicit Home-only apply still runs it.
func applySteps(m *config.Model) []deploy.Step {
	if m != nil && m.EmbeddedHome {
		return slices.DeleteFunc(slices.Clone(deploy.Steps), func(s deploy.Step) bool { return s == deploy.Home })
	}
	return deploy.Steps
}

// Apply runs the whole pipeline as one job.
func (a *App) Apply() (string, error) {
	m := a.Model()
	if m == nil {
		return "", errs.ErrNotFound
	}
	steps := applySteps(m)
	plan := a.Plan()
	job := a.beginJob("重建系统", true)
	job.initProgress(newJobProgress("deploy", "正在准备重建系统…", deployStagesFor(true, steps)...))
	go func() {
		job.run(func(ctx context.Context, out io.Writer) error {
			runner := a.deployRunner(out, plan.Dir)
			runner.OnStepStart = func(st deploy.Step) {
				job.updateProgress(func(p *JobProgress) {
					p.startStage(string(st), "正在"+deployStageLabel(st)+"…")
				})
			}
			// 预提权：密码在作业开头、用户在屏幕前时问，半小时的构建
			// 之后不会再问第二次。用户在这里取消就是取消整个部署，
			// 恰是正确的语义。
			job.updateProgress(func(p *JobProgress) {
				p.startStage("auth", "正在验证管理员权限…")
			})
			if err := runner.EnsureSession(ctx); err != nil {
				job.updateProgress(func(p *JobProgress) {
					p.finishStage("auth", StageFailed, "认证未通过", 0)
				})
				fmt.Fprintf(out, "! 提权失败: %v\n", err)
				return err
			}
			job.updateProgress(func(p *JobProgress) {
				p.finishStage("auth", StageDone, "已通过", 0)
			})
			_, err := deploy.Pipeline(ctx, plan, steps, runner,
				func(context.Context) deploy.Outcome { return checkStep(plan) },
				func(o deploy.Outcome) {
					fmt.Fprintf(out, "── %s 结束 (退出码 %d, %.0f 秒)\n", o.Step, o.ExitCode, o.Seconds.Seconds())
					job.updateProgress(func(p *JobProgress) {
						st := StageDone
						if o.Err != nil || o.ExitCode != 0 {
							st = StageFailed
						}
						p.finishStage(string(o.Step), st, formatStageDur(o.Seconds), o.Seconds)
					})
				})
			if err == nil {
				a.recordDeployBaseline("system", "home")
			}
			return err
		})
		a.RefreshSnapshot()
	}()
	return job.job.ID, nil
}

// RunStep runs one step of the pipeline as its own job.
func (a *App) RunStep(step deploy.Step) (string, error) {
	if a.Model() == nil {
		return "", errs.ErrNotFound
	}
	spec := a.PipelineJob(a.Plan(), []deploy.Step{step})
	return a.start(spec.Title, spec.Privileged, spec.Run), nil
}

// PipelineJob runs steps in order as one job. It needs privilege when
// the steps include the system step; the password is then asked at the
// start of the job. Every step's outcome is recorded on the job, so a
// caller that waits for it (RunSync) gets the exit code and the log of
// the job.
func (a *App) PipelineJob(plan deploy.Plan, steps []deploy.Step) JobSpec {
	privileged := slices.Contains(steps, deploy.System)
	run := func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			jb.initProgress(newJobProgress("deploy", "正在准备部署流程…", deployStagesFor(privileged, steps)...))
		}
		runner := a.deployRunner(out, plan.Dir)
		if hasJob {
			runner.OnStepStart = func(st deploy.Step) {
				jb.updateProgress(func(p *JobProgress) {
					p.startStage(string(st), "正在"+deployStageLabel(st)+"…")
				})
			}
		}
		if privileged {
			if hasJob {
				jb.updateProgress(func(p *JobProgress) {
					p.startStage("auth", "正在验证管理员权限…")
				})
			}
			if err := runner.EnsureSession(ctx); err != nil {
				if hasJob {
					jb.updateProgress(func(p *JobProgress) {
						p.finishStage("auth", StageFailed, "认证未通过", 0)
					})
				}
				fmt.Fprintf(out, "! 提权失败: %v\n", err)
				return err
			}
			if hasJob {
				jb.updateProgress(func(p *JobProgress) {
					p.finishStage("auth", StageDone, "已通过", 0)
				})
			}
		}
		_, err := deploy.Pipeline(ctx, plan, steps, runner,
			func(context.Context) deploy.Outcome { return checkStep(plan) },
			func(o deploy.Outcome) {
				noteOutcome(out, o)
				if hasJob {
					jb.updateProgress(func(p *JobProgress) {
						st := StageDone
						if o.Err != nil || o.ExitCode != 0 {
							st = StageFailed
						}
						p.finishStage(string(o.Step), st, formatStageDur(o.Seconds), o.Seconds)
					})
				}
			})
		if err == nil {
			// 成功的部署把基线记入快照链：待应用对比由此能以
			// 部署时的展开配置为旧侧。记录失败不否定已完成的部署。
			if slices.Contains(steps, deploy.System) {
				a.recordDeployBaseline("system")
			} else if slices.Contains(steps, deploy.Home) && len(steps) == 1 {
				a.recordDeployBaseline("home")
			}
			// 基线入链后重扫机器状态：世代的展开配置路径是部署
			// 时写死的，不扫就用旧世代的配置对比新部署，已应用的
			// 更改会原样躺在待应用里（回滚路径早已同样刷新）。
			a.RefreshSnapshot()
		}
		return err
	}
	return JobSpec{Title: jobTitle(steps[len(steps)-1]), Privileged: privileged, Run: run}
}

// recordDeployBaseline 在快照链上记录刚部署的树：文件集与编辑
// 快照同一口径（模型管理的全部文件加锁文件），每层一行部署标记。
// 快照失败降级为事件，部署本身已经成功。
func (a *App) recordDeployBaseline(layers ...string) {
	m := a.Model()
	if m == nil {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	g := deploy.Git{Dir: m.Repo.Root}
	files := snapshotFilesOf(m, nil)
	lines := make([]string, 0, len(layers))
	for _, layer := range layers {
		lines = append(lines, deploy.MarkDeployed(layer))
	}
	a.snapshotCacheMu.Lock()
	_, err := g.SnapshotCached(ctx, &a.snapshotCache, files, knownFilesOf(m, nil), strings.Join(lines, "\n"))
	a.snapshotCacheMu.Unlock()
	if err != nil {
		a.emit(Event{Kind: JobDone, Err: fmt.Errorf("部署基线快照失败（部署已完成）: %w", err)})
	}
	a.mu.Lock()
	a.deployMarkEpoch++
	a.mu.Unlock()
	a.RefreshPending()
}

// jobTitle names a job that ends with the given step.
func jobTitle(step deploy.Step) string {
	return map[deploy.Step]string{
		deploy.Check:  "检查",
		deploy.DryRun: "试运行",
		deploy.Build:  "预构建",
		deploy.Home:   "重建 Home",
		deploy.System: "重建系统",
	}[step]
}

// CommandJob runs one command as a job. A privileged command is
// checked against the helper's whitelist when the job is made, so a
// refused command fails before anything is asked for.
func (a *App) CommandJob(title string, privileged bool, dir string, argv []string) (JobSpec, error) {
	if privileged {
		env := []string{"GUIX_CONFIG_ROOT=" + dir}
		if dir == "" {
			env = nil
		}
		if err := (priv.Request{Argv: argv, Dir: dir, Env: env}).Validate(); err != nil {
			return JobSpec{}, err
		}
	}
	run := func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		runner := a.deployRunner(out, dir)
		if privileged {
			if err := runner.EnsureSession(ctx); err != nil {
				if hasJob {
					jb.updateProgress(func(p *JobProgress) {
						if p.stageIndex("auth") >= 0 {
							p.finishStage("auth", StageFailed, "认证未通过", 0)
						}
					})
				}
				fmt.Fprintf(out, "! 提权失败: %v\n", err)
				return err
			}
			if hasJob {
				jb.updateProgress(func(p *JobProgress) {
					if idx := p.stageIndex("auth"); idx >= 0 {
						p.finishStage("auth", StageDone, "已通过", 0)
						if idx+1 < len(p.Stages) {
							p.startStage(p.Stages[idx+1].ID, "正在"+p.Stages[idx+1].Label+"…")
						}
					}
				})
			}
		}
		o, err := deploy.RunCommand(ctx, runner, privileged, title, dir, argv)
		noteOutcome(out, o)
		return err
	}
	return JobSpec{Title: title, Privileged: privileged, Run: run}, nil
}

// runGuixPrivileged runs a whitelisted guix command as root.
func (a *App) runGuixPrivileged(title string, args ...string) (string, error) {
	plan := a.Plan()
	spec, err := a.CommandJob(title, true, plan.Dir, plan.Timemachine(args...))
	if err != nil {
		return "", err
	}
	return a.start(spec.Title, spec.Privileged, spec.Run), nil
}

// PreparedJob pairs the command shown in a confirmation with its start action.
type PreparedJob struct {
	Argv  []string
	Start func() string
}

// PrepareRollBack captures the layer, target, repository and command at selection time.
func (a *App) PrepareRollBack(layer guixstate.Layer, to int) (PreparedJob, error) {
	plan := a.Plan()
	argv, err := plan.SwitchGeneration(layer, to)
	if err != nil {
		return PreparedJob{}, err
	}
	privileged := layer == guixstate.System
	title := fmt.Sprintf("回滚 %s 到第 %d 代", layer, to)
	return PreparedJob{Argv: slices.Clone(argv), Start: func() string {
		return a.start(title, privileged, func(ctx context.Context, w io.Writer) error {
			jb, hasJob := jobFromWriter(w)
			if hasJob {
				stages := []JobStage{stageDef("switch", fmt.Sprintf("切换至第 %d 代", to)), stageDef("refresh", "刷新系统状态")}
				if privileged {
					stages = append([]JobStage{stageDef("auth", "验证权限")}, stages...)
				}
				jb.initProgress(newJobProgress("rollback", "正在准备回滚…", stages...))
			}
			runner := a.deployRunner(w, plan.Dir)
			if privileged {
				if hasJob {
					jb.updateProgress(func(p *JobProgress) { p.startStage("auth", "正在验证管理员权限…") })
				}
				if err := runner.EnsureSession(ctx); err != nil {
					if hasJob {
						jb.updateProgress(func(p *JobProgress) { p.finishStage("auth", StageFailed, "认证未通过", 0) })
					}
					fmt.Fprintf(w, "! 提权失败: %v\n", err)
					return err
				}
				if hasJob {
					jb.updateProgress(func(p *JobProgress) { p.finishStage("auth", StageDone, "已通过", 0) })
				}
			}
			if hasJob {
				jb.updateProgress(func(p *JobProgress) { p.startStage("switch", fmt.Sprintf("正在切换到第 %d 代…", to)) })
			}
			if _, err := deploy.RunCommand(ctx, runner, privileged, title, plan.Dir, argv); err != nil {
				return err
			}
			if hasJob {
				jb.updateProgress(func(p *JobProgress) {
					p.finishStage("switch", StageDone, "", 0)
					p.startStage("refresh", "正在刷新系统状态…")
				})
			}
			a.RefreshSnapshot()
			return nil
		})
	}}, nil
}

// DeleteGenerations deletes the generations older than a duration.
func (a *App) DeleteGenerations(layer guixstate.Layer, olderThan time.Duration) (string, error) {
	if layer != guixstate.System && layer != guixstate.Home {
		return "", fmt.Errorf("未知的世代层 %q: %w", layer, errs.ErrValidation)
	}
	spec := fmt.Sprintf("%dd", int(olderThan.Hours()/24))
	if layer == guixstate.Home {
		root := a.Plan().Dir
		id := a.start("修剪 Home 世代", false, func(ctx context.Context, out io.Writer) error {
			if jb, ok := jobFromWriter(out); ok {
				jb.initProgress(newJobProgress("prune", "正在清理过期 Home 世代…", stageDef("prune", "删除过期世代")))
				jb.updateProgress(func(p *JobProgress) { p.startStage("prune", "正在清理过期 Home 世代…") })
			}
			_, err := deploy.RunCommand(ctx, a.deployRunner(out, root), false, "修剪 Home 世代", "", []string{guixstate.GuixPath(), "home", "delete-generations", spec})
			return err
		})
		return id, nil
	}
	plan := a.Plan()
	argv := plan.Timemachine("system", "delete-generations", spec)
	if err := (priv.Request{Argv: argv, Dir: plan.Dir, Env: []string{"GUIX_CONFIG_ROOT=" + plan.Dir}}).Validate(); err != nil {
		return "", err
	}
	return a.start("修剪系统世代", true, func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			jb.initProgress(newJobProgress("prune", "正在准备修剪系统世代…", stageDef("auth", "验证权限"), stageDef("prune", "删除过期世代")))
			jb.updateProgress(func(p *JobProgress) { p.startStage("auth", "正在验证管理员权限…") })
		}
		runner := a.deployRunner(out, plan.Dir)
		if err := runner.EnsureSession(ctx); err != nil {
			fmt.Fprintf(out, "! 提权失败: %v\n", err)
			return err
		}
		if hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("auth", StageDone, "已通过", 0)
				p.startStage("prune", "正在清理过期系统世代…")
			})
		}
		o, err := deploy.RunCommand(ctx, runner, true, "修剪系统世代", plan.Dir, argv)
		noteOutcome(out, o)
		return err
	}), nil
}

// CollectGarbage runs guix gc; freeSpace like "20G" or "" for -C.
func (a *App) CollectGarbage(freeSpace string) (string, error) {
	spec, err := a.GarbageJob(freeSpace)
	if err != nil {
		return "", err
	}
	return a.start(spec.Title, spec.Privileged, spec.Run), nil
}

// CompareGenerations reads the selected layer's two stored configurations.
func (a *App) CompareGenerations(layer guixstate.Layer, from, to int) (deploy.Comparison, error) {
	var old, next string
	for _, g := range a.Snapshot().GenerationsOf(layer) {
		if g.Number == from {
			old = g.ConfigFile
		}
		if g.Number == to {
			next = g.ConfigFile
		}
	}
	if old == "" || next == "" {
		return deploy.Comparison{}, errs.ErrNotFound
	}
	return deploy.ReadComparison(old, next)
}

// ServiceAction addresses the user's Shepherd directly and the system
// Shepherd through the privileged helper.
func (a *App) ServiceAction(layer guixstate.Layer, action, name string) (string, error) {
	operands := []string{action, name}
	if err := priv.ValidateHerdAction(operands); err != nil {
		return "", err
	}
	var argv []string
	switch layer {
	case guixstate.Home:
		argv = []string{"herd"}
	case guixstate.System:
		argv = []string{"/run/current-system/profile/bin/herd", "-s", "/var/run/shepherd/socket"}
	default:
		return "", fmt.Errorf("未知的服务层 %q: %w", layer, errs.ErrValidation)
	}
	argv = append(argv, operands...)
	root := a.Plan().Dir
	title := serviceActionTitle(action, name)
	privileged := layer == guixstate.System
	id := a.start(title, privileged, func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			stages := []JobStage{stageDef("exec", title)}
			if privileged {
				stages = append([]JobStage{stageDef("auth", "验证权限")}, stages...)
			}
			jb.initProgress(newJobProgress("service", "正在"+title+"…", stages...))
		}
		runner := a.deployRunner(out, root)
		if privileged {
			if hasJob {
				jb.updateProgress(func(p *JobProgress) { p.startStage("auth", "正在验证管理员权限…") })
			}
			if err := runner.EnsureSession(ctx); err != nil {
				fmt.Fprintf(out, "! 提权失败: %v\n", err)
				return err
			}
			if hasJob {
				jb.updateProgress(func(p *JobProgress) { p.finishStage("auth", StageDone, "已通过", 0) })
			}
		}
		if hasJob {
			jb.updateProgress(func(p *JobProgress) { p.startStage("exec", "正在"+title+"…") })
		}
		_, err := deploy.RunCommand(ctx, runner, privileged, title, "", argv)
		return err
	})
	return id, nil
}

// git is the repository's Git operations.
func (a *App) git() (deploy.Git, error) {
	repo := a.Repo()
	if repo == nil {
		return deploy.Git{}, errs.ErrNotFound
	}
	if !isGitRepo(repo.Root) {
		return deploy.Git{}, errs.ErrNoGit
	}
	return deploy.Git{Dir: repo.Root}, nil
}

func isGitRepo(dir string) bool {
	_, err := os.Stat(filepath.Join(dir, ".git"))
	return err == nil
}

// GitStatus collects one status for the repository selected at request time.
func (a *App) GitStatus() error {
	if a.withoutWindow() {
		return nil
	}
	a.mu.Lock()
	if a.gitCancel != nil {
		a.gitCancel()
	}
	a.gitRevision++
	rev, repo, gitOK := a.gitRevision, a.repo, a.isGit
	if repo == nil || !gitOK {
		a.mu.Unlock()
		if repo == nil {
			return errs.ErrNotFound
		}
		return errs.ErrNoGit
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	a.gitCancel = cancel
	a.mu.Unlock()
	a.wg.Go(func() {
		defer cancel()
		g := deploy.Git{Dir: repo.Root}
		branch, entries, err := g.BranchStatus(ctx)
		stash := 0
		if err == nil {
			if n, sterr := g.StashCount(ctx); sterr == nil {
				stash = n
			}
		}
		a.publishRefresh(&a.gitRevision, rev, Event{Kind: GitStatusEvent, Err: err}, func() {
			a.gitStatus, a.branch, a.gitStash = entries, branch, stash
		})
	})
	return nil
}

// gitAt binds an action to the repository whose status supplied the path.
func (a *App) gitAt(root string) (deploy.Git, error) {
	g, err := a.git()
	if err == nil && g.Dir != root {
		return deploy.Git{}, errs.ErrChangedExternally
	}
	return g, err
}

// GitChangeTexts reads the two texts of one status entry's change, for
// the diff viewer and the structural comparison of the files page.
func (a *App) GitChangeTexts(root string, entry deploy.GitStatusEntry, staged bool) (deploy.Comparison, error) {
	g, err := a.gitAt(root)
	if err != nil {
		return deploy.Comparison{}, err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return g.ChangeTexts(ctx, entry, staged)
}

// GitSetStaged moves the displayed change into or out of the index.
func (a *App) GitSetStaged(root string, entry deploy.GitStatusEntry, staged bool) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	g, err := a.gitAt(root)
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if staged {
		err = g.Stage(ctx, entry.Paths(false)...)
	} else {
		err = g.Unstage(ctx, entry.Paths(true)...)
	}
	if err != nil {
		return err
	}
	return a.GitStatus()
}

// GitStageAll stages every change of the worktree, untracked included.
func (a *App) GitStageAll(root string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	g, err := a.gitAt(root)
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := g.StageAll(ctx); err != nil {
		return err
	}
	return a.GitStatus()
}

// GitUnstageAll moves every staged change back into the worktree.
func (a *App) GitUnstageAll(root string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	g, err := a.gitAt(root)
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := g.UnstageAll(ctx); err != nil {
		return err
	}
	return a.GitStatus()
}

// GitStashPush shelves every worktree change, untracked included. Like
// GitDiscard it writes managed files back, so they enter the same edit
// history a restore would use.
func (a *App) GitStashPush(root string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	g, err := a.gitAt(root)
	if err != nil {
		return err
	}
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	files := snapshotFilesOf(m, nil)
	a.ensureBaseline(m, files)
	if err := g.StashPush(ctx); err != nil {
		return err
	}
	a.snapshotAfterWrite(m, files, "储藏工作树改动")
	a.rereadAll()
	a.RefreshPending()
	return a.GitStatus()
}

// GitStashPop restores the newest stash entry back into the worktree.
func (a *App) GitStashPop(root string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	g, err := a.gitAt(root)
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := g.StashPop(ctx); err != nil {
		return err
	}
	a.rereadAll()
	a.RefreshPending()
	return a.GitStatus()
}

// GitCommit commits the index as one job.
func (a *App) GitCommit(root, message string) (string, error) {
	g, err := a.gitAt(root)
	if err != nil {
		return "", err
	}
	id := a.start("提交配置", false, func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			jb.initProgress(newJobProgress("git", "正在提交配置改动…", stageDef("commit", "写入提交"), stageDef("status", "刷新仓库状态")))
			jb.updateProgress(func(p *JobProgress) { p.startStage("commit", "正在将已暂存改动写入仓库…") })
		}
		_, err := g.Commit(ctx, message)
		if err == nil {
			if hasJob {
				jb.updateProgress(func(p *JobProgress) {
					p.finishStage("commit", StageDone, "", 0)
					p.startStage("status", "正在刷新仓库状态…")
				})
			}
			a.GitStatus()
		}
		return err
	})
	return id, nil
}

// GitDiscard restores one tracked worktree change from the index. Managed
// files remain recoverable through the same history as configuration edits.
func (a *App) GitDiscard(root string, entry deploy.GitStatusEntry, expected string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	if !entry.Unstaged || entry.Untracked {
		return errs.ErrValidation
	}
	g, err := a.gitAt(root)
	if err != nil {
		return err
	}
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	// 校验的对象是用户在工作区里看到并确认的那一侧：工作树文本。
	// 差异文本随 git 版本与设置漂移，文本本身不会。
	texts, err := g.ChangeTexts(ctx, entry, false)
	if err != nil {
		return err
	}
	if texts.New.Text == "" || texts.New.Text != expected {
		return errs.ErrChangedExternally
	}
	files := snapshotFilesOf(m, nil)
	paths := entry.Paths(false)
	managed := slices.ContainsFunc(paths, func(p string) bool { return slices.Contains(files, p) })
	if managed {
		a.ensureBaseline(m, files)
	}
	if err := g.Discard(ctx, paths...); err != nil {
		return err
	}
	if managed {
		a.snapshotAfterWrite(m, files, "丢弃 "+entry.Path+" 的工作树改动")
	}
	a.rereadAll()
	a.RefreshPending()
	return a.GitStatus()
}
