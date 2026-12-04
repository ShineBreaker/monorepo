// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// guix-center-helper is the privileged helper of Guix Center. pkexec or
// sudo runs it as root with one argument, the path of a JSON request
// file; it validates the request against the whitelist (shared with the
// application through internal/priv), runs the command with a minimal
// environment, passes its output through and exits with its status.
// It reads nothing else, writes nothing else and never invokes a shell.
package main

import (
	"context"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"strconv"
	"strings"
	"syscall"

	"github.com/shinebreaker/guix-center/internal/priv"
)

// version is the helper's version, replaced at build time with
// -ldflags "-X main.version=…".
var version = "0.1.0"

const usage = `用法: guix-center-helper [--version] run <request.json>

以 root 运行 GUI 写入的请求文件。请求只含命令与路径，由白名单校验。`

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
	cmd := exec.CommandContext(ctx, req.Argv[0], req.Argv[1:]...)
	cmd.Dir = req.Dir
	cmd.Env = []string{
		"HOME=/root",
		"PATH=/run/current-system/profile/bin:/usr/bin:/bin",
		"LC_ALL=C",
		"GUIX_LOCPATH=/run/current-system/profile/lib/locale",
		"XDG_CACHE_HOME=/root/.cache",
	}
	// 白名单环境变量经 Validate 过滤后转发；这是 GUIX_CONFIG_ROOT
	// 穿过特权边界到达配置求值的唯一通道。
	cmd.Env = append(cmd.Env, req.Env...)
	cmd.Stdin = nil
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	err = cmd.Run()
	var exit *exec.ExitError
	if errors.As(err, &exit) {
		os.Exit(exit.ExitCode())
	}
	return err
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
