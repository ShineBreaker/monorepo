// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"io"
	"slices"
	"testing"
)

func TestOverlappingJobOutputAndCancel(t *testing.T) {
	a := New()
	started := make(chan struct{})
	release := make(chan struct{})
	finished := make(chan struct{}, 2)
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			finished <- struct{}{}
		}
	}
	first := a.start("same", false, func(ctx context.Context, w io.Writer) error {
		close(started)
		<-release
		io.WriteString(w, "first\n")
		return nil
	})
	<-started
	second := a.start("same", false, func(ctx context.Context, w io.Writer) error {
		io.WriteString(w, "second\n")
		<-ctx.Done()
		return ctx.Err()
	})
	startedAt := a.Jobs()[0].StartedAt
	if startedAt.IsZero() {
		t.Fatal("job missing start time")
	}
	a.Cancel(second)
	<-finished
	close(release)
	<-finished
	jobs := a.Jobs()
	if jobs[0].ID != second || jobs[0].StartedAt != startedAt || jobs[0].State != "cancelled" || jobs[0].Lines[0] != "second" {
		t.Fatalf("second = %+v", jobs[0])
	}
	if jobs[1].ID != first || jobs[1].State != "done" || !slices.Equal(jobs[1].Lines, []string{"first"}) {
		t.Fatalf("first = %+v", jobs[1])
	}
	jobs[1].State = "changed"
	jobs[1].Lines[0] = "changed"
	if first := a.Jobs()[1]; first.State != "done" || first.Lines[0] != "first" {
		t.Fatalf("mutable snapshot: %+v", first)
	}
}
