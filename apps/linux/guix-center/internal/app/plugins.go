// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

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
	a.mu.Unlock()
	root := ""
	if repo != nil {
		root = repo.Root
	}
	found := plugin.Discover(root)
	a.mu.Lock()
	a.plugins = found
	if a.pluginStates == nil {
		a.pluginStates = map[string]plugin.State{}
	}
	a.mu.Unlock()
	a.emit(Event{Kind: PluginsReady})
	if len(found) == 0 {
		return
	}
	a.wg.Add(1)
	go func() {
		defer a.wg.Done()
		states := make(map[string]plugin.State, len(found))
		for _, p := range found {
			if p.Err != "" {
				states[p.ID] = plugin.State{Err: p.Err, At: time.Now()}
				continue
			}
			rep, err := plugin.Scan(p, root)
			st := plugin.State{Report: rep, At: time.Now()}
			if err != nil {
				st.Err = err.Error()
			}
			states[p.ID] = st
		}
		a.mu.Lock()
		for id, st := range states {
			a.pluginStates[id] = st
		}
		a.mu.Unlock()
		a.emit(Event{Kind: PluginsReady})
	}()
}

// RunPluginAction calls one declared action as a job, streaming its output
// into the job log and rescanning the plugin afterwards. Actions of the
// same plugin run one at a time: a plugin's state machine is single, so
// two of its actions overlapping would race in its own bookkeeping.
func (a *App) RunPluginAction(id, action string, args map[string]any) error {
	a.mu.Lock()
	var p plugin.Plugin
	found := false
	for _, cand := range a.plugins {
		if cand.ID == id {
			p, found = cand, true
			break
		}
	}
	repo := a.repo
	if a.pluginLocks == nil {
		a.pluginLocks = map[string]*sync.Mutex{}
	}
	lock := a.pluginLocks[id]
	if lock == nil {
		lock = &sync.Mutex{}
		a.pluginLocks[id] = lock
	}
	a.mu.Unlock()
	if !found {
		return errs.ErrNotFound
	}
	if _, ok := p.Action(action); !ok {
		return errs.ErrNotFound
	}
	root := ""
	if repo != nil {
		root = repo.Root
	}
	a.start("插件 "+p.Title.Text(p.ID)+": "+action, false, func(ctx context.Context, out io.Writer) error {
		lock.Lock()
		defer lock.Unlock()
		err := plugin.Run(ctx, p, action, args, root, out)
		a.RefreshPlugins()
		return err
	})
	return nil
}
