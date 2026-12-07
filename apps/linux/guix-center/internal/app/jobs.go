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
	for line := range strings.SplitSeq(string(p), "\n") {
		if line != "" {
			j.job.appendLine(line)
		}
	}
	j.app.mu.Unlock()
	j.app.emit(Event{Kind: JobLines})
	return len(p), nil
}

func (j *Job) appendLine(line string) {
	j.Lines = append(j.Lines, line)
	if len(j.Lines) > 400 {
		j.Lines = j.Lines[len(j.Lines)-400:]
	}
}

func (j runningJob) run(fn func(context.Context, io.Writer) error) error {
	defer j.cancel()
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
