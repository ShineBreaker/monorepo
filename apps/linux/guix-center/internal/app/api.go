// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package app is the use-case layer between the interface and the
// packages below: it holds the state (the opened repository and its
// model, the edit history, the machine's snapshot, the jobs) and the
// operations the pages trigger. The interface only calls this package.
//
// Blocking work runs on goroutines and is published to the interface
// through a Notify callback the window turns into Window.Update; methods
// that only read state are safe to call from the view.
package app

import (
	"context"
	"io"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/exec"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/plugin"
	"github.com/shinebreaker/guix-center/internal/priv"
)

// Event tells the interface that something changed.
type Event struct {
	Kind     EventKind
	Err      error
	ID       string              // 作业事件：哪个作业
	Tree     *buildtree.Snapshot // JobTree：不可变构建树快照
	UndoHash string              // ModelLoaded：本次写入前的快照哈希
}

// EventKind names what changed.
type EventKind uint8

const (
	ModelLoaded     EventKind = iota // repository loaded or reread
	SnapshotReady                    // live state collected
	PendingReady                     // pending diff computed
	JobLines                         // a job produced output
	JobTree                          // a build job published a new tree snapshot
	JobDone                          // a job ended
	ExternalChange                   // a watched file changed on disk
	Conflict                         // the working tree changed since the model was read
	GitStatusEvent                   // the repository's git status refreshed
	PasswordNeeded                   // the privilege fallback wants a password
	PluginsReady                     // plugin discovery or a plugin scan finished
	FilesReady                       // file browser listing refreshed
	SettingsUpdated                  // application settings updated
)

// GitState is the displayed Git status and the repository that owns its paths.
type GitState struct {
	Root, Branch string
	Entries      []deploy.GitStatusEntry
	StashCount   int // entries shelved with git stash
}

// App is the application state. Its methods that only read state are
// safe to call from the view; the others start goroutines and report
// through Notify, which the window turns into Window.Update.
type ItemTarget struct {
	CollectionID string
	Index        int
}

type PendingSem struct {
	System []config.SemEntry
	Home   []config.SemEntry
}

type App struct {
	repoMu           sync.Mutex // serializes repository selection, editing and snapshot history
	snapshotCacheMu  sync.Mutex // guards snapshotCache across reads and writes
	snapshotCache    deploy.SnapshotCache
	settingsWriteMu  sync.Mutex // serializes settings.json writes outside mu
	settingsSeq      uint64
	mu               sync.Mutex
	repo             *config.Repo
	model            *config.Model
	isGit            bool
	lastUndoHash     string
	snapshot         *guixstate.Snapshot
	pending          deploy.Pending
	pendingSem       PendingSem
	pendingRevision  uint64
	snapshotRevision uint64
	deployMarkEpoch  uint64
	pendingCancel    context.CancelFunc
	snapshotCancel   context.CancelFunc
	gitCancel        context.CancelFunc
	filesCancel      context.CancelFunc
	pendingMu        sync.Mutex
	jobs             []*Job
	cancels          map[string]func()
	branch           string
	gitStatus        []deploy.GitStatusEntry
	gitStash         int
	gitRevision      uint64
	filesRevision    uint64
	filePaths        []string
	repoFilePaths    []string
	indexRevision    uint64
	indexBuilding    bool                       // 本地频道索引重建进行中（单飞），界面据此置灰缓存刷新按钮
	jobAdapters      map[string][]sessionCloser // 作业的特权适配器，收尾统一关会话
	pluginRevision   uint64
	settings         Settings
	baselineCaches   map[string]baselineCache
	priv             *priv.Client
	runner           *exec.Runner
	catalog          *catalog.Client
	indexes          []*channeldb.Index
	kernels          []string
	firmwares        []string
	passwordRequests []*PasswordRequest
	plugins          []plugin.Plugin
	pluginStates     map[string]plugin.State
	pluginLocks      map[string]*sync.Mutex
	Notify           func(Event) // set by the window; called from goroutines
	// Output, when set, receives every line of every job as it happens.
	// A caller without a window (the command line) points it at the
	// terminal; set it before the first job starts.
	Output io.Writer
	// JobEnv holds extra KEY=VALUE variables for the environment of
	// unprivileged jobs. New seeds it with the inherited proxies and
	// GIT_CONFIG_* overrides; a non-empty Settings.Proxy replaces the
	// proxy variables per job. Privileged commands keep only what the
	// whitelist allows.
	JobEnv []string
	// PrivHelper and PrivSudo override the helper path and sudo path of
	// the privilege client. They exist for tests that run the elevation
	// chain against fabricated programs; production leaves them empty.
	PrivHelper string
	PrivSudo   string
	wg         sync.WaitGroup // pendingNow 一类写仓库 tmp/ 的后台任务
	headless   bool           // opened without a window: no background refresh
}

// Job is one running or finished command.
type Job struct {
	ID        string
	StartedAt time.Time
	Title     string
	Lines     []string // the last 400 lines
	LinesSeq  uint64   // monotonic counter bumped on every append or in-place overwrite
	State     string   // "running", "done", "failed", "cancelled"
	Code      int      // as Result.Code gives it; 0 until the job ended well
	// LogPath is the job's whole log: every line the panel showed, of the
	// privileged commands and plugin actions as of the others. "" when the
	// log could not be made.
	LogPath    string
	Privileged bool
	Tree       *buildtree.Snapshot // current build tree of a watched build, nil for plain jobs
	Progress   *JobProgress        // structured graphical progress snapshot for the UI
}

// Result is how a job ended when the caller waited for it (RunSync).
type Result struct {
	// Code is for the shell: the command's own exit code, 130 when the
	// job was interrupted, 1 for a failure that ran no command.
	Code int
	// Err is nil on success.
	Err error
	// LogPath is the job's whole log, "" when it could not be made.
	LogPath string
}

// Default deploy flags: a flag group left empty in the settings uses
// these, both when the settings file loads and when a deploy plan is
// built. --no-kexec is machine specific and never a default.
const (
	DefaultSystemFlags = "--allow-downgrades --fallback"
	DefaultBuildFlags  = "--fallback"
	DefaultHomeFlags   = "--allow-downgrades --fallback"
)

// Settings are the user's preferences, kept in ~/.config/guix-center.
type Settings struct {
	RepoPath          string
	Elevation         string // "auto", "polkit", "password"
	LandingWithoutAsk bool
	KeepGenerations   int
	SystemFlags       string // empty means DefaultSystemFlags
	BuildFlags        string // of the system build step; empty means DefaultBuildFlags
	HomeFlags         string // of the home reconfigure step; empty means DefaultHomeFlags
	PostActions       [][]string
	Language          string
	Appearance        string // "system", "light", "dark"
	// AutoFormat reformats the snippet before applying it. The formatter
	// is syntax-level and region-first: it rewrites only the text the
	// user edited. Whole-file formatting stays manual on the maintenance
	// page.
	AutoFormat bool
	// NetworkRetries is how many times a networked operation retries
	// after its first failure: 0 disables retrying. Only failures whose
	// output carries a network mark retry; deterministic failures like
	// compile errors end at once. Deploys, channel pulls and the online
	// catalog all follow this one budget.
	NetworkRetries int
	// Proxy is the network proxy URL applied to unprivileged jobs and the
	// online directory, e.g. "http://127.0.0.1:7890". Empty means follow
	// the inherited http_proxy/https_proxy/all_proxy variables.
	Proxy string
}

// PrivMode selects how privilege is obtained.
type PrivMode string

// RepoFileContent is a regular text file read from the open repository,
// carrying its sha256 digest and execute permission for conflict-checked edits.
type RepoFileContent struct {
	Path       string
	Data       []byte
	SHA256     [32]byte
	Executable bool
}

// WriteFileOptions controls arbitrary repository file writes.
type WriteFileOptions struct {
	Create     bool   // allow creating a new file (and parent dirs inside repo)
	Executable bool   // apply 0o755 on create; existing files preserve their mode
	Summary    string // snapshot summary override
}
