// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package exec

import (
	"bufio"
	"context"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// deadline bounds every wait in the tests; nothing sleeps on purpose.
const deadline = 20 * time.Second

func runner(t *testing.T) *Runner {
	t.Helper()
	return &Runner{LogDir: t.TempDir()}
}

func sh(script string) Job {
	return Job{Title: "test", Argv: []string{"sh", "-c", script}}
}

func waitDone(t *testing.T, h *Handle) Result {
	t.Helper()
	select {
	case res := <-h.Done:
		return res
	case <-time.After(deadline):
		t.Fatal("作业没有结束")
		return Result{}
	}
}

func collect(h *Handle) ([]Line, Result) {
	var lines []Line
	for l := range h.Lines {
		lines = append(lines, l)
	}
	return lines, <-h.Done
}

// eventually polls a condition of the system outside the test process.
func eventually(t *testing.T, what string, cond func() bool) {
	t.Helper()
	for start := time.Now(); !cond(); {
		if time.Since(start) > deadline {
			t.Fatalf("等待超时: %s", what)
		}
		time.Sleep(10 * time.Millisecond)
	}
}

func texts(lines []Line) []string {
	var out []string
	for _, l := range lines {
		out = append(out, l.Stream+":"+l.Text)
	}
	return out
}

func sorted(s []string) []string {
	out := append([]string(nil), s...)
	sort.Strings(out)
	return out
}

func TestStartStreamsLines(t *testing.T) {
	cases := []struct {
		name   string
		script string
		lines  []string
		code   int
		stdout string
	}{
		{"both streams and a non-zero exit", "echo out; echo err >&2; exit 3",
			[]string{"out:out", "err:err"}, 3, "out\n"},
		{"order within a stream", "echo 1; echo 2; echo 3", []string{"out:1", "out:2", "out:3"}, 0, "1\n2\n3\n"},
		{"interleaved streams", "for i in 1 2 3; do echo o$i; echo e$i >&2; done",
			[]string{"out:o1", "out:o2", "out:o3", "err:e1", "err:e2", "err:e3"}, 0, "o1\no2\no3\n"},
		{"last line without newline", "printf 'a\\nb'", []string{"out:a", "out:b"}, 0, "a\nb"},
		{"crlf", "printf 'x\\r\\ny\\r\\n'", []string{"out:x", "out:y"}, 0, "x\ny\n"},
		{"no output", "true", nil, 0, ""},
		{"stderr only", "echo e >&2", []string{"err:e"}, 0, ""},
		{"not found", "exit 127", nil, 127, ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			r := runner(t)
			h, err := r.Start(context.Background(), sh(tc.script))
			if err != nil {
				t.Fatal(err)
			}
			if h.Title != "test" || h.ID == "" {
				t.Fatalf("handle: %+v", h)
			}
			lines, res := collect(h)
			// the two streams are read by separate goroutines, so only
			// their own order is fixed
			if got := sorted(texts(lines)); strings.Join(got, " ") != strings.Join(sorted(tc.lines), " ") {
				t.Errorf("lines = %v, want %v", got, tc.lines)
			}
			for _, l := range lines {
				if l.Time.IsZero() {
					t.Errorf("line %q has no time", l.Text)
				}
			}
			if res.ExitCode != tc.code || res.Err != nil {
				t.Errorf("result = %+v, want exit %d and no error", res, tc.code)
			}
			if res.LogPath != filepath.Join(r.LogDir, h.ID+".log") {
				t.Errorf("LogPath = %s", res.LogPath)
			}
			var tail []string
			for _, l := range lines {
				tail = append(tail, l.Text)
			}
			if strings.Join(res.Tail, "|") != strings.Join(tail, "|") {
				t.Errorf("Tail = %v, want %v", res.Tail, tail)
			}
			if _, err := os.Stat(res.LogPath); err != nil {
				t.Errorf("log missing: %v", err)
			}

			out, res2, err := r.Run(context.Background(), sh(tc.script))
			if string(out) != tc.stdout {
				t.Errorf("Run output = %q, want %q", out, tc.stdout)
			}
			if res2.ExitCode != tc.code {
				t.Errorf("Run exit = %d", res2.ExitCode)
			}
			var exit *exec.ExitError
			if tc.code == 0 && err != nil {
				t.Errorf("Run error = %v", err)
			}
			if tc.code != 0 && (!errors.As(err, &exit) || exit.ExitCode() != tc.code) {
				t.Errorf("Run error = %v, want ExitError %d", err, tc.code)
			}
		})
	}
}

func TestTailBoundWhileRunning(t *testing.T) {
	j := &job{lines: make(chan Line, queueSize)}
	for i := range tailSize * 3 {
		j.emit(Line{Text: strconv.Itoa(i)}, true)
		if len(j.tail) > tailSize {
			t.Fatalf("after %d lines the tail holds %d", i+1, len(j.tail))
		}
	}
}

func TestFastOutput(t *testing.T) {
	const n = 1000
	script := "i=0; while [ $i -lt " + strconv.Itoa(n) + " ]; do echo line$i; i=$((i+1)); done"

	t.Run("nobody reads", func(t *testing.T) {
		r := runner(t)
		h, j, err := r.start(context.Background(), sh(script), nil)
		if err != nil {
			t.Fatal(err)
		}
		res := waitDone(t, h)
		if res.Err != nil || res.ExitCode != 0 {
			t.Fatalf("result = %+v", res)
		}
		var got []string
		for l := range h.Lines {
			got = append(got, l.Text)
		}
		if len(got) != queueSize || got[0] != "line744" || got[queueSize-1] != "line999" {
			t.Errorf("queue kept %d lines, first %q last %q", len(got), first(got), last(got))
		}
		if d := j.dropped.Load(); d != n-queueSize {
			t.Errorf("dropped = %d, want %d", d, n-queueSize)
		}
		if len(res.Tail) != tailSize || res.Tail[0] != "line950" || res.Tail[tailSize-1] != "line999" {
			t.Errorf("tail = %d lines, first %q last %q", len(res.Tail), first(res.Tail), last(res.Tail))
		}
		data, err := os.ReadFile(res.LogPath)
		if err != nil {
			t.Fatal(err)
		}
		fileLines := strings.Split(strings.TrimSpace(string(data)), "\n")
		var count int
		for _, l := range fileLines {
			if strings.HasPrefix(l, "line") {
				count++
			}
		}
		if count != n || !strings.HasPrefix(fileLines[0], "# ") {
			t.Errorf("log has %d of %d lines, header %q", count, n, fileLines[0])
		}
	})

	t.Run("stream delivers every line in order", func(t *testing.T) {
		count := 0
		res, err := runner(t).Stream(context.Background(), sh(script), func(l Line) {
			if l.Text != "line"+strconv.Itoa(count) {
				t.Errorf("line %d = %q", count, l.Text)
			}
			count++
		})
		if err != nil || res.Err != nil || count != n {
			t.Fatalf("got %d lines, result %+v, error %v", count, res, err)
		}
	})

	t.Run("Run returns the whole output", func(t *testing.T) {
		r := runner(t)
		out, res, err := r.Run(context.Background(), sh(script))
		if err != nil || res.ExitCode != 0 {
			t.Fatalf("err = %v, result %+v", err, res)
		}
		if got := strings.Count(string(out), "line"); got != n {
			t.Errorf("output has %d lines, want %d", got, n)
		}
	})
}

func first(s []string) string {
	if len(s) == 0 {
		return ""
	}
	return s[0]
}

func last(s []string) string {
	if len(s) == 0 {
		return ""
	}
	return s[len(s)-1]
}

func TestCancelInterruptsTheGroup(t *testing.T) {
	cases := []struct {
		name   string
		script string
	}{
		{"one process", "sleep 30"},
		{"child in the group", "sleep 30 & wait"},
		{"grandchildren", "sleep 30 & sleep 30 & wait"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			r := runner(t)
			h, j, err := r.start(context.Background(), sh(tc.script), nil)
			if err != nil {
				t.Fatal(err)
			}
			// the group exists once the shell has started its children
			eventually(t, "process group", func() bool { return syscall.Kill(-j.pid, 0) == nil })
			h.Cancel()
			h.Cancel() // twice is harmless
			res := waitDone(t, h)
			if !errors.Is(res.Err, errs.ErrCancelled) || res.ExitCode != -1 {
				t.Errorf("result = %+v, want ErrCancelled", res)
			}
			eventually(t, "group gone", func() bool { return syscall.Kill(-j.pid, 0) == syscall.ESRCH })
			if _, open := <-h.Lines; open {
				t.Error("Lines not closed")
			}
		})
	}
}

// A shell can exit on INT before a background child that ignores INT.
// The TERM acknowledgement is independent of orphan reaping by PID 1.
func TestCancelOutlivesGroupLeader(t *testing.T) {
	if runtime.GOOS != "linux" {
		t.Skip("Linux process group lifetime")
	}
	dir := t.TempDir()
	oldTerm, oldGrace := sigtermDelay, pipeGrace
	sigtermDelay, pipeGrace = 200*time.Millisecond, 20*time.Millisecond
	t.Cleanup(func() { sigtermDelay, pipeGrace = oldTerm, oldGrace })
	fifo := func(name string) *os.File {
		t.Helper()
		path := filepath.Join(dir, name)
		if err := syscall.Mkfifo(path, 0o600); err != nil {
			t.Fatal(err)
		}
		file, err := os.OpenFile(path, os.O_RDWR|syscall.O_NONBLOCK, 0)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(func() { file.Close() })
		return file
	}
	hold, ack := fifo("hold"), fifo("ack")
	t.Cleanup(func() { hold.WriteString("release\n") })
	spec := sh(`trap 'exit 1' INT
sh -c 'trap "" INT; trap "echo stopped > ack; exit" TERM; echo ready; read line < hold' &
wait`)
	spec.Dir = dir
	h, _, err := runner(t).start(context.Background(), spec, nil)
	if err != nil {
		t.Fatal(err)
	}
	select {
	case line := <-h.Lines:
		if line.Text != "ready" {
			t.Fatalf("child output %q", line.Text)
		}
	case <-time.After(deadline):
		t.Fatal("child did not start")
	}
	h.Cancel()
	waitDone(t, h)
	if err := ack.SetReadDeadline(time.Now().Add(deadline)); err != nil {
		t.Fatal(err)
	}
	if line, err := bufio.NewReader(ack).ReadString('\n'); err != nil || line != "stopped\n" {
		t.Fatalf("child TERM acknowledgement %q: %v", line, err)
	}
}

func TestCancelEscalatesToSIGTERM(t *testing.T) {
	old := sigtermDelay
	sigtermDelay = 200 * time.Millisecond
	t.Cleanup(func() { sigtermDelay = old })
	r := runner(t)
	h, j, err := r.start(context.Background(), sh(`trap "" INT; while :; do :; done`), nil)
	if err != nil {
		t.Fatal(err)
	}
	eventually(t, "shell running", func() bool { return syscall.Kill(-j.pid, 0) == nil })
	h.Cancel()
	res := waitDone(t, h)
	if !errors.Is(res.Err, errs.ErrCancelled) {
		t.Errorf("result = %+v, want ErrCancelled", res)
	}
}

func TestContextEndsTheJob(t *testing.T) {
	cases := []struct {
		name string
		ctx  func() (context.Context, context.CancelFunc)
		want error
	}{
		{"cancelled", func() (context.Context, context.CancelFunc) { return context.WithCancel(context.Background()) }, context.Canceled},
		{"deadline", func() (context.Context, context.CancelFunc) {
			return context.WithTimeout(context.Background(), 200*time.Millisecond)
		}, context.DeadlineExceeded},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			ctx, cancel := tc.ctx()
			defer cancel()
			r := runner(t)
			h, _, err := r.start(ctx, sh("sleep 30"), nil)
			if err != nil {
				t.Fatal(err)
			}
			if tc.want == context.Canceled {
				cancel()
			}
			res := waitDone(t, h)
			if !errors.Is(res.Err, errs.ErrCancelled) || !errors.Is(res.Err, tc.want) {
				t.Errorf("result = %+v, want ErrCancelled and %v", res, tc.want)
			}
		})
	}
}

func TestStartFailure(t *testing.T) {
	r := runner(t)
	for _, argv := range [][]string{{"/nonexistent/program"}, {"no-such-program-0b1e"}, {r.LogDir}} {
		h, err := r.Start(context.Background(), Job{Argv: argv})
		if err != nil {
			t.Fatalf("Start: %v", err)
		}
		res := waitDone(t, h)
		if res.Err == nil || res.ExitCode != -1 || len(res.Tail) != 1 {
			t.Errorf("argv %v: result = %+v", argv, res)
		}
		if _, open := <-h.Lines; open {
			t.Error("Lines not closed")
		}
	}
	if _, _, err := r.Run(context.Background(), Job{Argv: []string{"/nonexistent/program"}}); err == nil {
		t.Error("Run: want an error")
	}
}

func TestSetupErrors(t *testing.T) {
	r := runner(t)
	if _, err := r.Start(context.Background(), Job{}); err == nil {
		t.Error("empty job: want an error")
	}
	if _, err := r.Start(context.Background(), Job{Argv: []string{""}}); err == nil {
		t.Error("empty program: want an error")
	}
	asFile := &Runner{LogDir: filepath.Join(r.LogDir, "not-a-dir")}
	if err := os.WriteFile(asFile.LogDir, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := asFile.Start(context.Background(), sh("true")); err == nil {
		t.Error("log dir that is a file: want an error")
	}
}

func TestDirEnvStdin(t *testing.T) {
	t.Setenv("GUIX_CENTER_TEST_LEAK", "leaked")
	t.Setenv("LC_ALL", "zh_CN.UTF-8")
	dir := t.TempDir()
	t.Run("dir, env and stdin", func(t *testing.T) {
		out, res, err := runner(t).Run(context.Background(), Job{
			Dir:   dir,
			Argv:  []string{"sh", "-c", `pwd; echo "$FOO|$LC_ALL|${GUIX_CENTER_TEST_LEAK:-unset}|$HOME"`},
			Env:   []string{"FOO=bar", "LC_ALL=zh_CN.UTF-8"},
			Stdin: strings.NewReader("from stdin\n"),
		})
		if err != nil {
			t.Fatal(err)
		}
		real, _ := filepath.EvalSymlinks(dir)
		want := strings.Join([]string{real, "bar|C|unset|" + os.Getenv("HOME")}, "\n") + "\n"
		if string(out) != want {
			t.Errorf("output = %q, want %q", out, want)
		}
		if res.Err != nil {
			t.Errorf("result = %+v", res)
		}
	})
	t.Run("stdin", func(t *testing.T) {
		out, _, err := runner(t).Run(context.Background(), Job{Argv: []string{"cat"}, Stdin: strings.NewReader("hello")})
		if err != nil || string(out) != "hello" {
			t.Errorf("out = %q, err = %v", out, err)
		}
	})
	t.Run("stdin is empty by default", func(t *testing.T) {
		out, res, err := runner(t).Run(context.Background(), Job{Argv: []string{"cat"}})
		if err != nil || len(out) != 0 || res.ExitCode != 0 {
			t.Errorf("out = %q, result %+v, err = %v", out, res, err)
		}
	})
}

func TestLongLine(t *testing.T) {
	const n = 70000
	script := "i=0; while [ $i -lt " + strconv.Itoa(n) + " ]; do printf a; i=$((i+1)); done; echo"
	out, res, err := runner(t).Run(context.Background(), sh(script))
	if err != nil {
		t.Fatal(err)
	}
	if want := strings.Repeat("a", n) + "\n"; string(out) != want {
		t.Errorf("output has %d bytes, want %d", len(out), len(want))
	}
	// 分片边界取决于内核 pipe 分块与时序，不可预测；一次 Write 交付的
	// 字节可以超过 maxPartial（先 append 再查阈值），单片大小也不可靠。
	// 可靠的不变量只有：至少两片（行长超过 maxPartial 必切）、拼起来完整。
	if len(res.Tail) < 2 {
		t.Errorf("tail has %d pieces, want at least 2", len(res.Tail))
	}
	var joined string
	for _, piece := range res.Tail {
		joined += piece
	}
	if joined != strings.Repeat("a", n) {
		t.Errorf("tail pieces join to %d bytes, want %d", len(joined), n)
	}
}

// A grandchild that keeps the output pipes open must not hold the job
// past pipeGrace.
func TestGrandchildHoldingThePipe(t *testing.T) {
	old := pipeGrace
	pipeGrace = 300 * time.Millisecond
	t.Cleanup(func() { pipeGrace = old })
	start := time.Now()
	out, res, err := runner(t).Run(context.Background(), sh("echo started; sleep 5 &"))
	if err != nil || res.Err != nil || res.ExitCode != 0 || string(out) != "started\n" {
		t.Errorf("out %q, result %+v, err %v", out, res, err)
	}
	if took := time.Since(start); took > 3*time.Second {
		t.Errorf("Wait took %s, the grace period did not apply", took)
	}
}

// Cancel on a job that already ended must do nothing: no signal to a
// reaped pid, no timer left behind.
func TestCancelAfterEnd(t *testing.T) {
	old := sigtermDelay
	sigtermDelay = time.Hour
	t.Cleanup(func() { sigtermDelay = old })
	before := runtime.NumGoroutine()
	r := runner(t)
	for _, job := range []Job{{Argv: []string{"/nonexistent/program"}}, sh("true")} {
		h, err := r.Start(context.Background(), job)
		if err != nil {
			t.Fatal(err)
		}
		waitDone(t, h)
		h.Cancel()
		h.Cancel()
	}
	eventually(t, "no escalation timer left behind", func() bool { return runtime.NumGoroutine() <= before })
}

func TestHistory(t *testing.T) {
	r := runner(t)
	var paths []string
	for i := 0; i < 3; i++ {
		_, res, err := r.Run(context.Background(), sh("true"))
		if err != nil {
			t.Fatal(err)
		}
		paths = append(paths, res.LogPath)
	}
	if err := os.WriteFile(filepath.Join(r.LogDir, "notes.txt"), nil, 0o600); err != nil {
		t.Fatal(err)
	}
	logs, err := r.History()
	if err != nil {
		t.Fatal(err)
	}
	if strings.Join(logs, " ") != strings.Join([]string{paths[2], paths[1], paths[0]}, " ") {
		t.Errorf("history = %v", logs)
	}
	if _, err := (&Runner{LogDir: filepath.Join(r.LogDir, "none")}).History(); err != nil {
		t.Errorf("missing dir: %v", err)
	}
}

func TestDefaultLogDir(t *testing.T) {
	cache := t.TempDir()
	t.Setenv("XDG_CACHE_HOME", cache)
	dir, err := defaultLogDir()
	if err != nil || dir != filepath.Join(cache, "guix-center", "jobs") {
		t.Errorf("defaultLogDir = %q, %v", dir, err)
	}
	_, res, err := (&Runner{}).Run(context.Background(), sh("true"))
	if err != nil || filepath.Dir(res.LogPath) != dir {
		t.Errorf("log at %s, err %v", res.LogPath, err)
	}
	if _, err := os.Stat(dir); err != nil {
		t.Errorf("default dir not created: %v", err)
	}
}

func TestNoGoroutineLeak(t *testing.T) {
	before := runtime.NumGoroutine()
	r := runner(t)
	var running sync.WaitGroup
	for i := 0; i < 5; i++ {
		running.Add(1)
		go func() {
			defer running.Done()
			h, err := r.Start(context.Background(), sh("sleep 0.2; echo done"))
			if err != nil {
				t.Error(err)
				return
			}
			collect(h)
		}()
	}
	ctx, cancel := context.WithCancel(context.Background())
	h, _, _ := r.start(ctx, sh("sleep 30"), nil)
	cancel()
	waitDone(t, h)
	h2, _, _ := r.start(context.Background(), sh("sleep 30"), nil)
	h2.Cancel()
	waitDone(t, h2)
	finished := make(chan struct{})
	go func() { running.Wait(); close(finished) }()
	select {
	case <-finished:
	case <-time.After(deadline):
		t.Fatal("jobs still running")
	}
	eventually(t, "goroutines back to the baseline", func() bool { return runtime.NumGoroutine() <= before })
}

func TestLogContent(t *testing.T) {
	out, res, err := runner(t).Run(context.Background(), Job{Dir: "/tmp", Argv: []string{"sh", "-c", `echo hi`}})
	if err != nil || len(out) == 0 {
		t.Fatalf("out %q err %v", out, err)
	}
	data, _ := os.ReadFile(res.LogPath)
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	if len(lines) != 3 || !strings.HasPrefix(lines[0], "# ") || !strings.Contains(lines[0], `"sh" "-c" "echo hi"`) || !strings.Contains(lines[0], "cwd=/tmp") {
		t.Errorf("log = %q", lines)
	}
	if lines[1] != "hi" || !strings.HasPrefix(lines[2], "# exit 0") {
		t.Errorf("log = %q", lines)
	}
}

// TestJobEnvKeepsGnuPGHome 签名提交需要 GNUPGHOME 才能找到私钥：
// 用户的密钥家目录不在默认的 ~/.gnupg 时，丢掉它就是 No secret key。
func TestJobEnvKeepsGnuPGHome(t *testing.T) {
	t.Setenv("GNUPGHOME", "/home/test/.local/share/gnupg")
	env := jobEnv(nil)
	found := false
	for _, kv := range env {
		if kv == "GNUPGHOME=/home/test/.local/share/gnupg" {
			found = true
		}
	}
	if !found {
		t.Errorf("jobEnv 丢了 GNUPGHOME: %v", env)
	}
}
