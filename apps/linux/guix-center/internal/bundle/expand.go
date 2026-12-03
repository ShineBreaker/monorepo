// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package bundle

import (
	"fmt"
	"os"
	"path/filepath"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

func expand(opts Options) (*Result, error) {
	if opts.Entry == "" {
		return nil, fmt.Errorf("入口为空: %w", errs.ErrValidation)
	}
	entry, err := filepath.Abs(opts.Entry)
	if err != nil {
		return nil, err
	}
	maxDepth := opts.MaxDepth
	if maxDepth <= 0 {
		maxDepth = 64
	}
	e := &expander{
		entryDir: filepath.Dir(entry),
		maxDepth: maxDepth,
		seen:     make(map[string]bool),
		stack:    make(map[string]bool),
	}
	data, err := e.expandFile(entry, 0)
	if err != nil {
		return nil, err
	}
	return &Result{Bytes: data, Files: e.files, Loads: e.loads}, nil
}

type expander struct {
	entryDir string
	maxDepth int
	files    []string
	loads    int
	seen     map[string]bool
	stack    map[string]bool
}

func (e *expander) expandFile(path string, depth int) ([]byte, error) {
	if depth > e.maxDepth {
		return nil, fmt.Errorf("load 链超过 %d 层: %s", e.maxDepth, path)
	}
	abs, err := filepath.Abs(path)
	if err != nil {
		return nil, err
	}
	if e.stack[abs] {
		return nil, fmt.Errorf("%w: %s", ErrLoadCycle, abs)
	}
	data, err := os.ReadFile(abs)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, fmt.Errorf("%s: %w", abs, errs.ErrNotFound)
		}
		return nil, err
	}
	if !e.seen[abs] {
		e.seen[abs] = true
		rel, err := filepath.Rel(e.entryDir, abs)
		if err != nil {
			return nil, err
		}
		e.files = append(e.files, filepath.ToSlash(rel))
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", abs, err)
	}
	e.stack[abs] = true
	defer delete(e.stack, abs)

	var out []byte
	last := 0
	for _, form := range src.Root.Forms() {
		target, ok := loadForm(form)
		if !ok {
			continue
		}
		if form.Start < last || form.End > len(data) {
			return nil, fmt.Errorf("%s: load 形式区间无效: %w", abs, errs.ErrValidation)
		}
		targetPath := target
		if !filepath.IsAbs(targetPath) {
			targetPath = filepath.Join(filepath.Dir(abs), filepath.FromSlash(target))
		}
		targetPath = filepath.Clean(targetPath)
		if _, err := os.Stat(targetPath); err != nil {
			if os.IsNotExist(err) {
				return nil, fmt.Errorf("%s: %w", targetPath, errs.ErrNotFound)
			}
			return nil, err
		}
		out = append(out, data[last:form.Start]...)
		child, err := e.expandFile(targetPath, depth+1)
		if err != nil {
			return nil, err
		}
		out = append(out, child...)
		e.loads++
		last = form.End
	}
	out = append(out, data[last:]...)
	return out, nil
}

func loadForm(form *sexp.Node) (string, bool) {
	if form == nil || form.Kind != sexp.List || form.Head() != "load" {
		return "", false
	}
	forms := form.Forms()
	if len(forms) != 2 || forms[1].Kind != sexp.String {
		return "", false
	}
	value, ok := forms[1].Value()
	if !ok || value == "" {
		return "", false
	}
	return value, true
}

func defaultDestination(entry string) Destination {
	abs, err := filepath.Abs(entry)
	if err != nil {
		abs = entry
	}
	return Destination{
		Dir:  filepath.Join(filepath.Dir(abs), "tmp"),
		Name: "config.scm",
	}
}

func writeBundle(dir, name string, content []byte) (string, error) {
	if dir == "" || name == "" {
		return "", fmt.Errorf("目录或文件名为空: %w", errs.ErrValidation)
	}
	if filepath.Base(name) != name {
		return "", fmt.Errorf("文件名 %q 含路径: %w", name, errs.ErrValidation)
	}
	abs, err := filepath.Abs(dir)
	if err != nil {
		return "", err
	}
	if err := os.MkdirAll(abs, 0o755); err != nil {
		return "", err
	}
	tmp, err := os.CreateTemp(abs, "."+name+".tmp-*")
	if err != nil {
		return "", err
	}
	tmpName := tmp.Name()
	remove := true
	defer func() {
		tmp.Close()
		if remove {
			os.Remove(tmpName)
		}
	}()
	if err := tmp.Chmod(0o600); err != nil {
		return "", err
	}
	if _, err := tmp.Write(content); err != nil {
		return "", err
	}
	if err := tmp.Sync(); err != nil {
		return "", err
	}
	if err := tmp.Close(); err != nil {
		return "", err
	}
	target := filepath.Join(abs, name)
	if err := os.Rename(tmpName, target); err != nil {
		return "", err
	}
	remove = false
	return target, nil
}
