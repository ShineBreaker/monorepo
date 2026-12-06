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

// renameMode says what the current form is: executable code, quasiquoted
// data (only unquote is code) or a gexp template (only ungexp is host
// code). Symbols in the two data modes are values or build-time bindings,
// not references to the repository define being renamed.
type renameMode int

const (
	renameCode renameMode = iota
	renameQuasiquote
	renameGexp
)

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
		return nil, nil, err
	}
	paths[targetRel] = true
	out := make(map[string]*renameFile, len(paths))
	var skipped []RenameSkipped
	for rel := range paths {
		old, err := m.renameRead(rel)
		if err != nil {
			if rel == targetRel {
				return nil, nil, fmt.Errorf("%s: %w", rel, err)
			}
			skipped = append(skipped, RenameSkipped{File: rel, Reason: err.Error()})
			continue
		}
		src, err := sexp.Parse(old)
		if err != nil {
			if rel == targetRel {
				return nil, nil, fmt.Errorf("%s: %w", rel, err)
			}
			skipped = append(skipped, RenameSkipped{File: rel, Reason: err.Error()})
			continue
		}
		f := &renameFile{rel: rel, old: old, src: src}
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
				forms := form.Forms()
				if len(forms) < 2 || forms[1].Kind != sexp.Symbol {
					return nil, nil, fmt.Errorf("%s 的 define %s 不是符号名: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				switch form.Head() {
				case "define", "define*", "define-public":
				default:
					return nil, nil, fmt.Errorf("%s 的 %s 不是变量 define: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				if _, col := src.LineCol(form.Start); col != 1 {
					return nil, nil, fmt.Errorf("%s 的 define %s 不在列 0: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				f.spans = append(f.spans, renameSpan{start: forms[1].Start, end: forms[1].End})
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
		if rel != targetRel && ownOld {
			// The file has its own top-level define of the name; references
			// in it resolve locally, so no symbol in this file changes.
			out[rel] = f
			continue
		}
		loaded := m.Files[rel] != nil
		for _, form := range src.Root.Forms() {
			if name, ok := form.DefineName(); ok && name == oldName && rel == targetRel {
				// The define name itself was added above; only walk its value.
				forms := form.Forms()
				for _, child := range forms[2:] {
					walkRename(child, oldName, false, renameCode, rel, targetRel, loaded, m, f)
				}
				continue
			}
			walkRename(form, oldName, false, renameCode, rel, targetRel, loaded, m, f)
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
	if n == nil || n.Kind != sexp.List {
		return
	}
	forms := n.Forms()
	if len(forms) >= 2 && forms[0].Kind == sexp.Symbol && forms[0].Text == "define" {
		q := forms[1]
		if q.Kind == sexp.Quote && q.Prefix == "'" && len(q.Children) == 1 &&
			q.Children[0].Kind == sexp.Symbol && q.Children[0].Text == oldName {
			f.spans = append(f.spans, renameSpan{start: q.Children[0].Start, end: q.Children[0].End})
		}
	}
	for _, form := range forms {
		walkDescriptorRename(form, oldName, f)
	}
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

// walkRename visits one form, tracking whether oldName is locally bound and
// whether the form is executable code, quasiquote data or a gexp template.
// The special forms are the binding constructs that can shadow a top-level
// define; a generic walk would rename the bound occurrences too.
func walkRename(n *sexp.Node, oldName string, shadowed bool, mode renameMode, file, targetFile string, loaded bool, m *Model, f *renameFile) {
	if n == nil {
		return
	}
	if n.Kind == sexp.Symbol {
		if mode == renameCode && !shadowed && n.Text == oldName && renameRefersToTarget(file, targetFile, oldName, loaded, m) {
			f.spans = append(f.spans, renameSpan{start: n.Start, end: n.End})
		}
		return
	}
	if n.Kind == sexp.Quote {
		walkRenameQuote(n, oldName, shadowed, mode, file, targetFile, loaded, m, f)
		return
	}
	if n.Kind != sexp.List {
		return
	}
	forms := n.Forms()
	if len(forms) == 0 {
		return
	}
	if mode != renameCode {
		// Quasiquote data and gexp templates are not host code. Only the
		// matching unquote read macro is an expression again; a (unquote …)
		// list form is accepted too for sources the reader leaves as lists.
		if mode == renameQuasiquote && (n.Head() == "unquote" || n.Head() == "unquote-splicing") {
			for _, child := range forms[1:] {
				walkRename(child, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
			}
			return
		}
		for _, child := range forms {
			walkRename(child, oldName, shadowed, mode, file, targetFile, loaded, m, f)
		}
		return
	}
	switch n.Head() {
	case "quote":
		return
	case "quasiquote":
		for _, child := range forms[1:] {
			walkRename(child, oldName, shadowed, renameQuasiquote, file, targetFile, loaded, m, f)
		}
		return
	case "unquote", "unquote-splicing":
		for _, child := range forms[1:] {
			walkRename(child, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
		}
		return
	case "let", "let*", "letrec", "letrec*":
		walkRenameLet(n, forms, oldName, shadowed, file, targetFile, loaded, m, f)
		return
	case "lambda":
		bodyShadow := shadowed
		if len(forms) > 1 && bindingHasName(forms[1], oldName) {
			bodyShadow = true
		}
		for _, body := range forms[2:] {
			walkRename(body, oldName, bodyShadow, renameCode, file, targetFile, loaded, m, f)
		}
		return
	case "define", "define*", "define-public":
		if len(forms) >= 2 {
			if bindingHasName(forms[1], oldName) {
				for _, body := range forms[2:] {
					walkRename(body, oldName, true, renameCode, file, targetFile, loaded, m, f)
				}
				return
			}
			for _, body := range forms[2:] {
				walkRename(body, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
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
					walkRename(value, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
				}
			}
		}
		for _, body := range forms[2:] {
			walkRename(body, oldName, bodyShadow, renameCode, file, targetFile, loaded, m, f)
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
			walkRename(body, oldName, bodyShadow, renameCode, file, targetFile, loaded, m, f)
		}
		return
	}
	for _, child := range forms {
		walkRename(child, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
	}
}

// walkRenameLet handles the let family: bindings' init expressions, then the
// body with the binding names shadowed. A named let's name shadows the body
// only, not the init expressions.
func walkRenameLet(n *sexp.Node, forms []*sexp.Node, oldName string, shadowed bool, file, targetFile string, loaded bool, m *Model, f *renameFile) {
	idx := 1
	bodyShadow := shadowed
	if len(forms) > 1 && forms[1].Kind == sexp.Symbol {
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
				walkRename(value, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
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
		walkRename(body, oldName, bodyShadow, renameCode, file, targetFile, loaded, m, f)
	}
}

// walkRenameQuote follows the read macros: quote is data, quasiquote keeps
// only its unquotes as code, a gexp keeps only its ungexps as host code.
func walkRenameQuote(n *sexp.Node, oldName string, shadowed bool, mode renameMode, file, targetFile string, loaded bool, m *Model, f *renameFile) {
	if len(n.Children) == 0 {
		return
	}
	child := n.Children[0]
	switch n.Prefix {
	case "'":
		return
	case "`":
		walkRename(child, oldName, shadowed, renameQuasiquote, file, targetFile, loaded, m, f)
	case ",", ",@":
		if mode == renameQuasiquote || mode == renameCode {
			walkRename(child, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
		}
	case "#~":
		if mode == renameQuasiquote {
			return
		}
		walkRename(child, oldName, shadowed, renameGexp, file, targetFile, loaded, m, f)
	case "#$", "#$@":
		if mode == renameGexp {
			walkRename(child, oldName, shadowed, renameCode, file, targetFile, loaded, m, f)
		}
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
