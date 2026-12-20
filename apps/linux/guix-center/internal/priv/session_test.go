// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package priv

import (
	"bytes"
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// fakeHelper 写一个会说 serve 协议的假助手：读到 quit 退出，
// argv 含 "fail-output" 时回流一行 err 与退出码 1，否则回流一行 out
// 与退出码 0。它不执行任何真实命令——协议层的客户端行为不需要 root。
func fakeHelper(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	path := filepath.Join(dir, "guix-center-helper")
	script := `#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *\"quit\":true*) exit 0;;
    *fail-output*)
      echo '{"err":"download failed x.deb"}'
      echo '{"exit":1}';;
    *error-frame*)
      echo '{"error":"guix rm: 不在白名单"}';;
    *sleep-forever*)
      echo '{"out":"started"}'
      sleep 3600 &
      wait;;
    *)
      echo '{"out":"ran ok"}'
      echo '{"exit":0}';;
  esac
done
exit 0
`
	if err := os.WriteFile(path, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	return path
}

// directSession 绕过 pkexec/sudo 直接对 fake helper 开会话：
// 协议行为与被提升包装完全无关。
func directSession(t *testing.T, helper string) *session {
	t.Helper()
	s, err := openDirectSession(helper)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(s.close)
	return s
}

func TestSessionRunSuccess(t *testing.T) {
	s := directSession(t, fakeHelper(t))
	var out bytes.Buffer
	res, err := s.run(context.Background(), Request{Argv: []string{"anything"}}, &out)
	if err != nil {
		t.Fatal(err)
	}
	if res.ExitCode != 0 {
		t.Errorf("exit = %d, want 0", res.ExitCode)
	}
	if !strings.Contains(out.String(), "ran ok") {
		t.Errorf("输出没有回流: %q", out.String())
	}
}

func TestSessionRunFailureOutput(t *testing.T) {
	s := directSession(t, fakeHelper(t))
	var out bytes.Buffer
	res, _ := s.run(context.Background(), Request{Argv: []string{"fail-output"}}, &out)
	if res.ExitCode != 1 {
		t.Errorf("exit = %d, want 1", res.ExitCode)
	}
	if !strings.Contains(out.String(), "download failed") {
		t.Errorf("stderr 行没有回流: %q", out.String())
	}
}

// 助手的 error 帧是请求被拒，不是会话死亡：错误带原因、可识别，且同一
// 会话的下一条命令照常执行。
func TestSessionErrorFrameKeepsSession(t *testing.T) {
	s := directSession(t, fakeHelper(t))
	res, err := s.run(context.Background(), Request{Argv: []string{"error-frame"}}, nil)
	if err == nil || !RequestRejected(err) {
		t.Fatalf("err = %v, want a rejection", err)
	}
	if !strings.Contains(err.Error(), "不在白名单") {
		t.Errorf("错误丢了助手给的原因: %v", err)
	}
	if res.ExitCode != 126 {
		t.Errorf("exit = %d, want 126", res.ExitCode)
	}
	res, err = s.run(context.Background(), Request{Argv: []string{"anything"}}, nil)
	if err != nil || res.ExitCode != 0 {
		t.Errorf("拒绝之后的命令: err=%v exit=%d", err, res.ExitCode)
	}
}

func TestSessionSequentialCommands(t *testing.T) {
	s := directSession(t, fakeHelper(t))
	// 多条命令复用同一会话：串行锁下先后完成，帧不串台。
	for i := 0; i < 5; i++ {
		var out bytes.Buffer
		res, err := s.run(context.Background(), Request{Argv: []string{"anything"}}, &out)
		if err != nil || res.ExitCode != 0 {
			t.Fatalf("第 %d 条: err=%v exit=%d", i, err, res.ExitCode)
		}
	}
}

func TestSessionCancelAbandonsSession(t *testing.T) {
	s := directSession(t, fakeHelper(t))
	ctx, cancel := context.WithCancel(context.Background())
	go func() {
		// 命令输出第一行后取消——sleep-forever 永远不会自己结束。
		time.Sleep(150 * time.Millisecond)
		cancel()
	}()
	_, err := s.run(ctx, Request{Argv: []string{"sleep-forever"}}, nil)
	if !errors.Is(err, errs.ErrCancelled) {
		t.Errorf("err = %v, want ErrCancelled", err)
	}
	// 取消的会话已死：后续命令立即报会话结束，不再写僵尸管道。
	if _, err := s.run(context.Background(), Request{Argv: []string{"anything"}}, nil); err == nil {
		t.Error("已放弃的会话还接受命令")
	}
}

func TestSessionCloseIsIdempotent(t *testing.T) {
	s := directSession(t, fakeHelper(t))
	s.close()
	s.close() // 第二次不 panic 不阻塞
}

func TestViaOf(t *testing.T) {
	if viaOf("sudo") != viaPassword || viaOf("/usr/bin/sudo") != viaPassword {
		t.Error("sudo 应当识别为 password")
	}
	if viaOf("/usr/bin/pkexec") != viaPolkit {
		t.Error("pkexec 应当识别为 polkit")
	}
}

// sudoGate 写一个挑剔的假 sudo：只有密码 correct-horse 能通过 -v
// 验票，其余回答 sudo 风格的报错。它把验票次数写进 tries 文件。
func sudoGate(t *testing.T) (sudo, triesFile string) {
	t.Helper()
	dir := t.TempDir()
	triesFile = filepath.Join(dir, "tries")
	sudo = filepath.Join(dir, "sudo")
	script := `#!/bin/sh
verify=0
while [ $# -gt 0 ]; do
  case "$1" in
    -v) verify=1; shift;;
    --) shift; break;;
    *) shift;;
  esac
done
if [ "$verify" = 1 ]; then
  echo x >> "` + triesFile + `"
  IFS= read -r pw
  if [ "$pw" = correct-horse ]; then exit 0; fi
  echo "sudo: sorry, try again" >&2
  exit 1
fi
exec "$@"
`
	if err := os.WriteFile(sudo, []byte(script), 0o755); err != nil {
		t.Fatal(err)
	}
	return sudo, triesFile
}

func countTries(t *testing.T, triesFile string) int {
	t.Helper()
	data, err := os.ReadFile(triesFile)
	if err != nil {
		return 0
	}
	return len(strings.Fields(string(data)))
}

func TestSessionWrongPasswordRetries(t *testing.T) {
	sudo, triesFile := sudoGate(t)
	answers := []string{"nope", "also-nope", "correct-horse"}
	asked := 0
	c := &Client{
		HelperPath: fakeHelper(t),
		Mode:       Password,
		SudoPath:   sudo,
		Ask: func(ctx context.Context, p Prompt) (string, error) {
			answer := answers[asked]
			asked++
			return answer, nil
		},
	}
	s, err := c.OpenSession(context.Background())
	if err != nil {
		t.Fatalf("第三次密码正确应当开会话: %v", err)
	}
	s.Close()
	if asked != 3 {
		t.Errorf("问了 %d 次密码, want 3", asked)
	}
	if got := countTries(t, triesFile); got != 3 {
		t.Errorf("验票 %d 次, want 3", got)
	}
}

func TestSessionWrongPasswordGivesUp(t *testing.T) {
	sudo, _ := sudoGate(t)
	c := &Client{
		HelperPath: fakeHelper(t),
		Mode:       Password,
		SudoPath:   sudo,
		Ask: func(ctx context.Context, p Prompt) (string, error) {
			return "always-wrong", nil
		},
	}
	_, err := c.OpenSession(context.Background())
	if !errors.Is(err, errs.ErrElevationDenied) {
		t.Errorf("err = %v, want ErrElevationDenied", err)
	}
}
