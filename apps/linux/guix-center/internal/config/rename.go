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
	old      []byte
	spans    []renameSpan
	comments int
	captured *sexp.Node
}

// renameDefine rewrites one top-level define name and every reference to
// it in the repository. References are found by walking symbol nodes and
// asking the model's own resolver, never by a textual replace; a symbol
// bound by an enclosing let/lambda is skipped, comments stay as prose, and
// quoted data, quasiquote data and gexp template symbols are not
// references. Descriptor files under gui-center/modules name the define in
// (define 'name), which is rewritten by a dedicated pass. A file that
// cannot be read or parsed is reported and skipped, except the target file
// itself.
func (m *Model) renameDefine(file, oldName, newName string) (RenameReport, error) {
	var report RenameReport
	if m == nil || m.Repo == nil {
		return report, fmt.Errorf("仓库为空: %w", errs.ErrValidation)
	}
	rel, err := cleanChangePath(file)
	if err != nil {
		return report, err
	}
	if !validSymbolToken(oldName) || !validSymbolToken(newName) || oldName == newName {
		return report, fmt.Errorf("define 名 %q → %q 无效: %w", oldName, newName, errs.ErrValidation)
	}
	if len(m.defines[newName]) > 0 {
		return report, fmt.Errorf("define %s 已存在: %w", newName, errs.ErrValidation)
	}

	files, skipped, err := m.renameFiles(rel, oldName, newName)
	if err != nil {
		return report, err
	}
	target := files[rel]
	if target == nil {
		return report, fmt.Errorf("%s 不在仓库里: %w", rel, errs.ErrNotFound)
	}
	if len(target.spans) == 0 {
		return report, fmt.Errorf("%s 没有 define %s: %w", rel, oldName, errs.ErrNotFound)
	}
	for _, f := range files {
		report.Comments += f.comments
		report.References += len(f.spans)
	}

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
		change, err := renameChange(name, f.old, data, fmt.Sprintf("重命名 define %s → %s（注释提及 %d 处未改）", oldName, newName, report.Comments), "rename:"+oldName)
		if err != nil {
			return report, err
		}
		report.Changes = append(report.Changes, change)
	}
	report.Skipped = skipped
	return report, nil
}

// renameFiles parses every .scm in the repository and collects the target
// define plus references. A malformed or unreadable file other than the
// target is reported in skipped and the walk continues; the target file
// must parse. Descriptor files additionally get their (define 'name)
// entries rewritten.
func (m *Model) renameFiles(targetRel, oldName, newName string) (map[string]*renameFile, []RenameSkipped, error) {
	root, err := os.OpenRoot(m.Repo.Root)
	if err != nil {
		return nil, nil, err
	}
	defer root.Close()
	paths := map[string]bool{targetRel: true}
	err = fs.WalkDir(root.FS(), ".", func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			if d.Name() == ".git" {
				return fs.SkipDir
			}
		} else if strings.HasSuffix(d.Name(), ".scm") {
			paths[path] = true
		}
		return nil
	})
	if err != nil {
		return nil, nil, err
	}
	out := make(map[string]*renameFile, len(paths))
	var skipped []RenameSkipped
	for rel := range paths {
		file := m.Files[rel]
		if file == nil {
			file, err = readFile(root, rel)
			if err != nil {
				if rel == targetRel {
					return nil, nil, fmt.Errorf("%s: %w", rel, err)
				}
				skipped = append(skipped, RenameSkipped{File: rel, Reason: err.Error()})
				continue
			}
		}
		src := file.Src
		f := &renameFile{old: file.Data}
		f.comments = countCommentMentions(src.Root, oldName)
		ownOld := false
		targetForm := false
		for _, form := range src.Root.Forms() {
			name, ok := form.DefineName()
			if !ok {
				continue
			}
			if name == newName {
				return nil, nil, fmt.Errorf("define %s 已存在于 %s: %w", newName, rel, errs.ErrValidation)
			}
			if name != oldName {
				continue
			}
			if rel == targetRel {
				if targetForm {
					return nil, nil, fmt.Errorf("%s 有多个 define %s: %w", rel, oldName, errs.ErrValidation)
				}
				targetForm = true
				target, _ := form.VariableDefinition()
				if target == nil {
					return nil, nil, fmt.Errorf("%s 的 %s 不是变量 define: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				if _, col := src.LineCol(form.Start); col != 1 {
					return nil, nil, fmt.Errorf("%s 的 define %s 不在列 0: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				f.spans = append(f.spans, renameSpan{start: target.Start, end: target.End})
			} else {
				ownOld = true
			}
		}
		if m.isDescriptorFile(rel) {
			for _, form := range src.Root.Forms() {
				walkDescriptorRename(form, oldName, f)
			}
		}
		if rel == targetRel && !targetForm {
			return nil, nil, fmt.Errorf("%s 没有 define %s: %w", rel, oldName, errs.ErrNotFound)
		}
		loaded := m.Files[rel] != nil
		if !ownOld && renameRefersToTarget(rel, targetRel, oldName, loaded, m) {
			walker := &symWalker{visit: renameVisit(f, oldName, newName)}
			for _, form := range src.Root.Forms() {
				if name, value := form.VariableDefinition(); name != nil && rel == targetRel && name.Text == oldName {
					walker.walkScope(value, nil)
				} else {
					walker.walkScope(form, nil)
				}
			}
			if f.captured != nil {
				line, col := src.LineCol(f.captured.Start)
				return nil, nil, fmt.Errorf("%s:%d:%d 的引用会落到局部变量 %s: %w", rel, line, col, newName, errs.ErrValidation)
			}
		}
		out[rel] = f
	}
	sort.Slice(skipped, func(i, j int) bool { return skipped[i].File < skipped[j].File })
	return out, skipped, nil
}

// isDescriptorFile reports a file under the repository's descriptor
// directory. Its (define 'name) entries name config defines.
func (m *Model) isDescriptorFile(rel string) bool {
	dir := strings.TrimSuffix(filepath.ToSlash(m.Repo.DescriptorDir), "/")
	if dir == "" || !strings.HasSuffix(rel, ".scm") {
		return false
	}
	return strings.HasPrefix(rel, dir+"/")
}

// walkDescriptorRename rewrites the (define 'name) entries of a descriptor
// file: the quoted symbol is a reference to the config define, not ordinary
// data. Other quoted values in the file stay untouched, so the rule is the
// exact shape (define '<old name>), not the quote syntax in general.
func walkDescriptorRename(n *sexp.Node, oldName string, f *renameFile) {
	if n == nil || n.Kind != sexp.List || n.Prefix != "" {
		return
	}
	if q := n.SingleArgument("define"); q != nil {
		if q.Kind == sexp.Quote && q.Prefix == "'" && len(q.Children) == 1 &&
			q.Children[0].Kind == sexp.Symbol && q.Children[0].Text == oldName {
			f.spans = append(f.spans, renameSpan{start: q.Children[0].Start, end: q.Children[0].End})
		}
	}
	for _, form := range n.Forms() {
		walkDescriptorRename(form, oldName, f)
	}
}

// renameVisit collects the spans of oldName references the unified
// lexical walker of symbols.go reports. A reference inside the scope of a
// local binding of oldName never arrives; one inside the scope of
// newName would be captured by the rename and stops it.
func renameVisit(f *renameFile, oldName, newName string) func(*symVisit) {
	return func(v *symVisit) {
		if f.captured != nil {
			return
		}
		if v.Node.Text != oldName || scopeBound(v.Scope, oldName) {
			return
		}
		if scopeBound(v.Scope, newName) {
			f.captured = v.Node
			return
		}
		f.spans = append(f.spans, renameSpan{start: v.Node.Start, end: v.Node.End})
	}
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
