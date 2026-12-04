// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
	osexec "os/exec"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// jobTracker appends the output lines of commands to the job that
// started them. Jobs run one at a time in v1, so the newest running job
// receives the lines; a finished job keeps its own lines.
type jobTracker struct {
	mu      sync.Mutex
	running *Job
}

// Write is io.Writer for the runner adapter: lines arrive as text.
func (t *jobTracker) Write(p []byte) (int, error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.running == nil {
		return len(p), nil
	}
	for _, line := range strings.Split(strings.TrimRight(string(p), "\n"), "\n") {
		if line == "" {
			continue
		}
		t.running.Lines = append(t.running.Lines, line)
		if len(t.running.Lines) > 400 {
			t.running.Lines = t.running.Lines[len(t.running.Lines)-400:]
		}
	}
	return len(p), nil
}

// startJob registers a job and returns its id.
func (a *App) startJob(title string, privileged bool, cancel func()) *Job {
	a.mu.Lock()
	if a.cancels == nil {
		a.cancels = map[string]func(){}
	}
	id := fmt.Sprintf("job-%d", time.Now().UnixNano())
	j := &Job{ID: id, Title: title, State: "running", Privileged: privileged}
	a.jobs[id] = j
	if cancel != nil {
		a.cancels[id] = cancel
	}
	a.tracker.mu.Lock()
	a.tracker.running = j
	a.tracker.mu.Unlock()
	a.mu.Unlock()
	a.emit(Event{Kind: JobLines})
	return j
}

// finishJob closes a job.
func (a *App) finishJob(j *Job, state string, err error, logPath string) {
	a.tracker.mu.Lock()
	if a.tracker.running == j {
		a.tracker.running = nil
	}
	a.tracker.mu.Unlock()
	a.mu.Lock()
	j.State = state
	j.LogPath = logPath
	if err != nil {
		j.Lines = append(j.Lines, "! "+err.Error())
	}
	delete(a.cancels, j.ID)
	a.mu.Unlock()
	a.emit(Event{Kind: JobDone, Err: err})
}

// runner builds the deploy adapter over the job runner and the privilege
// client, streaming lines into the job tracker.
func (a *App) deployRunner() *deploy.Adapter {
	a.mu.Lock()
	runner, client, repo := a.runner, a.priv, a.repo
	a.mu.Unlock()
	adapter := deploy.NewRunner(runner, client).Output(&a.tracker)
	if repo != nil {
		adapter.Env = []string{"GUIX_CONFIG_ROOT=" + repo.Root}
	}
	return adapter
}

// start launches fn on a goroutine as one job.
func (a *App) start(title string, privileged bool, fn func(ctx context.Context) error) string {
	ctx, cancel := context.WithCancel(context.Background())
	j := a.startJob(title, privileged, cancel)
	go func() {
		err := fn(ctx)
		state := "done"
		if errors.Is(err, errs.ErrCancelled) || errors.Is(err, context.Canceled) {
			state = "cancelled"
		} else if err != nil {
			state = "failed"
		}
		a.finishJob(j, state, err, "")
	}()
	return j.ID
}

// checkStep is the pipeline's check: it parses the model, bundles the
// entry and balances the result. Its outcome carries the error.
func (a *App) checkStep() deploy.Outcome {
	m := a.Model()
	if m == nil {
		return deploy.Outcome{Step: deploy.Check, Err: errs.ErrNotFound}
	}
	for _, issue := range m.Issues {
		// issues are warnings; a parse failure of the entry is fatal
		_ = issue
	}
	if _, err := bundleExpand(m.Repo); err != nil {
		return deploy.Outcome{Step: deploy.Check, Err: err}
	}
	return deploy.Outcome{Step: deploy.Check}
}

// Apply runs the whole pipeline as one job. It writes the staged changes
// first when there are any.
func (a *App) Apply() (string, error) {
	if a.Model() == nil {
		return "", errs.ErrNotFound
	}
	if len(a.Staged()) > 0 {
		if err := a.Write(); err != nil {
			return "", err
		}
	}
	plan := a.Plan()
	id := a.start("重建系统", true, func(ctx context.Context) error {
		runner := a.deployRunner()
		outcomes, err := deploy.Pipeline(ctx, plan, deploy.Steps, runner,
			func(context.Context) deploy.Outcome { return a.checkStep() },
			func(o deploy.Outcome) {
				a.mu.Lock()
				for _, j := range a.jobs {
					if j.State == "running" {
						j.Lines = append(j.Lines, fmt.Sprintf("── %s 结束 (退出码 %d, %.0f 秒)", string(o.Step), o.ExitCode, o.Seconds.Seconds()))
					}
				}
				a.mu.Unlock()
				a.emit(Event{Kind: JobLines})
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
	go func() {
		// when the job ends, the machine has new generations
		for {
			a.mu.Lock()
			j := a.jobs[id]
			done := j == nil || j.State != "running"
			a.mu.Unlock()
			if done {
				a.RefreshSnapshot()
				a.RefreshPending()
				return
			}
			time.Sleep(500 * time.Millisecond)
		}
	}()
	return id, nil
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
	id := a.start(title, privileged, func(ctx context.Context) error {
		outcomes, err := deploy.Pipeline(ctx, plan, []deploy.Step{step}, a.deployRunner(),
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

// guixArgv builds one guix command inside the lock's time-machine.
func (a *App) guixArgv(args ...string) []string {
	return a.Plan().Timemachine(args...)
}

// runGuixPrivileged runs a whitelisted guix command as root.
func (a *App) runGuixPrivileged(title string, args ...string) (string, error) {
	argv := a.guixArgv(args...)
	id := a.start(title, true, func(ctx context.Context) error {
		out, err := a.deployRunner().RunPrivileged(ctx, title, a.Plan().Dir, argv)
		return firstErr(err, out.Err)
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

// RollBack rolls a layer back to a generation.
func (a *App) RollBack(layer guixstate.Layer, to int) (string, error) {
	n := fmt.Sprintf("%d", to)
	if layer == guixstate.Home {
		argv := append([]string{guixstate.GuixPath(), "home", "roll-back", n}, a.Plan().SystemFlags...)
		id := a.start("回滚 Home 到第 "+n+" 代", false, func(ctx context.Context) error {
			out, err := a.deployRunner().Run(ctx, "回滚 Home", "", argv)
			return firstErr(err, out.Err)
		})
		return id, nil
	}
	return a.runGuixPrivileged("回滚系统到第 "+n+" 代", "system", "roll-back", n)
}

// DeleteGenerations deletes the generations older than a duration.
func (a *App) DeleteGenerations(layer guixstate.Layer, olderThan time.Duration) (string, error) {
	spec := fmt.Sprintf("%dd", int(olderThan.Hours()/24))
	if layer == guixstate.Home {
		id := a.start("修剪 Home 世代", false, func(ctx context.Context) error {
			out, err := a.deployRunner().Run(ctx, "修剪 Home 世代", "", []string{guixstate.GuixPath(), "home", "delete-generations", spec})
			return firstErr(err, out.Err)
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
	id := a.start("herd "+action+" "+name, true, func(ctx context.Context) error {
		out, err := a.deployRunner().RunPrivileged(ctx, "herd "+action, "", argv)
		return firstErr(err, out.Err)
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
	id := a.start("提交配置", false, func(ctx context.Context) error {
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
