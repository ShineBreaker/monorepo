// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"fmt"
	"slices"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// Guix shorthand expands each argument into one module of this family.
func moduleFamily(head string) string {
	switch head {
	case "use-service-modules":
		return "services"
	case "use-package-modules":
		return "packages"
	case "use-system-modules":
		return "system"
	}
	return ""
}

type moduleRef struct {
	path    []string
	options []*sexp.Node
	node    *sexp.Node
}

func importsOf(form *sexp.Node) []moduleRef {
	head := form.Head()
	family := moduleFamily(head)
	if family == "" && head != "use-modules" {
		return nil
	}
	var refs []moduleRef
	for _, item := range form.Forms()[1:] {
		ref := moduleRef{node: item}
		if family != "" {
			if item.Kind != sexp.Symbol || strings.HasPrefix(item.Text, "#:") {
				continue
			}
			ref.path = []string{"gnu", family, item.Text}
		} else {
			if item.Kind != sexp.List {
				continue
			}
			parts := item.Forms()
			if len(parts) > 0 && parts[0].Kind == sexp.List {
				ref.options = parts[1:]
				parts = parts[0].Forms()
			}
			for i, part := range parts {
				if strings.HasPrefix(part.Text, "#:") {
					ref.options = parts[i:]
					break
				}
				if part.Kind != sexp.Symbol && part.Kind != sexp.Number {
					ref.path = nil
					break
				}
				ref.path = append(ref.path, part.Text)
			}
		}
		if len(ref.path) > 0 {
			refs = append(refs, ref)
		}
	}
	return refs
}

// A filtered import can satisfy a generated expression only for the exact
// unqualified names it exposes.
func (r moduleRef) provides(name string) bool {
	if len(r.options) == 0 {
		return true
	}
	if len(r.options) != 2 || r.options[0].Text != "#:select" || r.options[1].Kind != sexp.List {
		return false
	}
	for _, item := range r.options[1].Forms() {
		if item.Kind == sexp.Symbol && item.Text == name {
			return true
		}
	}
	return false
}

func inferImports(m *Model) {
	for _, rel := range importFiles(m) {
		f := m.Files[rel]
		if f == nil || f.Src == nil {
			continue
		}
		for _, form := range f.Src.Root.Forms() {
			for _, ref := range importsOf(form) {
				m.Imports = append(m.Imports, Import{Module: ref.path, File: rel, Start: ref.node.Start, End: ref.node.End})
			}
		}
	}
}

// ensureUseModules makes module's bindings importable in src. target is
// the byte offset of the form the import is for; a negative target means
// no anchoring form (the EnsureFileModules path), the import lands at
// the file head and the scan covers the whole file. An empty bindings
// list means the whole module is needed, so a filtered import of it
// cannot satisfy the request. Only the forms before the anchoring form
// count as existing imports when there is one, replicating the
// service-collection behavior.
func ensureUseModules(src []byte, target int, module, bindings []string) ([]byte, error) {
	parsed, err := sexp.Parse(src)
	if err != nil {
		return nil, err
	}
	children := parsed.Root.Children
	limit := len(children)
	pos := -1
	if target >= 0 {
		limit = 0
		for limit < len(children) && children[limit].End <= target {
			limit++
		}
		for _, form := range children {
			if form.Start > target {
				break
			}
			if form.End > target {
				if form.Kind == sexp.List {
					pos = form.Start
					docs := parsed.Root.LeadingComments(form, func(text string) bool { return !strings.HasPrefix(text, ";;;") })
					if len(docs) > 0 {
						pos = docs[0].Start
					}
				}
				break
			}
		}
		if pos < 0 {
			return nil, fmt.Errorf("无法定位服务集合的导入位置: %w", errs.ErrUnsupportedShape)
		}
	} else {
		// The file head: before the first form, above its doc comments,
		// or offset 0 of an empty file.
		for _, form := range children {
			if form.Kind == sexp.Comment || form.Kind == sexp.Whitespace {
				continue
			}
			pos = form.Start
			if form.Kind == sexp.List {
				docs := parsed.Root.LeadingComments(form, func(text string) bool { return !strings.HasPrefix(text, ";;;") })
				if len(docs) > 0 {
					pos = docs[0].Start
				}
			}
			break
		}
		if pos < 0 {
			pos = 0
		}
	}
	var full, short *sexp.Node
	missing := slices.Clone(bindings)
	unrestricted := false
	restricted := false
	for _, form := range children[:limit] {
		if full == nil && form.IsList("use-modules") {
			full = form
		}
		if family := moduleFamily(form.Head()); family != "" && len(module) == 3 && module[0] == "gnu" && module[1] == family && short == nil {
			short = form
		}
		for _, ref := range importsOf(form) {
			if !slices.Equal(ref.path, module) {
				continue
			}
			if len(ref.options) == 0 {
				unrestricted = true
				missing = nil
				continue
			}
			restricted = true
			missing = slices.DeleteFunc(missing, ref.provides)
		}
	}
	if len(bindings) == 0 {
		if unrestricted {
			return src, nil
		}
	} else if len(missing) == 0 {
		return src, nil
	}
	if len(bindings) > 0 && short != nil && !restricted {
		return insertModule(src, short, module[2], module), nil
	}
	arg := "(" + strings.Join(module, " ") + ")"
	if len(bindings) > 0 && restricted {
		arg = "(" + arg + " #:select (" + strings.Join(missing, " ") + "))"
	}
	if full != nil {
		return insertModule(src, full, arg, module), nil
	}
	return sexp.Insert(src, pos, []byte("(use-modules "+arg+")\n\n")), nil
}

func insertModule(src []byte, useModules *sexp.Node, moduleForm string, module []string) []byte {
	forms := useModules.Forms()
	var anchor *sexp.Node
	if len(forms) > 1 {
		anchor = forms[1]
	}
	multiline := bytes.IndexByte(src[useModules.Open:useModules.Close], '\n') >= 0
	// Two entries establish the ordering direction. Preserve annotated groups in place.
	refs := importsOf(useModules)
	if len(refs) >= 2 && len(refs) == len(forms)-1 && !bytes.ContainsRune(src[useModules.Open:useModules.Close], ';') {
		cmp := func(a, b moduleRef) int { return slices.Compare(a.path, b.path) }
		direction := 1
		if cmp(refs[0], refs[len(refs)-1]) > 0 {
			direction = -1
		}
		if slices.IsSortedFunc(refs, func(a, b moduleRef) int { return direction * cmp(a, b) }) {
			for _, ref := range refs {
				if direction*slices.Compare(module, ref.path) >= 0 {
					continue
				}
				sep := " "
				if multiline {
					sep = "\n" + strings.Repeat(" ", columnAt(src, ref.node.Start))
				}
				return sexp.Insert(src, ref.node.Start, []byte(moduleForm+sep))
			}
		}
	}
	if !multiline {
		if len(forms) == 1 {
			return sexp.Insert(src, forms[0].End, []byte(" "+moduleForm))
		}
		return sexp.Insert(src, useModules.Close, []byte(" "+moduleForm))
	}
	if anchor == nil {
		return sexp.Insert(src, forms[0].End, []byte("\n  "+moduleForm))
	}
	indent := strings.Repeat(" ", columnAt(src, anchor.Start))
	closeLine := bytes.LastIndexByte(src[:useModules.Close], '\n') + 1
	if closeLine > 0 && allBlankBytes(src[closeLine:useModules.Close]) {
		return sexp.Insert(src, closeLine, []byte(indent+moduleForm+"\n"))
	}
	return sexp.Insert(src, useModules.Close, []byte("\n"+indent+moduleForm))
}

func importFiles(m *Model) []string {
	files := append([]string(nil), m.LoadOrder...)
	seen := make(map[string]bool, len(files))
	for _, rel := range files {
		seen[rel] = true
	}
	var rest []string
	for rel := range m.Files {
		if !seen[rel] {
			rest = append(rest, rel)
		}
	}
	sort.Strings(rest)
	return append(files, rest...)
}

// ensureFileModules imports every space-separated module path into file
// through the same ensureUseModules pass the service collections use,
// anchored at the file head. A module already imported (unrestricted)
// and duplicate entries in the input collapse; a file needing no edit
// yields nil changes.
func (m *Model) ensureFileModules(file string, modules []string) ([]Change, error) {
	rel, err := cleanChangePath(file)
	if err != nil {
		return nil, err
	}
	f := m.Files[rel]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s 未加载: %w", rel, errs.ErrNotFound)
	}
	data := f.Data
	changed := false
	seen := make(map[string]bool)
	for _, module := range modules {
		parts := strings.Fields(module)
		if len(parts) == 0 {
			return nil, fmt.Errorf("模块名 %q 无效: %w", module, errs.ErrValidation)
		}
		for _, part := range parts {
			if !validSymbolToken(part) {
				return nil, fmt.Errorf("模块名 %q 无效: %w", module, errs.ErrValidation)
			}
		}
		key := strings.Join(parts, " ")
		if seen[key] {
			continue
		}
		seen[key] = true
		updated, err := ensureUseModules(data, -1, parts, nil)
		if err != nil {
			return nil, err
		}
		if !bytes.Equal(updated, data) {
			changed = true
			data = updated
		}
	}
	if !changed {
		return nil, nil
	}
	summary := fmt.Sprintf("导入模块 %s", strings.Join(modules, "、"))
	change, err := m.change(rel, data, summary, "imports")
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
