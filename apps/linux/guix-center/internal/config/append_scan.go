// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import "github.com/shinebreaker/guix-center/internal/sexp"

// scanKind is what one element of a collection value is.
type scanKind int

const (
	scanUnknown    scanKind = iota // a form whose kind the model cannot tell
	scanService                    // (service …) or (simple-service …)
	scanPackage                    // a package spec string or a package variable
	scanFileSystem                 // a (file-system …) record or a reference to one
)

// appendScan is what an append-style or list value yields as a collection:
// its elements with their kinds, the defines it includes through symbol
// references, and whether it holds a part the model could read at all.
type appendScan struct {
	items    []*sexp.Node
	kinds    []scanKind
	foreign  map[*sexp.Node]bool
	linked   []defineRef
	readable bool
}

func (s *appendScan) add(n *sexp.Node, k scanKind, foreign bool) {
	if s == nil || n == nil {
		return
	}
	s.items = append(s.items, n)
	s.kinds = append(s.kinds, k)
	if foreign {
		if s.foreign == nil {
			s.foreign = make(map[*sexp.Node]bool)
		}
		s.foreign[n] = true
	}
}

// merge appends everything sub found. Its elements came through a symbol
// reference, so they are foreign to the collection that merges them.
func (s *appendScan) merge(sub *appendScan) {
	if s == nil || sub == nil {
		return
	}
	if sub.readable {
		s.readable = true
	}
	for i, item := range sub.items {
		s.add(item, sub.kinds[i], true)
	}
	s.linked = append(s.linked, sub.linked...)
}

// singleKind is the one kind every element shares, scanUnknown when the
// elements differ or there are none.
func (s *appendScan) singleKind() scanKind {
	if s == nil {
		return scanUnknown
	}
	kind := scanUnknown
	for _, k := range s.kinds {
		if k == scanUnknown {
			continue
		}
		if kind == scanUnknown {
			kind = k
			continue
		}
		if kind != k {
			return scanUnknown
		}
	}
	return kind
}

func (s *appendScan) collectionKind(define string) Kind {
	switch s.singleKind() {
	case scanService:
		return Services
	case scanPackage:
		return Packages
	case scanFileSystem:
		return FileSystems
	}
	return collectionKindFromName(define)
}

// conflicts reports whether an element contradicts the collection kind a
// caller already knows. An unknown element does not.
func (s *appendScan) conflicts(kind Kind) bool {
	for _, k := range s.kinds {
		if k == scanUnknown {
			continue
		}
		if kindOfScan(k) != kind {
			return true
		}
	}
	return false
}

func kindOfScan(k scanKind) Kind {
	switch k {
	case scanService:
		return Services
	case scanPackage:
		return Packages
	case scanFileSystem:
		return FileSystems
	}
	return ""
}

// elements returns the elements of the one kind.
func (s *appendScan) elements(kind Kind) []*sexp.Node {
	if s == nil {
		return nil
	}
	var out []*sexp.Node
	for i, item := range s.items {
		if kindOfScan(s.kinds[i]) == kind {
			out = append(out, item)
		}
	}
	return out
}

// scanAppendValue reads an (append …) value: each (list …) argument gives
// its elements, each simple-service argument is one service entry, a
// specifications->packages argument gives its specs, a symbol argument is
// resolved and read by the same rules, and any other argument ((map …),
// (let …), a nested compound) stays a read-only part. depth and seen stop
// a reference cycle.
func (m *Model) scanAppendValue(rel string, list *sexp.Node, depth int, seen map[string]bool) *appendScan {
	c := compoundOf(list)
	if c == nil {
		return nil
	}
	s := &appendScan{}
	for _, a := range c.anchors {
		switch {
		case a.head == "list" && a.editable:
			s.readable = true
			for _, item := range a.items {
				s.add(item, m.scanElement(rel, item, depth, seen), false)
			}
		case a.head == "arg" && a.editable:
			s.readable = true
			s.add(a.node, scanService, false)
		case a.head == "specifications->packages" || a.head == "specifications->manifest":
			s.readable = true
			for _, item := range specificationItems(a.node) {
				s.add(item, scanPackage, false)
			}
		case a.node != nil && a.node.Kind == sexp.Symbol:
			sub, ok := m.scanSymbol(rel, a.node, depth, seen)
			if !ok {
				continue
			}
			s.readable = true
			s.merge(sub)
		default:
			s.readable = true
		}
	}
	return s
}

// scanSymbol reads the define a symbol names. It reports false for an
// external or undefined symbol, for a value that is not a list of
// elements, and for a symbol already on the reference chain.
func (m *Model) scanSymbol(rel string, ref *sexp.Node, depth int, seen map[string]bool) (*appendScan, bool) {
	if ref == nil || ref.Kind != sexp.Symbol {
		return nil, false
	}
	name := ref.Text
	if seen[name] || depth >= symbolDepthLimit {
		return nil, false
	}
	site, ok := m.resolveSite(rel, name)
	if !ok {
		return nil, false
	}
	if seen == nil {
		seen = make(map[string]bool)
	}
	seen[name] = true
	sub := m.scanValue(rel, site.value, depth+1, seen)
	delete(seen, name)
	if sub == nil {
		return nil, false
	}
	sub.readable = true
	sub.linked = append([]defineRef{{file: site.file, name: name}}, sub.linked...)
	return sub, true
}

// scanValue reads the value of a define.
func (m *Model) scanValue(rel string, value *sexp.Node, depth int, seen map[string]bool) *appendScan {
	if value == nil {
		return nil
	}
	if isFileSystemForm(value) {
		s := &appendScan{readable: true}
		s.add(value, scanFileSystem, false)
		return s
	}
	if value.Kind == sexp.Quote && len(value.Children) == 1 {
		// '(a b) is data: its elements are the collection.
		list := unwrapList(value)
		items := dataNodes(list)
		if len(items) == 0 || !allKind(items, func(n *sexp.Node) bool {
			return n.Kind == sexp.String || n.Kind == sexp.Symbol
		}) {
			return nil
		}
		s := &appendScan{readable: true}
		for _, item := range items {
			s.add(item, m.scanElement(rel, item, depth, seen), false)
		}
		return s
	}
	list := unwrapList(value)
	if list == nil {
		return nil
	}
	switch list.Head() {
	case "append":
		return m.scanAppendValue(rel, list, depth, seen)
	case "list", "list*", "cons", "cons*":
	case "specifications->packages", "specifications->manifest":
		s := &appendScan{readable: true}
		for _, item := range specificationItems(list) {
			s.add(item, scanPackage, false)
		}
		return s
	default:
		// (map …), (let …), (filter …): a computed list, not data.
		return nil
	}
	s := &appendScan{readable: true}
	for _, item := range dataNodes(list) {
		s.add(item, m.scanElement(rel, item, depth, seen), false)
	}
	return s
}

// scanElement classifies one element of a literal list. A symbol that
// names a define takes that define's kind; a symbol no define names is a
// package variable, the way a package list names packages.
func (m *Model) scanElement(rel string, item *sexp.Node, depth int, seen map[string]bool) scanKind {
	switch {
	case item == nil:
		return scanUnknown
	case isServiceForm(item):
		return scanService
	case isFileSystemForm(item):
		return scanFileSystem
	case item.Kind == sexp.String:
		return scanPackage
	case item.Kind == sexp.Symbol:
		if sub, ok := m.scanSymbol(rel, item, depth, seen); ok {
			return sub.singleKind()
		}
		return scanPackage
	}
	return scanUnknown
}

// specificationItems are the elements of the quoted spec list of
// (specifications->packages '(…)).
func specificationItems(n *sexp.Node) []*sexp.Node {
	if n == nil {
		return nil
	}
	forms := n.Forms()
	if len(forms) < 2 {
		return nil
	}
	inner := unwrapList(forms[1])
	if inner == nil {
		return nil
	}
	return dataNodes(inner)
}
