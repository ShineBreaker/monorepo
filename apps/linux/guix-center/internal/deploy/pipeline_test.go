// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// call is one command a fake runner was asked to run.
type call struct {
	privileged bool
	title      string
	dir        string
	argv       []string
}

func (c call) String() string {
	kind := ""
	if c.privileged {
		kind = "特权 "
	}
	return kind + c.title + ": " + join(c.argv...)
}

// fakeRunner records the commands and answers from the hook; without a
// hook every command succeeds and its log is named after its title.
type fakeRunner struct {
	calls []call
	hook  func(c call, ctx context.Context) (Outcome, error)
}

func (f *fakeRunner) record(privileged bool, ctx context.Context, title, dir string, argv []string) (Outcome, error) {
	c := call{privileged: privileged, title: title, dir: dir, argv: append([]string(nil), argv...)}
	f.calls = append(f.calls, c)
	if f.hook != nil {
		return f.hook(c, ctx)
	}
	return Outcome{ExitCode: 0, LogPath: "log-" + title}, nil
}

func (f *fakeRunner) Run(ctx context.Context, title, dir string, argv []string) (Outcome, error) {
	return f.record(false, ctx, title, dir, argv)
}

func (f *fakeRunner) RunPrivileged(ctx context.Context, title, dir string, argv []string) (Outcome, error) {
	return f.record(true, ctx, title, dir, argv)
}

// systemGens is the generations dependency of a machine with count
// system generations, newest first.
func systemGens(count int) deps {
	return deps{generations: func(context.Context) ([]guixstate.Generation, error) {
		numbers := make([]int, 0, count)
		for n := count; n >= 1; n-- {
			numbers = append(numbers, n)
		}
		return gens(numbers...), nil
	}}
}

// brokenGens is a dependency that cannot list the generations.
func brokenGens() deps {
	return deps{generations: func(context.Context) ([]guixstate.Generation, error) {
		return nil, errors.New("guix system list-generations 失败")
	}}
}

func okCheck(context.Context) Outcome { return Outcome{ExitCode: 0, LogPath: "check"} }

// collectDone returns a done callback and the outcomes it saw.
func collectDone() (func(Outcome), *[]Outcome) {
	var seen []Outcome
	return func(out Outcome) { seen = append(seen, out) }, &seen
}

// pipelinePlan is the plan of a repository with a lock file, a home
// entry, a flag and one post action.
func pipelinePlan() Plan {
	plan := testPlan()
	plan.Guix = "/gnu/store/g/bin/guix"
	plan.Dir = "/repo"
	plan.Entry = "/repo/tmp/config.scm"
	plan.HomeEntry = "/repo/tmp/home.scm"
	plan.SystemFlags = []string{"--fallback"}
	plan.Post = [][]string{{"/gnu/store/g/bin/guix", "locate", "--update"}}
	return plan
}

func stepsOf(outcomes []Outcome) []Step {
	steps := make([]Step, 0, len(outcomes))
	for _, out := range outcomes {
		steps = append(steps, out.Step)
	}
	return steps
}

func TestPipelineRunsEveryStep(t *testing.T) {
	plan := pipelinePlan()
	runner := &fakeRunner{}
	done, seen := collectDone()
	outcomes, err := pipeline(context.Background(), plan, Steps, runner, okCheck, done, systemGens(22))
	if err != nil {
		t.Fatal(err)
	}
	lock := " time-machine -C " + plan.Lock + " --"
	wantCalls := []string{
		"预演: /gnu/store/g/bin/guix" + lock + " system build /repo/tmp/config.scm --dry-run",
		"构建: /gnu/store/g/bin/guix" + lock + " system build /repo/tmp/config.scm",
		"应用 Home: /gnu/store/g/bin/guix" + lock + " home reconfigure /repo/tmp/home.scm",
		"特权 修剪系统世代: /gnu/store/g/bin/guix" + lock + " system delete-generations 1,2",
		"特权 重建系统: /gnu/store/g/bin/guix" + lock + " system reconfigure /repo/tmp/config.scm --fallback",
		"后置动作 guix locate: /gnu/store/g/bin/guix locate --update",
	}
	var gotCalls []string
	for _, c := range runner.calls {
		gotCalls = append(gotCalls, c.String())
		if c.dir != "/repo" {
			t.Errorf("%s ran in %q, want /repo", c, c.dir)
		}
	}
	if got := strings.Join(gotCalls, "\n"); got != strings.Join(wantCalls, "\n") {
		t.Fatalf("calls:\n%s\nwant:\n%s", got, strings.Join(wantCalls, "\n"))
	}
	if got := fmt.Sprint(stepsOf(outcomes)); got != fmt.Sprint(Steps) {
		t.Fatalf("outcomes steps = %s, want %s", got, stepsOf(outcomes))
	}
	if len(*seen) != len(Steps) {
		t.Fatalf("done called %d times, want %d", len(*seen), len(Steps))
	}
	for i, out := range outcomes {
		if out.ExitCode != 0 || out.Err != nil {
			t.Errorf("step %s: %+v, want success", out.Step, out)
		}
		if (*seen)[i] != out {
			t.Errorf("done saw %+v, want %+v", (*seen)[i], out)
		}
		if out.Seconds < 0 {
			t.Errorf("step %s: negative duration", out.Step)
		}
	}
	if last := outcomes[len(outcomes)-1]; last.LogPath != "log-后置动作 guix locate" {
		t.Errorf("system log = %q, want the last command's log", last.LogPath)
	}
}

func TestPipelinePrivileges(t *testing.T) {
	runner := &fakeRunner{}
	if _, err := pipeline(context.Background(), pipelinePlan(), Steps, runner, okCheck, nil, systemGens(22)); err != nil {
		t.Fatal(err)
	}
	privileged := map[string]bool{}
	for _, c := range runner.calls {
		privileged[c.title] = c.privileged
	}
	want := map[string]bool{
		"预演": false, "构建": false, "应用 Home": false,
		"修剪系统世代": true, "重建系统": true, "后置动作 guix locate": false,
	}
	for title, isPrivileged := range want {
		got, ok := privileged[title]
		if !ok {
			t.Fatalf("命令 %q 没有运行", title)
		}
		if got != isPrivileged {
			t.Errorf("%q privileged = %v, want %v", title, got, isPrivileged)
		}
	}
}

func TestPipelineStopsAtFirstFailure(t *testing.T) {
	plan := pipelinePlan()
	runner := &fakeRunner{hook: func(c call, _ context.Context) (Outcome, error) {
		if c.title == "构建" {
			return Outcome{ExitCode: 1, LogPath: "log-build"}, nil
		}
		return Outcome{LogPath: "log-" + c.title}, nil
	}}
	done, seen := collectDone()
	outcomes, err := pipeline(context.Background(), plan, Steps, runner, okCheck, done, systemGens(22))
	if err == nil {
		t.Fatal("want an error when the build fails")
	}
	if !strings.Contains(err.Error(), "构建") || !strings.Contains(err.Error(), "退出码 1") {
		t.Fatalf("error = %v, want it to name the build and its exit code", err)
	}
	if len(runner.calls) != 2 {
		t.Fatalf("ran %d commands, want 2: %v", len(runner.calls), runner.calls)
	}
	if got := fmt.Sprint(stepsOf(outcomes)); got != "[check dryrun build]" {
		t.Fatalf("outcomes = %s, want check, dryrun and build", got)
	}
	if len(*seen) != 3 {
		t.Fatalf("done called %d times, want 3", len(*seen))
	}
	if last := outcomes[len(outcomes)-1]; last.ExitCode != 1 || last.LogPath != "log-build" {
		t.Fatalf("build outcome = %+v, want exit code 1 and its log", last)
	}
}

func TestPipelineCheckFailureRunsNothing(t *testing.T) {
	runner := &fakeRunner{}
	check := func(context.Context) Outcome {
		return Outcome{ExitCode: 1, Err: fmt.Errorf("括号不匹配: %w", errs.ErrValidation)}
	}
	outcomes, err := pipeline(context.Background(), pipelinePlan(), Steps, runner, check, nil, systemGens(22))
	if !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("error = %v, want ErrValidation", err)
	}
	if len(runner.calls) != 0 {
		t.Fatalf("ran %d commands after a failed check, want none", len(runner.calls))
	}
	if len(outcomes) != 1 || outcomes[0].Step != Check {
		t.Fatalf("outcomes = %+v, want the check alone", outcomes)
	}
}

func TestPipelineHomeSkippedWithoutEntry(t *testing.T) {
	plan := pipelinePlan()
	plan.HomeEntry = ""
	runner := &fakeRunner{}
	outcomes, err := pipeline(context.Background(), plan, Steps, runner, okCheck, nil, systemGens(22))
	if err != nil {
		t.Fatal(err)
	}
	if got := fmt.Sprint(stepsOf(outcomes)); got != "[check dryrun build system]" {
		t.Fatalf("outcomes = %s, want Home left out", got)
	}
	for _, c := range runner.calls {
		if c.argv[1] == "home" {
			t.Fatalf("ran %s without a home entry", c)
		}
	}
}

func TestPipelineNoPruneWithinKeep(t *testing.T) {
	plan := pipelinePlan()
	runner := &fakeRunner{}
	outcomes, err := pipeline(context.Background(), plan, Steps, runner, okCheck, nil, systemGens(20))
	if err != nil {
		t.Fatal(err)
	}
	for _, c := range runner.calls {
		if strings.Contains(strings.Join(c.argv, " "), "delete-generations") {
			t.Fatalf("pruned with %d generations and a limit of %d: %s", 20, plan.KeepGenerations, c)
		}
	}
	if len(outcomes) != len(Steps) {
		t.Fatalf("outcomes = %d, want %d", len(outcomes), len(Steps))
	}
}

func TestPipelineGenerationsUnavailable(t *testing.T) {
	runner := &fakeRunner{}
	outcomes, err := pipeline(context.Background(), pipelinePlan(), Steps, runner, okCheck, nil, brokenGens())
	if err == nil || !strings.Contains(err.Error(), "列出系统世代") {
		t.Fatalf("error = %v, want the generation listing", err)
	}
	for _, c := range runner.calls {
		if c.title == "重建系统" {
			t.Fatalf("reconfigured after the listing failed: %s", c)
		}
	}
	if len(outcomes) != len(Steps) {
		t.Fatalf("outcomes = %d, want the system step reported as failed", len(outcomes))
	}
	if last := outcomes[len(outcomes)-1]; last.Step != System || last.Err == nil {
		t.Fatalf("system outcome = %+v, want the listing error", last)
	}
}

func TestPipelinePostFailure(t *testing.T) {
	plan := pipelinePlan()
	runner := &fakeRunner{hook: func(c call, _ context.Context) (Outcome, error) {
		if c.argv[1] == "locate" {
			return Outcome{ExitCode: 3}, nil
		}
		return Outcome{LogPath: "log-" + c.title}, nil
	}}
	outcomes, err := pipeline(context.Background(), plan, Steps, runner, okCheck, nil, systemGens(22))
	if err == nil || !strings.Contains(err.Error(), "退出码 3") {
		t.Fatalf("error = %v, want the post action's exit code", err)
	}
	if !strings.Contains(err.Error(), "locate") {
		t.Fatalf("error = %v, want it to name the post action", err)
	}
	last := outcomes[len(outcomes)-1]
	if last.Step != System || last.ExitCode != 3 {
		t.Fatalf("system outcome = %+v, want exit code 3", last)
	}
}

func TestPipelineCancelled(t *testing.T) {
	t.Run("before the first step", func(t *testing.T) {
		ctx, cancel := context.WithCancel(context.Background())
		cancel()
		runner := &fakeRunner{}
		outcomes, err := pipeline(ctx, pipelinePlan(), Steps, runner, okCheck, nil, systemGens(22))
		if !errors.Is(err, errs.ErrCancelled) {
			t.Fatalf("error = %v, want ErrCancelled", err)
		}
		if len(outcomes) != 0 || len(runner.calls) != 0 {
			t.Fatalf("outcomes = %d and calls = %d after a cancel, want none", len(outcomes), len(runner.calls))
		}
	})
	t.Run("during a step", func(t *testing.T) {
		ctx, cancel := context.WithCancel(context.Background())
		runner := &fakeRunner{hook: func(c call, _ context.Context) (Outcome, error) {
			if c.title == "预演" {
				cancel()
				return Outcome{ExitCode: -1}, nil
			}
			return Outcome{}, nil
		}}
		outcomes, err := pipeline(ctx, pipelinePlan(), Steps, runner, okCheck, nil, systemGens(22))
		if !errors.Is(err, errs.ErrCancelled) {
			t.Fatalf("error = %v, want ErrCancelled", err)
		}
		if got := fmt.Sprint(stepsOf(outcomes)); got != "[check dryrun]" {
			t.Fatalf("outcomes = %s, want the pipeline to stop at the cancelled step", got)
		}
		if last := outcomes[len(outcomes)-1]; !errors.Is(last.Err, errs.ErrCancelled) {
			t.Fatalf("dry run outcome = %+v, want its interruption reported as a cancel", last)
		}
		if len(runner.calls) != 1 {
			t.Fatalf("ran %d commands, want 1", len(runner.calls))
		}
	})
	t.Run("named by another error", func(t *testing.T) {
		ctx, cancel := context.WithCancel(context.Background())
		runner := &fakeRunner{hook: func(c call, _ context.Context) (Outcome, error) {
			if c.title == "预演" {
				cancel()
				return Outcome{ExitCode: 130, Err: errors.New("signal: interrupt")}, nil
			}
			return Outcome{}, nil
		}}
		outcomes, err := pipeline(ctx, pipelinePlan(), Steps, runner, okCheck, nil, systemGens(22))
		if !errors.Is(err, errs.ErrCancelled) {
			t.Fatalf("error = %v, want it to wrap ErrCancelled even when the runner names the interruption otherwise", err)
		}
		if last := outcomes[len(outcomes)-1]; !errors.Is(last.Err, errs.ErrCancelled) {
			t.Fatalf("outcome = %+v, want ErrCancelled", last)
		}
		if !strings.Contains(err.Error(), "signal: interrupt") {
			t.Fatalf("error = %v, want the runner's reason kept", err)
		}
	})
	t.Run("reported by the runner", func(t *testing.T) {
		runner := &fakeRunner{hook: func(c call, _ context.Context) (Outcome, error) {
			if c.title == "构建" {
				return Outcome{ExitCode: 130, Err: errs.ErrCancelled}, errs.ErrCancelled
			}
			return Outcome{}, nil
		}}
		_, err := pipeline(context.Background(), pipelinePlan(), Steps, runner, okCheck, nil, systemGens(22))
		if !errors.Is(err, errs.ErrCancelled) {
			t.Fatalf("error = %v, want ErrCancelled", err)
		}
	})
}

func TestPipelineRefusesUnrunnablePlans(t *testing.T) {
	plan := pipelinePlan()
	noEntry := plan
	noEntry.Entry = ""
	noGuix := plan
	noGuix.Guix = ""
	homeWithoutGuix := plan
	homeWithoutGuix.Guix = ""
	cases := []struct {
		name   string
		plan   Plan
		steps  []Step
		runner Runner
		check  func(context.Context) Outcome
	}{
		{"no runner", plan, Steps, nil, okCheck},
		{"unknown step", plan, []Step{DryRun, Step("frobnicate")}, &fakeRunner{}, okCheck},
		{"no entry", noEntry, []Step{DryRun}, &fakeRunner{}, okCheck},
		{"no guix", noGuix, []Step{System}, &fakeRunner{}, okCheck},
		{"no check function", plan, []Step{Check}, &fakeRunner{}, nil},
		{"home without guix", homeWithoutGuix, []Step{Home}, &fakeRunner{}, okCheck},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			runner := tc.runner
			outcomes, err := pipeline(context.Background(), tc.plan, tc.steps, runner, tc.check, nil, systemGens(22))
			if err == nil {
				t.Fatal("want an error")
			}
			if len(outcomes) != 0 {
				t.Fatalf("outcomes = %+v, want none before the pipeline starts", outcomes)
			}
			if f, ok := runner.(*fakeRunner); ok && len(f.calls) != 0 {
				t.Fatalf("ran %v, want nothing to run", f.calls)
			}
		})
	}
}

func TestPipelineNoSteps(t *testing.T) {
	outcomes, err := pipeline(context.Background(), pipelinePlan(), nil, &fakeRunner{}, okCheck, nil, systemGens(0))
	if err != nil {
		t.Fatal(err)
	}
	if len(outcomes) != 0 {
		t.Fatalf("outcomes = %+v, want none", outcomes)
	}
}

func TestPipelineRunnerErrorOnly(t *testing.T) {
	// A runner that reports the failure only as its returned error.
	runner := &fakeRunner{hook: func(c call, _ context.Context) (Outcome, error) {
		if c.title == "构建" {
			return Outcome{LogPath: "log-build"}, errors.New("找不到 guix")
		}
		return Outcome{}, nil
	}}
	outcomes, err := pipeline(context.Background(), pipelinePlan(), Steps, runner, okCheck, nil, systemGens(22))
	if err == nil || !strings.Contains(err.Error(), "找不到 guix") {
		t.Fatalf("error = %v, want the runner's error", err)
	}
	if last := outcomes[len(outcomes)-1]; last.Err == nil {
		t.Fatalf("outcome = %+v, want the error kept", last)
	}
}

func TestPipelineDeadline(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), time.Hour)
	defer cancel()
	runner := &fakeRunner{hook: func(c call, _ context.Context) (Outcome, error) {
		return Outcome{Err: context.DeadlineExceeded}, nil
	}}
	// The deadline has not passed, so the runner's context error is kept
	// as it is rather than renamed.
	_, err := pipeline(ctx, pipelinePlan(), []Step{DryRun}, runner, nil, nil, systemGens(0))
	if !errors.Is(err, context.DeadlineExceeded) {
		t.Fatalf("error = %v, want the deadline", err)
	}
}

// 无 lock 的 plan 必须被拒绝：不带 lock 会按当前 guix 的频道求值，
// 而不是锁定的那一份（包消失或静默降级）。
func TestPipelineRejectsMissingLock(t *testing.T) {
	_, err := Pipeline(context.Background(), Plan{Guix: "/x", Lock: "", Entry: "/e"}, Steps, nil, nil, nil)
	if err == nil {
		t.Fatal("missing lock accepted")
	}
}

func TestPipelineChecksLockBeforeStartingCommands(t *testing.T) {
	plan := pipelinePlan()
	plan.Lock = filepath.Join(t.TempDir(), "channel.lock")
	pin := `(list (channel (name 'guix) (commit "0123456789abcdef0123456789abcdef01234567")))`
	for _, tc := range []struct {
		lock string
		runs bool
	}{
		{"", false}, {"(list)", false}, {"(list", false},
		{`(list (channel (branch "main")))`, false}, {pin + " 42", false},
		{`(list (channel (name 'guix) (commit "` + strings.Repeat("b", 63) + `")))`, false},
		{pin, true}, {"(compute-my-pinned-channels)", true},
		{`(list (channel (name 'guix) (commit "` + strings.Repeat("b", 64) + `")))`, true},
	} {
		if err := os.WriteFile(plan.Lock, []byte(tc.lock), 0o600); err != nil {
			t.Fatal(err)
		}
		r := &fakeRunner{}
		_, err := Pipeline(t.Context(), plan, []Step{DryRun}, r, nil, nil)
		if tc.runs != (err == nil) || tc.runs != (len(r.calls) == 1) || (!tc.runs && !errors.Is(err, errs.ErrValidation)) {
			t.Errorf("%q: calls %v, error %v", tc.lock, r.calls, err)
		}
	}
}

// A command that ran reports its exit code through an *ExitError; the
// command line gives that code to the shell.
func TestFailureIsAnExitError(t *testing.T) {
	cases := []struct {
		name string
		out  Outcome
		want int
	}{
		{"exit code", Outcome{ExitCode: 3}, 3},
		{"launch failure", Outcome{Err: errors.New("没有那个文件或目录")}, 1},
		{"cancelled", Outcome{ExitCode: -1, Err: fmt.Errorf("%w: 结束", errs.ErrCancelled)}, 130},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			err := failure("构建", tc.out)
			var exit *ExitError
			if !errors.As(err, &exit) {
				t.Fatalf("failure = %v, want an *ExitError", err)
			}
			if exit.Code != tc.want {
				t.Fatalf("Code = %d, want %d", exit.Code, tc.want)
			}
		})
	}
	if err := failure("构建", Outcome{}); err != nil {
		t.Fatalf("a successful outcome: %v, want nil", err)
	}
}
