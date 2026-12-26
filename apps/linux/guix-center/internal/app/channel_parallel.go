// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	_ "embed"
	"errors"
	"fmt"
	"io"
	"os"
	"slices"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

//go:embed channel_worker.scm
var channelWorkerScript []byte

// ResolveChannelsParallel resolves and prefetches the named channels of
// the repository's channels file in parallel, returning name → commit.
// It is the same work guix pull would do for those channels one after
// another, split into one isolated `guix repl` worker per channel. The
// selection is validated like PullChannels: undeclared, pinned or empty
// names fail before any process starts.
func (a *App) ResolveChannelsParallel(ctx context.Context, names []string, out io.Writer) (map[string]string, error) {
	repo := a.Repo()
	if repo == nil || repo.Channels == "" {
		return nil, fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	selected, err := normalizeChannelSelection(names)
	if err != nil {
		return nil, err
	}
	if err := validateChannelSelection(a.Model(), selected); err != nil {
		return nil, err
	}
	return a.resolveChannelsParallel(ctx, repo.Abs(repo.Channels), repo.Root, selected, out)
}

// FloatingChannels asks a worker to evaluate the repository's channels
// file and returns the names of every channel without an explicit commit,
// sorted. Enabling the full update to resolve all of them in parallel.
// A channels file that cannot be evaluated (indirections, syntax errors)
// returns an error so callers fall back to the serial Guix path.
func (a *App) FloatingChannels(ctx context.Context, out io.Writer) ([]string, error) {
	repo := a.Repo()
	if repo == nil || repo.Channels == "" {
		return nil, fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	if out == nil {
		out = io.Discard
	}
	script, err := writeChannelWorker()
	if err != nil {
		return nil, err
	}
	defer os.Remove(script)
	job := exec.Job{
		Title: "枚举频道",
		Dir:   repo.Root,
		Argv:  []string{guixstate.GuixPath(), "repl", script},
		Env:   a.unprivilegedEnv("GC_CHANNELS_FILE=" + repo.Abs(repo.Channels)),
	}
	stdout, result, runErr := a.runner.Run(ctx, job)
	if runErr == nil && result.Err != nil {
		runErr = result.Err
	}
	if runErr == nil && result.ExitCode != 0 {
		tail := strings.TrimSpace(strings.Join(result.Tail, "\n"))
		if tail == "" {
			tail = fmt.Sprintf("退出码 %d", result.ExitCode)
		}
		runErr = errors.New(tail)
	}
	if runErr != nil {
		return nil, runErr
	}
	pinned := map[string]bool{}
	floating := map[string]bool{}
	for _, line := range strings.Split(strings.TrimSpace(string(stdout)), "\n") {
		fields := strings.Fields(strings.TrimSpace(line))
		if len(fields) != 2 {
			continue
		}
		name, state := fields[0], fields[1]
		switch state {
		case "pinned":
			pinned[name] = true
		case "floating":
			floating[name] = true
		}
	}
	if len(pinned) == 0 && len(floating) == 0 {
		return nil, errors.New("频道枚举没有返回任何频道")
	}
	var names []string
	for name := range floating {
		if !pinned[name] {
			names = append(names, name)
		}
	}
	slices.Sort(names)
	return names, nil
}

// ResolveAnyChannelsParallel resolves names without validating them
// against the config model: used for enumerated full updates whose
// channels may come from %default-channels rather than explicit forms.
func (a *App) ResolveAnyChannelsParallel(ctx context.Context, names []string, out io.Writer) (map[string]string, error) {
	repo := a.Repo()
	if repo == nil || repo.Channels == "" {
		return nil, fmt.Errorf("仓库没有 channels.scm: %w", errs.ErrNotFound)
	}
	selected, err := normalizeChannelSelection(names)
	if err != nil {
		return nil, err
	}
	return a.resolveChannelsParallel(ctx, repo.Abs(repo.Channels), repo.Root, selected, out)
}

// resolveChannelsParallel runs one worker per channel and prints one line
// per finished worker in completion order. A failure in any channel
// fails the whole resolution: callers then leave every file untouched.
func (a *App) resolveChannelsParallel(ctx context.Context, channelsFile, dir string, names []string, out io.Writer) (map[string]string, error) {
	if out == nil {
		out = io.Discard
	}
	if len(names) == 0 {
		return map[string]string{}, nil
	}
	script, err := writeChannelWorker()
	if err != nil {
		return nil, err
	}
	defer os.Remove(script)
	fmt.Fprintf(out, "并行解析 %d 个频道: %s\n", len(names), strings.Join(names, "、"))
	jb, hasJob := jobFromWriter(out)
	if hasJob {
		jb.updateProgress(func(p *JobProgress) {
			for _, name := range names {
				p.upsertItem(JobItem{
					ID:       "ch:" + name,
					Kind:     "channel",
					Label:    name,
					Status:   StageRunning,
					Detail:   "拉取最新提交",
					Progress: -1,
				})
			}
			p.Summary = fmt.Sprintf("正在并行同步 %d 个频道（0/%d）…", len(names), len(names))
			p.Metric = fmt.Sprintf("0 / %d 个频道", len(names))
		})
	}
	type resolved struct {
		name    string
		commit  string
		err     error
		seconds time.Duration
	}
	results := make(chan resolved, len(names))
	guix := guixstate.GuixPath()
	for _, name := range names {
		name := name
		go func() {
			start := time.Now()
			job := exec.Job{
				Title: "解析频道 " + name,
				Dir:   dir,
				Argv:  []string{guix, "repl", script},
				Env: a.unprivilegedEnv(
					"GC_CHANNELS_FILE="+channelsFile,
					"GC_CHANNEL_NAME="+name,
				),
			}
			stdout, result, err := a.runner.Run(ctx, job)
			r := resolved{name: name, seconds: time.Since(start)}
			if err == nil && result.Err != nil {
				err = result.Err
			}
			if err == nil && result.ExitCode != 0 {
				tail := strings.TrimSpace(strings.Join(result.Tail, "\n"))
				if tail == "" {
					tail = fmt.Sprintf("退出码 %d", result.ExitCode)
				}
				err = errors.New(tail)
			}
			if err == nil {
				r.commit, err = parseWorkerCommit(stdout, name)
			}
			r.err = err
			results <- r
		}()
	}
	commits := make(map[string]string, len(names))
	var failures []string
	doneCount := 0
	for range names {
		r := <-results
		if ctx.Err() != nil || errors.Is(r.err, errs.ErrCancelled) {
			return nil, errs.ErrCancelled
		}
		doneCount++
		if r.err != nil {
			fmt.Fprintf(out, "✗ %s 解析失败: %s\n", r.name, oneLine(r.err.Error()))
			failures = append(failures, r.name+"："+oneLine(r.err.Error()))
			if hasJob {
				errNote := oneLine(r.err.Error())
				jb.updateProgress(func(p *JobProgress) {
					p.upsertItem(JobItem{
						ID:     "ch:" + r.name,
						Kind:   "channel",
						Label:  r.name,
						Status: StageFailed,
						Detail: errNote,
					})
				})
			}
			continue
		}
		commits[r.name] = r.commit
		fmt.Fprintf(out, "✓ %s → %s\n", r.name, shortCommit(r.commit))
		if hasJob {
			short := shortCommit(r.commit)
			dur := formatStageDur(r.seconds)
			jb.updateProgress(func(p *JobProgress) {
				detail := "已同步"
				if dur != "" {
					detail = "已同步 · " + dur
				}
				p.upsertItem(JobItem{
					ID:       "ch:" + r.name,
					Kind:     "channel",
					Label:    r.name,
					Meta:     short,
					Status:   StageDone,
					Detail:   detail,
					Progress: 1,
				})
				frac := float64(doneCount) / float64(len(names))
				if idx := p.stageIndex("resolve"); idx >= 0 {
					p.Stages[idx].Progress = frac
					p.Stages[idx].Detail = fmt.Sprintf("%d/%d", doneCount, len(names))
				}
				p.Metric = fmt.Sprintf("%d / %d 个频道", doneCount, len(names))
				p.Summary = fmt.Sprintf("正在并行同步 %d 个频道（已完成 %d/%d）…", len(names), doneCount, len(names))
				p.recomputePercent()
			})
		}
	}
	if len(failures) > 0 {
		return nil, fmt.Errorf("频道解析失败: %s: %w", strings.Join(failures, "；"), errs.ErrValidation)
	}
	return commits, nil
}

// parseWorkerCommit reads the "<name> <commit>" line the worker prints;
// Guix's own stderr chatter never reaches stdout, but tolerate blank
// lines around the answer.
func parseWorkerCommit(stdout []byte, name string) (string, error) {
	lines := strings.Split(strings.TrimSpace(string(stdout)), "\n")
	for i := len(lines) - 1; i >= 0; i-- {
		fields := strings.Fields(strings.TrimSpace(lines[i]))
		if len(fields) == 2 && fields[0] == name && fields[1] != "" {
			return fields[1], nil
		}
	}
	return "", fmt.Errorf("频道解析器没有输出提交（期望 %q）", name)
}

func writeChannelWorker() (string, error) {
	f, err := os.CreateTemp("", "guix-center-channel-*.scm")
	if err != nil {
		return "", err
	}
	name := f.Name()
	if _, err := f.Write(channelWorkerScript); err != nil {
		f.Close()
		os.Remove(name)
		return "", err
	}
	if err := f.Close(); err != nil {
		os.Remove(name)
		return "", err
	}
	if err := os.Chmod(name, 0o644); err != nil {
		os.Remove(name)
		return "", err
	}
	return name, nil
}

func oneLine(s string) string {
	s = strings.ReplaceAll(s, "\r", "")
	lines := strings.Split(strings.TrimSpace(s), "\n")
	if len(lines) == 0 {
		return ""
	}
	// 错误尾部的最后一行通常最有信息量。
	return strings.TrimSpace(lines[len(lines)-1])
}

func shortCommit(commit string) string {
	if len(commit) > 8 {
		return commit[:8]
	}
	return commit
}
