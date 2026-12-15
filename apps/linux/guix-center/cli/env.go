// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package cli

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/signal"
	"strings"
	"sync"
	"syscall"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/cmdline"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// 命令行专用的哨兵：退出码的分派读它们。
var (
	errElevation   = errors.New("提权失败")
	errInterrupted = errors.New("被 SIGINT 打断")
	errTerminated  = errors.New("被 SIGTERM 打断")
	errDeclined    = errors.New("用户取消")
)

// env 是命令行一侧的运行环境：输出落点。测试用缓冲区替换。
type env struct {
	out      io.Writer
	errOut   io.Writer
	pluginID string // 插件入口时经 dispatch 接力：动作命令是临时构造的
	treeMode string // 构建树显示模式：auto（默认）、always、never
	term     *treeTerminal
}

// openApp 打开仓库的命令行侧 App：作业输出流进终端，代理与 git
// 环境进非特权作业，密码经终端问答。打开失败是作业级失败（1）。
func (e *env) openApp(p cmdline.Parsed) (*app.App, error) {
	a := app.New()
	mode := e.treeMode
	if mode == "" {
		mode = "auto"
	}
	term := newTreeTerminal(e.out, mode)
	e.term = term
	a.Output = term
	a.JobEnv = jobEnv(os.Environ())
	// 助手与 sudo 的路径覆盖是发行与测试的接缝：打包把助手放在
	// 二进制旁边时它们为空，测试指向伪造程序。
	a.PrivHelper = os.Getenv("GUIX_CENTER_HELPER")
	a.PrivSudo = os.Getenv("GUIX_CENTER_SUDO")
	a.Notify = func(ev app.Event) {
		switch ev.Kind {
		case app.PasswordNeeded:
			// emit 从作业 goroutine 同步调用；密码问答必须异步，
			// 否则 askPassword 等应答的正是这个 goroutine，死锁。
			go e.answerPassword(a)
		case app.JobTree:
			term.OnTree(ev.ID, ev.Tree)
		case app.JobDone:
			term.OnDone(ev.ID)
		}
	}
	if err := a.OpenHeadless(p.Str("repo")); err != nil {
		return nil, fmt.Errorf("打开配置仓库: %w", err)
	}
	return a, nil
}

// jobEnv 挑出要带进非特权作业的变量：代理与 Git 的配置覆盖。特权
// 命令的白名单不收它们，进不去。
func jobEnv(environ []string) []string {
	keep := []string{
		"http_proxy", "https_proxy", "all_proxy", "no_proxy",
		"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
	}
	var out []string
	for _, kv := range environ {
		key, _, _ := strings.Cut(kv, "=")
		if strings.HasPrefix(key, "GIT_CONFIG_") {
			out = append(out, kv)
			continue
		}
		for _, name := range keep {
			if key == name {
				out = append(out, kv)
				break
			}
		}
	}
	return out
}

// answerPassword 应答最旧的密码请求：直接读 /dev/tty，不经 stdin，
// 管道喂命令行的场景也能问。终端不可用或读错视为拒绝。
func (e *env) answerPassword(a *app.App) {
	req := a.PasswordRequest()
	if req == nil {
		return
	}
	fmt.Fprintf(e.errOut, "需要密码以运行特权命令: %s\n", strings.Join(req.Argv, " "))
	if req.Reason != "" {
		fmt.Fprintf(e.errOut, "（polkit 不可用：%s）\n", req.Reason)
	}
	password, err := readPassword(e.errOut)
	if err != nil {
		fmt.Fprintf(e.errOut, "读密码失败: %v\n", err)
	}
	a.AnswerPassword(req, password)
}

// signals 把 SIGINT/SIGTERM 接到作业的取消上：第一个信号取消作业
// （子进程组收到 SIGINT），第二个直接退，用户连按 Ctrl-C 时不等
// 宽限期。
type signals struct {
	ctx    context.Context
	stop   func()
	mu     sync.Mutex
	which  os.Signal
	cancel context.CancelFunc
}

func newSignals() *signals {
	ctx, cancel := context.WithCancel(context.Background())
	s := &signals{ctx: ctx, cancel: cancel}
	ch := make(chan os.Signal, 2)
	signal.Notify(ch, os.Interrupt, syscall.SIGTERM)
	s.stop = func() { signal.Stop(ch) }
	go func() {
		sig := <-ch
		s.mu.Lock()
		s.which = sig
		s.mu.Unlock()
		cancel()
		<-ch
		os.Exit(130)
	}()
	return s
}

// confirmTTY asks a yes/no question on the controlling terminal and
// reports whether the answer is affirmative. It is a variable so tests
// can answer without a terminal.
var confirmTTY = func(prompt string) (bool, error) {
	tty, err := os.OpenFile("/dev/tty", os.O_RDWR, 0)
	if err != nil {
		return false, fmt.Errorf("打不开 /dev/tty: %w", err)
	}
	defer tty.Close()
	fmt.Fprint(tty, prompt)
	line, err := bufio.NewReader(tty).ReadString('\n')
	if err != nil && line == "" {
		return false, err
	}
	answer := strings.ToLower(strings.TrimSpace(line))
	return answer == "y" || answer == "yes" || answer == "是", nil
}

// closeTree 收尾恢复终端光标；没有树终端时什么都不做。
func (e *env) closeTree() {
	if e.term != nil {
		e.term.Close()
	}
}

// seen 报告第一个到达的信号，没有则为 nil。
func (s *signals) seen() os.Signal {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.which
}

// runJob 在打开的 App 上跑一件准备好的工作并把结局折成命令行
// 错误：退出码非零或出错都算失败，中断与提权被拒换成哨兵供
// 退出码分派。
func (e *env) runJob(a *app.App, spec app.JobSpec) error {
	sig := newSignals()
	defer sig.stop()
	res := a.RunSync(sig.ctx, spec)
	if sig.seen() != nil && errors.Is(res.Err, errs.ErrCancelled) {
		if sig.seen() == syscall.SIGTERM {
			return errTerminated
		}
		return errInterrupted
	}
	if res.Err != nil {
		if errors.Is(res.Err, errs.ErrElevationDenied) {
			return fmt.Errorf("%w: %v", errElevation, res.Err)
		}
		return res.Err
	}
	if res.Code != 0 {
		return fmt.Errorf("命令退出码 %d", res.Code)
	}
	return nil
}
