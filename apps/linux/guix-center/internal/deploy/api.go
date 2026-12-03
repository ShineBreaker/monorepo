// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package deploy is the deployment page's engine: the pipeline that
// turns a config into a new generation, the diff between two generations
// or between the working tree and the current generation, and the Git
// operations that save a config's versions. It builds commands; it runs
// them through internal/exec and internal/priv.
package deploy

import (
	"context"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// Step is one stage of the pipeline.
type Step string

const (
	Check  Step = "check"  // parse, bundle, balance
	DryRun Step = "dryrun" // guix … system build --dry-run
	Build  Step = "build"  // guix … system build (prebuild)
	Home   Step = "home"   // guix home reconfigure, when the repo has a home entry
	System Step = "system" // prune generations, then guix system reconfigure, then the post actions
)

// Steps is the pipeline in order.
var Steps = []Step{Check, DryRun, Build, Home, System}

// Plan is how the pipeline runs for a repository.
type Plan struct {
	Guix            string     // absolute path of the guix binary
	Lock            string     // absolute path of the lock file, "" for none
	Entry           string     // absolute path of the bundled entry (tmp/config.scm)
	HomeEntry       string     // absolute path of the bundled home entry, "" when none
	KeepGenerations int        // prune older generations beyond this before reconfiguring; 0 keeps all
	SystemFlags     []string   // extra arguments of system reconfigure, e.g. --allow-downgrades --fallback --no-kexec
	Post            [][]string // commands run after a successful system step, each an argv
	Dir             string     // the repository root
}

// Timemachine wraps a guix subcommand in the lock's time-machine.
func (p Plan) Timemachine(args ...string) []string { return nil }

// Command returns the argv of a step. Step Check runs no command and
// returns nil.
func (p Plan) Command(s Step) []string { return nil }

// Outcome is one finished step.
type Outcome struct {
	Step     Step
	ExitCode int
	Err      error
	LogPath  string
	Seconds  time.Duration
}

// Runner is what the pipeline needs to run things; app supplies one
// built on exec.Runner and priv.Client.
type Runner interface {
	// Run runs argv unprivileged in dir, streaming to out, and returns
	// the exit code (and ErrCancelled when ctx ended).
	Run(ctx context.Context, title, dir string, argv []string) (Outcome, error)
	// RunPrivileged is Run through the helper; the password dialog may
	// be shown.
	RunPrivileged(ctx context.Context, title, dir string, argv []string) (Outcome, error)
}

// Pipeline runs steps in order and stops at the first failure. Each
// outcome is reported as it ends through done; the returned slice holds
// all of them. Step Check runs the caller's check function, so that the
// model's own parse and balance results count.
func Pipeline(ctx context.Context, plan Plan, steps []Step, r Runner, check func(ctx context.Context) Outcome, done func(Outcome)) ([]Outcome, error) {
	return nil, errs.ErrNotImplemented
}

// Diff is a unified diff of two texts, with n lines of context.
func Diff(a, b []byte, n int) string { return "" }

// DiffFiles is Diff of two files, read as UTF-8 and compared by lines;
// a missing file is an error.
func DiffFiles(a, b string, n int) (string, error) { return "", errs.ErrNotImplemented }

// Pending says what applying would change: the diff of the bundle that
// would be built now against the current generation's configuration.scm,
// for the system and the home layer. Same is true when nothing differs.
type Pending struct {
	SystemDiff string
	HomeDiff   string
	SystemSame bool
	HomeSame   bool
}

// PendingOf computes Pending from the two pairs of paths; an empty
// current path (no generation yet) means everything is pending.
func PendingOf(bundle, current, homeBundle, homeCurrent string) (Pending, error) {
	return Pending{}, errs.ErrNotImplemented
}

// GitStatus is one changed path of the repository.
type GitStatusEntry struct {
	Path      string
	Staged    bool
	Unstaged  bool
	Untracked bool
	Deleted   bool
}

// Git runs the repository's Git operations; each one is one git command
// in Dir, nothing more (no branch merging, no history rewriting).
type Git struct {
	Dir string
}

// Status lists the changed paths.
func (g Git) Status(ctx context.Context) ([]GitStatusEntry, error) {
	return nil, errs.ErrNotImplemented
}

// Diff is the diff of a path: staged when staged, else unstaged; all
// paths when path is "".
func (g Git) Diff(ctx context.Context, path string, staged bool) (string, error) {
	return "", errs.ErrNotImplemented
}

// Stage and Unstage add or remove paths from the index.
func (g Git) Stage(ctx context.Context, paths ...string) error { return errs.ErrNotImplemented }

// Unstage reverses Stage.
func (g Git) Unstage(ctx context.Context, paths ...string) error { return errs.ErrNotImplemented }

// Commit commits the index with message; signing follows the
// repository's configuration. It returns the new commit's hash.
func (g Git) Commit(ctx context.Context, message string) (string, error) {
	return "", errs.ErrNotImplemented
}

// Log lists the last n commits: hash, subject, author time.
func (g Git) Log(ctx context.Context, n int) ([]Commit, error) { return nil, errs.ErrNotImplemented }

// Show is the diff of a commit.
func (g Git) Show(ctx context.Context, hash string) (string, error) {
	return "", errs.ErrNotImplemented
}

// Discard restores the working tree's paths from the index; the
// interface asks for confirmation first.
func (g Git) Discard(ctx context.Context, paths ...string) error { return errs.ErrNotImplemented }

// Head is the current commit's hash, "" with no commits.
func (g Git) Head(ctx context.Context) string { return "" }

// Commit is one entry of the log.
type Commit struct {
	Hash    string
	Subject string
	When    time.Time
}

// Summary is the one-line subject of a git log line.
func Summary(line string) string { return strings.TrimSpace(line) }
