// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package priv

import (
	"bytes"
	"context"
	"errors"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// deadline bounds every wait of these tests.
const deadline = 20 * time.Second

// fake is one test's directory of stand-in programs: pkexec, sudo and
// the helper are shell scripts of testdata/ that record what they got
// and do what a mode file says.
type fake struct {
	t       *testing.T
	dir     string
	runtime string // XDG_RUNTIME_DIR
}

func newFake(t *testing.T) *fake {
	t.Helper()
	f := &fake{t: t, dir: t.TempDir(), runtime: t.TempDir()}
	t.Setenv("XDG_RUNTIME_DIR", f.runtime)
	t.Setenv("XDG_CACHE_HOME", t.TempDir()) // the job logs of the client's runner
	for name, src := range map[string]string{
		"pkexec":             "testdata/fake-pkexec.sh",
		"sudo":               "testdata/fake-sudo.sh",
		"guix-center-helper": "testdata/fake-helper.sh",
	} {
		f.script(name, src)
	}
	t.Setenv("PATH", f.dir+string(os.PathListSeparator)+os.Getenv("PATH"))
	return f
}

func (f *fake) script(name, src string) {
	f.t.Helper()
	data, err := os.ReadFile(src)
	if err != nil {
		f.t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(f.dir, name), data, 0o755); err != nil {
		f.t.Fatal(err)
	}
}

// set writes a file the scripts read.
func (f *fake) set(name, value string) {
	f.t.Helper()
	if err := os.WriteFile(filepath.Join(f.dir, name), []byte(value+"\n"), 0o644); err != nil {
		f.t.Fatal(err)
	}
}

// read returns a file the scripts wrote, "" when it is absent.
func (f *fake) read(name string) string {
	f.t.Helper()
	data, err := os.ReadFile(filepath.Join(f.dir, name))
	if err != nil {
		if errors.Is(err, os.ErrNotExist) {
			return ""
		}
		f.t.Fatal(err)
	}
	return string(data)
}

// calls are the argument lists of a script's calls, in order.
func (f *fake) calls(name string) [][]string {
	var calls [][]string
	for _, block := range strings.Split(f.read(name), "#call\n")[1:] {
		calls = append(calls, strings.Split(strings.TrimSuffix(block, "\n"), "\n"))
	}
	return calls
}

// client is a client that runs the fakes.
func (f *fake) client() *Client {
	return &Client{
		HelperPath: filepath.Join(f.dir, "guix-center-helper"),
		SudoPath:   filepath.Join(f.dir, "sudo"),
	}
}

// request is a request the whitelist allows: a guix in the test's store.
func (f *fake) request() Request {
	guix, _ := store(f.t)
	return Request{Argv: []string{guix, "gc", "--free-space"}}
}

// requests lists the request files left behind.
func (f *fake) requests() []string {
	entries, err := os.ReadDir(filepath.Join(f.runtime, "guix-center"))
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		f.t.Fatal(err)
	}
	var names []string
	for _, e := range entries {
		names = append(names, e.Name())
	}
	return names
}

// asker answers the password dialog and records the prompts.
type asker struct {
	answers []string
	prompts []Prompt
	err     error
}

func (a *asker) Ask(_ context.Context, p Prompt) (string, error) {
	a.prompts = append(a.prompts, p)
	if a.err != nil {
		return "", a.err
	}
	if len(a.answers) == 0 {
		return "", nil
	}
	answer := a.answers[0]
	a.answers = a.answers[1:]
	return answer, nil
}

func (f *fake) helperArgs(t *testing.T) []string {
	t.Helper()
	return strings.Split(strings.TrimSuffix(f.read("helper.args"), "\n"), "\n")
}

func sleepFile(f *fake) { f.set("helper.sleep", "30") }

func TestHelper(t *testing.T) {
	got := Helper()
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	if real, err := filepath.EvalSymlinks(exe); err == nil {
		exe = real
	}
	want := filepath.Join(filepath.Dir(exe), "guix-center-helper")
	if got != want || !filepath.IsAbs(got) {
		t.Errorf("Helper() = %q, want %q", got, want)
	}
}

func TestWhitelistBeforeAnything(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "ok")
	guix, _ := store(t)
	req := Request{Argv: []string{guix, "unsupported-command"}}
	out := &bytes.Buffer{}
	a := &asker{answers: []string{"pw"}}
	c := f.client()
	c.Ask = a.Ask
	if _, err := c.Run(context.Background(), req, out); !errors.Is(err, errs.ErrNotWhitelisted) {
		t.Fatalf("err = %v, want ErrNotWhitelisted", err)
	}
	if f.read("pkexec.args") != "" || f.read("sudo.args") != "" || f.read("helper.args") != "" {
		t.Error("a program ran for a refused request")
	}
	if len(a.prompts) != 0 {
		t.Error("a password was asked for a refused request")
	}
	if got := f.requests(); len(got) != 0 {
		t.Errorf("request files left: %v", got)
	}

	bad := []Request{
		{},
		{Argv: []string{"guix", "gc"}}, // relative program
		{Argv: []string{"/gnu/store/x/bin/guix", "gc"}}, // program does not exist
		{Argv: req.Argv, Dir: "/nonexistent"},           // refused differently, still refused
	}
	for _, req := range bad {
		if _, err := c.Run(context.Background(), req, out); err == nil {
			t.Errorf("%v: want an error", req.Argv)
		}
	}
}

func TestPolkitSucceeds(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "ok")
	f.set("pkexec.uid", strconv.Itoa(os.Getuid()))
	req := f.request()
	out := &bytes.Buffer{}
	var a asker
	c := f.client()
	c.Ask = a.Ask
	res, err := c.Run(context.Background(), req, out)
	if err != nil {
		t.Fatal(err)
	}
	if res.Via != "polkit" || res.ExitCode != 0 || res.Err != nil {
		t.Errorf("result = %+v", res)
	}
	if !strings.Contains(out.String(), `"argv"`) || !strings.Contains(out.String(), req.Argv[0]) {
		t.Errorf("output = %q, want the helper's echo of the request", out.String())
	}
	calls := f.calls("pkexec.args")
	if len(calls) != 1 {
		t.Fatalf("pkexec called %d times", len(calls))
	}
	want := []string{"--disable-internal-agent", filepath.Join(f.dir, "guix-center-helper"), "run"}
	if strings.Join(calls[0][:3], " ") != strings.Join(want, " ") {
		t.Errorf("pkexec argv = %v", calls[0])
	}
	file := calls[0][3]
	if filepath.Dir(file) != filepath.Join(f.runtime, "guix-center") {
		t.Errorf("request file %s outside the runtime directory", file)
	}
	if _, err := os.Stat(file); !errors.Is(err, os.ErrNotExist) {
		t.Errorf("request file still there: %v", err)
	}
	if args := f.helperArgs(t); strings.Join(args, " ") != "run "+file {
		t.Errorf("helper argv = %v", args)
	}
	if len(a.prompts) != 0 {
		t.Error("password asked although polkit worked")
	}
}

func TestPolkitFallsBack(t *testing.T) {
	for _, mode := range []string{"noagent", "authority"} {
		t.Run(mode, func(t *testing.T) {
			f := newFake(t)
			f.set("pkexec.mode", mode)
			f.set("sudo.mode", "ok")
			f.set("sudo.uid", strconv.Itoa(os.Getuid()))
			req := f.request()
			out := &bytes.Buffer{}
			a := &asker{answers: []string{"hunter2"}}
			c := f.client()
			c.Ask = a.Ask
			res, err := c.Run(context.Background(), req, out)
			if err != nil {
				t.Fatal(err)
			}
			if res.Via != "password" || res.ExitCode != 0 || res.Err != nil {
				t.Errorf("result = %+v", res)
			}
			if len(a.prompts) != 1 {
				t.Fatalf("%d prompts", len(a.prompts))
			}
			p := a.prompts[0]
			if strings.Join(p.Argv, " ") != strings.Join(req.Argv, " ") {
				t.Errorf("prompt argv = %v", p.Argv)
			}
			if !strings.Contains(p.Reason, "polkit 不可用") {
				t.Errorf("prompt reason = %q", p.Reason)
			}
			calls := f.calls("sudo.args")
			if len(calls) != 2 {
				t.Fatalf("sudo called %d times, want the -n probe and -S", len(calls))
			}
			if strings.Join(calls[0][:3], " ") != "-n -p " {
				t.Errorf("probe argv = %v", calls[0])
			}
			if strings.Join(calls[1][:3], " ") != "-S -p " {
				t.Errorf("password argv = %v", calls[1])
			}
			file := calls[1][6]
			if f.read("sudo.stdin") != "hunter2\n" {
				t.Errorf("sudo stdin = %q", f.read("sudo.stdin"))
			}
			if args := f.helperArgs(t); strings.Join(args, " ") != "run "+file {
				t.Errorf("helper argv = %v", args)
			}
			if _, err := os.Stat(file); !errors.Is(err, os.ErrNotExist) {
				t.Errorf("request file still there: %v", err)
			}
		})
	}
}

func TestPolkitCancelIsFinal(t *testing.T) {
	for _, mode := range []string{"dismissed", "notauth"} {
		t.Run(mode, func(t *testing.T) {
			f := newFake(t)
			f.set("pkexec.mode", mode)
			f.set("sudo.mode", "ok")
			a := &asker{answers: []string{"hunter2"}}
			c := f.client()
			c.Ask = a.Ask
			res, err := c.Run(context.Background(), f.request(), &bytes.Buffer{})
			if !errors.Is(err, errs.ErrElevationDenied) {
				t.Fatalf("err = %v, want ErrElevationDenied", err)
			}
			if res.Via != "polkit" || res.ExitCode != 126 || res.Err != err {
				t.Errorf("result = %+v", res)
			}
			if len(a.prompts) != 0 || f.read("sudo.args") != "" {
				t.Error("fell back to the password dialog after a cancelled dialog")
			}
		})
	}
}

func TestPolkitModeHasNoFallback(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "noagent")
	f.set("sudo.mode", "ok")
	a := &asker{answers: []string{"hunter2"}}
	c := f.client()
	c.Mode = Polkit
	c.Ask = a.Ask
	if _, err := c.Run(context.Background(), f.request(), &bytes.Buffer{}); !errors.Is(err, errs.ErrNoAuthAgent) {
		t.Fatalf("err = %v, want ErrNoAuthAgent", err)
	}
	if len(a.prompts) != 0 || f.read("sudo.args") != "" {
		t.Error("fell back although the mode is polkit only")
	}
}

func TestNoAskHasNoFallback(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "noagent")
	c := f.client() // Ask is nil
	if _, err := c.Run(context.Background(), f.request(), &bytes.Buffer{}); !errors.Is(err, errs.ErrNoAuthAgent) {
		t.Fatalf("err = %v, want ErrNoAuthAgent", err)
	}
	if f.read("sudo.args") != "" {
		t.Error("sudo ran without a password dialog")
	}
}

func TestPKexecMissing(t *testing.T) {
	f := newFake(t)
	// A PATH without pkexec, so that LookPath fails.
	t.Setenv("PATH", t.TempDir())
	f.set("sudo.mode", "ok")
	f.set("sudo.uid", strconv.Itoa(os.Getuid()))
	a := &asker{answers: []string{"pw"}}
	c := f.client()
	c.Ask = a.Ask
	res, err := c.Run(context.Background(), f.request(), &bytes.Buffer{})
	if err != nil || res.Via != "password" {
		t.Fatalf("result = %+v, err = %v", res, err)
	}
	if len(a.prompts) != 1 || !strings.Contains(a.prompts[0].Reason, "找不到 pkexec") {
		t.Errorf("prompts = %+v", a.prompts)
	}
}

func TestPasswordMode(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "ok")
	f.set("sudo.mode", "nopass")
	c := f.client()
	c.Mode = Password
	var a asker
	c.Ask = a.Ask
	res, err := c.Run(context.Background(), f.request(), &bytes.Buffer{})
	if err != nil {
		t.Fatal(err)
	}
	if res.Via != "password" || res.ExitCode != 0 {
		t.Errorf("result = %+v", res)
	}
	if f.read("pkexec.args") != "" {
		t.Error("pkexec ran although the mode is password only")
	}
	if len(a.prompts) != 0 {
		t.Error("a valid sudo credential still asked for a password")
	}
	if calls := f.calls("sudo.args"); len(calls) != 1 {
		t.Errorf("sudo called %d times", len(calls))
	}
}

func TestPasswordModeWithoutAsk(t *testing.T) {
	f := newFake(t)
	c := f.client() // Ask nil, sudo asks for a password
	c.Mode = Password
	if _, err := c.Run(context.Background(), f.request(), &bytes.Buffer{}); !errors.Is(err, errs.ErrElevationDenied) {
		t.Fatalf("err = %v, want ErrElevationDenied", err)
	}
	if calls := f.calls("sudo.args"); len(calls) != 1 {
		t.Errorf("sudo called %d times, want only the probe", len(calls))
	}
}

func TestWrongPasswords(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "noagent")
	f.set("sudo.mode", "badpass")
	a := &asker{answers: []string{"one", "two", "three"}}
	c := f.client()
	c.Ask = a.Ask
	res, err := c.Run(context.Background(), f.request(), &bytes.Buffer{})
	if !errors.Is(err, errs.ErrElevationDenied) {
		t.Fatalf("err = %v, want ErrElevationDenied", err)
	}
	if res.Via != "password" || res.ExitCode != 1 {
		t.Errorf("result = %+v", res)
	}
	if len(a.prompts) != passwordTries {
		t.Errorf("%d prompts, want %d", len(a.prompts), passwordTries)
	}
	if calls := f.calls("sudo.args"); len(calls) != passwordTries+1 {
		t.Errorf("sudo called %d times, want the probe and %d attempts", len(calls), passwordTries)
	}
}

func TestPasswordCancel(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "noagent")
	f.set("sudo.mode", "ok")
	a := &asker{answers: []string{""}}
	c := f.client()
	c.Ask = a.Ask
	if _, err := c.Run(context.Background(), f.request(), &bytes.Buffer{}); !errors.Is(err, errs.ErrElevationDenied) {
		t.Fatalf("err = %v, want ErrElevationDenied", err)
	}
	if len(a.prompts) != 1 {
		t.Errorf("%d prompts", len(a.prompts))
	}
	if calls := f.calls("sudo.args"); len(calls) != 1 {
		t.Errorf("sudo called %d times, want only the probe", len(calls))
	}
}

func TestAskError(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "noagent")
	boom := errors.New("对话框坏了")
	a := &asker{err: boom}
	c := f.client()
	c.Ask = a.Ask
	if _, err := c.Run(context.Background(), f.request(), &bytes.Buffer{}); !errors.Is(err, boom) {
		t.Fatalf("err = %v, want the dialog's error", err)
	}
}

func TestSudoDenied(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "noagent")
	f.set("sudo.mode", "nosudoers")
	a := &asker{answers: []string{"pw"}}
	c := f.client()
	c.Ask = a.Ask
	if _, err := c.Run(context.Background(), f.request(), &bytes.Buffer{}); !errors.Is(err, errs.ErrElevationDenied) {
		t.Fatalf("err = %v, want ErrElevationDenied", err)
	}
	if len(a.prompts) != 1 {
		t.Errorf("%d prompts, a sudoers refusal is final", len(a.prompts))
	}
}

func TestHelperFailureIsPassedThrough(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "ok")
	f.set("helper.exit", "7")
	res, err := f.client().Run(context.Background(), f.request(), &bytes.Buffer{})
	if err == nil || errors.Is(err, errs.ErrElevationDenied) || errors.Is(err, errs.ErrNoAuthAgent) {
		t.Fatalf("err = %v, want the helper's failure", err)
	}
	if res.Via != "polkit" || res.ExitCode != 7 {
		t.Errorf("result = %+v", res)
	}
	if f.read("sudo.args") != "" {
		t.Error("a failing command fell back to the password dialog")
	}
}

func TestHelperMissing(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "ok")
	c := f.client()
	c.HelperPath = filepath.Join(f.dir, "absent-helper")
	if _, err := c.Run(context.Background(), f.request(), &bytes.Buffer{}); err == nil {
		t.Fatal("want an error")
	}
	if f.read("pkexec.args") != "" || f.read("sudo.args") != "" || len(f.requests()) != 0 {
		t.Error("something ran or a request file was left")
	}
}

func TestNilWriter(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "ok")
	if _, err := f.client().Run(context.Background(), f.request(), nil); err != nil {
		t.Fatalf("nil writer: %v", err)
	}
}

type cancelOnOutput struct{ cancel context.CancelFunc }

func (w cancelOnOutput) Write(p []byte) (int, error) {
	w.cancel()
	return len(p), nil
}

func TestCancel(t *testing.T) {
	f := newFake(t)
	f.set("pkexec.mode", "ok")
	sleepFile(f)
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	done := make(chan error, 1)
	req := f.request()
	go func() {
		_, err := f.client().Run(ctx, req, cancelOnOutput{cancel})
		done <- err
	}()
	select {
	case err := <-done:
		if !errors.Is(err, errs.ErrCancelled) {
			t.Fatalf("err = %v, want ErrCancelled", err)
		}
	case <-time.After(deadline):
		t.Fatal("Run did not return after the cancellation")
	}
}

func TestRequestFile(t *testing.T) {
	runtime := t.TempDir()
	t.Setenv("XDG_RUNTIME_DIR", runtime)
	req := Request{Argv: []string{"/gnu/store/x/bin/guix", "gc"}, Dir: "/tmp"}
	path, err := writeRequest(req)
	if err != nil {
		t.Fatal(err)
	}
	dir := filepath.Join(runtime, "guix-center")
	if st, err := os.Stat(dir); err != nil || !st.IsDir() || st.Mode().Perm() != 0o700 {
		t.Fatalf("request dir: %v, mode %v", err, st.Mode().Perm())
	}
	st, err := os.Stat(path)
	if err != nil {
		t.Fatal(err)
	}
	if st.Mode().Perm() != 0o600 || fileOwner(st) != uint32(os.Getuid()) {
		t.Errorf("request file mode %o, owner %d", st.Mode().Perm(), fileOwner(st))
	}
	got, err := ParseRequest(path)
	if err != nil {
		t.Fatal(err)
	}
	if strings.Join(got.Argv, " ") != strings.Join(req.Argv, " ") || got.Dir != req.Dir {
		t.Errorf("parsed %+v", got)
	}
	if !strings.HasSuffix(path, ".json") || filepath.Dir(path) != dir {
		t.Errorf("path = %s", path)
	}
}

func TestRequestDirWithoutRuntime(t *testing.T) {
	t.Setenv("XDG_RUNTIME_DIR", "")
	dir, err := requestDir()
	if err != nil {
		t.Fatal(err)
	}
	want := filepath.Join(os.TempDir(), "guix-center-"+strconv.Itoa(os.Getuid()))
	if dir != want {
		t.Errorf("requestDir = %s, want %s", dir, want)
	}
	st, err := os.Stat(dir)
	if err != nil || !st.IsDir() || st.Mode().Perm() != 0o700 {
		t.Errorf("stat %v", err)
	}
}

func TestSecret(t *testing.T) {
	cases := []struct {
		in   string
		want string
	}{
		{"hunter2", "hunter2\n"},
		{"hunter2\n", "hunter2\n"},
		{"hunter2\r\n", "hunter2\n"},
		{" with space ", " with space \n"},
	}
	for _, tc := range cases {
		s := newSecret(tc.in)
		var buf bytes.Buffer
		if _, err := buf.ReadFrom(s); err != nil {
			t.Fatal(err)
		}
		if buf.String() != tc.want {
			t.Errorf("%q: reads %q, want %q", tc.in, buf.String(), tc.want)
		}
		s.wipe()
		for i, b := range s.all {
			if b != 0 {
				t.Fatalf("%q: byte %d not wiped", tc.in, i)
			}
		}
		if n, err := s.Read(make([]byte, 4)); n != 0 || err == nil {
			t.Error("a wiped secret still reads")
		}
	}
}

func TestPolkitUnusable(t *testing.T) {
	cases := []struct {
		name   string
		stderr string
		want   bool
	}{
		{"no agent", "Error executing command as another user: No authentication agent found.", true},
		{"no authority", "Error getting authority: Error initializing authority: Could not connect: No such file or directory", true},
		{"no policy", "Error checking for authorization io.github.shinebreaker.guixcenter.privileged: GDBus.Error:org.freedesktop.PolicyKit1.Error.Failed: Action ... is not registered", true},
		{"bad shell", "The value for the SHELL variable was not found in the /etc/shells file\nThis incident has been reported.", true},
		{"not setuid", "pkexec must be setuid root", true},
		{"dismissed", "Error executing command as another user: Request dismissed", false},
		{"not authorized", "Error executing command as another user: Not authorized", false},
		{"helper message", "guix-center-helper: 命令不在特权白名单内", false},
		{"empty", "", false},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			kind, _ := classifyPkexec(127, tc.stderr)
			if got := kind == pkUnusable; got != tc.want {
				t.Errorf("polkitUnusable(%q) = %v", tc.stderr, got)
			}
		})
	}
}

func classifyPkexec(code int, stderr string) (pkKind, string) {
	var d diagnostics
	for line := range strings.SplitSeq(stderr, "\n") {
		d.observePk(line)
	}
	return d.polkit(code)
}

func classifySudo(code int, stderr string) (sudoKind, string) {
	var d diagnostics
	for line := range strings.SplitSeq(stderr, "\n") {
		d.observeSudo(line)
	}
	return d.password(code)
}

func TestClassifyPkexec(t *testing.T) {
	cases := []struct {
		name   string
		code   int
		stderr string
		want   pkKind
	}{
		{"success", 0, "", pkNone},
		{"helper exit 126", 126, "guix-center-helper: 请求文件不属于 PKEXEC_UID=1000", pkNone},
		{"command exit 126", 126, "herd: 错误: /var/run/shepherd/socket: 权限不够", pkNone},
		{"dismissed", 126, "Error executing command as another user: Request dismissed", pkDenied},
		{"not authorized", 126, "Error executing command as another user: Not authorized", pkDenied},
		{"authentication failed", 126, "** (process:1): CRITICAL **: polkit_agent_text_listener: authentication failed", pkDenied},
		{"no agent", 127, "Error executing command as another user: No authentication agent found.", pkUnusable},
		{"denial takes precedence", 127, "error getting authority\nrequest dismissed", pkDenied},
		{"helper origin takes precedence", 127, "guix-center-helper: error\nrequest dismissed", pkNone},
		{"dismissed but not 126", 1, "Error executing command as another user: Request dismissed", pkNone},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got, _ := classifyPkexec(tc.code, tc.stderr); got != tc.want {
				t.Errorf("classifyPkexec(%d, %q) = %v, want %v", tc.code, tc.stderr, got, tc.want)
			}
		})
	}
	kind, reason := classifyPkexec(126, "\nError getting authority: nope\n")
	if kind != pkUnusable || reason != "Error getting authority: nope" {
		t.Errorf("kind %v, reason %q", kind, reason)
	}
}

func TestClassifySudo(t *testing.T) {
	cases := []struct {
		name   string
		stderr string
		want   sudoKind
	}{
		{"needs credential takes precedence", "a password is required\nsorry, try again", sudoNeedsPassword},
		{"needs password", "sudo: a password is required", sudoNeedsPassword},
		{"wrong password", "Sorry, try again.\nsudo: 1 incorrect password attempt", sudoWrongPassword},
		{"not in sudoers", "brokenshine is not in the sudoers file.  This incident will be reported.", sudoDenied},
		{"command failed", "guix gc: error: invalid argument", sudoOther},
		{"nothing", "", sudoOther},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got, _ := classifySudo(1, tc.stderr); got != tc.want {
				t.Errorf("classifySudo(%q) = %v, want %v", tc.stderr, got, tc.want)
			}
		})
	}
	if _, text := classifySudo(3, ""); text != "退出码 3" {
		t.Errorf("empty stderr text = %q", text)
	}
}
