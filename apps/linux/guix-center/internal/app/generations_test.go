// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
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

func TestCompareGenerationsByLayer(t *testing.T) {
	dir := t.TempDir()
	history := func(layer guixstate.Layer) []guixstate.Generation {
		var gens []guixstate.Generation
		for _, n := range []int{4, 3} {
			file := filepath.Join(dir, fmt.Sprintf("%s-%d", layer, n))
			writeFile(t, file, filepath.Base(file))
			gens = append(gens, guixstate.Generation{Layer: layer, Number: n, ConfigFile: file, Current: n == 3})
		}
		return gens
	}
	a := New()
	a.snapshot = &guixstate.Snapshot{System: history(guixstate.System), Home: history(guixstate.Home)}
	for _, layer := range []guixstate.Layer{guixstate.Home, guixstate.System} {
		pair, err := a.CompareGenerations(layer, 3, 4)
		if err != nil || pair.Old.Text != string(layer)+"-3" || pair.New.Text != string(layer)+"-4" {
			t.Fatalf("%s: %+v, %v", layer, pair, err)
		}
		if current, ok := a.snapshot.CurrentGeneration(layer); !ok || current.Number != 3 {
			t.Fatalf("current %s = %+v", layer, current)
		}
	}
	if _, err := a.CompareGenerations("unknown", 3, 4); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("unknown layer: %v", err)
	}
}

func TestHomeGenerationFailureReachesJob(t *testing.T) {
	fakeGuix(t, "")
	a := New()
	defer a.WaitIdle()
	finished := make(chan Event, 1)
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			finished <- e
		}
	}
	job, err := a.PrepareRollBack(guixstate.Home, 3)
	if err != nil {
		t.Fatal(err)
	}
	job.Start()
	event := <-finished
	if event.Err == nil || !strings.Contains(event.Err.Error(), "退出码 1") || a.Jobs()[0].State != "failed" {
		t.Fatalf("event %v, job %+v", event.Err, a.Jobs()[0])
	}
}

func TestHomeServiceUsesUserShepherd(t *testing.T) {
	dir := t.TempDir()
	t.Setenv("XDG_CACHE_HOME", dir)
	if err := os.WriteFile(filepath.Join(dir, "herd"), []byte(shellHeader(t)+"printf '%s\\n' \"$@\"\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", dir)
	a := New()
	if _, err := a.ServiceAction("other", "status", "demo"); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("service layer: %v", err)
	}
	if _, err := a.DeleteGenerations("other", 24*time.Hour); !errors.Is(err, errs.ErrValidation) {
		t.Fatalf("generation layer: %v", err)
	}
	done := make(chan Event, 1)
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
	}
	if _, err := a.ServiceAction(guixstate.Home, "status", "demo"); err != nil {
		t.Fatal(err)
	}
	if e := <-done; e.Err != nil {
		t.Fatal(e.Err)
	}
	j := a.Jobs()[0]
	if j.Privileged || strings.Join(j.Lines, ",") != "status,demo" {
		t.Fatalf("job %+v", j)
	}
}
