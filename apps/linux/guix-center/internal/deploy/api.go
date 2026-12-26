// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package deploy is the deployment page's engine: the pipeline that
// turns a config into a new generation, the diff between two generations
// or between the working tree and the current generation, and the Git
// operations that save a config's versions. It builds commands; it runs
// them through internal/exec and internal/priv.
package deploy

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"strconv"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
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

// StepTitle is the Chinese name the pipeline and the command line show
// for a step. The application's job titles keep their own wording (the
// jobTitle function in internal/app), so the two vocabularies stay
// distinct.
func StepTitle(s Step) string { return stepTitle(s) }

// Plan is how the pipeline runs for a repository.
type Plan struct {
	Guix            string   // absolute path of the guix binary
	Lock            string   // absolute path of the lock file, "" for none
	Entry           string   // absolute path of the repository entry
	HomeEntry       string   // absolute path of the repository home entry, "" when none
	KeepGenerations int      // prune older generations beyond this before reconfiguring; 0 keeps all
	SystemFlags     []string // extra arguments of system reconfigure, e.g. --allow-downgrades --fallback --no-kexec
	BuildFlags      []string // extra arguments of system build, e.g. --fallback
	HomeFlags       []string // extra arguments of home reconfigure, e.g. --allow-downgrades --fallback
	LoadPaths       []string // absolute repository-contained -L module load paths for guix system/home
	// Post holds commands run after a successful system step, each an
	// argv. They run as the user, not through the helper, and are run
	// verbatim: a post action that must be reproducible against the
	// lock's channels is wrapped by the caller with Timemachine before
	// it is put here. The pipeline adds no prefix of its own.
	Post [][]string
	Dir  string // the repository root
}

// Timemachine wraps a guix subcommand in the lock's time-machine.
func (p Plan) Timemachine(args ...string) []string { return timemachine(p, args...) }

// SwitchGeneration constructs the command for one explicitly selected generation.
func (p Plan) SwitchGeneration(layer guixstate.Layer, to int) ([]string, error) {
	if to <= 0 {
		return nil, fmt.Errorf("世代号 %d 无效: %w", to, errs.ErrValidation)
	}
	args := []string{string(layer), "switch-generation", strconv.Itoa(to)}
	switch layer {
	case guixstate.System:
		return p.Timemachine(args...), nil
	case guixstate.Home:
		return append([]string{p.Guix}, args...), nil
	default:
		return nil, fmt.Errorf("未知的世代层 %q: %w", layer, errs.ErrValidation)
	}
}

// PruneCommand returns the argv that deletes the system generations
// beyond KeepGenerations, or nil when there is nothing to prune:
// KeepGenerations is 0, gens has no more than KeepGenerations entries,
// or the ones over the limit are only the current generation and
// generation 0. gens is the system generation list as
// guixstate.Generations returns it, newest first. The command runs
// through Runner.RunPrivileged, like the pruning inside the system step.
func (p Plan) PruneCommand(gens []guixstate.Generation) []string {
	if numbers := staleGenerations(p, gens); numbers != "" {
		return p.Timemachine("system", "delete-generations", numbers)
	}
	return nil
}

// PruneHomeCommand is PruneCommand for the home generations, newest
// first. The command runs as the user through Runner.Run: deleting
// home generations needs no privilege.
func (p Plan) PruneHomeCommand(gens []guixstate.Generation) []string {
	if numbers := staleGenerations(p, gens); numbers != "" {
		return []string{p.Guix, "home", "delete-generations", numbers}
	}
	return nil
}

// Command returns the argv of a step. Step Check runs no command and
// returns nil.
func (p Plan) Command(s Step) []string { return command(p, s) }

// SystemCommands lists what the system step runs, in order: the
// pruning of the generations beyond KeepGenerations when there is
// something to prune, the reconfigure, then the post actions. Listing
// the generations is what can fail. It shows a command line what
// rebuild would run without running it.
func (p Plan) SystemCommands(ctx context.Context) ([]SystemCommand, error) {
	return systemCommands(ctx, p, defaultDeps)
}

// Outcome is one finished step.
type Outcome struct {
	Step     Step
	ExitCode int
	Err      error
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

// BuildTreeRunner is an optional Runner capability: the pipeline asks
// it to run the Build step as a watched derivation build. Runners
// without it get the plain command, so behaviour never regresses.
type BuildTreeRunner interface {
	RunBuildTree(ctx context.Context, title, dir string, argv []string) (Outcome, error)
}

// StepObserver is an optional Runner capability: the pipeline notifies it
// right before each step starts so callers can update structured stage UI.
type StepObserver interface {
	StepStart(step Step)
}

// ExitError is the failure of a command that was run: Code is the exit
// code it ended with, 130 when it was cancelled, 1 when it failed
// without an exit code of its own (it could not start). A pipeline or
// RunCommand error that is not an ExitError comes from before any
// command ran, such as the lock check.
type ExitError struct {
	Title string
	Code  int
	Err   error
}

func (e *ExitError) Error() string {
	if e.Err != nil {
		return e.Title + "失败: " + e.Err.Error()
	}
	return fmt.Sprintf("%s失败: 退出码 %d", e.Title, e.Code)
}

func (e *ExitError) Unwrap() error { return e.Err }

// RunCommand executes one command and returns its outcome. Launch errors,
// cancellation and nonzero exit codes all produce an error for the caller,
// an *ExitError naming the exit code.
func RunCommand(ctx context.Context, r Runner, privileged bool, title, dir string, argv []string) (Outcome, error) {
	start := time.Now()
	run := r.Run
	if privileged {
		run = r.RunPrivileged
	}
	out, err := run(ctx, title, dir, argv)
	if out.Err == nil {
		out.Err = err
	}
	finalize(ctx, start, &out)
	return out, failure(title, out)
}

// Pipeline runs steps in order and stops at the first failure. Each
// outcome is reported as it ends through done; the returned slice holds
// all of them. Step Check runs the caller's check function, so that the
// model's own parse and balance results count.
//
// A plan without a lock is rejected: reconfiguring against whatever
// channels ~/.config/guix/current happens to hold silently drops or
// downgrades packages, because the checkout on the load path need not
// match the lock.
func Pipeline(ctx context.Context, plan Plan, steps []Step, r Runner, check func(ctx context.Context) Outcome, done func(Outcome)) ([]Outcome, error) {
	if plan.Lock == "" {
		return nil, fmt.Errorf("部署缺少 channel.lock: %w", errs.ErrValidation)
	}
	data, err := os.ReadFile(plan.Lock)
	if err != nil {
		return nil, fmt.Errorf("读取频道锁: %w", err)
	}
	// Existing repositories can compute the channel list in Scheme. Guix
	// evaluates those locks. Literal describe output can be checked here.
	if _, err := guixstate.ParseChannelLock(data); err != nil && !errors.Is(err, errs.ErrUnsupportedShape) {
		return nil, fmt.Errorf("%s: %w", plan.Lock, err)
	}
	return pipeline(ctx, plan, steps, r, check, done, defaultDeps)
}

// Diff is a unified diff of two texts, with n lines of context.
func Diff(a, b []byte, n int) string { return diff(a, b, n) }

// FileText is the source label and bytes shown on one side of a comparison.
type FileText struct{ Path, Text string }

// Comparison keeps the two inputs in display order.
type Comparison struct{ Old, New FileText }

// ReadComparison reads both files for a side-by-side comparison.
func ReadComparison(oldPath, newPath string) (Comparison, error) {
	old, err := readFileText(oldPath)
	if err != nil {
		return Comparison{}, err
	}
	next, err := readFileText(newPath)
	if err != nil {
		return Comparison{}, err
	}
	return Comparison{Old: old, New: next}, nil
}

// Pending compares the expanded source for each layer with the configuration
// saved by its current generation.
type Pending struct{ System, Home Comparison }

// Changed reports whether the two source texts differ.
func (c Comparison) Changed() bool { return c.Old.Text != c.New.Text }

// Unified renders the comparison with n context lines.
func (c Comparison) Unified(n int) string { return Diff([]byte(c.Old.Text), []byte(c.New.Text), n) }

// GitStatus is one changed path of the repository. The counts are the
// added and deleted lines of each side's diff; -1 means the diff is
// binary or unknown. HeadMissing says the path is new in the index,
// IndexMissing that it is new in the working tree, which decides what
// the empty side of ChangeTexts means.
type GitStatusEntry struct {
	Path                                 string
	IndexFrom                            string // original path of a staged rename
	WorktreeFrom                         string // original path of an unstaged rename
	Staged, Unstaged, Untracked, Deleted bool
	HeadMissing, IndexMissing            bool
	StagedAdds, StagedDels               int
	WtAdds, WtDels                       int
}

// Paths returns the literal paths on one side of the index for this change.
func (e GitStatusEntry) Paths(staged bool) []string {
	from := e.WorktreeFrom
	if staged {
		from = e.IndexFrom
	}
	if from != "" {
		return []string{from, e.Path}
	}
	return []string{e.Path}
}

// Git runs the repository's Git operations; each one is one git command
// in Dir, nothing more (no branch merging, no history rewriting).
type Git struct {
	Dir string
}

// Init initialises a repository in Dir. git init is idempotent, so an
// existing repository is left alone, and no commit is made: the first
// commit belongs to the user.
func (g Git) Init(ctx context.Context) error { return initRepo(g, ctx) }

// Status lists the changed paths.
func (g Git) Status(ctx context.Context) ([]GitStatusEntry, error) {
	_, entries, err := g.BranchStatus(ctx)
	return entries, err
}

// BranchStatus reads the current branch and changed paths from one git status.
func (g Git) BranchStatus(ctx context.Context) (string, []GitStatusEntry, error) {
	return status(g, ctx)
}

// ChangeTexts reads the two texts of one change as the diff viewer
// compares them: HEAD against the index for a staged change, the index
// against the working tree otherwise, an untracked file always the
// latter. A missing side comes out empty, which the viewer shows as a
// whole-file addition or deletion.
func (g Git) ChangeTexts(ctx context.Context, entry GitStatusEntry, staged bool) (Comparison, error) {
	return changeTexts(g, ctx, entry, staged)
}

// Stage and Unstage add or remove paths from the index.
func (g Git) Stage(ctx context.Context, paths ...string) error { return stage(g, ctx, paths...) }

// Unstage reverses Stage.
func (g Git) Unstage(ctx context.Context, paths ...string) error { return unstage(g, ctx, paths...) }

// StageAll stages every change, untracked files included; UnstageAll
// moves the whole index back to HEAD.
func (g Git) StageAll(ctx context.Context) error   { return stageAll(g, ctx) }
func (g Git) UnstageAll(ctx context.Context) error { return unstageAll(g, ctx) }

// StashPush shelves the working tree and index, untracked files
// included; StashPop applies and drops the newest stash entry, as git
// stash pop does. StashCount reports how many entries the stash holds.
func (g Git) StashPush(ctx context.Context) error         { return stashPush(g, ctx) }
func (g Git) StashPop(ctx context.Context) error          { return stashPop(g, ctx) }
func (g Git) StashCount(ctx context.Context) (int, error) { return stashCount(g, ctx) }

// Commit commits the index with message; signing follows the
// repository's configuration. It returns the new commit's hash.
func (g Git) Commit(ctx context.Context, message string) (string, error) {
	return commit(g, ctx, message)
}

// CommitPaths commits only paths with message, taking their working
// tree contents and leaving every other staged change in the index, as
// `git commit -- paths` does; nothing is staged first. sign asks for a
// signature; without it the commit is made unsigned even where the
// repository's configuration signs commits, which is what an
// unattended run needs. It returns the new commit's hash.
func (g Git) CommitPaths(ctx context.Context, paths []string, message string, sign bool) (string, error) {
	return commitPaths(g, ctx, paths, message, sign)
}

// CommitState reports what keeps CommitPaths from committing on the
// current branch: a detached HEAD, or a rebase, merge, cherry-pick or
// revert in progress. nil means a commit can be made.
func (g Git) CommitState(ctx context.Context) error { return commitState(g, ctx) }

// Snapshot writes the working-tree bytes of files as one commit onto the
// snapshot chain refs/guix-center/history, a ref the user's branches, log
// and push never see. The user's index and HEAD stay untouched: the tree
// is built on a temporary index. A file missing from the disk is skipped,
// which is how deletions enter the chain. It returns the new commit's
// hash, or an empty string when nothing was snapshotted.
func (g Git) Snapshot(ctx context.Context, files []string, summary string) (string, error) {
	return recordSnapshot(g, ctx, files, summary, false)
}

// History lists the snapshot chain, newest first. n < 0 means all.
func (g Git) History(ctx context.Context, n int) ([]Commit, error) { return historyList(g, ctx, n) }

// HistoryFiles lists the files one snapshot carries.
func (g Git) HistoryFiles(ctx context.Context, hash string) ([]string, error) {
	return historyFileList(g, ctx, hash)
}

// HistoryFile reads one file's bytes out of a snapshot.
func (g Git) HistoryFile(ctx context.Context, hash, path string) ([]byte, error) {
	return historyFileBytes(g, ctx, hash, path)
}

// EnsureBaseline snapshots the working-tree state of files when it differs
// from the chain tip, so undo can always reach the state an edit started
// from. It returns the baseline commit hash, or empty when the tip already
// matches the disk.
func (g Git) EnsureBaseline(ctx context.Context, files []string, summary string) (string, error) {
	return recordSnapshot(g, ctx, files, summary, true)
}

// HistoryTip is the snapshot chain's current head commit, empty before
// the first snapshot.
func (g Git) HistoryTip(ctx context.Context) string { tip, _ := readHistoryTip(g, ctx); return tip }

// Log lists the last n commits: hash, subject, author time.
func (g Git) Log(ctx context.Context, n int) ([]Commit, error) { return logOf(g, ctx, n) }

// Show is the diff of a commit.
func (g Git) Show(ctx context.Context, hash string) (string, error) { return show(g, ctx, hash) }

// Discard restores the working tree's paths from the index; the
// interface asks for confirmation first.
func (g Git) Discard(ctx context.Context, paths ...string) error { return discard(g, ctx, paths...) }

// Commit is one entry of the log.
type Commit struct {
	Hash    string
	Subject string
	When    time.Time
}

// KnownFile supplies an already-loaded file digest to avoid rereading disk
// while checking whether the snapshot chain tip already matches the worktree.
type KnownFile struct {
	Data    []byte
	SHA256  [32]byte
	ModTime time.Time
}

// TreeFile is one regular file read out of a snapshot tree along with its mode.
type TreeFile struct {
	Data []byte
	Mode fs.FileMode
}

// SnapshotCache keeps the snapshot chain tip, per-file digests and commit list
// in memory so unchanged baselines take zero git subprocesses and snapshots run
// a single git fast-import streaming only modified paths.
type SnapshotCache struct {
	dir           string
	tip           string
	entries       map[string]cachedEntry
	history       []Commit
	historyLoaded bool
}

// Reset clears all cached snapshot metadata.
func (c *SnapshotCache) Reset() {
	if c == nil {
		return
	}
	c.dir = ""
	c.tip = ""
	c.entries = nil
	c.history = nil
	c.historyLoaded = false
}

// SnapshotCached writes a snapshot using a single git fast-import call,
// streaming only changed or added files relative to cache.
func (g Git) SnapshotCached(ctx context.Context, cache *SnapshotCache, files []string, known map[string]KnownFile, summary string) (string, error) {
	return recordSnapshotCached(g, ctx, cache, files, known, summary, false)
}

// EnsureBaselineCached snapshots files only when their worktree bytes or modes
// differ from the chain tip. When cache matches the tip, no git process runs.
func (g Git) EnsureBaselineCached(ctx context.Context, cache *SnapshotCache, files []string, known map[string]KnownFile, summary string) (string, error) {
	return recordSnapshotCached(g, ctx, cache, files, known, summary, true)
}

// HistoryCached returns the snapshot chain newest first, reusing cache when
// refs/guix-center/history has not moved.
func (g Git) HistoryCached(ctx context.Context, cache *SnapshotCache) ([]Commit, error) {
	return historyListCached(g, ctx, cache)
}

// HistoryTreeFiles reads all regular files and modes of a snapshot in one git archive call.
func (g Git) HistoryTreeFiles(ctx context.Context, hash string) (map[string]TreeFile, error) {
	return historyTreeFiles(g, ctx, hash)
}

// HistoryTipFast reads the loose snapshot ref directly when present, falling
// back to git rev-parse otherwise.
func (g Git) HistoryTipFast(ctx context.Context) string {
	tip, _ := readHistoryTipFast(g, ctx)
	return tip
}
