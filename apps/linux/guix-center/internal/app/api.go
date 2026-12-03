// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package app is the use-case layer between the interface and the
// packages below: it holds the state (the opened repository and its
// model, the staged changes, the machine's snapshot, the jobs) and the
// operations the pages trigger. The interface only calls this package.
//
// Blocking work runs on goroutines and is published to the interface
// through a Notify callback the window turns into Window.Update; methods
// that only read state are safe to call from the view.
package app

import (
	"context"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
)

// Event tells the interface that something changed.
type Event struct {
	Kind EventKind
	Err  error
}

// EventKind names what changed.
type EventKind uint8

const (
	ModelLoaded    EventKind = iota // repository loaded or reread
	StagedChanged                   // changes staged, written or discarded
	SnapshotReady                   // live state collected
	PendingReady                    // pending diff computed
	JobLines                        // a job produced output
	JobDone                         // a job ended
	ExternalChange                  // a watched file changed on disk
	Conflict                        // a staged change meets an external change
	CatalogReady                    // a search answered
)

// App is the application state.
type App struct {
	mu        sync.Mutex
	repo      *config.Repo
	model     *config.Model
	staged    []config.Change
	snapshot  *guixstate.Snapshot
	pending   deploy.Pending
	jobs      map[string]*Job
	gitStatus []deploy.GitStatusEntry
	settings  Settings
	priv      PrivMode
	Notify    func(Event) // set by the window; called from goroutines
}

// Job is one running or finished command.
type Job struct {
	ID         string
	Title      string
	Lines      []string // the last 400 lines
	State      string   // "running", "done", "failed", "cancelled"
	Code       int
	LogPath    string
	Privileged bool
}

// Settings are the user's preferences, kept in ~/.config/guix-center.
type Settings struct {
	RepoPath          string
	Elevation         string // "auto", "polkit", "password"
	LandingWithoutAsk bool
	KeepGenerations   int
	SystemFlags       []string
	PostActions       [][]string
	Language          string
}

// PrivMode selects how privilege is obtained.
type PrivMode string

// New makes an App with default settings loaded.
func New() *App { return &App{} }

// Repo returns the opened repository, nil before Open.
func (a *App) Repo() *config.Repo { return nil }

// Model returns the config model, nil before Open.
func (a *App) Model() *config.Model { return nil }

// Open loads the repository at path (or the remembered one when path is
// ""), builds its model and starts the file watch and the live
// collection. It returns ErrNotFound when config.scm is missing.
func (a *App) Open(path string) error { return errs.ErrNotImplemented }

// Staged lists the changes not written yet.
func (a *App) Staged() []config.Change { return nil }

// StageDiff is the diff of one staged change against the file on disk.
func (a *App) StageDiff(change config.Change) string { return "" }

// Discard drops one staged change.
func (a *App) Discard(change config.Change) {}

// Write writes every staged change atomically; on ErrChangedExternally
// the model is reread and the conflicting changes are reported through
// a Conflict event, the others written.
func (a *App) Write() error { return errs.ErrNotImplemented }

// AddPackage, AddService, AddChannel, RemoveItem, SetToggle, SetField
// and SetPair stage the change of their name; the Staged ones report a
// StagedChanged event when they return.
func (a *App) AddPackage(collID, spec string) error { return errs.ErrNotImplemented }
func (a *App) AddService(collID, module, name string, needsConfig bool) error {
	return errs.ErrNotImplemented
}
func (a *App) AddChannel(snippet string) error                 { return errs.ErrNotImplemented }
func (a *App) RemoveItem(collID string, i int) error           { return errs.ErrNotImplemented }
func (a *App) SetToggle(id string, on bool) error              { return errs.ErrNotImplemented }
func (a *App) SetField(id, value string) error                 { return errs.ErrNotImplemented }
func (a *App) SetPair(collID string, i int, k, v string) error { return errs.ErrNotImplemented }

// Landing returns the landing choice for an addition and stages it on
// Decide; with LandingWithoutAsk the suggestion is taken at once.
func (a *App) Landing(kind config.Kind, module string) (config.Landing, error) {
	return config.Landing{}, errs.ErrNotImplemented
}
func (a *App) CreateCollection(layer config.Layer, kind config.Kind, channel, category, title, module string) (string, error) {
	return "", errs.ErrNotImplemented
}

// Search queries the online directory; the result arrives as a
// CatalogReady event carrying the page.
func (a *App) Search(ctx context.Context, kind config.Kind, query string, page int) error {
	return errs.ErrNotImplemented
}

// Catalog returns the last search's results for the interface.
func (a *App) Catalog() catalog.Page[catalog.Package] { return catalog.Page[catalog.Package]{} }

// RefreshSnapshot collects the live state on a goroutine.
func (a *App) RefreshSnapshot() {}

// Snapshot is the last collected state, nil before the first.
func (a *App) Snapshot() *guixstate.Snapshot { return nil }

// RefreshPending bundles the entry and diffs it against the current
// generation on a goroutine; the result is a PendingReady event.
func (a *App) RefreshPending() {}

// Pending is the last computed pending diff.
func (a *App) Pending() deploy.Pending { return deploy.Pending{} }

// Plan is the pipeline plan for the repository and the settings.
func (a *App) Plan() deploy.Plan { return deploy.Plan{} }

// RunStep runs one pipeline step as a job; Apply runs them all in order
// and stops at the first failure. Both return the job's id at once and
// report through JobLines and JobDone events.
func (a *App) RunStep(step deploy.Step) (string, error) { return "", errs.ErrNotImplemented }
func (a *App) Apply() (string, error)                   { return "", errs.ErrNotImplemented }

// RollBack and DeleteGenerations and CollectGarbage are the maintenance
// actions; each is a privileged job.
func (a *App) RollBack(layer guixstate.Layer, to int) (string, error) {
	return "", errs.ErrNotImplemented
}
func (a *App) DeleteGenerations(layer guixstate.Layer, olderThan time.Duration) (string, error) {
	return "", errs.ErrNotImplemented
}
func (a *App) CollectGarbage(freeSpace string) (string, error) { return "", errs.ErrNotImplemented }

// GenerationDiff is the diff of two stored configuration files.
func (a *App) GenerationDiff(a1, b1 string) (string, error) { return "", errs.ErrNotImplemented }

// ServiceAction starts, stops or restarts a user service, or a system
// service through privilege.
func (a *App) ServiceAction(layer guixstate.Layer, action, name string) (string, error) {
	return "", errs.ErrNotImplemented
}

// Git operations; each reloads the status and reports StagedChanged.
func (a *App) GitStatus() error                                 { return errs.ErrNotImplemented }
func (a *App) GitDiff(path string, staged bool) (string, error) { return "", errs.ErrNotImplemented }
func (a *App) GitStage(paths ...string) error                   { return errs.ErrNotImplemented }
func (a *App) GitUnstage(paths ...string) error                 { return errs.ErrNotImplemented }
func (a *App) GitCommit(message string) (string, error)         { return "", errs.ErrNotImplemented }
func (a *App) GitLog(n int) ([]deploy.Commit, error)            { return nil, errs.ErrNotImplemented }
func (a *App) GitShow(hash string) (string, error)              { return "", errs.ErrNotImplemented }
func (a *App) GitDiscard(paths ...string) error                 { return errs.ErrNotImplemented }

// Jobs lists the jobs of this session, newest first.
func (a *App) Jobs() []*Job { return nil }

// Cancel interrupts a job.
func (a *App) Cancel(id string) {}

// Save persists the settings.
func (a *App) Save() error { return errs.ErrNotImplemented }

// ResolveExternalChange applies the user's choice after a conflict:
// keep the staged changes (replayed on the new file contents), or drop
// them.
func (a *App) ResolveExternalChange(keepStaged bool) error { return errs.ErrNotImplemented }
