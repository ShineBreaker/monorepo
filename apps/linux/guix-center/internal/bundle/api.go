// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package bundle expands literal Guile loads in place for configuration previews.
package bundle

import "errors"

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
func Expand(opts Options) (*Result, error) { return expand(opts) }

// Destination is where the expanded file goes for a repository: the
// directory the entry's relative paths assume (tmp/ by convention) and
// the file name. It is decided by the caller and passed in; the package
// only computes it.
type Destination struct {
	Dir  string // absolute
	Name string // "config.scm"
}

// DefaultDestination returns tmp/<entry name> beside the original entry.
func DefaultDestination(entry string) Destination { return defaultDestination(entry) }

// Write publishes the expansion under dir/name atomically. The destination
// directory itself must be a directory entry, so a symlink cannot redirect a preview.
func Write(dir, name string, content []byte) (string, error) {
	return writeBundle(dir, name, content)
}

// ExpandTree expands in memory over a tree-shaped file set: readFile
// resolves slash paths relative to the entry's directory, with the same
// semantics as the disk expansion. Snapshot trees in a git object store
// expand without touching the filesystem. The entry is its path at the
// tree's root; a missing file from readFile is ErrNotFound.
func ExpandTree(entry string, readFile func(string) ([]byte, error)) (*Result, error) {
	return expandTree(entry, readFile)
}

// HasLoads reports whether data contains at least one top-level literal
// (load "...") form that Expand would inline.
func HasLoads(data []byte) bool { return hasLoads(data) }
