// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"

	"github.com/shinebreaker/guix-center/internal/priv"
)

// binPath is the helper built once for the tests; building it exercises
// the real main, which a call of run cannot.
var (
	buildOnce sync.Once
	binPath   string
	buildErr  error
)

func helper(t *testing.T) string {
	t.Helper()
	buildOnce.Do(func() {
		dir, err := os.MkdirTemp("", "guix-center-helper-test")
		if err != nil {
			buildErr = err
			return
		}
		binPath = filepath.Join(dir, "guix-center-helper")
		out, err := exec.Command("go", "build", "-o", binPath, ".").CombinedOutput()
		if err != nil {
			buildErr = errors.New(err.Error() + ": " + string(out))
		}
	})
	if buildErr != nil {
		t.Fatal(buildErr)
	}
	return binPath
}

// storeProgram resolves name on PATH into a store path whose file name
// still is name, the shape of herd and nft.
func storeProgram(t *testing.T, name string) (string, bool) {
	t.Helper()
	p, err := exec.LookPath(name)
	if err != nil {
		return "", false
	}
	real, err := filepath.EvalSymlinks(p)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(real, "/gnu/store/") || filepath.Base(real) != name {
		return "", false
	}
	return real, true
}

// guixProgram is the guix the whitelist accepts, "" when there is none.
func guixProgram(t *testing.T) string {
	t.Helper()
	p, err := exec.LookPath("guix")
	if err != nil {
		return ""
	}
	real, err := filepath.EvalSymlinks(p)
	if err != nil || !strings.HasPrefix(real, "/gnu/store/") {
		return ""
	}
	if err := (priv.Request{Argv: []string{real, "gc", "--free-space"}}).Validate(); err != nil {
		return ""
	}
	return real
}

// guixPath is guixProgram, or a skip saying what the whitelist did with
// the guix on PATH.
func guixPath(t *testing.T) string {
	t.Helper()
	if guix := guixProgram(t); guix != "" {
		return guix
	}
	p, _ := exec.LookPath("guix")
	if p == "" {
		t.Skip("guix 不在 PATH 上")
	}
	real, err := filepath.EvalSymlinks(p)
	if err != nil {
		t.Fatal(err)
	}
	t.Skipf("白名单拒绝 %s: %v", real, (priv.Request{Argv: []string{real, "gc", "--free-space"}}).Validate())
	return ""
}

// herdPath is the herd the whitelist accepts, or "" when herd is not
// installed.
func herdPath(t *testing.T) string {
	t.Helper()
	real, ok := storeProgram(t, "herd")
	if !ok {
		t.Skip("herd 不可用")
	}
	return real
}

// writeRequest writes a request file of the user.
func writeRequest(t *testing.T, req priv.Request) string {
	t.Helper()
	data, err := json.Marshal(req)
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "request.json")
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

// runHelper runs the helper with extra environment and returns its
// streams and exit code.
func runHelper(t *testing.T, env []string, args ...string) (stdout, stderr string, code int) {
	t.Helper()
	cmd := exec.Command(helper(t), args...)
	cmd.Env = append(os.Environ(), env...)
	var out, errb bytes.Buffer
	cmd.Stdout, cmd.Stderr = &out, &errb
	err := cmd.Run()
	var exit *exec.ExitError
	switch {
	case err == nil:
		code = 0
	case errors.As(err, &exit):
		code = exit.ExitCode()
	default:
		t.Fatalf("helper: %v", err)
	}
	return out.String(), errb.String(), code
}

func TestVersion(t *testing.T) {
	for _, arg := range []string{"--version", "-V"} {
		stdout, stderr, code := runHelper(t, nil, arg)
		if code != 0 || stdout != "guix-center-helper "+version+"\n" || stderr != "" {
			t.Errorf("%s: code %d, stdout %q, stderr %q", arg, code, stdout, stderr)
		}
	}
}

func TestUsage(t *testing.T) {
	cases := [][]string{{}, {"run"}, {"run", "a", "b"}, {"--help", "x"}}
	for _, args := range cases {
		stdout, stderr, code := runHelper(t, nil, args...)
		if code != 2 || stdout != "" || !strings.Contains(stderr, "用法") {
			t.Errorf("%v: code %d, stdout %q, stderr %q", args, code, stdout, stderr)
		}
	}
	stdout, stderr, code := runHelper(t, nil, "--help")
	if code != 0 || stdout != "" || !strings.Contains(stderr, "用法") {
		t.Errorf("--help: code %d, stdout %q, stderr %q", code, stdout, stderr)
	}
}

// TestRunsWhitelistedCommand passes a real whitelisted command through.
// Every whitelisted command changes the system, so the test uses one
// that fails before doing anything: as a user, herd cannot read the
// system socket, and guix refuses --free-space without a size. Both
// failures are the command's own, in the C locale the helper sets.
func TestRunsWhitelistedCommand(t *testing.T) {
	if os.Getuid() == 0 {
		t.Skip("以 root 运行时这些命令会成功，测试无法断言失败")
	}
	type run struct {
		name string
		argv []string
		want string
	}
	herd := herdPath(t)
	cases := []run{
		{"herd socket", []string{herd, "-s", "/var/run/shepherd/socket", "status"}, "Permission denied"},
	}
	if guix := guixProgram(t); guix != "" {
		cases = append(cases, run{"guix gc", []string{guix, "gc", "--free-space"}, "Missing required argument after `--free-space'"})
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			path := writeRequest(t, priv.Request{Argv: tc.argv})
			for _, args := range [][]string{{"run", path}, {path}} {
				stdout, stderr, code := runHelper(t, nil, args...)
				if code != 1 {
					t.Errorf("%v: code %d, want 1", args, code)
				}
				if stdout != "" {
					t.Errorf("%v: stdout %q", args, stdout)
				}
				if !strings.Contains(stderr, tc.want) {
					t.Errorf("%v: stderr %q, want %q", args, stderr, tc.want)
				}
				if strings.Contains(stderr, "guix-center-helper:") {
					t.Errorf("%v: the helper refused the request: %q", args, stderr)
				}
			}
		})
	}
}

func TestRefusesExpression(t *testing.T) {
	guix := guixPath(t)
	req := priv.Request{Argv: []string{guix, "system", "reconfigure", "-e", `(begin (display "ran"))`}}
	stdout, stderr, code := runHelper(t, nil, "run", writeRequest(t, req))
	if code != 126 {
		t.Errorf("code %d, want 126", code)
	}
	if strings.Contains(stdout, "ran") {
		t.Errorf("the expression ran: %q", stdout)
	}
	if !strings.Contains(stderr, "guix-center-helper:") || !strings.Contains(stderr, "不允许执行代码的选项") {
		t.Errorf("stderr = %q", stderr)
	}
}

func TestRefusesNotWhitelisted(t *testing.T) {
	herd := herdPath(t)
	cases := []priv.Request{
		{Argv: []string{herd, "-s", "/var/run/shepherd/socket", "load", "root", "x.scm"}},
		{Argv: []string{"/bin/sh", "-c", "id"}},
		{Argv: []string{herd, "-s", "/var/run/shepherd/socket", "status", "a b"}},
	}
	if guix := guixProgram(t); guix != "" {
		cases = append(cases, priv.Request{Argv: []string{guix, "shell", "python"}})
	}
	for _, req := range cases {
		_, stderr, code := runHelper(t, nil, "run", writeRequest(t, req))
		if code != 126 || !strings.Contains(stderr, "guix-center-helper:") {
			t.Errorf("%v: code %d, stderr %q", req.Argv, code, stderr)
		}
	}
}

func TestRefusesBadRequestFile(t *testing.T) {
	herd := herdPath(t)
	req := priv.Request{Argv: []string{herd, "-s", "/var/run/shepherd/socket", "status"}}
	good := writeRequest(t, req)

	loose := writeRequest(t, req)
	if err := os.Chmod(loose, 0o666); err != nil {
		t.Fatal(err)
	}
	notJSON := filepath.Join(t.TempDir(), "request.json")
	if err := os.WriteFile(notJSON, []byte("not json"), 0o600); err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()

	cases := []struct {
		name string
		path string
		env  []string
		want string
	}{
		{"missing", filepath.Join(t.TempDir(), "absent.json"), nil, "no such file"},
		{"not json", notJSON, nil, "invalid character"},
		{"not a file", dir, nil, "不是普通文件"},
		{"writable by others", loose, nil, "可被其他用户写入"},
		{"pkexec uid", good, []string{"PKEXEC_UID=" + strconv.Itoa(os.Getuid()+1)}, "请求文件不属于 PKEXEC_UID"},
		{"sudo uid", good, []string{"SUDO_UID=0"}, "请求文件不属于 SUDO_UID"},
		{"bad uid", good, []string{"PKEXEC_UID=abc"}, "不是有效的 uid"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			_, stderr, code := runHelper(t, tc.env, "run", tc.path)
			if code != 126 || !strings.Contains(stderr, tc.want) {
				t.Errorf("code %d, stderr %q, want %q", code, stderr, tc.want)
			}
		})
	}
}

func TestOwnUidIsAccepted(t *testing.T) {
	if os.Getuid() == 0 {
		t.Skip("以 root 运行时 herd status 会成功")
	}
	herd := herdPath(t)
	req := priv.Request{Argv: []string{herd, "-s", "/var/run/shepherd/socket", "status"}}
	_, stderr, code := runHelper(t, []string{"PKEXEC_UID=" + strconv.Itoa(os.Getuid())}, "run", writeRequest(t, req))
	if code != 1 || strings.Contains(stderr, "guix-center-helper:") {
		t.Errorf("code %d, stderr %q", code, stderr)
	}
}

func TestRequestPath(t *testing.T) {
	cases := []struct {
		args []string
		path string
		ok   bool
	}{
		{[]string{"run", "/tmp/r.json"}, "/tmp/r.json", true},
		{[]string{"/tmp/r.json"}, "/tmp/r.json", true},
		{[]string{"run", ""}, "", false},
		{[]string{""}, "", false},
		{nil, "", false},
		{[]string{"run"}, "", false},
		{[]string{"-x"}, "", false},
		{[]string{"run", "/tmp/r.json", "x"}, "", false},
	}
	for _, tc := range cases {
		path, ok := requestPath(tc.args)
		if path != tc.path || ok != tc.ok {
			t.Errorf("%v: %q %v, want %q %v", tc.args, path, ok, tc.path, tc.ok)
		}
	}
}

// serveFrames 把 serve 的输出帧收集成切片：in 写请求，out 读帧。
// 帧与请求一一对应，按行分隔，测试顺序断言即可。
func serveFrames(t *testing.T, input string) []serveFrame {
	t.Helper()
	var out bytes.Buffer
	done := make(chan struct{})
	go func() {
		serve(strings.NewReader(input), &out)
		close(done)
	}()
	<-done
	var frames []serveFrame
	for _, line := range strings.Split(strings.TrimSpace(out.String()), "\n") {
		if line == "" {
			continue
		}
		var frame serveFrame
		if err := json.Unmarshal([]byte(line), &frame); err != nil {
			t.Fatalf("帧损坏 %q: %v", line, err)
		}
		frames = append(frames, frame)
	}
	return frames
}

func TestServeRejectsOutsideWhitelist(t *testing.T) {
	frames := serveFrames(t, `{"argv":["/bin/false"],"dir":"/tmp"}
{"quit":true}
`)
	if len(frames) != 1 {
		t.Fatalf("frames = %d, want 1", len(frames))
	}
	if frames[0].Error == "" {
		t.Errorf("白名单外命令应当 error 帧: %+v", frames[0])
	}
}

func TestServeQuitEndsWithoutFrames(t *testing.T) {
	frames := serveFrames(t, `{"quit":true}
`)
	if len(frames) != 0 {
		t.Errorf("quit 后还有帧: %+v", frames)
	}
}

func TestServeBadJSON(t *testing.T) {
	frames := serveFrames(t, `not json
{"quit":true}
`)
	if len(frames) != 1 || frames[0].Error == "" {
		t.Fatalf("坏 JSON 应当 error 帧: %+v", frames)
	}
}

// 白名单内命令真实执行：坏 lock 的 time-machine 秒败且非零退出，
//
//	stderr 帧承载 guix 的报错。白名单里没有既快又无副作用又成功的
//
// 形态，成功路径由错误帧与退出帧的真实性共同旁证。命令不在时跳过。
func TestServeRunsWhitelistedCommand(t *testing.T) {
	guix := guixProgram(t)
	if guix == "" {
		t.Skip("没有白名单认可的 guix")
	}
	input := `{"argv":["` + guix + `","time-machine","-C","/etc/hostname","--","gc","--list-dead"],"dir":"/tmp"}
{"quit":true}
`
	frames := serveFrames(t, input)
	var exitCodes []int
	var sawErrorOutput bool
	for _, f := range frames {
		if f.Exit != nil {
			exitCodes = append(exitCodes, *f.Exit)
		}
		if f.Err != "" {
			sawErrorOutput = true
		}
	}
	if len(exitCodes) != 1 {
		t.Fatalf("exit 帧 = %v, want 1 个", exitCodes)
	}
	if exitCodes[0] == 0 {
		t.Error("坏 lock 应当非零退出")
	}
	if !sawErrorOutput {
		t.Error("没有 stderr 帧：guix 的报错没有回流")
	}
}
