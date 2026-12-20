// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// guix-center-helper is the privileged helper of Guix Center. pkexec or
// sudo runs it as root with one argument, the path of a JSON request
// file; it validates the request against the whitelist (shared with the
// application through internal/priv), runs the command with a minimal
// environment, passes its output through and exits with its status.
// It reads nothing else, writes nothing else and never invokes a shell.
package main

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"os/signal"
	"strconv"
	"strings"
	"sync"
	"syscall"

	"github.com/shinebreaker/guix-center/internal/priv"
)

// version is the helper's version, replaced at build time with
// -ldflags "-X main.version=…".
var version = "0.1.0"

const usage = `用法: guix-center-helper [--version] (run <request.json> | serve)

run 以 root 运行 GUI 写入的单个请求文件；serve 常驻：从 stdin 逐行读
JSON 请求，经 stdout 回送行帧与退出码，直到收到 quit 或 stdin 关闭。
请求只含命令与路径，由白名单校验。`

func main() {
	args := os.Args[1:]
	if len(args) == 1 {
		switch args[0] {
		case "--version", "-V":
			fmt.Println("guix-center-helper " + version)
			return
		case "--help", "-h":
			fmt.Fprintln(os.Stderr, usage)
			os.Exit(0)
		case "serve":
			serve(os.Stdin, os.Stdout)
			return
		}
	}
	path, ok := requestPath(args)
	if !ok {
		fmt.Fprintln(os.Stderr, usage)
		os.Exit(2)
	}
	if err := run(path); err != nil {
		fmt.Fprintln(os.Stderr, "guix-center-helper:", err)
		os.Exit(126)
	}
}

// requestPath accepts "run <file>" and the bare "<file>" the earlier
// pkexec command line used.
func requestPath(args []string) (string, bool) {
	switch len(args) {
	case 1:
		if args[0] == "" || args[0] == "run" || strings.HasPrefix(args[0], "-") {
			return "", false
		}
		return args[0], true
	case 2:
		if args[0] == "run" && args[1] != "" {
			return args[1], true
		}
	}
	return "", false
}

func run(requestPath string) error {
	if err := checkOwner(requestPath); err != nil {
		return err
	}
	req, err := priv.ParseRequest(requestPath)
	if err != nil {
		return err
	}
	if err := req.Validate(); err != nil {
		return err
	}
	// Signals from the terminal group reach us and the child alike; a
	// cancelled job is interrupted from the client side.
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()
	cmd := execRequest(ctx, req)
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	err = cmd.Run()
	var exit *exec.ExitError
	if errors.As(err, &exit) {
		os.Exit(exit.ExitCode())
	}
	return err
}

// execRequest 按请求构造命令：最小环境，白名单环境变量经 Validate
// 过滤后转发——这是 GUIX_CONFIG_ROOT 穿过特权边界到达配置求值的唯一
// 通道。run 与 serve 共用同一份构造，两条路径的行为没有差别。
func execRequest(ctx context.Context, req priv.Request) *exec.Cmd {
	cmd := exec.CommandContext(ctx, req.Argv[0], req.Argv[1:]...)
	cmd.Dir = req.Dir
	cmd.Env = []string{
		"HOME=/root",
		"PATH=/run/current-system/profile/bin:/usr/bin:/bin",
		"LC_ALL=C",
		"GUIX_LOCPATH=/run/current-system/profile/lib/locale",
		"XDG_CACHE_HOME=/root/.cache",
	}
	cmd.Env = append(cmd.Env, req.Env...)
	cmd.Stdin = nil
	return cmd
}

// serve 是常驻模式：stdin 每行一个 JSON 请求（{"argv":[…],"dir":…,"env":[…]}
// 或 {"quit":true}），stdout 每行一个帧（{"out":"…"}/{"err":"…"} 为输出行，
// {"exit":N} 收尾，{"error":"…"} 为请求本身被拒）。stdout 自此只承载帧，
// 诊断信息全走 stderr。请求经同一份白名单校验，与 run 没有差别。
func serve(in io.Reader, out io.Writer) {
	enc := json.NewEncoder(out)
	send := func(frame serveFrame) {
		_ = enc.Encode(frame) // stdout 断开时进程随 stdin 关闭退出
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()
	scanner := bufio.NewScanner(in)
	scanner.Buffer(make([]byte, 64<<10), 1<<20)
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" {
			continue
		}
		var msg serveMessage
		if err := json.Unmarshal([]byte(line), &msg); err != nil {
			send(serveFrame{Error: "请求不是有效的 JSON"})
			continue
		}
		if msg.Quit {
			return
		}
		req := priv.Request{Argv: msg.Argv, Dir: msg.Dir, Env: msg.Env}
		if err := req.Validate(); err != nil {
			send(serveFrame{Error: err.Error()})
			continue
		}
		serveRun(ctx, req, send)
	}
}

// serveRun 跑一条 serve 请求：stdout 与 stderr 逐行转为帧，互不穿插
// 靠同一 goroutine 组串行收进 channel。exit 帧带退出码，命令根本没
// 跑起来时 error 帧说明原因。
func serveRun(ctx context.Context, req priv.Request, send func(serveFrame)) {
	cmd := execRequest(ctx, req)
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		send(serveFrame{Error: err.Error()})
		return
	}
	stderr, err := cmd.StderrPipe()
	if err != nil {
		send(serveFrame{Error: err.Error()})
		return
	}
	if err := cmd.Start(); err != nil {
		send(serveFrame{Error: err.Error()})
		return
	}
	lines := make(chan serveFrame, 64)
	var wg sync.WaitGroup
	pump := func(r io.Reader, stream string) {
		defer wg.Done()
		sc := bufio.NewScanner(r)
		sc.Buffer(make([]byte, 64<<10), 1<<20)
		for sc.Scan() {
			frame := serveFrame{Out: sc.Text()}
			if stream == "err" {
				frame = serveFrame{Err: sc.Text()}
			}
			select {
			case lines <- frame:
			case <-ctx.Done():
				return
			}
		}
	}
	wg.Add(2)
	go pump(stdout, "out")
	go pump(stderr, "err")
	go func() {
		wg.Wait()
		close(lines)
	}()
	for frame := range lines {
		send(frame)
	}
	err = cmd.Wait()
	code := 0
	if err != nil {
		var exit *exec.ExitError
		if errors.As(err, &exit) {
			code = exit.ExitCode()
		} else {
			send(serveFrame{Error: err.Error()})
			return
		}
	}
	send(serveFrame{Exit: &code})
}

// serveMessage 是 stdin 上的一条请求。
type serveMessage struct {
	Argv []string `json:"argv"`
	Dir  string   `json:"dir"`
	Env  []string `json:"env"`
	Quit bool     `json:"quit"`
}

// serveFrame 是 stdout 上的一帧：输出行、退出码或请求级错误，三者只居其一。
type serveFrame struct {
	Out   string `json:"out,omitempty"`
	Err   string `json:"err,omitempty"`
	Exit  *int   `json:"exit,omitempty"`
	Error string `json:"error,omitempty"`
}

// callerUIDs are the variables pkexec and sudo set to the invoking
// user's uid.
var callerUIDs = []string{"PKEXEC_UID", "SUDO_UID"}

// checkOwner refuses a request file that the invoking user does not
// own, or that anyone but them can write: the path comes from the
// command line, and the file's content decides what runs as root.
func checkOwner(path string) error {
	st, err := os.Stat(path)
	if err != nil {
		return err
	}
	if !st.Mode().IsRegular() {
		return errors.New("请求不是普通文件: " + path)
	}
	if st.Mode().Perm()&0o022 != 0 {
		return errors.New("请求文件可被其他用户写入: " + path)
	}
	for _, name := range callerUIDs {
		value := os.Getenv(name)
		if value == "" {
			continue
		}
		uid, err := strconv.ParseUint(value, 10, 32)
		if err != nil {
			return errors.New(name + " 不是有效的 uid: " + value)
		}
		if owner(st) != uint32(uid) {
			return errors.New("请求文件不属于 " + name + "=" + value)
		}
	}
	return nil
}
