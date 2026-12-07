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

// SourceFiles is the last file browser listing.
func (a *App) SourceFiles() []string {
	a.mu.Lock()
	defer a.mu.Unlock()
	return slices.Clone(a.filePaths)
}

// SourceFile reads one regular file of the open repository and names the
// collection definitions the snippet editor can write there.
func (a *App) SourceFile(path string) (string, []string, error) {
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
	var defines []string
	for _, col := range m.Collections {
		if col.File == path && col.Define != "" {
			defines = append(defines, col.Define)
		}
	}
	slices.Sort(defines)
	return string(data), slices.Compact(defines), nil
}
