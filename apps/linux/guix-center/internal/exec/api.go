// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package exec runs the commands of the interface as jobs: a process in a
// directory, its output streamed line by line to the interface, a cancel
// that interrupts it and the whole log kept on disk. Jobs never carry a
// password and never run with privileges; privileged commands go through
// internal/priv, which uses this runner with the helper.
package exec

import (
	"context"
	"io"
	"os"
	"time"
)

// Line is one line of a job's output.
type Line struct {
	Stream string // "out" or "err"
	Text   string
	Time   time.Time
}

// Result is how a job ended.
type Result struct {
	ExitCode int
	Err      error // ErrCancelled, the context's error, or a start failure; nil on a normal end
	LogPath  string
	Tail     []string // the last 50 lines, for an error message
}

// Job is one command to run.
type Job struct {
	Title string    // for the interface: "检查", "重建系统"
	Dir   string    // working directory, "" for the process's
	Argv  []string  // program and arguments, no shell
	Env   []string  // KEY=VALUE added on top of a minimal environment
	Stdin io.Reader // nil for an empty input
}

// Handle is a running job.
type Handle struct {
	ID     string
	Title  string
	Lines  <-chan Line // closed after Done is sent
	Done   <-chan Result
	Cancel func() // interrupts: SIGINT to the process group, SIGTERM after 10 s
}

// Runner starts jobs and keeps their logs under LogDir.
type Runner struct {
	LogDir string // "" for ~/.cache/guix-center/jobs
}

// Start runs job. The returned lines are dropped beyond a bounded
// queue when nobody reads them, so a fast command never grows memory;
// the log file keeps everything. Jobs run with LC_ALL=C.
func (r *Runner) Start(ctx context.Context, job Job) (*Handle, error) {
	h, _, err := r.start(ctx, job, nil)
	return h, err
}

// Stream waits for the job and delivers every output line in log order.
// The consumer runs synchronously. A slow consumer applies backpressure.
// Setup failures return an error. Process failures are reported in Result.
func (r *Runner) Stream(ctx context.Context, job Job, consume func(Line)) (Result, error) {
	h, _, err := r.start(ctx, job, func(line Line, _ bool) { consume(line) })
	if err != nil {
		return Result{}, err
	}
	return <-h.Done, nil
}

// Run is Start waited to the end, returning the output and the result.
func (r *Runner) Run(ctx context.Context, job Job) ([]byte, Result, error) {
	return r.run(ctx, job)
}

// RunTap is Run that also hands every output line to consume as it
// happens: a caller shows the command's progress while it waits for the
// output. A nil consume is Run.
func (r *Runner) RunTap(ctx context.Context, job Job, consume func(Line)) ([]byte, Result, error) {
	return r.runTap(ctx, job, consume)
}

// CreateLog makes a new log file under LogDir and returns it open with
// its path: a log of the caller's own, made where the jobs' logs are
// and by the same rule. The application keeps one per job for what it
// shows of the job. The caller writes and closes the file.
func (r *Runner) CreateLog() (*os.File, string, error) {
	return r.createLog()
}
