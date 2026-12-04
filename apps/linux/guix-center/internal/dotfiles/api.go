// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package dotfiles models the GNU Stow packages of a dotfiles repository
// and deploys them into $HOME. It scans the stow directory once per call,
// derives the home path of every deployable file from the package's own
// file list (it never walks $HOME), and runs stow for the two write
// actions as a subprocess with LC_ALL=C.
//
// The rules below are the ones the live repository uses
// (~/Projects/dotfiles/guix/Guix-configs/dotfiles); they were checked
// against the trees there and against GNU Stow 2.4.1 itself, and where
// blue's blueprint.md differs the live tree wins:
//
//   - A package is a directory holding .stow-package. Nothing else makes
//     a directory a package: the marker is explicit so that dot clutter
//     does not create false packages and an empty package is still seen.
//   - A directory without the marker is a grouping container; its
//     marked children one level down are packages named "group/child".
//     stow itself is always called with the group as --dir and the child
//     as the single package name, because GNU Stow takes one level only.
//   - .stow-folding opts the package into directory folding; without it
//     stow runs with --no-folding so that application state written into
//     a target directory cannot leak into the repository.
//   - .stow-local-ignore, when present in the package root, replaces the
//     ignore list entirely: the built-in one, or ~/.stow-global-ignore.
//     The top-level ignore file itself is never deployed. A nested
//     .stow-local-ignore is an ordinary file and is deployed.
//   - The package root's marker files are never deployed: blue's stow
//     always passes --ignore=\.stow-(folding|package)$.
//
// A dot directory inside a package that is not one of the three markers
// is not a rule. tools/secrets carries an empty .stow-overlay directory
// that nothing reads; it is treated like any other directory and, being
// empty, contributes no link.
//
// The dotfiles root passed to Scan is the stow directory itself, that is
// <repo>/dotfiles/mutable in a Guix configuration repository, not the
// repository root; DefaultRoot resolves it from the repository root.
package dotfiles

import "errors"

// Marker files of the stow rules.
const (
	MarkerPackage = ".stow-package" // declares the directory a stow package
	MarkerFolding = ".stow-folding" // opts the package into directory folding
	MarkerIgnore  = ".stow-local-ignore"
)

// ErrConflict says stow would have to overwrite something in home that it
// does not own. *ConflictError unwraps to it and lists the paths.
var ErrConflict = errors.New("$HOME 中已有 stow 不拥有的文件")

// State is the result of one scan: the stow directory that was read and
// its packages, sorted by name.
type State struct {
	Root     string    // absolute path of the stow directory
	Packages []Package // sorted by Name
}

// Package is one stow package and how much of it reached home.
type Package struct {
	Name      string   // stow package name, "group/child" for a grouped package
	Group     string   // grouping container, "" for a top-level package
	Path      string   // absolute path of the package directory
	Markers   []string // marker files present in the package root, sorted
	Folding   bool     // .stow-folding is present, so stow runs without --no-folding
	Links     []Link   // home symlinks into this package, sorted by HomePath
	Files     []File   // deployable files and their state, sorted by Rel
	Missing   []string // absolute home paths that should exist but do not, sorted
	Conflicts []string // absolute home paths that block stow, sorted
	Complete  bool     // every deployable file is linked correctly
	Partial   bool     // some deployable files are linked and some are not
}

// Link is one symlink in home that points into the package. A folded
// package has one Link for the folded directory and the files underneath
// are covered by it.
type Link struct {
	HomePath  string // absolute path of the symlink
	RelTarget string // the target exactly as stored in the symlink
	Broken    bool   // the target does not resolve to the file it should cover
}

// FileState is the deployment state of one deployable file of a package.
type FileState string

const (
	Linked     FileState = "linked"   // a symlink into the package covers it
	Missing    FileState = "missing"  // nothing at the home path
	Broken     FileState = "broken"   // a symlink of ours that points elsewhere or dangles
	Conflicted FileState = "conflict" // something stow does not own is in the way
)

// File is one deployable file of a package and its state in home. Rel is
// slash separated and relative to the package root.
type File struct {
	Rel      string
	HomePath string
	State    FileState
}

// ConflictError is what Stow returns when the dry run found conflicts: it
// lists the home paths stow would have to overwrite and the messages stow
// printed, and the filesystem was not touched.
type ConflictError struct {
	Package string   // the package that could not be stowed
	Paths   []string // absolute home paths in the way, sorted
	Reasons []string // stow's conflict messages, without the leading bullet
}

// Error implements error.
func (e *ConflictError) Error() string {
	if len(e.Paths) == 0 {
		return "stow 拒绝部署 " + e.Package + "，原因见 Reasons"
	}
	return "stow 会与 $HOME 冲突: " + e.Package + " 被 " + e.Paths[0] + " 挡住"
}

// Unwrap makes errors.Is(err, ErrConflict) true.
func (e *ConflictError) Unwrap() error { return ErrConflict }

// Scan walks the stow directory root and reports every stow package with
// its deployment state against home. root is the stow directory itself
// (dotfiles/mutable, see DefaultRoot), home is the directory stow targets,
// normally $HOME. Both must exist and be directories, else the error
// wraps errs.ErrNotFound. Grouping containers are looked at one level
// deep, .git is skipped, and nothing else in root becomes a package.
//
// The state of a file is decided from the package's own file list only:
// each expected home path is lstat'ed, and a folded directory link higher
// up counts as covering everything below it. Two consequences follow: a
// scan costs one walk of the package and one lstat per file and directory
// prefix, and a symlink in home that points into the package at a path the
// package no longer has is not reported. Empty directories of a package
// are not modelled: they carry no link.
//
// A package with nothing deployable (every file ignored) counts as
// Complete, since nothing is missing; a package whose files are all
// linked but through a mismatched fold still counts as Complete, because
// what matters is whether each file reaches home through a link of ours.
func Scan(root, home string) (*State, error) { return scan(root, home) }

// Stow links pkg into home by running GNU stow, with LC_ALL=C, from the
// stow directory root. It runs the same command with --no --verbose first
// and returns a *ConflictError, touching nothing, when that dry run
// reports conflicts. stow not being on PATH, pkg missing, or home not
// existing all wrap errs.ErrNotFound. The package's .stow-folding marker
// chooses whether folding is allowed. pkg.Path, which Scan fills in, says
// where the package is; root only has to be given when Path is empty, and
// then the name is split against it the way blue's %stow-split-pkg does.
func Stow(root string, pkg Package, home string) error { return stow(root, pkg, home) }

// Unstow removes pkg's links from home, with stow -D. It is Stow with the
// same dry run first and the same errors.
func Unstow(root string, pkg Package, home string) error { return unstow(root, pkg, home) }

// DefaultRoot returns the stow directory of a Guix configuration
// repository: <repoRoot>/dotfiles/mutable when it holds a package,
// otherwise repoRoot itself when it does, otherwise
// <repoRoot>/dotfiles/mutable whether or not it exists, so that Scan
// reports the path it looked for.
func DefaultRoot(repoRoot string) string { return defaultRoot(repoRoot) }
