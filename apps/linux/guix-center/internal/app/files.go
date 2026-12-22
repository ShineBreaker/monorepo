// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"bytes"
	"context"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"unicode/utf8"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// RefreshFiles enumerates the open repository once and publishes two listings
// from that walk: the Scheme and lock files the model edits, and every regular
// text file the user may open and edit (scripts, rules, dotfiles, .scm, .lock).
func (a *App) RefreshFiles() {
	if a.withoutWindow() {
		return
	}
	a.mu.Lock()
	if a.filesCancel != nil {
		a.filesCancel()
	}
	repo := a.repo
	a.filesRevision++
	revision := a.filesRevision
	if repo == nil {
		a.mu.Unlock()
		return
	}
	ctx, cancel := context.WithCancel(context.Background())
	a.filesCancel = cancel
	a.mu.Unlock()
	a.wg.Go(func() {
		defer cancel()
		var paths, repoPaths []string
		root, err := os.OpenRoot(repo.Root)
		if err == nil {
			defer root.Close()
			err = fs.WalkDir(root.FS(), ".", func(path string, d fs.DirEntry, err error) error {
				if ctx.Err() != nil {
					return fs.SkipAll
				}
				if err != nil {
					if path == "." {
						return err
					}
					return nil
				}
				if d.IsDir() {
					// .git 与 tmp/ 不是用户的配置内容：前者是版本库，后者是
					// bundle 与作业产物。其余隐藏目录照收，界面用开关过滤。
					if path != "." && (d.Name() == ".git" || d.Name() == "tmp") {
						return fs.SkipDir
					}
					return nil
				}
				if d.Name() == ".git" || !d.Type().IsRegular() {
					return nil
				}
				ext := filepath.Ext(path)
				if ext == ".scm" || ext == ".lock" {
					if !hasHiddenDir(path) {
						paths = append(paths, path)
					}
				}
				info, err := d.Info()
				if err != nil || info.Size() > maxRepoFileSize {
					return nil
				}
				if !textFile(root, path) {
					return nil
				}
				repoPaths = append(repoPaths, path)
				return nil
			})
		}
		if ctx.Err() != nil {
			return
		}
		slices.Sort(paths)
		slices.Sort(repoPaths)
		a.publishRefresh(&a.filesRevision, revision, Event{Kind: FilesReady, Err: err}, func() {
			a.filePaths = paths
			a.repoFilePaths = repoPaths
		})
	})
}

// hasHiddenDir reports whether a slash path sits inside a dot directory.
func hasHiddenDir(path string) bool {
	dirs := strings.Split(path, "/")
	for _, dir := range dirs[:len(dirs)-1] {
		if strings.HasPrefix(dir, ".") {
			return true
		}
	}
	return false
}

// textFile probes the first 8 KiB of a repository file: text means no NUL byte
// and valid UTF-8. A multi-byte character cut by the probe boundary is not a
// binary signal, so up to three trailing bytes are dropped before the check.
func textFile(root *os.Root, path string) bool {
	f, err := root.Open(path)
	if err != nil {
		return false
	}
	defer f.Close()
	head := make([]byte, 8192)
	n, err := io.ReadFull(f, head)
	if err != nil && err != io.EOF && err != io.ErrUnexpectedEOF {
		return false
	}
	return textHead(head[:n])
}

// textHead is textFile's check on bytes already in memory.
func textHead(head []byte) bool {
	if bytes.IndexByte(head, 0) >= 0 {
		return false
	}
	if utf8.Valid(head) {
		return true
	}
	// 末尾可能是被探测边界切断的半截多字节字符：回退到合法的前缀，且
	// 回退部分必须以一个长度大于自身的 lead 字节开头。完整但非法的序列
	// 与文件中间的坏字节都不算文本。
	for back := 1; back <= 3 && back < len(head); back++ {
		cut := head[:len(head)-back]
		if !utf8.Valid(cut) {
			continue
		}
		need := 0
		switch lead := head[len(cut)]; {
		case lead&0xE0 == 0xC0:
			need = 2
		case lead&0xF0 == 0xE0:
			need = 3
		case lead&0xF8 == 0xF0:
			need = 4
		}
		return need > back
	}
	return false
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
