// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package atomicfile

import (
	"errors"
	"io"
	"os"
	"path/filepath"
	"testing"
)

func TestFailedWritePreservesTarget(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "config.scm")
	if err := WriteFile(path, []byte("base"), 0o600); err != nil {
		t.Fatal(err)
	}
	failure := errors.New("encode failed")
	err := Write(path, 0o600, func(w io.Writer) error {
		if _, err := io.WriteString(w, "partial"); err != nil {
			return err
		}
		return failure
	})
	if !errors.Is(err, failure) {
		t.Fatal(err)
	}
	data, err := os.ReadFile(path)
	if err != nil || string(data) != "base" {
		t.Fatalf("after failure: %q, %v", data, err)
	}
	entries, err := os.ReadDir(dir)
	if err != nil || len(entries) != 1 {
		t.Fatalf("files after failure: %v, %v", entries, err)
	}
}

func TestOverlappingWriters(t *testing.T) {
	path := filepath.Join(t.TempDir(), "index.json")
	ready, release := make(chan struct{}), make(chan struct{})
	done := make(chan error, 1)
	go func() {
		done <- Write(path, 0o600, func(w io.Writer) error {
			close(ready)
			<-release
			_, err := io.WriteString(w, "first")
			return err
		})
	}()
	<-ready
	err := WriteFile(path, []byte("second"), 0o600)
	close(release)
	if firstErr := <-done; err != nil || firstErr != nil {
		t.Fatalf("overlapping writes: %v, %v", firstErr, err)
	}
	data, err := os.ReadFile(path)
	if err != nil || string(data) != "first" {
		t.Fatalf("last rename: %q, %v", data, err)
	}
}
