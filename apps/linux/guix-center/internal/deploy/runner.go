// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"context"
	"errors"
	"io"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/exec"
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
	// GUIX_CONFIG_ROOT 让配置求值找到仓库根，见
	// docs/design/RUNTIME-PATHS.md。
	Env []string

	mu  sync.Mutex
	out io.Writer
}

// NewRunner is the adapter over the job runner and the privilege
// client. Either may be nil; commands that need the missing one fail
// with an error instead of running.
func NewRunner(runner *exec.Runner, client *priv.Client) *Adapter {
	return &Adapter{exec: runner, priv: client}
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
	start := time.Now()
	if a == nil || a.exec == nil {
		return Outcome{Err: errors.New("没有作业运行器")}, errors.New("没有作业运行器")
	}
	if len(argv) == 0 {
		err := errors.New("空命令")
		return Outcome{Err: err}, err
	}
	handle, err := a.exec.Start(ctx, exec.Job{Title: title, Dir: dir, Argv: argv, Env: a.Env})
	if err != nil {
		out := Outcome{Err: err, Seconds: time.Since(start)}
		return out, err
	}
	for line := range handle.Lines {
		a.write(line)
	}
	result := <-handle.Done
	out := Outcome{
		ExitCode: result.ExitCode,
		Err:      result.Err,
		LogPath:  result.LogPath,
		Seconds:  time.Since(start),
	}
	return out, result.Err
}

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
	result, err := a.priv.Run(ctx, req, a.stream())
	if err == nil {
		err = result.Err
	}
	out := Outcome{ExitCode: result.ExitCode, Err: err, Seconds: time.Since(start)}
	return out, err
}
