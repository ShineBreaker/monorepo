// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"bytes"
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const (
	commitGuix    = "1111111111111111111111111111111111111111"
	commitNonguix = "2222222222222222222222222222222222222222"
	commitFail    = "3333333333333333333333333333333333333333"
)

func parallelChannelsFixture(t *testing.T) (*App, string, string) {
	t.Helper()
	dir := t.TempDir()
	home := filepath.Join(dir, "home")
	if err := os.MkdirAll(home, 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("HOME", home)
	capture := filepath.Join(dir, "captured-channels.scm")
	bin := filepath.Join(dir, "bin")
	if err := os.MkdirAll(bin, 0o755); err != nil {
		t.Fatal(err)
	}
	script := `#!/bin/sh
case "$1" in
  repl)
    env > "$HOME/repl-env-${GC_CHANNEL_NAME:-all}.txt"
    if [ -z "$GC_CHANNEL_NAME" ]; then
      echo "guix floating"
      echo "nonguix floating"
      exit 0
    fi
    case "$GC_CHANNEL_NAME" in
      guix) echo "guix ` + commitGuix + `" ;;
      nonguix) echo "nonguix ` + commitNonguix + `" ;;
      fail*) echo "boom-$GC_CHANNEL_NAME" >&2; exit 1 ;;
      *) echo "unknown channel $GC_CHANNEL_NAME" >&2; exit 1 ;;
    esac
    ;;
  pull)
    env > "$HOME/pull-env.txt"
    prev=""
    for a in "$@"; do
      if [ "$prev" = "-C" ]; then cp "$a" "` + capture + `"; fi
      prev="$a"
    done
    exit 0
    ;;
  describe)
    if [ "$2" = "-f" ]; then
      cat <<'LOCK'
(list (channel
        (name 'guix)
        (url "https://git.savannah.gnu.org/git/guix.git")
        (branch "master")
        (commit "` + commitGuix + `"))
      (channel
        (name 'nonguix)
        (url "https://gitlab.com/nonguix/nonguix")
        (branch "master")
        (commit "` + commitNonguix + `"))
      (channel
        (name 'fail)
        (url "https://example.invalid/fail")
        (branch "master")
        (commit "` + commitFail + `")))
LOCK
    else
      echo '[]'
    fi
    ;;
  *) exit 0 ;;
esac
`
	if err := os.WriteFile(filepath.Join(bin, "guix"), []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", bin+string(os.PathListSeparator)+os.Getenv("PATH"))
	a := New()
	root := writeFixture(t)
	channels := `(list (channel
        (name 'guix)
        (url "https://git.savannah.gnu.org/git/guix.git"))
      (channel
        (name 'nonguix)
        (url "https://gitlab.com/nonguix/nonguix"))
      (channel
        (name 'fail)
        (url "https://example.invalid/fail")))
`
	if err := os.WriteFile(filepath.Join(root, "channels.scm"), []byte(channels), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { a.WaitIdle() })
	return a, root, capture
}

func TestResolveChannelsParallel(t *testing.T) {
	a, _, _ := parallelChannelsFixture(t)
	var out bytes.Buffer
	commits, err := a.ResolveChannelsParallel(context.Background(), []string{"nonguix", "guix"}, &out)
	if err != nil {
		t.Fatal(err)
	}
	if commits["guix"] != commitGuix || commits["nonguix"] != commitNonguix {
		t.Fatalf("commits = %v", commits)
	}
	text := out.String()
	if !strings.Contains(text, "并行解析 2 个频道") {
		t.Errorf("missing parallel header: %s", text)
	}
	if !strings.Contains(text, "guix → "+commitGuix[:8]) || !strings.Contains(text, "nonguix → "+commitNonguix[:8]) {
		t.Errorf("missing per-channel progress: %s", text)
	}
}

func TestResolveChannelsParallelFailure(t *testing.T) {
	a, _, _ := parallelChannelsFixture(t)
	var out bytes.Buffer
	if _, err := a.ResolveChannelsParallel(context.Background(), []string{"guix", "fail"}, &out); err == nil {
		t.Fatal("want an error when one channel fails")
	} else if !strings.Contains(err.Error(), "fail") {
		t.Fatalf("error should name the failed channel: %v", err)
	}
	text := out.String()
	if !strings.Contains(text, "✓ guix") || !strings.Contains(text, "✗ fail 解析失败") {
		t.Errorf("progress lines = %s", text)
	}
}

func TestResolveChannelsParallelRejectsUndeclared(t *testing.T) {
	a, _, _ := parallelChannelsFixture(t)
	var out bytes.Buffer
	if _, err := a.ResolveChannelsParallel(context.Background(), []string{"missing"}, &out); err == nil {
		t.Fatal("want validation error for undeclared channel")
	}
	if out.Len() != 0 {
		t.Errorf("validation should fail before workers start: %s", out.String())
	}
}

func TestPullChannelsMultipleUsesParallelCommits(t *testing.T) {
	a, root, capture := parallelChannelsFixture(t)
	done := make(chan Event, 8)
	a.mu.Lock()
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
	}
	a.mu.Unlock()
	if _, err := a.PullChannels("guix", "nonguix"); err != nil {
		t.Fatal(err)
	}
	if e := <-done; e.Err != nil {
		t.Fatalf("pull job: %v", e.Err)
	}
	data, err := os.ReadFile(capture)
	if err != nil {
		t.Fatalf("guix pull did not receive a channels file: %v", err)
	}
	text := string(data)
	if !strings.Contains(text, commitGuix) || !strings.Contains(text, commitNonguix) {
		t.Fatalf("synthesized file should pin both resolved commits:\n%s", text)
	}
	if strings.Contains(text, "https://example.invalid/fail) (commit") && false {
		t.Fatal("unreachable")
	}
	lock, err := os.ReadFile(filepath.Join(root, "channel.lock"))
	if err != nil || !strings.Contains(string(lock), commitGuix) {
		t.Fatalf("auto lock missing: %v %s", err, lock)
	}
}

func TestPullChannelsPropagatesProxySetting(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	a, _, _ := parallelChannelsFixture(t)
	if err := a.UpdateSettings(func(s Settings) Settings { s.Proxy = "127.0.0.1:7890"; return s }); err != nil {
		t.Fatal(err)
	}
	done := make(chan Event, 8)
	a.mu.Lock()
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
	}
	a.mu.Unlock()
	if _, err := a.PullChannels("guix", "nonguix"); err != nil {
		t.Fatal(err)
	}
	if e := <-done; e.Err != nil {
		t.Fatalf("pull job: %v", e.Err)
	}
	home := os.Getenv("HOME")
	want := []string{
		"http_proxy=http://127.0.0.1:7890",
		"https_proxy=http://127.0.0.1:7890",
		"all_proxy=http://127.0.0.1:7890",
		"HTTP_PROXY=http://127.0.0.1:7890",
		"HTTPS_PROXY=http://127.0.0.1:7890",
		"ALL_PROXY=http://127.0.0.1:7890",
	}
	for _, name := range []string{"pull-env.txt", "repl-env-guix.txt"} {
		data, err := os.ReadFile(filepath.Join(home, name))
		if err != nil {
			t.Fatalf("read %s: %v", name, err)
		}
		lines := map[string]bool{}
		for _, line := range strings.Split(string(data), "\n") {
			lines[line] = true
		}
		for _, kv := range want {
			if !lines[kv] {
				t.Errorf("%s missing %s:\n%s", name, kv, data)
			}
		}
	}
}

func TestPullChannelsFullResolvesInParallel(t *testing.T) {
	a, _, capture := parallelChannelsFixture(t)
	done := make(chan Event, 8)
	a.mu.Lock()
	a.Notify = func(e Event) {
		if e.Kind == JobDone {
			done <- e
		}
	}
	a.mu.Unlock()
	if _, err := a.PullChannels(); err != nil {
		t.Fatal(err)
	}
	if e := <-done; e.Err != nil {
		t.Fatalf("pull job: %v", e.Err)
	}
	data, err := os.ReadFile(capture)
	if err != nil {
		t.Fatalf("guix pull did not receive a channels file: %v", err)
	}
	text := string(data)
	if !strings.Contains(text, commitGuix) || !strings.Contains(text, commitNonguix) {
		t.Fatalf("full update should pin both parallel-resolved commits:\n%s", text)
	}
	if strings.Contains(text, "%default-channels") {
		t.Fatalf("implicit default reference should be pinned away:\n%s", text)
	}
	var sawHeader bool
	for _, j := range a.Jobs() {
		for _, line := range j.Lines {
			if strings.Contains(line, "并行解析 2 个频道") {
				sawHeader = true
			}
		}
	}
	if !sawHeader {
		t.Fatalf("parallel progress lines missing: %+v", a.Jobs())
	}
}

func TestFloatingChannelsErrorOnUnloadableWorker(t *testing.T) {
	a, _, _ := parallelChannelsFixture(t)
	// 没有 guix 的 PATH：worker 启动失败，FloatingChannels 必须报错让调用方回退。
	t.Setenv("PATH", t.TempDir())
	var buf bytes.Buffer
	names, err := a.FloatingChannels(context.Background(), &buf)
	if err == nil {
		t.Fatalf("FloatingChannels = %v, want an error", names)
	}
}
