// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// renameSpan is one symbol occurrence to replace.
type renameSpan struct {
	start int
	end   int
}

// renameFile is one scanned .scm file: its original bytes, parsed source,
// the symbol spans to rewrite and the number of comment mentions left
// untouched for the report.
type renameFile struct {
	rel      string
	old      []byte
	src      *sexp.Source
	spans    []renameSpan
	comments int
}

// renameDefine rewrites one top-level define name and every reference to
// it in the repository. References are found by walking symbol nodes and
// asking the model's own resolver, never by a textual replace; a symbol
// bound by an enclosing let/lambda is skipped, and comments stay as prose.
func (m *Model) renameDefine(file, oldName, newName string) ([]Change, error) {
	if m == nil || m.Repo == nil {
		return nil, fmt.Errorf("仓库为空: %w", errs.ErrValidation)
	}
	rel, err := cleanChangePath(file)
	if err != nil {
		return nil, err
	}
	if !validSymbolToken(oldName) || !validSymbolToken(newName) || oldName == newName {
		return nil, fmt.Errorf("define 名 %q → %q 无效: %w", oldName, newName, errs.ErrValidation)
	}
	if len(m.defines[newName]) > 0 {
		return nil, fmt.Errorf("define %s 已存在: %w", newName, errs.ErrValidation)
	}

	files, err := m.renameFiles(rel, oldName, newName)
	if err != nil {
		return nil, err
	}
	target := files[rel]
	if target == nil {
		return nil, fmt.Errorf("%s 不在仓库里: %w", rel, errs.ErrNotFound)
	}
	if len(target.spans) == 0 {
		return nil, fmt.Errorf("%s 没有 define %s: %w", rel, oldName, errs.ErrNotFound)
	}
	commentCount := 0
	for _, f := range files {
		commentCount += f.comments
	}

	var changes []Change
	rels := make([]string, 0, len(files))
	for name := range files {
		rels = append(rels, name)
	}
	sort.Strings(rels)
	for _, name := range rels {
		f := files[name]
		if len(f.spans) == 0 {
			continue
		}
		data := applyRename(f.old, f.spans, newName)
		change, err := renameChange(name, f.old, data, fmt.Sprintf("重命名 define %s → %s（注释提及 %d 处未改）", oldName, newName, commentCount), "rename:"+oldName)
		if err != nil {
			return nil, err
		}
		changes = append(changes, change)
	}
	return changes, nil
}

// renameFiles parses every .scm in the repository and collects the target
// define plus references. The target file is always included even when the
// walk skips it; an unreadable or malformed .scm is an error rather than a
// silent partial rename.
func (m *Model) renameFiles(targetRel, oldName, newName string) (map[string]*renameFile, error) {
	paths := make(map[string]bool)
	err := filepath.WalkDir(m.Repo.Root, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			if d.Name() == ".git" {
				return filepath.SkipDir
			}
			return nil
		}
		if strings.HasSuffix(d.Name(), ".scm") {
			rel, err := filepath.Rel(m.Repo.Root, path)
			if err != nil {
				return err
			}
			paths[filepath.ToSlash(rel)] = true
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	paths[targetRel] = true
	out := make(map[string]*renameFile, len(paths))
	for rel := range paths {
		old, err := m.renameRead(rel)
		if err != nil {
			return nil, err
		}
		src, err := sexp.Parse(old)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", rel, err)
		}
		f := &renameFile{rel: rel, old: old, src: src}
		f.comments = countCommentMentions(src.Root, oldName)
		ownOld := false
		targetForm := false
		for _, form := range src.Root.Forms() {
			name, ok := defineName(form)
			if !ok {
				continue
			}
			if name == newName {
				return nil, fmt.Errorf("define %s 已存在于 %s: %w", newName, rel, errs.ErrValidation)
			}
			if name != oldName {
				continue
			}
			if rel == targetRel {
				if targetForm {
					return nil, fmt.Errorf("%s 有多个 define %s: %w", rel, oldName, errs.ErrValidation)
				}
				targetForm = true
				forms := form.Forms()
				if len(forms) < 2 || forms[1].Kind != sexp.Symbol {
					return nil, fmt.Errorf("%s 的 define %s 不是符号名: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				f.spans = append(f.spans, renameSpan{start: forms[1].Start, end: forms[1].End})
			} else {
				ownOld = true
			}
		}
		if rel != targetRel && ownOld {
			// The file has its own top-level define of the name; references
			// in it resolve locally, so no symbol in this file changes.
			out[rel] = f
			continue
		}
		loaded := m.Files[rel] != nil
		for _, form := range src.Root.Forms() {
			if name, ok := defineName(form); ok && name == oldName && rel == targetRel {
				// The define name itself was added above; only walk its value.
				forms := form.Forms()
				for _, child := range forms[2:] {
					walkRename(child, oldName, false, rel, targetRel, loaded, m, f)
				}
				continue
			}
			walkRename(form, oldName, false, rel, targetRel, loaded, m, f)
		}
		out[rel] = f
	}
	return out, nil
}

// renameRead uses the loaded bytes when the model has them, so the change
// compares against the same base the write path will check.
func (m *Model) renameRead(rel string) ([]byte, error) {
	if f := m.Files[rel]; f != nil {
		return f.Data, nil
	}
	data, err := os.ReadFile(m.Repo.Abs(rel))
	if err != nil {
		return nil, err
	}
	return data, nil
}

// walkRename visits one form, tracking whether oldName is locally bound.
// The special forms are the binding constructs that can shadow a top-level
// define; a generic walk would rename the bound occurrences too.
func walkRename(n *sexp.Node, oldName string, shadowed bool, file, targetFile string, loaded bool, m *Model, f *renameFile) {
	if n == nil {
		return
	}
	if n.Kind == sexp.Symbol {
		if !shadowed && n.Text == oldName && renameRefersToTarget(file, targetFile, oldName, loaded, m) {
			f.spans = append(f.spans, renameSpan{start: n.Start, end: n.End})
		}
		return
	}
	if n.Kind == sexp.Quote {
		if n.Prefix == "'" {
			return // quoted data, not a reference
		}
		for _, child := range n.Children {
			walkRename(child, oldName, shadowed, file, targetFile, loaded, m, f)
		}
		return
	}
	if n.Kind != sexp.List {
		return
	}
	forms := n.Forms()
	if len(forms) == 0 {
		return
	}
	switch n.Head() {
	case "let", "let*", "letrec", "letrec*":
		idx := 1
		bodyShadow := shadowed
		if len(forms) > 1 && forms[1].Kind == sexp.Symbol {
			// Named let: (let loop ((x v)) body).
			if forms[1].Text == oldName {
				bodyShadow = true
			}
			idx = 2
		}
		if len(forms) > idx && forms[idx].Kind == sexp.List {
			bindings := forms[idx].Forms()
			sequential := n.Head() != "let" && n.Head() != "letrec"
			for _, binding := range bindings {
				parts := binding.Forms()
				if len(parts) < 2 {
					continue
				}
				for _, value := range parts[1:] {
					walkRename(value, oldName, shadowed, file, targetFile, loaded, m, f)
				}
				if parts[0].Text == oldName {
					bodyShadow = true
					if sequential {
						shadowed = true
					}
				}
			}
		}
		for _, body := range forms[idx+1:] {
			walkRename(body, oldName, bodyShadow, file, targetFile, loaded, m, f)
		}
		return
	case "lambda":
		bodyShadow := shadowed
		if len(forms) > 1 && bindingHasName(forms[1], oldName) {
			bodyShadow = true
		}
		for _, body := range forms[2:] {
			walkRename(body, oldName, bodyShadow, file, targetFile, loaded, m, f)
		}
		return
	case "define", "define*", "define-public":
		if len(forms) >= 2 {
			if bindingHasName(forms[1], oldName) {
				for _, body := range forms[2:] {
					walkRename(body, oldName, true, file, targetFile, loaded, m, f)
				}
				return
			}
			for _, body := range forms[2:] {
				walkRename(body, oldName, shadowed, file, targetFile, loaded, m, f)
			}
			return
		}
	case "do":
		bodyShadow := shadowed
		if len(forms) > 1 && forms[1].Kind == sexp.List {
			for _, binding := range forms[1].Forms() {
				parts := binding.Forms()
				if len(parts) > 0 && parts[0].Text == oldName {
					bodyShadow = true
				}
				for _, value := range parts[1:] {
					walkRename(value, oldName, shadowed, file, targetFile, loaded, m, f)
				}
			}
		}
		for _, body := range forms[2:] {
			walkRename(body, oldName, bodyShadow, file, targetFile, loaded, m, f)
		}
		return
	case "guard":
		bodyShadow := shadowed
		if len(forms) > 1 && forms[1].Kind == sexp.List {
			parts := forms[1].Forms()
			if len(parts) > 0 && parts[0].Text == oldName {
				bodyShadow = true
			}
		}
		for _, body := range forms[2:] {
			walkRename(body, oldName, bodyShadow, file, targetFile, loaded, m, f)
		}
		return
	}
	for _, child := range forms {
		walkRename(child, oldName, shadowed, file, targetFile, loaded, m, f)
	}
}

// bindingHasName reports whether a binding form (a symbol, a list of
// parameters, or a define target) names oldName.
func bindingHasName(n *sexp.Node, oldName string) bool {
	if n == nil {
		return false
	}
	if n.Kind == sexp.Symbol {
		return n.Text == oldName
	}
	if n.Kind != sexp.List {
		return false
	}
	forms := n.Forms()
	for _, form := range forms {
		if bindingHasName(form, oldName) {
			return true
		}
	}
	return false
}

// renameRefersToTarget asks the model resolver (or, for an unloaded file,
// the fact that it has no local define of the name) whether this symbol
// names the target define.
func renameRefersToTarget(file, targetFile, oldName string, loaded bool, m *Model) bool {
	if file == targetFile {
		return true
	}
	if loaded {
		site, ok := m.resolveSite(file, oldName)
		return ok && site.file == targetFile && site.name == oldName
	}
	return true
}

// applyRename applies non-overlapping spans from the end so offsets stay
// valid. Spans are already unique: a define name and its references are
// different nodes.
func applyRename(data []byte, spans []renameSpan, newName string) []byte {
	sort.Slice(spans, func(i, j int) bool { return spans[i].start > spans[j].start })
	for _, span := range spans {
		data = append(append(append([]byte(nil), data[:span.start]...), []byte(newName)...), data[span.end:]...)
	}
	return data
}

func renameChange(rel string, old, new []byte, summary, source string) (Change, error) {
	if err := validateEdit(rel, new); err != nil {
		return Change{}, err
	}
	return Change{File: rel, Old: old, New: new, Summary: summary, Source: source}, nil
}

func countCommentMentions(root *sexp.Node, name string) int {
	count := 0
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil {
			return
		}
		if n.Kind == sexp.Comment {
			count += strings.Count(n.Text, name)
		}
		for _, child := range n.Children {
			walk(child)
		}
	}
	walk(root)
	return count
}
