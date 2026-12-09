// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// RefreshFiles enumerates Scheme and lock files independently of the files
// evaluated by Guix. The published listing belongs to one open repository.
func (a *App) RefreshFiles() {
	a.mu.Lock()
	repo := a.repo
	a.filesRevision++
	revision := a.filesRevision
	a.mu.Unlock()
	if repo == nil {
		return
	}
	a.wg.Go(func() {
		var paths []string
		root, err := os.OpenRoot(repo.Root)
		if err == nil {
			defer root.Close()
			err = fs.WalkDir(root.FS(), ".", func(path string, d fs.DirEntry, err error) error {
				if err != nil {
					if path == "." {
						return err
					}
					return nil
				}
				if d.IsDir() {
					if path != "." && strings.HasPrefix(d.Name(), ".") {
						return fs.SkipDir
					}
				} else if filepath.Ext(path) == ".scm" || filepath.Ext(path) == ".lock" {
					paths = append(paths, path)
				}
				return nil
			})
		}
		slices.Sort(paths)
		a.publishRefresh(&a.filesRevision, revision, Event{Kind: FilesReady, Err: err}, func() { a.filePaths = paths })
	})
}

// SourceFiles is the last file browser listing (.scm and .lock files).
func (a *App) SourceFiles() []string {
	a.mu.Lock()
	defer a.mu.Unlock()
	return slices.Clone(a.filePaths)
}

// RepoFiles is the last listing of all editable text files in the open
// repository (including scripts, rules, dotfiles, .scm and .lock files).
func (a *App) RepoFiles() []string {
	a.mu.Lock()
	defer a.mu.Unlock()
	return slices.Clone(a.repoFilePaths)
}

// SourceFile reads one regular file of the open repository and names the
// top-level defines the snippet editor can write there, in source order:
// collections and any other define alike.
func (a *App) SourceFile(path string) (string, []string, error) {
	text, locs, err := a.SourceFileLocations(path)
	if err != nil {
		return "", nil, err
	}
	var defines []string
	for _, loc := range locs {
		defines = append(defines, loc.Define)
	}
	return text, defines, nil
}

// SourceFileLocations is SourceFile with every top-level define's exact
// 1-based line span, so the browser can scroll to the one the user picked.
// It works on any .scm file of the repository, loaded by the model or not.
func (a *App) SourceFileLocations(path string) (string, []config.DefineLocation, error) {
	m := a.Model()
	if m == nil || !fs.ValidPath(path) {
		return "", nil, errs.ErrNotFound
	}
	root, err := os.OpenRoot(m.Repo.Root)
	if err != nil {
		return "", nil, err
	}
	defer root.Close()
	info, err := root.Stat(path)
	if err != nil {
		return "", nil, err
	}
	if !info.Mode().IsRegular() {
		return "", nil, errs.ErrUnsupportedShape
	}
	data, err := root.ReadFile(path)
	if err != nil {
		return "", nil, err
	}
	return string(data), config.ScanDefines(path, data), nil
}

// LocateDefine finds where a symbol is defined at top level across the
// managed files; it is config.Model.LocateDefine on the open model.
func (a *App) LocateDefine(name string) (config.DefineLocation, bool) {
	return a.Model().LocateDefine(name)
}

// LocateCollection finds a collection's, or a "file#define" target's, source
// span on the open model.
func (a *App) LocateCollection(collID string) (config.DefineLocation, bool) {
	return a.Model().LocateCollection(collID)
}

// LocateField finds a field's value node in the source on the open model.
func (a *App) LocateField(fieldID string) (config.DefineLocation, bool) {
	return a.Model().LocateField(fieldID)
}
