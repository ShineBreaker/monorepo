// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

//go:build linux

package guixstate

import (
	"fmt"
	"syscall"
)

func freeSpace() (uint64, error) {
	var stat syscall.Statfs_t
	if err := syscall.Statfs("/gnu/store", &stat); err != nil {
		return 0, fmt.Errorf("statfs /gnu/store: %w", err)
	}
	return uint64(stat.Bavail) * uint64(stat.Bsize), nil
}
