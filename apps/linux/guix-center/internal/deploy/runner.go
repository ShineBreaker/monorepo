// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"context"
	"errors"
	"fmt"
	"io"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// Adapter is the Runner the pipeline gets from the application: it runs
// unprivileged commands through exec.Runner as jobs, and privileged ones
// through priv.Client, which reaches root only through the helper and
// its whitelist. Both stream their output into the writer set with
// Output, which the application points at the job panel. The zero value
// is usable only once Output is set; NewRunner fills in the two
// collaborators.
type Adapter struct {
	exec *exec.Runner
	priv *priv.Client

	// Env 是每条命令都要带上的环境变量（特权命令经白名单过滤）。
	// GUIX_CONFIG_ROOT 让配置求值找到仓库根，见 docs/RUNTIME-PATHS.md。
	Env []string

	// UnprivilegedEnv 只进非特权命令：代理设置一类的变量对特权的
	// 请求不在白名单内，带上去会让整个请求被拒绝。
	UnprivilegedEnv []string

	// Retries 是网络故障时的重试次数：0 不重试，N 是最初一次失败后再
	// 尝试 N 次。只有输出带网络故障印记的失败才消耗重试预算
	// （guixstate.IsNetworkFailure），编译错误这类确定性失败一次即终。
	Retries int

	// Backoff 是第 n 次重试前的等待， nil 时按指数退避。测试注入它
	// 避免 wall-clock 等待。
	Backoff func(attempt int) time.Duration

	// Tree receives every changed build-tree snapshot of a tree-aware
	// build. Nil discards them; callers that do not render a tree leave
	// it unset and the build still runs through the runner.
	Tree func(*buildtree.Snapshot)

	// OnStepStart, when set, is called right before each pipeline step runs.
	OnStepStart func(Step)

	mu      sync.Mutex
	out     io.Writer
	session *priv.Session
	sessErr error
	sessMu  sync.Mutex
}

// NewRunner is the adapter over the job runner and the privilege
// client. Either may be nil; commands that need the missing one fail
// with an error instead of running.
func NewRunner(runner *exec.Runner, client *priv.Client) *Adapter {
	return &Adapter{exec: runner, priv: client}
}

// StepStart implements StepObserver.
func (a *Adapter) StepStart(step Step) {
	if a != nil && a.OnStepStart != nil {
		a.OnStepStart(step)
	}
}

// Output sets where the commands' output lines go and returns the
// adapter, for chaining. A nil writer discards them.
func (a *Adapter) Output(w io.Writer) *Adapter {
	a.mu.Lock()
	a.out = w
	a.mu.Unlock()
	return a
}

// stream is where a command writes, one locked write at a time so that
// two jobs never interleave a line. A nil Adapter discards.
func (a *Adapter) stream() io.Writer {
	if a == nil {
		return io.Discard
	}
	return lockedWriter{a}
}

type lockedWriter struct{ a *Adapter }

func (w lockedWriter) Write(p []byte) (int, error) {
	w.a.mu.Lock()
	defer w.a.mu.Unlock()
	if w.a.out == nil {
		return len(p), nil
	}
	return w.a.out.Write(p)
}

// write publishes one line of output. A line of the error stream is
// marked with "! " and otherwise kept as it came.
func (a *Adapter) write(line exec.Line) {
	if a == nil {
		return
	}
	text := line.Text + "\n"
	if line.Stream == "err" {
		text = "! " + text
	}
	_, _ = io.WriteString(a.stream(), text)
}

// Run runs argv as a job in dir, streaming its output to Output, and
// returns the exit code. A job the context stopped reports
// errs.ErrCancelled through exec.Result's error.
func (a *Adapter) Run(ctx context.Context, title, dir string, argv []string) (Outcome, error) {
	out, err := a.runRetrying(ctx, nil, title, dir, argv)
	return out, err
}

// Capture is Run that also returns what the command wrote to its
// standard output, of the attempt that ended the retries.
func (a *Adapter) Capture(ctx context.Context, title, dir string, argv []string) ([]byte, Outcome, error) {
	var stdout []byte
	out, err := a.runRetrying(ctx, &stdout, title, dir, argv)
	return stdout, out, err
}

// runRetrying 跑一条命令并按网络印记重试。stdout 非空时收下每次尝试
// 的标准输出，留下的是最后一次。
func (a *Adapter) runRetrying(ctx context.Context, stdout *[]byte, title, dir string, argv []string) (Outcome, error) {
	start := time.Now()
	if a == nil || a.exec == nil {
		err := errors.New("没有作业运行器")
		return Outcome{Err: err}, err
	}
	if len(argv) == 0 {
		err := errors.New("空命令")
		return Outcome{Err: err}, err
	}
	run := func(ctx context.Context) (Outcome, string, error) {
		env := append(slices.Clone(a.Env), a.UnprivilegedEnv...)
		job := exec.Job{Title: title, Dir: dir, Argv: argv, Env: env}
		var result exec.Result
		var err error
		if stdout != nil {
			*stdout, result, err = a.exec.RunTap(ctx, job, a.write)
		} else {
			result, err = a.exec.Stream(ctx, job, a.write)
		}
		outcome := Outcome{ExitCode: result.ExitCode, Err: result.Err}
		if err != nil {
			outcome.Err = err
		}
		return outcome, strings.Join(result.Tail, "\n"), outcome.Err
	}
	out, err := a.retryRun(ctx, title, run, nil)
	out.Seconds = time.Since(start)
	return out, err
}

// retryRun 执行一轮命令并按输出尾部判定网络故障重试：退避随次数指数
// 增长，上下文取消立即终止不再重试。面板流里写明每次重试，用户看得见
// 等待花在了哪里。run 返回本次的 Outcome、输出尾部与错误；onRetry 在
// 决定重试后、退避等待前调用，构建树借它立刻把快照刷到新一轮状态。
func (a *Adapter) retryRun(ctx context.Context, title string, run func(context.Context) (Outcome, string, error), onRetry func()) (Outcome, error) {
	retries := a.Retries
	if retries < 0 {
		retries = 0
	}
	for attempt := 0; ; attempt++ {
		if attempt > 0 {
			if onRetry != nil {
				onRetry()
			}
			_, _ = fmt.Fprintf(a.stream(), "—— 网络故障，第 %d/%d 次重试 %s\n", attempt, retries, title)
			if err := a.sleep(ctx, attempt); err != nil {
				return Outcome{Err: err}, err
			}
		}
		outcome, tail, err := run(ctx)
		if err == nil && outcome.ExitCode == 0 {
			return outcome, nil
		}
		if errors.Is(err, errs.ErrCancelled) || errors.Is(ctx.Err(), context.Canceled) {
			return outcome, err
		}
		if attempt >= retries || !guixstate.IsNetworkFailure(tail) {
			return outcome, err
		}
	}
}

// sleep 等待第 attempt 次重试的退避；上下文取消提前返回错误。
func (a *Adapter) sleep(ctx context.Context, attempt int) error {
	wait := defaultBackoff(attempt)
	if a.Backoff != nil {
		wait = a.Backoff(attempt)
	}
	if wait <= 0 {
		return nil
	}
	timer := time.NewTimer(wait)
	defer timer.Stop()
	select {
	case <-ctx.Done():
		return errs.ErrCancelled
	case <-timer.C:
		return nil
	}
}

// defaultBackoff 指数退避：2、4、8、16 秒，封顶 30 秒。重试等的是对端
// 限流或链路抖动缓过来，比秒级更短的间隔没有意义。
func defaultBackoff(attempt int) time.Duration {
	wait := time.Second << uint(attempt) // 第 1 次重试 2 秒
	if wait > 30*time.Second {
		wait = 30 * time.Second
	}
	return wait
}

// tailBuffer 只留末尾 limit 字节的输出：网络故障印记出现在失败的尾声，
// 大型构建日志不需要全留。
type tailBuffer struct {
	buf   []byte
	limit int
}

func (t *tailBuffer) Write(p []byte) (int, error) {
	t.buf = append(t.buf, p...)
	if len(t.buf) > t.limit {
		t.buf = append([]byte(nil), t.buf[len(t.buf)-t.limit:]...)
	}
	return len(p), nil
}

func (t *tailBuffer) String() string { return string(t.buf) }

// RunPrivileged runs argv through the helper as root and streams its
// output to Output. The request is validated before any password is
// asked for, so a command outside the whitelist fails at once.
func (a *Adapter) RunPrivileged(ctx context.Context, title, dir string, argv []string) (Outcome, error) {
	start := time.Now()
	req := priv.Request{Argv: argv, Dir: dir, Env: a.Env}
	// The whitelist comes first: a refused command must fail before any
	// password is asked for, and before the client is even needed.
	if err := req.Validate(); err != nil {
		out := Outcome{Err: err, Seconds: time.Since(start)}
		return out, err
	}
	if a == nil || a.priv == nil {
		err := errors.New("没有特权客户端")
		out := Outcome{Err: err, Seconds: time.Since(start)}
		return out, err
	}
	run := func(ctx context.Context) (Outcome, string, error) {
		tail := &tailBuffer{limit: 64 << 10}
		result, err := a.runPrivilegedOnce(ctx, req, io.MultiWriter(a.stream(), tail))
		if err == nil {
			err = result.Err
		}
		outcome := Outcome{ExitCode: result.ExitCode, Err: err}
		return outcome, tail.String(), err
	}
	out, err := a.retryRun(ctx, title, run, nil)
	out.Seconds = time.Since(start)
	return out, err
}

// runPrivilegedOnce 经会话跑一条特权命令：会话在时复用，没有会话
// 且能开就开，开不起来退回一次性提权——单次动作（回滚、修剪）不应
// 因为会话机制故障而少一条路。
func (a *Adapter) runPrivilegedOnce(ctx context.Context, req priv.Request, out io.Writer) (priv.Result, error) {
	if s, err := a.sessionOrNil(ctx); err == nil && s != nil {
		res, err := s.Run(ctx, req, out)
		if err == nil || errors.Is(err, errs.ErrCancelled) || priv.RequestRejected(err) {
			return res, err
		}
		// 会话死了（进程崩溃、管道断开）：放弃它，一次性提权兜住
		// 这一趟，下一条命令重新开会话。助手拒绝请求不算会话死亡：
		// 会话还健康，一次性重试只会多提权一次并丢掉真正的原因。
		a.dropSession()
	}
	return a.priv.Run(ctx, req, out)
}

// EnsureSession 现在就提权拉起常驻助手：调用点是作业的开头，
// 用户在屏幕前，密码就在此时问——而不是半小时的构建之后。
// 已经活着的会话复用，不提权第二次。
func (a *Adapter) EnsureSession(ctx context.Context) error {
	_, err := a.sessionOrNil(ctx)
	return err
}

// sessionOrNil 惰性开会话：nil 客户端或开不起来的错误缓存住，
// 一个作业的提权对话框只弹一次，失败也不连环弹。
func (a *Adapter) sessionOrNil(ctx context.Context) (*priv.Session, error) {
	a.sessMu.Lock()
	defer a.sessMu.Unlock()
	if a.session != nil {
		return a.session, nil
	}
	if a.sessErr != nil {
		return nil, a.sessErr
	}
	if a == nil || a.priv == nil {
		err := errors.New("没有特权客户端")
		a.sessErr = err
		return nil, err
	}
	s, err := a.priv.OpenSession(ctx)
	if err != nil {
		a.sessErr = err
		return nil, err
	}
	a.session = s
	return s, nil
}

// dropSession 放弃死掉的会话并清掉缓存错误，下一条命令重新开。
func (a *Adapter) dropSession() {
	a.sessMu.Lock()
	defer a.sessMu.Unlock()
	if a.session != nil {
		a.session.Close()
		a.session = nil
	}
	a.sessErr = nil
}

// CloseSession 结束会话：作业收尾调用，root 助手随之退出。
// 多次调用安全。
func (a *Adapter) CloseSession() {
	a.sessMu.Lock()
	defer a.sessMu.Unlock()
	if a.session != nil {
		a.session.Close()
		a.session = nil
	}
	a.sessErr = nil
}
