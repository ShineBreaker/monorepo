// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"io"
	"sync"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/plugin"
)

// PluginState pairs a discovered plugin with its latest scan. The zero
// State means the scan has not finished yet; Err carries a declaration or
// scan failure so the page can show it.
type PluginState struct {
	Plugin plugin.Plugin
	State  plugin.State
}

// Plugins returns the discovered plugins with their scans, in discovery
// order: page order first, then id.
func (a *App) Plugins() []PluginState {
	a.mu.Lock()
	defer a.mu.Unlock()
	out := make([]PluginState, 0, len(a.plugins))
	for _, p := range a.plugins {
		out = append(out, PluginState{Plugin: p, State: a.pluginStates[p.ID]})
	}
	return out
}

// RefreshPlugins discovers the plugins of the open repository and scans
// them on a goroutine. Discovery is synchronous and cheap, so the sidebar
// can show the pages before the scans finish; each scan then updates its
// own state. A scan failure stays on the snapshot as that plugin's error,
// never as a crash.
func (a *App) RefreshPlugins() {
	a.mu.Lock()
	repo := a.repo
	a.pluginRevision++
	rev := a.pluginRevision
	a.mu.Unlock()
	root := ""
	if repo != nil {
		root = repo.Root
	}
	found := plugin.Discover(root)
	current := a.publishRefresh(&a.pluginRevision, rev, Event{Kind: PluginsReady}, func() { a.plugins = found })
	if !current || len(found) == 0 {
		return
	}
	env := a.unprivilegedEnv()
	a.wg.Go(func() {
		states := make(map[string]plugin.State, len(found))
		for _, p := range found {
			if p.Err != "" {
				states[p.ID] = plugin.State{Err: p.Err, At: time.Now()}
				continue
			}
			rep, err := plugin.Scan(p, root, env...)
			st := plugin.State{Report: rep, At: time.Now()}
			if err != nil {
				st.Err = err.Error()
			}
			states[p.ID] = st
		}
		a.publishRefresh(&a.pluginRevision, rev, Event{Kind: PluginsReady}, func() { a.pluginStates = states })
	})
}

// pluginFor finds the plugin id among the discovered ones, the root of
// the open repository and the lock its actions take one at a time: a
// plugin's state machine is single, so two of its actions overlapping
// would race in its own bookkeeping.
func (a *App) pluginFor(id string) (p plugin.Plugin, root string, lock *sync.Mutex, found bool) {
	a.mu.Lock()
	defer a.mu.Unlock()
	for _, cand := range a.plugins {
		if cand.ID == id {
			p, found = cand, true
			break
		}
	}
	if a.pluginLocks == nil {
		a.pluginLocks = map[string]*sync.Mutex{}
	}
	if lock = a.pluginLocks[id]; lock == nil {
		lock = &sync.Mutex{}
		a.pluginLocks[id] = lock
	}
	if a.repo != nil {
		root = a.repo.Root
	}
	return p, root, lock, found
}

// RunPluginAction calls one declared action as a job, streaming its output
// into the job log and rescanning the plugin afterwards.
func (a *App) RunPluginAction(id, action string, args map[string]any) error {
	p, root, lock, found := a.pluginFor(id)
	if _, declared := p.Action(action); !found || !declared {
		return errs.ErrNotFound
	}
	a.start("插件 "+p.Title.Text(p.ID)+": "+action, false, func(ctx context.Context, out io.Writer) error {
		jb, hasJob := jobFromWriter(out)
		if hasJob {
			jb.initProgress(newJobProgress("plugin", "正在执行插件动作…",
				stageDef("run", "执行 "+action),
				stageDef("scan", "刷新插件状态"),
			))
			jb.updateProgress(func(p *JobProgress) { p.startStage("run", "正在执行 "+action+"…") })
		}
		lock.Lock()
		defer lock.Unlock()
		_, err := plugin.Run(ctx, p, action, args, root, out, a.unprivilegedEnv()...)
		if err == nil && hasJob {
			jb.updateProgress(func(p *JobProgress) {
				p.finishStage("run", StageDone, "", 0)
				p.startStage("scan", "正在刷新插件状态…")
			})
		}
		a.RefreshPlugins()
		return err
	})
	return nil
}

// RunPlugin runs one declared action to the end on the calling
// goroutine and returns the plugin's exit code, 130 when ctx ended
// first. Its output goes to out. errs.ErrNotFound when no plugin of
// that id declares the action.
func (a *App) RunPlugin(ctx context.Context, id, action string, args map[string]any, out io.Writer) (int, error) {
	p, root, lock, found := a.pluginFor(id)
	if _, declared := p.Action(action); !found || !declared {
		return -1, errs.ErrNotFound
	}
	lock.Lock()
	defer lock.Unlock()
	code, err := plugin.Run(ctx, p, action, args, root, out, a.unprivilegedEnv()...)
	if ctx.Err() != nil && err != nil {
		return 130, err
	}
	return code, err
}
