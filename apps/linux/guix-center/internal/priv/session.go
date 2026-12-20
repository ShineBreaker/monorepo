// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package priv

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	osexec "os/exec"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// session 是一次提权拉起的常驻 root 助手：pkexec 或 sudo 只在启动时
// 问一次，之后整批命令复用同一个进程——跨过重试、跨过比 polkit 与
// sudo 的凭证缓存都长得多的构建，不会再问第二次。助手经 stdin 收
// JSON 请求、stdout 回帧，协议与 cmd/guix-center-helper 的 serve 对应。
type session struct {
	cmd    *osexec.Cmd
	stdin  io.WriteCloser
	frames *bufio.Reader
	mu     sync.Mutex // 请求-响应严格串行：一条命令跑完才发下一条
	via    string
	done   chan error  // 进程退出时收到 Wait 的结果
	dead   atomic.Bool // 进程已死或会话已被放弃
}

// serveMessage 与 serveFrame 是助手协议的客户端镜像，字段保持一致。
type serveMessage struct {
	Argv []string `json:"argv"`
	Dir  string   `json:"dir"`
	Env  []string `json:"env"`
	Quit bool     `json:"quit"`
}

type serveFrame struct {
	Out   string `json:"out,omitempty"`
	Err   string `json:"err,omitempty"`
	Exit  *int   `json:"exit,omitempty"`
	Error string `json:"error,omitempty"`
}

// errRequestRejected marks an error frame: the helper refused the request
// itself before running anything. The session process is healthy, so the
// caller must not discard it and must not retry as a one-shot.
var errRequestRejected = errors.New("特权请求被助手拒绝")

// OpenSession 一次性提权拉起常驻助手。提权路径与单次 Run 相同：
// polkit 优先，Mode Password 或没有 polkit 时走 sudo 密码框。认证失败
// 不留任何进程。返回的会话不属于任何单条命令，调用方负责 Close。
func (c *Client) OpenSession(ctx context.Context) (*Session, error) {
	s, err := c.openSession(ctx)
	if err != nil {
		return nil, err
	}
	return &Session{s}, nil
}

// openDirectSession 对 helper 直接开会话，不经过 pkexec/sudo——
// 测试协议行为用，生产路径永远走 openSession 的提权包装。
func openDirectSession(helper string) (*session, error) {
	cmd := osexec.Command(helper, "serve")
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	cmd.Stderr = nil
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	s := &session{
		cmd:    cmd,
		stdin:  stdin,
		frames: bufio.NewReader(stdout),
		via:    viaPassword,
		done:   make(chan error, 1),
	}
	go func() {
		err := cmd.Wait()
		s.dead.Store(true)
		s.done <- err
	}()
	return s, nil
}

func (c *Client) openSession(ctx context.Context) (*session, error) {
	helper := c.HelperPath
	if helper == "" {
		helper = helperPath()
	}
	// 与 run 同一道预检：助手不在时 pkexec/sudo 的原始报错
	// （"Error accessing …"）不说明原因，这里先给出可读诊断。
	if st, err := os.Stat(helper); err != nil || !st.Mode().IsRegular() {
		return nil, fmt.Errorf("找不到特权助手 %s：它应该与主程序在同一目录（开发构建需同时编译 cmd/guix-center-helper）", helper)
	}
	argv, secret, err := c.elevationCommand(ctx, helper)
	if err != nil {
		return nil, err
	}
	cmd := osexec.Command(argv[0], argv[1:]...)
	// 不用 CommandContext：ctx 只是启动窗口的约束，会话的寿命归
	// Close 管。启动本身用 goroutine + 轮询覆盖 ctx。
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return nil, err
	}
	// serve 的 stdout 只承载帧；pkexec/sudo 自己的报错走 stderr，
	// 启动失败时它是唯一的诊断来源。
	var stderrBuf lockedLines
	cmd.Stderr = &stderrBuf
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	s := &session{
		cmd:    cmd,
		stdin:  stdin,
		frames: bufio.NewReader(stdout),
		via:    viaOf(argv[0]),
		done:   make(chan error, 1),
	}
	go func() {
		err := cmd.Wait()
		s.dead.Store(true)
		s.done <- err
	}()
	if secret != nil {
		// sudo -S 从 stdin 读密码读到换行为止；密码独占一行，
		// 其后的字节才是 serve 协议，两行互不粘连。
		line := append([]byte(secret), '\n')
		if _, err := stdin.Write(line); err != nil {
			s.kill()
			return nil, fmt.Errorf("写入提权密码: %w", err)
		}
		for i := range line {
			line[i] = 0
		}
	}
	// 启动即失败（密码错误、pkexec 被拒、助手不存在）的表现是进程
	// 立刻退出；给它一点时间露出死相，启动错误才能带诊断回去。
	// polkit 弹窗等用户操作的时间不在这条路径上：agent 不可用时
	// pkexec 立即失败，agent 在则启动本来就快。
	deadline := time.Now().Add(300 * time.Millisecond)
	for time.Now().Before(deadline) {
		if s.dead.Load() {
			if text := strings.TrimSpace(stderrBuf.String()); text != "" {
				return nil, fmt.Errorf("提权会话启动失败: %s", firstLine(text))
			}
			return nil, errors.New("提权会话启动失败：进程立即退出")
		}
		if ctx.Err() != nil {
			s.kill()
			return nil, errs.ErrCancelled
		}
		time.Sleep(10 * time.Millisecond)
	}
	return s, nil
}

func firstLine(text string) string {
	if i := strings.IndexByte(text, '\n'); i >= 0 {
		return text[:i]
	}
	return text
}

// elevationCommand 决定用什么拉起 serve：polkit 可用就 pkexec，
// 否则 sudo 密码。返回 argv 与要喂给 sudo 的密码（polkit 路径为 nil）。
// sudo 路径的密码只问一次；密码错误时进程启动即死，错误密码的重问
// 由调用方的整体重试覆盖，不在这里循环。
func (c *Client) elevationCommand(ctx context.Context, helper string) (argv []string, secret []byte, err error) {
	sudo := c.SudoPath
	if sudo == "" {
		sudo = "sudo"
	}
	if c.Mode == Password {
		return c.sudoSessionCommand(ctx, sudo, helper)
	}
	pkexec, lookErr := osexec.LookPath(pkexecName)
	if lookErr != nil {
		if c.Mode == Polkit || c.Ask == nil {
			return nil, nil, &polkitFailure{reason: "找不到 pkexec"}
		}
		return c.sudoSessionCommand(ctx, sudo, helper)
	}
	return []string{pkexec, "--disable-internal-agent", helper, "serve"}, nil, nil
}

// sudoSessionCommand 先把密码喂给 sudo -v 验票：-v 只刷新凭证不执行
// 命令，密码错误当场败露且能带 sudo 自己的报错回去。验票通过后
// 凭证已缓存，正式会话的 sudo 不再读 stdin，协议帧从第一行起就是
// 干净的 JSON。若直接把密码写在会话 stdin 第一行，凭证恰好还在
// 缓存期时 sudo 不读它，密码会被 helper 当成第一条协议帧。
func (c *Client) sudoSessionCommand(ctx context.Context, sudo, helper string) ([]string, []byte, error) {
	if c.Ask == nil {
		return nil, nil, fmt.Errorf("%w: 需要密码但没有密码框", errs.ErrElevationDenied)
	}
	// 与一次性提权一致的三次机会：密码错误重新问，取消即终。
	prompt := Prompt{Argv: []string{helper, "serve"}, Reason: "常驻提权会话：一次密码覆盖整批特权命令"}
	for try := 0; try < passwordTries; try++ {
		pw, err := c.Ask(ctx, prompt)
		if err != nil {
			return nil, nil, err
		}
		if pw == "" {
			return nil, nil, fmt.Errorf("%w: 密码框已取消", errs.ErrElevationDenied)
		}
		err = validateSudoPassword(ctx, sudo, pw)
		if err == nil {
			return []string{sudo, "--", helper, "serve"}, nil, nil
		}
		if errors.Is(err, errs.ErrCancelled) {
			return nil, nil, err
		}
		prompt.Reason = "密码错误，请重试：" + prompt.Reason
	}
	return nil, nil, fmt.Errorf("%w: 三次密码都未通过验证", errs.ErrElevationDenied)
}

// validateSudoPassword 用 sudo -v 验票：-S 从 stdin 读密码，-k 强制
// 忽略已有缓存（否则验证形同虚设），stdin 写完即关，sudo 得不到
// 更多输入时一次失败即终。密码写入用完后立即从内存清除。
func validateSudoPassword(ctx context.Context, sudo, pw string) error {
	cmd := osexec.CommandContext(ctx, sudo, "-S", "-k", "-p", "", "-v")
	cmd.Stdin = strings.NewReader(pw + "\n")
	var stderr bytes.Buffer
	cmd.Stderr = &stderr
	defer clearString(&pw)
	err := cmd.Run()
	if err != nil {
		if ctx.Err() != nil {
			return errs.ErrCancelled
		}
		if text := strings.TrimSpace(stderr.String()); text != "" {
			return fmt.Errorf("%w: %s", errs.ErrElevationDenied, firstLine(text))
		}
		return fmt.Errorf("%w: 密码验证失败", errs.ErrElevationDenied)
	}
	return nil
}

// clearString 尽力清除密码字符串的底层字节：编译器不保证，但栈上
// 的副本总是越少越好。
func clearString(s *string) {
	b := []byte(*s)
	for i := range b {
		b[i] = 0
	}
	*s = ""
}

func viaOf(program string) string {
	if program == "sudo" || strings.HasSuffix(program, "/sudo") {
		return viaPassword
	}
	return viaPolkit
}

// run 经会话跑一条命令：写请求、逐帧回流输出、读到退出帧收尾。
// 进程死了报会话死亡错误。ctx 取消时放弃整个会话——帧流与请求
// 的对应关系已经不可恢复，半死不活的会话比没有会话更危险。
func (s *session) run(ctx context.Context, req Request, out io.Writer) (Result, error) {
	res := Result{Via: s.via, ExitCode: -1}
	if s.dead.Load() {
		err := errors.New("提权会话已结束")
		res.Err = err
		return res, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	msg, err := json.Marshal(serveMessage{Argv: req.Argv, Dir: req.Dir, Env: req.Env})
	if err != nil {
		res.Err = err
		return res, err
	}
	if _, err := s.stdin.Write(append(msg, '\n')); err != nil {
		res.Err = fmt.Errorf("提权会话写入失败: %w", err)
		return res, res.Err
	}
	if out == nil {
		out = io.Discard
	}
	type frameResult struct {
		frame serveFrame
		err   error
	}
	frameCh := make(chan frameResult, 1)
	// 帧读取在独立 goroutine 串行接力：ctx 取消要能即时生效，
	// 阻塞在管道上的读必须让得出来。同一时刻最多一个在飞，
	// 由会话级串行锁保证。
	readNext := func() {
		line, err := s.frames.ReadBytes('\n')
		if err != nil {
			frameCh <- frameResult{err: err}
			return
		}
		var frame serveFrame
		if err := json.Unmarshal(line, &frame); err != nil {
			frameCh <- frameResult{err: fmt.Errorf("会话帧损坏: %w", err)}
			return
		}
		frameCh <- frameResult{frame: frame}
	}
	go readNext()
	for {
		select {
		case <-ctx.Done():
			s.abandon()
			res.Err = errs.ErrCancelled
			return res, res.Err
		case err := <-s.done:
			res.Err = fmt.Errorf("提权会话进程已退出: %v", err)
			return res, res.Err
		case fr := <-frameCh:
			if fr.err != nil {
				res.Err = fmt.Errorf("提权会话读取失败: %w", fr.err)
				return res, res.Err
			}
			switch {
			case fr.frame.Exit != nil:
				res.ExitCode = *fr.frame.Exit
				return res, nil
			case fr.frame.Error != "":
				res.Err = fmt.Errorf("%w: %s", errRequestRejected, fr.frame.Error)
				res.ExitCode = 126
				return res, res.Err
			case fr.frame.Err != "":
				fmt.Fprintln(out, fr.frame.Err)
			default:
				fmt.Fprintln(out, fr.frame.Out)
			}
			go readNext()
		}
	}
}

// abandon 取消路径：杀掉进程并标记死亡。帧流已经错位，
// 这个会话不能再服务任何命令。
func (s *session) abandon() {
	s.dead.Store(true)
	s.kill()
}

func (s *session) kill() {
	if s.cmd.Process != nil {
		_ = s.cmd.Process.Kill()
	}
}

// close 请求助手退出，三秒内不退就杀掉。多次调用安全。
func (s *session) close() {
	if s.dead.Load() {
		return
	}
	s.dead.Store(true)
	quit, _ := json.Marshal(serveMessage{Quit: true})
	_, _ = s.stdin.Write(append(quit, '\n'))
	_ = s.stdin.Close()
	timer := time.AfterFunc(3*time.Second, s.kill)
	defer timer.Stop()
	<-s.done
}

// lockedLines 收集 stderr 供启动失败诊断。
type lockedLines struct {
	mu    sync.Mutex
	lines []string
}

func (b *lockedLines) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	if len(b.lines) >= 20 {
		b.lines = b.lines[1:]
	}
	b.lines = append(b.lines, string(p))
	return len(p), nil
}

func (b *lockedLines) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	var out strings.Builder
	for _, l := range b.lines {
		out.WriteString(l)
	}
	return out.String()
}
