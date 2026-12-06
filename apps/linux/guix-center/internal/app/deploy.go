// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"os"
	osexec "os/exec"
	"path/filepath"
	"slices"
	"strings"
	"time"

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
		client = &snapshot
	}
	a.mu.Unlock()
	adapter := deploy.NewRunner(runner, client).Output(out)
	if root != "" {
		adapter.Env = []string{"GUIX_CONFIG_ROOT=" + root}
	}
	return adapter
}

// checkStep is the pipeline's check: it parses the model, bundles the
// entry and balances the result. Its outcome carries the error.
func (a *App) checkStep() deploy.Outcome {
	m := a.Model()
	if m == nil {
		return deploy.Outcome{Step: deploy.Check, Err: errs.ErrNotFound}
	}
	if _, err := bundleExpand(m.Repo); err != nil {
		return deploy.Outcome{Step: deploy.Check, Err: err}
	}
	return deploy.Outcome{Step: deploy.Check}
}

// Apply runs the whole pipeline as one job.
func (a *App) Apply() (string, error) {
	if a.Model() == nil {
		return "", errs.ErrNotFound
	}
	plan := a.Plan()
	job := a.beginJob("重建系统", true)
	go func() {
		job.run(func(ctx context.Context, out io.Writer) error {
			runner := a.deployRunner(out, plan.Dir)
			outcomes, err := deploy.Pipeline(ctx, plan, deploy.Steps, runner,
				func(context.Context) deploy.Outcome { return a.checkStep() },
				func(o deploy.Outcome) {
					fmt.Fprintf(out, "── %s 结束 (退出码 %d, %.0f 秒)\n", o.Step, o.ExitCode, o.Seconds.Seconds())
				})
			if err != nil {
				return err
			}
			for _, o := range outcomes {
				if o.Err != nil {
					return fmt.Errorf("%s: %w", string(o.Step), o.Err)
				}
			}
			return nil
		})
		a.RefreshSnapshot()
		a.RefreshPending()
	}()
	return job.job.ID, nil
}

// RunStep runs one step of the pipeline as its own job.
func (a *App) RunStep(step deploy.Step) (string, error) {
	if a.Model() == nil {
		return "", errs.ErrNotFound
	}
	plan := a.Plan()
	privileged := step == deploy.System
	title := map[deploy.Step]string{
		deploy.Check:  "检查",
		deploy.DryRun: "试运行",
		deploy.Build:  "预构建",
		deploy.Home:   "重建 Home",
		deploy.System: "重建系统",
	}[step]
	id := a.start(title, privileged, func(ctx context.Context, out io.Writer) error {
		outcomes, err := deploy.Pipeline(ctx, plan, []deploy.Step{step}, a.deployRunner(out, plan.Dir),
			func(context.Context) deploy.Outcome { return a.checkStep() }, nil)
		if err != nil {
			return err
		}
		for _, o := range outcomes {
			if o.Err != nil {
				return o.Err
			}
		}
		return nil
	})
	return id, nil
}

// runGuixPrivileged runs a whitelisted guix command as root.
func (a *App) runGuixPrivileged(title string, args ...string) (string, error) {
	plan := a.Plan()
	argv := plan.Timemachine(args...)
	id := a.start(title, true, func(ctx context.Context, out io.Writer) error {
		result, err := a.deployRunner(out, plan.Dir).RunPrivileged(ctx, title, plan.Dir, argv)
		return firstErr(err, result.Err)
	})
	return id, nil
}

func firstErr(errs ...error) error {
	for _, err := range errs {
		if err != nil {
			return err
		}
	}
	return nil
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
			runner := a.deployRunner(w, plan.Dir)
			run := runner.Run
			if privileged {
				run = runner.RunPrivileged
			}
			result, err := run(ctx, title, plan.Dir, argv)
			if err := firstErr(err, result.Err); err != nil {
				return err
			}
			a.RefreshSnapshot()
			return nil
		})
	}}, nil
}

// DeleteGenerations deletes the generations older than a duration.
func (a *App) DeleteGenerations(layer guixstate.Layer, olderThan time.Duration) (string, error) {
	spec := fmt.Sprintf("%dd", int(olderThan.Hours()/24))
	if layer == guixstate.Home {
		root := a.Plan().Dir
		id := a.start("修剪 Home 世代", false, func(ctx context.Context, out io.Writer) error {
			result, err := a.deployRunner(out, root).Run(ctx, "修剪 Home 世代", "", []string{guixstate.GuixPath(), "home", "delete-generations", spec})
			return firstErr(err, result.Err)
		})
		return id, nil
	}
	return a.runGuixPrivileged("修剪系统世代", "system", "delete-generations", spec)
}

// CollectGarbage runs guix gc; freeSpace like "20G" or "" for -C.
func (a *App) CollectGarbage(freeSpace string) (string, error) {
	args := []string{"gc"}
	if freeSpace != "" {
		args = append(args, "--free-space", freeSpace)
	} else {
		args = append(args, "-C")
	}
	return a.runGuixPrivileged("垃圾回收", args...)
}

// GenerationDiff diffs the configuration.scm of two generations.
func (a *App) GenerationDiff(aNum, bNum string) (string, error) {
	snap := a.Snapshot()
	if snap == nil {
		return "", errs.ErrNotFound
	}
	find := func(num string) string {
		for _, g := range append(append([]guixstate.Generation{}, snap.System...), snap.Home...) {
			if fmt.Sprintf("%d", g.Number) == strings.TrimPrefix(num, "#") {
				return g.ConfigFile
			}
		}
		return ""
	}
	fa, fb := find(aNum), find(bNum)
	if fa == "" || fb == "" {
		return "", errs.ErrNotFound
	}
	return deploy.DiffFiles(fa, fb, 3)
}

// ServiceAction runs herd status/start/stop/restart as root.
func (a *App) ServiceAction(layer guixstate.Layer, action, name string) (string, error) {
	argv := []string{"/run/current-system/profile/bin/herd", "-s", "/var/run/shepherd/socket", action, name}
	root := a.Plan().Dir
	id := a.start("herd "+action+" "+name, true, func(ctx context.Context, out io.Writer) error {
		result, err := a.deployRunner(out, root).RunPrivileged(ctx, "herd "+action, "", argv)
		return firstErr(err, result.Err)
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

func (a *App) gitCtx() (deploy.Git, context.Context) {
	g, _ := a.git()
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	go func() {
		time.Sleep(16 * time.Second)
		cancel()
	}()
	return g, ctx
}

// GitStatus refreshes the status on a goroutine; SnapshotReady
// arrives when it ends.
func (a *App) GitStatus() error {
	g, err := a.git()
	if err != nil {
		return err
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		entries, serr := g.Status(ctx)
		branch := ""
		if b, berr := gitOutput(ctx, repoDir(g), "rev-parse", "--abbrev-ref", "HEAD"); berr == nil {
			branch = strings.TrimSpace(b)
		}
		a.mu.Lock()
		a.gitStatus = entries
		a.branch = branch
		a.mu.Unlock()
		a.emit(Event{Kind: GitStatusEvent, Err: serr})
	}()
	return nil
}

func repoDir(g deploy.Git) string { return g.Dir }

// gitOutput runs one git command and returns its output.
func gitOutput(ctx context.Context, dir string, args ...string) (string, error) {
	cmd := osexec.CommandContext(ctx, "git", args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), "LC_ALL=C")
	var out bytes.Buffer
	cmd.Stdout = &out
	if err := cmd.Run(); err != nil {
		return "", err
	}
	return out.String(), nil
}

func (a *App) GitDiff(path string, staged bool) (string, error) {
	g, err := a.git()
	if err != nil {
		return "", err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return g.Diff(ctx, path, staged)
}

func (a *App) GitStage(paths ...string) error {
	g, err := a.git()
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := g.Stage(ctx, paths...); err != nil {
		return err
	}
	return a.GitStatus()
}

func (a *App) GitUnstage(paths ...string) error {
	g, err := a.git()
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := g.Unstage(ctx, paths...); err != nil {
		return err
	}
	return a.GitStatus()
}

// GitCommit commits the index as one job.
func (a *App) GitCommit(message string) (string, error) {
	g, err := a.git()
	if err != nil {
		return "", err
	}
	id := a.start("提交配置", false, func(ctx context.Context, out io.Writer) error {
		_, err := g.Commit(ctx, message)
		if err == nil {
			a.GitStatus()
		}
		return err
	})
	return id, nil
}

func (a *App) GitLog(n int) ([]deploy.Commit, error) {
	g, err := a.git()
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return g.Log(ctx, n)
}

func (a *App) GitShow(hash string) (string, error) {
	g, err := a.git()
	if err != nil {
		return "", err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	return g.Show(ctx, hash)
}

func (a *App) GitDiscard(paths ...string) error {
	g, err := a.git()
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	if err := g.Discard(ctx, paths...); err != nil {
		return err
	}
	return a.GitStatus()
}
