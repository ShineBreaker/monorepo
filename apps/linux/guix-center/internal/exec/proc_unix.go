// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

//go:build unix

package exec

import "syscall"

// newProcessGroup puts the child in a process group of its own, so that
// an interruption reaches the child and everything it started, and
// nothing else.
func newProcessGroup() *syscall.SysProcAttr {
	return &syscall.SysProcAttr{Setpgid: true}
}

func interruptGroup(pid int) {
	if pid > 0 {
		_ = syscall.Kill(-pid, syscall.SIGINT)
	}
}

func terminateGroup(pid int) {
	if pid > 0 {
		_ = syscall.Kill(-pid, syscall.SIGTERM)
	}
}
