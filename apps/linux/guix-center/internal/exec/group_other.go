// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

//go:build !linux

package exec

import (
	"os"
	"time"
)

func waitForGroupLeader(pid int) bool                                    { return false }
func scheduleGroupTermination(p *os.Process, delay time.Duration) func() { return nil }
