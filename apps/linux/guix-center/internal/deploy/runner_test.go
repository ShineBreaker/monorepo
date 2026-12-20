// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package deploy

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/exec"
	"github.com/shinebreaker/guix-center/internal/priv"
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

// flakyScript 生成一个前 failCount 次以网络故障失败、之后成功的脚本；
// 状态写在 dir 里的计数文件，跨进程拉取真实执行次数。
func flakyScript(t *testing.T, failCount int, failOutput string) (argv []string, runs func() int32) {
	t.Helper()
	dir := t.TempDir()
	counter := filepath.Join(dir, "runs")
	script := filepath.Join(dir, "flaky.sh")
	content := `#!/bin/sh
n=0
[ -f "` + counter + `" ] && n=$(cat "` + counter + `")
n=$((n+1))
echo "$n" > "` + counter + `"
if [ "$n" -le ` + fmt.Sprint(failCount) + ` ]; then
  echo "` + failOutput + `" >&2
  exit 1
fi
echo done
exit 0
`
	if err := os.WriteFile(script, []byte(content), 0o755); err != nil {
		t.Fatal(err)
	}
	readRuns := func() int32 {
		data, err := os.ReadFile(counter)
		if err != nil {
			return 0
		}
		var n int32
		_, _ = fmt.Sscanf(strings.TrimSpace(string(data)), "%d", &n)
		return n
	}
	return []string{script}, readRuns
}

func TestAdapterRetriesNetworkFailure(t *testing.T) {
	argv, runs := flakyScript(t, 2, `download failed "https://github.com/x/y.deb" 404 "Not Found"`)
	var buf bytes.Buffer
	adapter := NewRunner(&exec.Runner{}, nil).Output(&buf)
	adapter.Retries = 5
	adapter.Backoff = func(int) time.Duration { return 0 }
	out, err := adapter.Run(context.Background(), "构建", t.TempDir(), argv)
	if err != nil {
		t.Fatalf("run: %v", err)
	}
	if n := runs(); n != 3 {
		t.Errorf("runs = %d, want 3 (两次失败后第三次成功)", n)
	}
	if out.ExitCode != 0 {
		t.Errorf("exit = %d, want 0", out.ExitCode)
	}
	if !strings.Contains(buf.String(), "第 1/5 次重试") || !strings.Contains(buf.String(), "第 2/5 次重试") {
		t.Errorf("面板流缺少重试提示:\n%s", buf.String())
	}
}

func TestAdapterNoRetryOnDeterministicFailure(t *testing.T) {
	argv, runs := flakyScript(t, 99, "guix system: error: antigravity: unknown package")
	adapter := NewRunner(&exec.Runner{}, nil).Output(io.Discard)
	adapter.Retries = 5
	adapter.Backoff = func(int) time.Duration { return 0 }
	out, _ := adapter.Run(context.Background(), "构建", t.TempDir(), argv)
	if out.ExitCode == 0 {
		t.Fatal("确定失败的命令应当非零退出")
	}
	if n := runs(); n != 1 {
		t.Errorf("runs = %d, want 1：编译错误不消耗重试预算", n)
	}
}

func TestAdapterRetryBudgetExhausted(t *testing.T) {
	argv, runs := flakyScript(t, 99, "download failed")
	adapter := NewRunner(&exec.Runner{}, nil).Output(io.Discard)
	adapter.Retries = 2
	adapter.Backoff = func(int) time.Duration { return 0 }
	out, _ := adapter.Run(context.Background(), "构建", t.TempDir(), argv)
	if out.ExitCode == 0 {
		t.Fatal("一直失败的命令应当非零退出")
	}
	if n := runs(); n != 3 {
		t.Errorf("runs = %d, want 3：最初一次加两次重试", n)
	}
}

func TestAdapterZeroRetriesDisablesRetry(t *testing.T) {
	argv, runs := flakyScript(t, 99, "download failed")
	adapter := NewRunner(&exec.Runner{}, nil).Output(io.Discard)
	adapter.Retries = 0
	adapter.Backoff = func(int) time.Duration { return 0 }
	out, _ := adapter.Run(context.Background(), "构建", t.TempDir(), argv)
	if out.ExitCode == 0 {
		t.Fatal("失败的命令应当非零退出")
	}
	if n := runs(); n != 1 {
		t.Errorf("runs = %d, want 1：Retries=0 不重试", n)
	}
}

// cancelWriter 在看到重试提示时取消上下文：退避等待必须随之终止，
// 不能等满整个退避才死。
type cancelWriter struct {
	cancel context.CancelFunc
	fired  bool
}

func (w *cancelWriter) Write(p []byte) (int, error) {
	if !w.fired && strings.Contains(string(p), "重试") {
		w.fired = true
		w.cancel()
	}
	return len(p), nil
}

func TestAdapterCancelStopsRetryBackoff(t *testing.T) {
	argv, runs := flakyScript(t, 99, "download failed")
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	cw := &cancelWriter{cancel: cancel}
	adapter := NewRunner(&exec.Runner{}, nil).Output(cw)
	adapter.Retries = 5
	adapter.Backoff = func(int) time.Duration { return time.Hour } // 等得到就完蛋的时长
	_, err := adapter.Run(ctx, "构建", t.TempDir(), argv)
	if err == nil {
		t.Fatal("取消的命令应当返回错误")
	}
	if n := runs(); n != 1 {
		t.Errorf("runs = %d, want 1：退避中取消不再跑第二次", n)
	}
}

// sudoShim 写两个文件：说 serve 协议的假助手，和剥掉 sudo 参数直接
// 执行剩余 argv 的假 sudo。提权包装因此不需要 root 也不需要真 sudo。
func sudoShim(t *testing.T) (helper, sudo string, cleanups *int32) {
	t.Helper()
	dir := t.TempDir()
	helper = filepath.Join(dir, "guix-center-helper")
	helperScript := `#!/bin/sh
echo "$$" >> "` + dir + `/sessions"
while IFS= read -r line; do
  case "$line" in
    *\"quit\":true*) exit 0;;
    *)
      echo '{"out":"ran ok"}'
      echo '{"exit":0}';;
  esac
done
exit 0
`
	if err := os.WriteFile(helper, []byte(helperScript), 0o755); err != nil {
		t.Fatal(err)
	}
	sudo = filepath.Join(dir, "sudo")
	// 模拟验票协议：-v 调用从 stdin 读一行密码，非空即视为正确（exit 0）；
	// 正式会话调用剥掉 -- 直接 exec，不再读 stdin——密码已在验票时缓存。
	sudoScript := `#!/bin/sh
verify=0
args=""
while [ $# -gt 0 ]; do
  case "$1" in
    -v) verify=1; shift;;
    --) shift; break;;
    *) shift;;
  esac
done
if [ "$verify" = 1 ]; then
  IFS= read -r pw
  [ -n "$pw" ] && exit 0
  echo "sudo: sorry, try again" >&2
  exit 1
fi
exec "$@"
`
	if err := os.WriteFile(sudo, []byte(sudoScript), 0o755); err != nil {
		t.Fatal(err)
	}
	return helper, sudo, nil
}

func sessionCount(t *testing.T, dir string) int {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(dir, "sessions"))
	if err != nil {
		return 0
	}
	return len(strings.Fields(string(data)))
}

// fakePrivClient 造一个走密码路径的客户端：假 sudo + 假助手，
// 密码框直接答非空密码，不问用户。
func fakePrivClient(t *testing.T) (*priv.Client, string) {
	t.Helper()
	helper, sudo, _ := sudoShim(t)
	return &priv.Client{
		HelperPath: helper,
		Mode:       priv.Password,
		SudoPath:   sudo,
		Ask: func(ctx context.Context, p priv.Prompt) (string, error) {
			return "fake-password", nil
		},
	}, filepath.Dir(helper)
}

func TestAdapterSessionReusedAcrossCommands(t *testing.T) {
	client, dir := fakePrivClient(t)
	adapter := NewRunner(&exec.Runner{}, client).Output(io.Discard)
	adapter.Backoff = func(int) time.Duration { return 0 }
	guix := whitelistedGuix(t)
	if guix == "" {
		t.Skip("没有白名单认可的 guix")
	}
	// 同一条命令跑三次：会话复用，假助手只启动一次。
	for i := 0; i < 3; i++ {
		// 假助手不执行真实命令——协议层测试只看会话行为，
		// 白名单校验在客户端仍然真实发生，所以 argv 必须合法。
		dir := t.TempDir()
		for _, name := range []string{"channel.lock", "config.scm"} {
			if err := os.WriteFile(filepath.Join(dir, name), []byte("(list)\n"), 0o644); err != nil {
				t.Fatal(err)
			}
		}
		argv := []string{guix, "time-machine", "-C", filepath.Join(dir, "channel.lock"), "--", "system", "reconfigure", filepath.Join(dir, "config.scm")}
		_, _ = adapter.RunPrivileged(context.Background(), "重建系统", dir, argv)
	}
	if n := sessionCount(t, dir); n != 1 {
		t.Errorf("助手启动 %d 次, want 1：会话没有复用", n)
	}
	adapter.CloseSession()
}

func TestAdapterEnsureSessionIdempotent(t *testing.T) {
	client, dir := fakePrivClient(t)
	adapter := NewRunner(&exec.Runner{}, client).Output(io.Discard)
	if err := adapter.EnsureSession(context.Background()); err != nil {
		t.Fatal(err)
	}
	if err := adapter.EnsureSession(context.Background()); err != nil {
		t.Fatal(err)
	}
	if n := sessionCount(t, dir); n != 1 {
		t.Errorf("助手启动 %d 次, want 1：EnsureSession 不是幂等复用", n)
	}
	adapter.CloseSession()
	if adapter.session != nil {
		t.Error("CloseSession 后会话还活着")
	}
}

func TestAdapterElevationCancelFailsOnce(t *testing.T) {
	helper, sudo, _ := sudoShim(t)
	asked := 0
	client := &priv.Client{
		HelperPath: helper,
		Mode:       priv.Password,
		SudoPath:   sudo,
		Ask: func(ctx context.Context, p priv.Prompt) (string, error) {
			asked++
			return "", nil // 用户取消密码框
		},
	}
	adapter := NewRunner(&exec.Runner{}, client).Output(io.Discard)
	if err := adapter.EnsureSession(context.Background()); err == nil {
		t.Fatal("取消密码框应当失败")
	}
	if asked != 1 {
		t.Errorf("密码框问了 %d 次, want 1：失败被缓存不连环弹", asked)
	}
	// 第二次 EnsureSession 命中缓存错误，不再问。
	_ = adapter.EnsureSession(context.Background())
	if asked != 1 {
		t.Errorf("缓存错误后又问了 %d 次", asked-1)
	}
}

// 助手用 error 帧拒绝请求不是会话死亡：不再浪费一次提权退回一次性
// 运行，错误要保留助手给的原因。
func TestAdapterRejectedRequestKeepsSession(t *testing.T) {
	helper, sudo, _ := sudoShim(t)
	dir := filepath.Dir(helper)
	script := `#!/bin/sh
echo "$$" >> "` + dir + `/sessions"
while IFS= read -r line; do
  case "$line" in
    *\"quit\":true*) exit 0;;
    *) echo '{"error":"guix rm: 不在白名单"}';;
  esac
done
exit 0
`
	if err := os.WriteFile(helper, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	client := &priv.Client{
		HelperPath: helper,
		Mode:       priv.Password,
		SudoPath:   sudo,
		Ask: func(context.Context, priv.Prompt) (string, error) {
			return "fake-password", nil
		},
	}
	adapter := NewRunner(&exec.Runner{}, client).Output(io.Discard)
	adapter.Backoff = func(int) time.Duration { return 0 }
	guix := whitelistedGuix(t)
	if guix == "" {
		t.Skip("没有白名单认可的 guix")
	}
	res, err := adapter.RunPrivileged(context.Background(), "垃圾回收", "", []string{guix, "gc", "-C"})
	if err == nil || !strings.Contains(err.Error(), "不在白名单") {
		t.Fatalf("err = %v, want the frame's reason", err)
	}
	if res.ExitCode != 126 {
		t.Errorf("exit = %d, want 126", res.ExitCode)
	}
	if n := sessionCount(t, dir); n != 1 {
		t.Errorf("助手拉起 %d 次, want 1：请求被拒不应退回一次性提权", n)
	}
	adapter.CloseSession()
}
