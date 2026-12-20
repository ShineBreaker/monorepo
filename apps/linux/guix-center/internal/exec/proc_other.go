// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

//go:build !unix

package exec

import "syscall"

// Without process groups (not a target of Guix Center) the child is
// started as it is and an interruption reaches nothing.
func newProcessGroup() *syscall.SysProcAttr { return nil }

func interruptGroup(pid int) {}

func terminateGroup(pid int) {}
