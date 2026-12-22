// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"slices"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// Hosts returns the selectable host entrypoints declared by the repository.
func (a *App) Hosts() []config.RepoHost {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.repo == nil {
		return nil
	}
	return slices.Clone(a.repo.Hosts)
}

// ActiveHost returns the active host name, or "" when using the default entry.
func (a *App) ActiveHost() string {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.repo == nil {
		return ""
	}
	return a.repo.ActiveHost
}

// SelectHost switches the opened repository to host (declared in
// guix-center/repo.scm) and reloads the model. A failed switch keeps the
// repository and its model as they were.
func (a *App) SelectHost(name string) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	a.mu.Lock()
	repo := a.repo
	a.mu.Unlock()
	if repo == nil {
		return errs.ErrNotFound
	}
	next, err := config.OpenWithHost(repo.Root, name)
	if err != nil {
		return err
	}
	model, err := config.Load(next)
	if err != nil {
		return err
	}
	a.mu.Lock()
	a.repo, a.model = next, model
	a.deployMarkEpoch++
	a.baselineCaches = nil
	a.pendingSem = PendingSem{}
	a.filesRevision++
	a.filePaths = nil
	a.pending = deploy.Pending{}
	a.mu.Unlock()
	a.emit(Event{Kind: ModelLoaded})
	a.RefreshFiles()
	a.RefreshPending()
	return nil
}

// OverrideInheritedField writes a child-local override for an inherited field
// without modifying the parent record.
func (a *App) OverrideInheritedField(fieldID, value string) error {
	return a.edit(func(m *config.Model) ([]config.Change, error) {
		return m.OverrideInheritedField(fieldID, value)
	})
}
