// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package atomicfile publishes complete files by renaming a sibling temporary file.
package atomicfile

import (
	"crypto/rand"
	"io"
	"io/fs"
	"os"
	"path/filepath"
)

// Write replaces path with the bytes produced by encode. The directory must exist.
// The new file uses perm subject to umask. A failed write leaves path untouched.
func Write(path string, perm fs.FileMode, encode func(io.Writer) error) error {
	name := filepath.Join(filepath.Dir(path), ".guix-center-"+rand.Text())
	f, err := os.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_EXCL, perm)
	if err != nil {
		return err
	}
	defer os.Remove(name)
	if err := encode(f); err != nil {
		f.Close()
		return err
	}
	if err := f.Sync(); err != nil {
		f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	return os.Rename(name, path)
}

// WriteFile replaces path with data under the same contract as Write.
func WriteFile(path string, data []byte, perm fs.FileMode) error {
	return Write(path, perm, func(w io.Writer) error {
		_, err := w.Write(data)
		return err
	})
}
