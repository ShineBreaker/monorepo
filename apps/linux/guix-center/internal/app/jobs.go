// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"slices"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
)

// runningJob binds the output stream and cancellation to one command.
// term 按值共享给全部写入方：作业的输出清洗器只有一个，谁写都接
// 在同一个行模型上。log 是作业的完整日志：面板留什么它留什么。
type runningJob struct {
	app    *App
	job    *Job
	ctx    context.Context
	cancel context.CancelFunc
	term   *jobTerm
	log    *os.File // nil when the log could not be made
}

// jobTerm 是作业输出的终端行模型：与 exec 的流式清洗同一份
// TermCleaner，外加「最后一行是否在写」的账本。guix 的进度行用
// \r 覆盖重写、用 \x1b[K 擦除，过了这层模型后面板看到的与终端
// 一致：同一行原位更新，没有控制序列残渣。
type jobTerm struct {
	mu      sync.Mutex
	cleaner exec.TermCleaner
	pending bool // job.Lines 的最后一行是未完成行，下一次写入原位更新它
	// lastEmit 是最近一次发 JobLines 的时刻，零值让首块输出必发；
	// queued 报告压下的输出的到点补发已排定，同时至多一个。now、
	// after 与 emit 是限频读的时钟、排定补发的入口与发事件的动作。
	lastEmit time.Time
	queued   bool
	now      func() time.Time
	after    func(d time.Duration, fn func())
	emit     func()
}

// jobEventInterval 是 JobLines 的最小间隔。窗口每收到一条事件就把作业
// 面板重算一次，而面板样式只在出帧时回收：输出密集时每块输出都发事件，
// 事件在窗口线程里积压，积压的重算会把样式表填满（MyGo 上限 4M，之后
// panic）。间隔内的输出到点补发一条，面板最多晚一个间隔。
const jobEventInterval = 100 * time.Millisecond

func (a *App) beginJob(title string, privileged bool) runningJob {
	ctx, cancel := context.WithCancel(context.Background())
	j := &Job{
		StartedAt:  time.Now(),
		Title:      title,
		State:      "running",
		Privileged: privileged,
		Progress:   newJobProgress("generic", "正在准备…"),
	}
	// 作业日志留下面板看到的一切：特权命令、插件动作与各步的结局行都经
	// 作业的输出流，这里是它们唯一的汇合处。日志建不出来不挡作业（回滚
	// 这类救火操作不能因为写不了日志而拒绝执行），面板留一行说明。
	log, logPath, err := a.runner.CreateLog()
	if err != nil {
		j.appendLine("! 作业日志未落盘: " + err.Error())
	} else {
		j.LogPath = logPath
		fmt.Fprintf(log, "# %s job %q\n", j.StartedAt.Format(time.RFC3339), title)
	}
	a.mu.Lock()
	id := fmt.Sprintf("job-%d", len(a.jobs)+1)
	j.ID = id
	a.jobs = append(a.jobs, j)
	a.cancels[id] = cancel
	a.mu.Unlock()
	a.emit(Event{Kind: JobLines})
	return runningJob{app: a, job: j, ctx: ctx, cancel: cancel, log: log, term: &jobTerm{
		now:   time.Now,
		after: func(d time.Duration, fn func()) { time.AfterFunc(d, fn) },
		emit:  func() { a.emit(Event{Kind: JobLines}) },
	}}
}

// notify 记一块输出，报告它是否当场发 JobLines；调用方持 t.mu。间隔
// 内的块不发，排定一个到点补发（flush），密集输出也只在每个间隔发
// 一条。当场发的块不撤销挂起的补发：它到点多发一条事件无害。
func (t *jobTerm) notify() bool {
	now := t.now()
	if wait := jobEventInterval - now.Sub(t.lastEmit); wait > 0 {
		if !t.queued {
			t.queued = true
			t.after(wait, t.flush)
		}
		return false
	}
	t.lastEmit = now
	return true
}

// flush 是压下的输出的到点补发。
func (t *jobTerm) flush() {
	t.mu.Lock()
	t.queued = false
	t.lastEmit = t.now()
	t.mu.Unlock()
	t.emit()
}

// Write 按终端的行模型接输出：清洗器吃掉 \x1b[K 一类擦除序列与
// \r 覆盖语义，未完成行原位更新作业的最后一行（终端上「同一行被
// 反复覆盖」的进度，面板里也是一行），\n 提交该行。行模型跨 Write
// 持续，半行不再被切碎。
func (j runningJob) Write(p []byte) (int, error) {
	if len(p) == 0 {
		return 0, nil
	}
	term := j.term
	var commits []string
	term.mu.Lock()
	rest := p
	for len(rest) > 0 {
		i := bytes.IndexByte(rest, '\n')
		if i < 0 {
			term.cleaner.Write(rest)
			rest = nil
			break
		}
		term.cleaner.Write(rest[:i])
		rest = rest[i+1:]
		commits = append(commits, term.cleaner.Finish())
	}
	live := term.cleaner.Text()
	open := len(rest) == 0 && len(p) > 0 && p[len(p)-1] != '\n'
	notify := term.notify()
	term.mu.Unlock()

	j.app.mu.Lock()
	// 账本：上一笔以未完成行结尾时，Lines 末位属于清洗器，原位更新；
	// 否则每条提交追加一行，live 非空再开一条新的未完成行。
	// 提交为空行也落地（终端上空行也是行），否则进度结束时的覆盖
	// 语义会吃掉用户写的分隔空行。
	pos := 0
	if term.pending && len(j.job.Lines) > 0 {
		pos = len(j.job.Lines) - 1
		j.job.Lines = j.job.Lines[:pos]
		j.job.LinesSeq++
		term.pending = false
	}
	for _, line := range commits {
		j.job.appendLine(line)
		j.logLine(line)
		j.job.Progress.ingestLine(line)
	}
	if open {
		j.job.appendLine(live)
		term.pending = true
		j.job.Progress.ingestLine(live)
	}
	out := j.app.Output
	j.app.mu.Unlock()

	// 命令行前端边跑边看：提交行换行落地，未完成行 \r 原位刷新并
	// 擦除残尾，真实终端的进度条由同样的字节驱动。
	if out != nil {
		for _, line := range commits {
			fmt.Fprintln(out, line)
		}
		if open {
			fmt.Fprintf(out, "\r\x1b[K%s", live)
		}
	}
	if notify {
		term.emit()
	}
	return len(p), nil
}

// logLine 把一行写进作业日志。调用方持 app.mu，日志的行序因此与面板
// 一致；写失败无处可报，与 exec 的命令日志同。
func (j runningJob) logLine(line string) {
	if j.log != nil {
		j.log.WriteString(line + "\n")
	}
}

// note 记录作业里一条命令的结局：退出码保留最后一条失败命令的。
func (j runningJob) note(o deploy.Outcome) {
	j.app.mu.Lock()
	if o.ExitCode != 0 {
		j.job.Code = o.ExitCode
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
	j.LinesSeq++
}

func (j runningJob) run(fn func(context.Context, io.Writer) error) error {
	defer j.cancel()
	defer j.closeSessions()
	err := fn(j.ctx, j)
	j.app.mu.Lock()
	// 作业体已返回，之后再没有输出：在写的尾行到此定型，没有尾换行
	// 的最后一行也要进日志。
	if j.term.pending {
		j.term.pending = false
		j.logLine(j.job.Lines[len(j.job.Lines)-1])
	}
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
		j.logLine("! " + err.Error())
	}
	j.job.Progress.finishJob(j.job.State, err)
	delete(j.app.cancels, j.job.ID)
	if j.log != nil {
		fmt.Fprintf(j.log, "# %s exit %d %s\n", j.job.State, exitCode(j.job.Code, err), time.Now().Format(time.RFC3339))
		j.log.Close()
	}
	j.app.mu.Unlock()
	j.app.emit(Event{Kind: JobDone, Err: err, ID: j.job.ID})
	return err
}

func (a *App) start(title string, privileged bool, fn func(context.Context, io.Writer) error) string {
	j := a.beginJob(title, privileged)
	go j.run(fn)
	return j.job.ID
}

// setTree 记录一次构建树快照并通知界面；快照是不可变对象，界面可
// 直接跨 goroutine 读取。事件带上快照与作业 ID，命令行无需再回查。
func (j runningJob) setTree(snap *buildtree.Snapshot) {
	if snap == nil {
		return
	}
	j.app.mu.Lock()
	j.job.Tree = snap
	j.job.Progress.applyTree(snap)
	id := j.job.ID
	j.app.mu.Unlock()
	j.app.emit(Event{Kind: JobTree, Err: nil, ID: id, Tree: snap})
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
		snapshot.Progress = j.Progress.Clone()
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
