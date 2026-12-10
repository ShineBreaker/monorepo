// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"context"
	"errors"
	"fmt"
	"io"
	"slices"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// runningJob binds the output stream and cancellation to one command.
type runningJob struct {
	app    *App
	job    *Job
	ctx    context.Context
	cancel context.CancelFunc
}

func (a *App) beginJob(title string, privileged bool) runningJob {
	ctx, cancel := context.WithCancel(context.Background())
	a.mu.Lock()
	id := fmt.Sprintf("job-%d", len(a.jobs)+1)
	j := &Job{ID: id, StartedAt: time.Now(), Title: title, State: "running", Privileged: privileged}
	a.jobs = append(a.jobs, j)
	a.cancels[id] = cancel
	a.mu.Unlock()
	a.emit(Event{Kind: JobLines})
	return runningJob{a, j, ctx, cancel}
}

func (j runningJob) Write(p []byte) (int, error) {
	j.app.mu.Lock()
	lines := make([]string, 0, 8)
	for line := range strings.SplitSeq(string(p), "\n") {
		if line != "" {
			j.job.appendLine(line)
			lines = append(lines, line)
		}
	}
	// 没有窗口的调用方（命令行）把作业输出直接写到终端，边跑边看。
	out := j.app.Output
	j.app.mu.Unlock()
	if out != nil {
		for _, line := range lines {
			fmt.Fprintln(out, line)
		}
	}
	j.app.emit(Event{Kind: JobLines})
	return len(p), nil
}

// note 记录作业里一条命令的结局：退出码保留最后一条失败命令的，日志
// 路径取最后一条写了日志的。
func (j runningJob) note(o deploy.Outcome) {
	j.app.mu.Lock()
	if o.ExitCode != 0 {
		j.job.Code = o.ExitCode
	}
	if o.LogPath != "" {
		j.job.LogPath = o.LogPath
	}
	j.app.mu.Unlock()
}

// noteOutcome 把结局记到 out 所属的作业上；out 不是作业时什么都不做。
func noteOutcome(out io.Writer, o deploy.Outcome) {
	if job, ok := out.(runningJob); ok {
		job.note(o)
	}
}

// exitCode 是作业结束后的退出码：命令自己报告的优先；没有被命令
// 报告过的失败里，中断是 130，其余是 1。
func exitCode(recorded int, err error) int {
	var exit *deploy.ExitError
	switch {
	case err == nil:
		return 0
	case errors.As(err, &exit):
		return exit.Code
	case errors.Is(err, context.Canceled), errors.Is(err, errs.ErrCancelled):
		return 130
	case recorded != 0:
		return recorded
	}
	return 1
}

// runSync 在调用方 goroutine 上把一个作业体跑到结束。ctx 结束时
// 取消作业并等它收尾（子进程组收到信号、特权会话关闭）再返回。
func (a *App) runSync(ctx context.Context, title string, privileged bool, fn func(context.Context, io.Writer) error) Result {
	j := a.beginJob(title, privileged)
	ended := make(chan Result, 1)
	go func() { ended <- j.wait(fn) }()
	stop := make(chan struct{})
	defer close(stop)
	go func() {
		select {
		case <-ctx.Done():
			j.cancel()
		case <-stop:
		}
	}()
	return <-ended
}

// wait 跑完作业体并取出它的结局。
func (j runningJob) wait(fn func(context.Context, io.Writer) error) Result {
	err := j.run(fn)
	j.app.mu.Lock()
	defer j.app.mu.Unlock()
	return Result{Code: exitCode(j.job.Code, err), Err: err, LogPath: j.job.LogPath}
}

func (j *Job) appendLine(line string) {
	j.Lines = append(j.Lines, line)
	if len(j.Lines) > 400 {
		j.Lines = j.Lines[len(j.Lines)-400:]
	}
}

func (j runningJob) run(fn func(context.Context, io.Writer) error) error {
	defer j.cancel()
	defer j.closeSessions()
	err := fn(j.ctx, j)
	j.app.mu.Lock()
	switch {
	case err == nil:
		j.job.State = "done"
	case errors.Is(err, errs.ErrCancelled), errors.Is(err, context.Canceled):
		j.job.State = "cancelled"
	default:
		j.job.State = "failed"
	}
	if err != nil {
		j.job.appendLine("! " + err.Error())
	}
	delete(j.app.cancels, j.job.ID)
	j.app.mu.Unlock()
	j.app.emit(Event{Kind: JobDone, Err: err})
	return err
}

func (a *App) start(title string, privileged bool, fn func(context.Context, io.Writer) error) string {
	j := a.beginJob(title, privileged)
	go j.run(fn)
	return j.job.ID
}

// trackAdapter 登记作业的特权适配器：收尾统一关会话，调用点不用记。
func (j runningJob) trackAdapter(adapter sessionCloser) {
	j.app.mu.Lock()
	if j.app.jobAdapters == nil {
		j.app.jobAdapters = map[string][]sessionCloser{}
	}
	j.app.jobAdapters[j.job.ID] = append(j.app.jobAdapters[j.job.ID], adapter)
	j.app.mu.Unlock()
}

// closeSessions 作业收尾：常驻 root 助手随作业退出，不留后台特权进程。
func (j runningJob) closeSessions() {
	j.app.mu.Lock()
	adapters := j.app.jobAdapters[j.job.ID]
	delete(j.app.jobAdapters, j.job.ID)
	j.app.mu.Unlock()
	for _, adapter := range adapters {
		adapter.CloseSession()
	}
}

// sessionCloser 是 deploy.Adapter 的会话侧脸，avoid 循环 import 用它。
type sessionCloser interface {
	CloseSession()
}

// Jobs returns independent snapshots, newest first.
func (a *App) Jobs() []*Job {
	a.mu.Lock()
	defer a.mu.Unlock()
	out := make([]*Job, 0, len(a.jobs))
	for _, j := range slices.Backward(a.jobs) {
		snapshot := *j
		snapshot.Lines = slices.Clone(j.Lines)
		out = append(out, &snapshot)
	}
	return out
}

// Cancel interrupts the job with the given ID.
func (a *App) Cancel(id string) {
	a.mu.Lock()
	cancel := a.cancels[id]
	a.mu.Unlock()
	if cancel != nil {
		cancel()
	}
}
