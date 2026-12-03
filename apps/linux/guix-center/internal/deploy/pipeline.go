// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"context"
	"errors"
	"fmt"
	"path/filepath"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// stepTitle names a step for the interface.
func stepTitle(s Step) string {
	switch s {
	case Check:
		return "检查"
	case DryRun:
		return "预演"
	case Build:
		return "构建"
	case Home:
		return "应用 Home"
	case System:
		return "重建系统"
	}
	return string(s)
}

// deps is what the pipeline reads beyond what it runs; tests substitute.
type deps struct {
	generations func(ctx context.Context) ([]guixstate.Generation, error)
}

var defaultDeps = deps{
	generations: func(ctx context.Context) ([]guixstate.Generation, error) {
		return guixstate.Generations(ctx, guixstate.System)
	},
}

func pipeline(ctx context.Context, plan Plan, steps []Step, r Runner, check func(context.Context) Outcome, done func(Outcome), d deps) ([]Outcome, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	if r == nil {
		return nil, errors.New("没有提供命令运行器")
	}
	if err := checkPlan(plan, steps, check); err != nil {
		return nil, err
	}
	var outcomes []Outcome
	for _, s := range steps {
		if ctx.Err() != nil {
			return outcomes, fmt.Errorf("%s: %w", stepTitle(s), errs.ErrCancelled)
		}
		out, ran, err := runStep(ctx, plan, s, r, check, d)
		if !ran {
			if err != nil {
				return outcomes, err
			}
			continue
		}
		if done != nil {
			done(out)
		}
		outcomes = append(outcomes, out)
		if err != nil {
			return outcomes, err
		}
	}
	return outcomes, nil
}

// checkPlan refuses, before anything is started, a plan that cannot run
// the steps asked for.
func checkPlan(plan Plan, steps []Step, check func(context.Context) Outcome) error {
	for _, s := range steps {
		switch s {
		case Check:
			if check == nil {
				return fmt.Errorf("步骤 %s 没有检查函数", Check)
			}
		case DryRun, Build, System:
			if plan.Guix == "" || plan.Entry == "" {
				return fmt.Errorf("步骤 %s 需要 guix 路径与入口文件", s)
			}
		case Home:
			if plan.HomeEntry != "" && plan.Guix == "" {
				return fmt.Errorf("步骤 %s 需要 guix 路径", s)
			}
		default:
			return fmt.Errorf("未知步骤 %q", s)
		}
	}
	return nil
}

// runStep runs one step. ran is false when the step has nothing to run;
// the error is the step's failure, nil on success.
func runStep(ctx context.Context, plan Plan, s Step, r Runner, check func(context.Context) Outcome, d deps) (out Outcome, ran bool, err error) {
	switch s {
	case Check:
		start := time.Now()
		out = check(ctx)
		out.Step = Check
		finalize(ctx, start, &out)
		return out, true, failure(stepTitle(s), out)
	case DryRun, Build, Home:
		argv := command(plan, s)
		if argv == nil {
			return Outcome{}, false, nil
		}
		out = invoke(ctx, r.Run, stepTitle(s), plan.Dir, argv)
		out.Step = s
		return out, true, failure(stepTitle(s), out)
	case System:
		return runSystem(ctx, plan, r, d)
	}
	return Outcome{}, false, fmt.Errorf("未知步骤 %q", s)
}

// systemCommand is one of the commands of the system step.
type systemCommand struct {
	title      string
	argv       []string
	privileged bool
}

// systemCommands lists what the system step runs, in order: the pruning
// of the generations beyond KeepGenerations, the reconfigure, then the
// post actions. The pruning needs the generations, so it is listed only
// when there is something to prune; a listing that fails is an error.
func systemCommands(ctx context.Context, plan Plan, d deps) ([]systemCommand, error) {
	var cmds []systemCommand
	if plan.KeepGenerations > 0 {
		gens, err := d.generations(ctx)
		if err != nil {
			return nil, fmt.Errorf("列出系统世代: %w", err)
		}
		if argv := pruneCommand(plan, gens); argv != nil {
			cmds = append(cmds, systemCommand{title: "修剪系统世代", argv: argv, privileged: true})
		}
	}
	cmds = append(cmds, systemCommand{title: stepTitle(System), argv: command(plan, System), privileged: true})
	for _, argv := range plan.Post {
		if len(argv) == 0 {
			continue
		}
		cmds = append(cmds, systemCommand{title: postTitle(argv), argv: argv})
	}
	return cmds, nil
}

// postTitle names a post action by its program and subcommand, as the
// job panel lists it.
func postTitle(argv []string) string {
	title := "后置动作 " + filepath.Base(argv[0])
	if len(argv) > 1 && !strings.HasPrefix(argv[1], "-") {
		title += " " + argv[1]
	}
	return title
}

// runSystem runs the system step's commands in order and stops at the
// first failure. The outcome sums them up: the exit code, the error and
// the log of the command that failed, or the log of the last one when
// all ended well.
func runSystem(ctx context.Context, plan Plan, r Runner, d deps) (Outcome, bool, error) {
	start := time.Now()
	total := Outcome{Step: System}
	cmds, err := systemCommands(ctx, plan, d)
	if err != nil {
		total.Err = err
		finalize(ctx, start, &total)
		return total, true, failure(stepTitle(System), total)
	}
	for _, c := range cmds {
		run := r.Run
		if c.privileged {
			run = r.RunPrivileged
		}
		out := invoke(ctx, run, c.title, plan.Dir, c.argv)
		if failed(out) {
			total.ExitCode, total.Err, total.LogPath = out.ExitCode, out.Err, out.LogPath
			total.Seconds = time.Since(start)
			return total, true, failure(c.title, out)
		}
		total.LogPath = out.LogPath
	}
	total.Seconds = time.Since(start)
	return total, true, nil
}

// invoke runs one command and completes its outcome: an error the runner
// only returns counts as the outcome's error, and a context that ended
// turns the interruption into errs.ErrCancelled.
func invoke(ctx context.Context, run func(context.Context, string, string, []string) (Outcome, error), title, dir string, argv []string) Outcome {
	start := time.Now()
	out, err := run(ctx, title, dir, argv)
	if out.Err == nil {
		out.Err = err
	}
	finalize(ctx, start, &out)
	return out
}

// finalize measures an outcome's duration when the runner did not, and
// names a context that ended as a cancellation: whatever a command
// reports once its context is done, the pipeline has to stop with
// errs.ErrCancelled, so a failure is wrapped in it and a non-zero exit
// with no error becomes it. A command that ended well before the cancel
// stays successful.
func finalize(ctx context.Context, start time.Time, out *Outcome) {
	if out.Seconds <= 0 {
		out.Seconds = time.Since(start)
	}
	if ctx.Err() == nil || !failed(*out) || errors.Is(out.Err, errs.ErrCancelled) {
		return
	}
	if out.Err == nil {
		out.Err = errs.ErrCancelled
		return
	}
	out.Err = fmt.Errorf("%w: %v", errs.ErrCancelled, out.Err)
}

// failed says whether an outcome ends the pipeline.
func failed(out Outcome) bool {
	return out.Err != nil || out.ExitCode != 0
}

// failure is the error of a failed outcome, naming its command; nil on
// success.
func failure(title string, out Outcome) error {
	if !failed(out) {
		return nil
	}
	if out.Err != nil {
		return fmt.Errorf("%s失败: %w", title, out.Err)
	}
	return fmt.Errorf("%s失败: 退出码 %d", title, out.ExitCode)
}
