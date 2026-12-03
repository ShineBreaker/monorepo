// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package bundle expands a config entry file into the single file that
// guix stores as a generation's configuration.scm: every (load "x.scm")
// line is replaced by the bytes of x, recursively, and nothing else
// changes. use-modules may appear anywhere at the top level in Guile, so
// inlining text is a correct program, and each generation becomes
// complete and self-contained, which is what lets two generations be
// diffed and lets the pending changes be a plain text diff.
package bundle

import (
	"errors"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// ErrLoadCycle says the entry loads a file that loads itself.
var ErrLoadCycle = errors.New("load 形成循环")

// Options control an expansion.
type Options struct {
	Entry    string // absolute path of the entry file
	MaxDepth int    // 64 when 0; a deeper load chain is an error
}

// Result is one expansion.
type Result struct {
	Bytes []byte   // the expanded file
	Files []string // the entry and the files it loaded, relative to the entry's directory, in order of first appearance, without repeats
	Loads int      // the (load …) lines expanded
}

// Expand reads the entry and returns its expansion. A (load "…") whose
// file is missing is ErrNotFound naming the path; a relative load path
// resolves against the directory of the file that loads it, as Guile
// does. A load that is commented out, or inside a string, is left alone.
func Expand(opts Options) (*Result, error) { return nil, errs.ErrNotImplemented }

// Destination is where the expanded file goes for a repository: the
// directory the entry's relative paths assume (tmp/ by convention) and
// the file name. It is decided by the caller and passed in; the package
// only computes it.
type Destination struct {
	Dir  string // absolute
	Name string // "config.scm"
}

// DefaultDestination returns <repo>/tmp/config.scm for an entry at
// <repo>/config.scm, so that the relative local-file paths written
// against tmp/ keep working.
func DefaultDestination(entry string) Destination { return Destination{} }

// Write writes the expansion to dir/name atomically and returns its path.
func Write(dir, name string, content []byte) (string, error) { return "", errs.ErrNotImplemented }
