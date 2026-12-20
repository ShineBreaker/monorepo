// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

// scanKind is what one element of a collection value is.
type scanKind int

const (
	scanUnknown    scanKind = iota // a form whose kind the model cannot tell
	scanService                    // (service …) or (simple-service …)
	scanPackage                    // a package specification or a package variable of a packages collection
	scanFileSystem                 // a (file-system …) record or a reference to one
	scanString                     // a string or symbol that is plain data, not any of the above
)

// appendScan is what an append-style or list value yields as a collection:
// its elements with their kinds, the defines it includes through symbol
// references, and whether it holds a part the model could read at all.
type appendScan struct {
	items         []*sexp.Node
	kinds         []scanKind
	origins       []string    // file each item's bytes live in
	sources       []defineRef // define each item's bytes come from, zero for a literal entry
	foreign       map[*sexp.Node]bool
	linked        []defineRef
	machineSlices []machineSliceRef
	readable      bool

	// assembly inputs: an (append …) is pure wiring when every argument is
	// a bare symbol and at least one of them resolves to a data list. A
	// literal argument (a (list …), a specifications call, a whole service
	// form, a machine slice, a computed form) makes it data, not wiring.
	literalArgs int
	symbolArgs  int
	refKinds    []scanKind
}

// machineSliceRef is an (append …) argument that reads a machine archive key
// holding a list; the archive resolves its size at Load time.
type machineSliceRef struct {
	key      string
	required bool
}

func (s *appendScan) add(n *sexp.Node, k scanKind, foreign bool, origin string, source defineRef) {
	if s == nil || n == nil {
		return
	}
	s.items = append(s.items, n)
	s.kinds = append(s.kinds, k)
	s.origins = append(s.origins, origin)
	s.sources = append(s.sources, source)
	if foreign {
		if s.foreign == nil {
			s.foreign = make(map[*sexp.Node]bool)
		}
		s.foreign[n] = true
	}
}

// merge appends everything sub found. Its elements came through a symbol
// reference, so they are foreign to the collection that merges them, and
// an element whose own source is empty comes from the define the reference
// names (sub.linked[0], prepended by scanSymbol). An element from a deeper
// reference keeps that deeper define, so per-entry coverage names the
// leaf define that owns the bytes.
func (s *appendScan) merge(sub *appendScan) {
	if s == nil || sub == nil {
		return
	}
	if sub.readable {
		s.readable = true
	}
	var ref defineRef
	if len(sub.linked) > 0 {
		ref = sub.linked[0]
	}
	for i, item := range sub.items {
		origin := ""
		if i < len(sub.origins) {
			origin = sub.origins[i]
		}
		source := defineRef{}
		if i < len(sub.sources) {
			source = sub.sources[i]
		}
		if source.name == "" {
			source = ref
		}
		s.add(item, sub.kinds[i], true, origin, source)
	}
	s.linked = append(s.linked, sub.linked...)
	s.machineSlices = append(s.machineSlices, sub.machineSlices...)
}

// scanKindOfKind is the element kind a collection of kind reads.
func scanKindOfKind(kind Kind) scanKind {
	switch kind {
	case Services:
		return scanService
	case Packages:
		return scanPackage
	case FileSystems:
		return scanFileSystem
	case Strings:
		return scanString
	}
	return scanUnknown
}

// isAssembly reports that the scanned (append …) value is pure wiring: it
// has no literal argument, at least one argument is a bare symbol, and
// every symbol argument that resolves inside the repository reads another
// collection define of this collection's kind. A symbol outside the
// repository is an external list the model cannot expand; it is wiring
// too, since it contributes no literal entry. Every element therefore
// came through a reference (foreign), and the collection owns nothing.
func (s *appendScan) isAssembly(kind Kind) bool {
	if s == nil || !s.readable || s.literalArgs > 0 || len(s.machineSlices) > 0 {
		return false
	}
	if s.symbolArgs == 0 || len(s.refKinds) == 0 {
		return false
	}
	want := scanKindOfKind(kind)
	if want == scanUnknown {
		return false
	}
	for _, k := range s.refKinds {
		if k != want {
			return false
		}
	}
	for _, item := range s.items {
		if !s.foreign[item] {
			return false
		}
	}
	return true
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
	if kind := kindOfScan(s.singleKind()); kind != "" {
		return kind
	}
	// The elements disagree or the model could read none of them: the
	// define name decides, then a specifications anchor and plain data.
	if kind := collectionKindFromName(define); kind != "" {
		return kind
	}
	if s.hasKind(scanPackage) {
		return Packages
	}
	if s.hasKind(scanString) {
		return Strings
	}
	return ""
}

// hasKind reports whether some element has this kind.
func (s *appendScan) hasKind(k scanKind) bool {
	if s == nil {
		return false
	}
	for _, kind := range s.kinds {
		if kind == k {
			return true
		}
	}
	return false
}

// conflicts reports whether an element contradicts the collection kind a
// caller already knows. An unknown element and a plain string or symbol do
// not: they are no item of any other kind, they just are not packages.
func (s *appendScan) conflicts(kind Kind) bool {
	for _, k := range s.kinds {
		if k == scanUnknown || k == scanString {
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
	case scanString:
		return Strings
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
// (let …), a nested compound) stays a read-only part. anchor names the
// collection the value belongs to, which decides whether a bare string or
// symbol is a package; depth and seen stop a reference cycle.
func (m *Model) scanAppendValue(rel, anchor string, list *sexp.Node, depth int, seen map[string]bool) *appendScan {
	c := compoundOf(list)
	if c == nil {
		return nil
	}
	s := &appendScan{}
	for _, a := range c.anchors {
		switch {
		case a.head == "list" && a.editable:
			s.literalArgs++
			s.readable = true
			for _, item := range a.items {
				s.add(item, m.scanElement(rel, anchor, item, depth, seen), false, rel, defineRef{})
			}
		case a.head == "arg" && a.editable:
			s.literalArgs++
			s.readable = true
			s.add(a.node, scanService, false, rel, defineRef{})
		case a.head == "specifications->packages" || a.head == "specifications->manifest":
			s.literalArgs++
			s.readable = true
			for _, item := range specificationItems(a.node) {
				s.add(item, scanPackage, false, rel, defineRef{})
			}
		case a.node != nil && a.node.Kind == sexp.List:
			s.literalArgs++
			// (machine-required 'kernel-hardware-arguments) is one slice of
			// the append: its items live in the machine archive, not here.
			if key, required, _, ok := machineRefOf(a.node, m.Files[rel].Data); ok {
				s.readable = true
				s.machineSlices = append(s.machineSlices, machineSliceRef{key: key, required: required})
				continue
			}
			// A let/begin wrapper around a service list is still that list:
			// unwrap it when the tail reads as services only.
			if inner := unwrapScopedBody(a.node); inner != nil {
				if sub := m.scanValue(rel, anchor, inner, depth+1, seen); sub != nil && sub.singleKind() == scanService {
					s.readable = true
					for _, item := range sub.elements(Services) {
						s.add(item, scanService, false, rel, defineRef{})
					}
					continue
				}
			}
			s.readable = true
			s.add(a.node, scanUnknown, false, rel, defineRef{})
		case a.node != nil && a.node.Kind == sexp.Symbol:
			s.symbolArgs++
			sub, ok := m.scanSymbol(rel, anchor, a.node, depth, seen)
			if !ok {
				continue
			}
			s.readable = true
			s.refKinds = append(s.refKinds, sub.singleKind())
			s.merge(sub)
		default:
			s.literalArgs++
			s.readable = true
		}
	}
	return s
}

// scanSymbol reads the define a symbol names. It reports false for an
// external or undefined symbol, for a value that is not a list of
// elements, and for a symbol already on the reference chain.
func (m *Model) scanSymbol(rel, anchor string, ref *sexp.Node, depth int, seen map[string]bool) (*appendScan, bool) {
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
	sub := m.scanValue(site.file, anchor, site.value, depth+1, seen)
	delete(seen, name)
	if sub == nil {
		return nil, false
	}
	sub.readable = true
	sub.linked = append([]defineRef{{file: site.file, name: name}}, sub.linked...)
	return sub, true
}

// scanValue reads the value of a define.
func (m *Model) scanValue(rel, anchor string, value *sexp.Node, depth int, seen map[string]bool) *appendScan {
	if value == nil {
		return nil
	}
	if isFileSystemForm(value) {
		s := &appendScan{readable: true}
		s.add(value, scanFileSystem, false, rel, defineRef{})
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
			s.add(item, m.scanElement(rel, anchor, item, depth, seen), false, rel, defineRef{})
		}
		return s
	}
	list := unwrapList(value)
	if list == nil {
		return nil
	}
	switch list.Head() {
	case "append":
		return m.scanAppendValue(rel, anchor, list, depth, seen)
	case "list", "list*", "cons", "cons*":
	case "specifications->packages", "specifications->manifest":
		s := &appendScan{readable: true}
		for _, item := range specificationItems(list) {
			s.add(item, scanPackage, false, rel, defineRef{})
		}
		return s
	default:
		// (map …), (filter …): a computed list, not data.
		if inner := unwrapScopedBody(list); inner != nil {
			return m.scanValue(rel, anchor, inner, depth+1, seen)
		}
		return nil
	}
	s := &appendScan{readable: true}
	for _, item := range dataNodes(list) {
		s.add(item, m.scanElement(rel, anchor, item, depth, seen), false, rel, defineRef{})
	}
	return s
}

// unwrapScopedBody returns the last body expression of a begin, let,
// let*, letrec or letrec* wrapper, peeling nested wrappers. A named let
// (let loop …), a wrapper without a body and any other form return nil:
// they are not a pure wrapper the scan can safely step through.
func unwrapScopedBody(n *sexp.Node) *sexp.Node {
	peeled := false
	body := n
	for body != nil && body.Kind == sexp.List {
		forms := body.Forms()
		if len(forms) < 2 {
			return nil
		}
		var next *sexp.Node
		switch body.Head() {
		case "begin":
			next = forms[len(forms)-1]
		case "let", "let*", "letrec", "letrec*":
			if len(forms) < 3 || forms[1].Kind != sexp.List {
				return nil
			}
			next = forms[len(forms)-1]
		default:
			if !peeled {
				return nil
			}
			return body
		}
		if next == nil || next == body {
			return nil
		}
		peeled = true
		body = next
	}
	if !peeled {
		return nil
	}
	return body
}

// singleSpecification returns the string argument of a literal package lookup.
func singleSpecification(n *sexp.Node) *sexp.Node {
	if !n.IsList("specification->package") {
		return nil
	}
	forms := n.Forms()
	if len(forms) != 2 || forms[1].Kind != sexp.String {
		return nil
	}
	return forms[1]
}

// scanElement classifies one element of a literal list. A symbol that
// names a define takes that define's kind. A bare string or a symbol no
// define names is a package only in a packages collection: the anchor is
// the specification list, not the string. Elsewhere it is plain data.
func (m *Model) scanElement(rel, anchor string, item *sexp.Node, depth int, seen map[string]bool) scanKind {
	switch {
	case item == nil:
		return scanUnknown
	case singleSpecification(item) != nil:
		return scanPackage
	case isServiceForm(item):
		return scanService
	case isFileSystemForm(item):
		return scanFileSystem
	case item.Kind == sexp.String:
		if value, ok := item.Value(); ok && anchorReadsPackages(anchor) && packageSpecText(value) {
			return scanPackage
		}
		return scanString
	case item.Kind == sexp.Symbol:
		if sub, ok := m.scanSymbol(rel, anchor, item, depth, seen); ok {
			return sub.singleKind()
		}
		if anchorReadsPackages(anchor) {
			return scanPackage
		}
		return scanString
	}
	return scanUnknown
}

// anchorReadsPackages reports whether a collection reads a bare string or
// symbol as a package: the collection is the environment's (packages …)
// field, or a define whose name carries the -packages suffix. A package
// list that refers to another define keeps the referring collection's
// name, because that define is the group the items belong to.
func anchorReadsPackages(anchor string) bool {
	lower := strings.ToLower(anchor)
	if lower == "" {
		return false
	}
	return lower == "packages" || strings.HasSuffix(lower, "-packages")
}

// packageSpecText reports whether a string has the shape of a
// specifications entry: a package name or name@version, with no space,
// no `=` and no `/` or `:`. Anything else reads as plain data, which is
// what a kernel argument in the same (list …) is.
func packageSpecText(text string) bool {
	return text != "" && !strings.ContainsAny(text, " \t\r\n=:/")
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

// specificationsDataList is the quoted data list of a
// (specifications->packages '(…)) argument: where a new specification
// lands. It is nil for any other argument and for a computed spec list
// ((specifications->packages %specs), (specifications->packages (list …)))
// and for a list that holds something other than strings.
func specificationsDataList(n *sexp.Node) *sexp.Node {
	if n == nil || n.Kind != sexp.List {
		return nil
	}
	switch n.Head() {
	case "specifications->packages", "specifications->manifest":
	default:
		return nil
	}
	forms := n.Forms()
	if len(forms) < 2 {
		return nil
	}
	arg := forms[1]
	if arg.Kind != sexp.Quote || len(arg.Children) != 1 {
		return nil
	}
	list := unwrapList(arg)
	if list == nil || list.Kind != sexp.List {
		return nil
	}
	for _, item := range dataNodes(list) {
		if item == nil || item.Kind != sexp.String {
			return nil
		}
	}
	return list
}
