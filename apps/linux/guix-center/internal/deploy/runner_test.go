// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"bytes"
	"context"
	"fmt"
	"strings"
	"sync"
	"testing"

	"github.com/shinebreaker/guix-center/internal/exec"
)

func TestAdapterWithoutCollaborators(t *testing.T) {
	ctx := context.Background()
	adapter := NewRunner(nil, nil)
	if _, err := adapter.Run(ctx, "检查", "/tmp", []string{"/bin/true"}); err == nil {
		t.Fatal("Run without a job runner: want an error")
	}
	if _, err := adapter.Run(ctx, "检查", "/tmp", nil); err == nil {
		t.Fatal("Run without a command: want an error")
	}
	guix := whitelistedGuix(t)
	if _, err := adapter.RunPrivileged(ctx, "重建系统", "/tmp", []string{guix, "system", "roll-back"}); err == nil {
		t.Fatal("RunPrivileged without a privilege client: want an error")
	} else if strings.Contains(err.Error(), "白名单") {
		t.Fatalf("error = %v, want it to report the missing client, not the whitelist", err)
	}
}

// TestAdapterPrivilegedValidatesFirst checks that a command outside the
// whitelist is refused before any client is asked to run it, so that no
// password is ever asked for a command the helper would refuse.
func TestAdapterPrivilegedValidatesFirst(t *testing.T) {
	adapter := NewRunner(nil, nil)
	guix := whitelistedGuix(t)
	cases := []struct {
		name string
		argv []string
	}{
		{"relative program", []string{"guix", "system", "roll-back"}},
		{"unknown subcommand", []string{guix, "shell", "python"}},
		{"expression refused", []string{guix, "system", "reconfigure", "-e", "(+)", "/tmp/config.scm"}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			out, err := adapter.RunPrivileged(context.Background(), "重建系统", "/tmp", tc.argv)
			if err == nil {
				t.Fatal("want the whitelist to refuse the command")
			}
			if out.Err == nil || !strings.Contains(out.Err.Error(), "白名单") && !strings.Contains(out.Err.Error(), "绝对路径") &&
				!strings.Contains(out.Err.Error(), "不允许") && !strings.Contains(out.Err.Error(), "缺少") {
				t.Fatalf("outcome error = %v, want the validation's reason", out.Err)
			}
			if out.ExitCode != 0 {
				t.Fatalf("exit code = %d, want 0 for a command that never ran", out.ExitCode)
			}
		})
	}
}

func TestAdapterWritesLines(t *testing.T) {
	var buf bytes.Buffer
	adapter := NewRunner(nil, nil).Output(&buf)
	adapter.write(exec.Line{Stream: "out", Text: "(define %system"})
	adapter.write(exec.Line{Stream: "err", Text: "warning: 下载慢"})
	want := "(define %system\n! warning: 下载慢\n"
	if buf.String() != want {
		t.Fatalf("output = %q, want %q", buf.String(), want)
	}
	adapter.Output(nil)
	adapter.write(exec.Line{Stream: "out", Text: "丢掉"})
	if buf.String() != want {
		t.Fatalf("output = %q after Output(nil), want it unchanged", buf.String())
	}
	// A nil adapter writes nothing and does not panic.
	var nilAdapter *Adapter
	nilAdapter.write(exec.Line{Stream: "out", Text: "丢掉"})
	if _, err := nilAdapter.Run(context.Background(), "检查", "/tmp", []string{"/bin/true"}); err == nil {
		t.Fatal("Run on a nil adapter: want an error")
	}
}

// TestAdapterConcurrentLines writes from several goroutines, as the job
// panel does when two jobs run, and checks that no line is cut in two.
func TestAdapterConcurrentLines(t *testing.T) {
	var buf bytes.Buffer
	adapter := NewRunner(nil, nil).Output(&buf)
	const workers, perWorker = 8, 50
	var wg sync.WaitGroup
	for w := 0; w < workers; w++ {
		wg.Add(1)
		go func(w int) {
			defer wg.Done()
			for i := 0; i < perWorker; i++ {
				adapter.write(exec.Line{Stream: "out", Text: fmt.Sprintf("w%d-%d", w, i)})
			}
		}(w)
	}
	wg.Wait()
	lines := strings.Split(strings.TrimSuffix(buf.String(), "\n"), "\n")
	if len(lines) != workers*perWorker {
		t.Fatalf("%d lines, want %d", len(lines), workers*perWorker)
	}
	seen := make(map[string]bool, len(lines))
	for _, line := range lines {
		if !strings.HasPrefix(line, "w") || strings.Count(line, "-") != 1 {
			t.Fatalf("line %q was cut or mixed with another", line)
		}
		if seen[line] {
			t.Fatalf("line %q written twice", line)
		}
		seen[line] = true
	}
}

// TestAdapterNewRunnerShape states the constructor's contract: it
// returns a Runner over the two collaborators.
func TestAdapterNewRunnerShape(t *testing.T) {
	var adapter Runner = NewRunner(nil, nil)
	if adapter == nil {
		t.Fatal("NewRunner returned nil")
	}
	if _, err := adapter.Run(context.Background(), "预演", "/tmp", []string{"/bin/true"}); err == nil {
		t.Fatal("want an error without a job runner")
	}
}
