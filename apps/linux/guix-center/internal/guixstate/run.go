// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixstate

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

func runCommand(ctx context.Context, argv ...string) ([]byte, error) {
	if len(argv) == 0 {
		return nil, fmt.Errorf("空命令")
	}
	if ctx == nil {
		ctx = context.Background()
	}
	cmd := exec.CommandContext(ctx, argv[0], argv[1:]...)
	cmd.Env = append(os.Environ(), "LC_ALL=C")
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	err := cmd.Run()
	if err != nil {
		if ctxErr := ctx.Err(); ctxErr != nil {
			return nil, ctxErr
		}
		msg := strings.TrimSpace(stderr.String())
		if msg != "" {
			return nil, fmt.Errorf("%s: %w: %s", strings.Join(argv, " "), err, msg)
		}
		return nil, fmt.Errorf("%s: %w", strings.Join(argv, " "), err)
	}
	return stdout.Bytes(), nil
}

func guixBinary() string {
	if path := GuixPath(); path != "" {
		return path
	}
	return "guix"
}

func guixPath() string {
	current := ""
	if home, err := os.UserHomeDir(); err == nil {
		current = filepath.Join(home, ".config", "guix", "current", "bin", "guix")
	}
	return resolveGuixPath(current, exec.LookPath)
}

func resolveGuixPath(current string, lookPath func(string) (string, error)) string {
	if current != "" {
		if info, err := os.Stat(current); err == nil && !info.IsDir() && info.Mode()&0o111 != 0 {
			return current
		}
	}
	if path, err := lookPath("guix"); err == nil {
		return path
	}
	return ""
}
