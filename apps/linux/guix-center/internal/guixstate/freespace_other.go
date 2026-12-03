// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

//go:build !linux

package guixstate

import "fmt"

func freeSpace() (uint64, error) {
	return 0, fmt.Errorf("store free space is only available on Linux")
}
