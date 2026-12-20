// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

//go:build !unix

package priv

import "os"

// fileOwner: without file owners every file counts as the user's.
func fileOwner(st os.FileInfo) uint32 { return uint32(os.Getuid()) }
