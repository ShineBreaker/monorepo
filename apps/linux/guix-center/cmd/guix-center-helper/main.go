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
	"syscall"

	"github.com/shinebreaker/guix-center/internal/priv"
)

func main() {
	if len(os.Args) != 2 || os.Args[1] == "-h" || os.Args[1] == "--help" {
		fmt.Fprintln(os.Stderr, "用法: guix-center-helper <request.json>")
		os.Exit(2)
	}
	if err := run(os.Args[1]); err != nil {
		fmt.Fprintln(os.Stderr, "guix-center-helper:", err)
		os.Exit(126)
	}
}

func run(requestPath string) error {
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
