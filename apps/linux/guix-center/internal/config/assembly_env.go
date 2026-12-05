// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import "github.com/shinebreaker/guix-center/internal/sexp"

// markEnvironmentAssemblies completes the assembly flag for the
// environment-level (packages …) and (services …) lists. The append scan
// sees some environment symbols as editable args, which makes its own
// literal count non-zero even though every element is a reference. The
// environment collection has no define and its whole value is a symbol
// list, so the narrower test here is enough: every element must be a
// symbol, and at least one must resolve to a collection value; an external
// base list such as %base-home-services may stay unresolved.
func markEnvironmentAssemblies(m *Model) {
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Define != "" || c.IsAssembly || c.Node == nil {
			continue
		}
		switch c.Kind {
		case Packages, Services, Strings:
		default:
			continue
		}
		switch c.Node.Head() {
		case "append", "list", "list*", "cons", "cons*":
		default:
			continue
		}
		forms := c.Node.Forms()
		if len(forms) < 2 {
			continue
		}
		resolved := 0
		ok := true
		for _, form := range forms[1:] {
			if form.Kind != sexp.Symbol {
				ok = false
				break
			}
			site, found := m.resolveSite(c.File, form.Text)
			if !found {
				continue
			}
			if !collectionValue(site.value) {
				ok = false
				break
			}
			resolved++
		}
		if ok && resolved > 0 {
			c.IsAssembly = true
		}
	}
}

func collectionValue(n *sexp.Node) bool {
	if n == nil || n.Kind != sexp.List {
		return false
	}
	switch n.Head() {
	case "append", "list", "list*", "cons", "cons*", "modify-services", "map", "let", "let*", "letrec", "letrec*",
		"specifications->packages", "specifications->manifest":
		return true
	}
	return false
}

// markAssemblyCoverage marks the wiring collections that can be hidden
// without losing an entry: every same-kind define they include through a
// symbol reference has a collection of its own in the model. A mixed
// define that did not become a collection (it holds service forms next to
// values, as %system-udev-services does) leaves its assembly uncovered;
// the interface keeps that assembly visible and its members inline, so
// every entry still has exactly one display place.
func markAssemblyCoverage(m *Model) {
	for i := range m.Collections {
		c := &m.Collections[i]
		if !c.IsAssembly {
			continue
		}
		c.AssemblyCovered = true
		for _, ref := range c.linked {
			if m.collectionOf(ref.file, ref.name, c.Kind) != nil {
				continue
			}
			c.AssemblyCovered = false
			break
		}
	}
}

// collectionOf returns the collection of a define, nil when the define did
// not become a collection of kind.
func (m *Model) collectionOf(file, define string, kind Kind) *Collection {
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.File == file && c.Define == define && c.Kind == kind {
			return c
		}
	}
	return nil
}

// markServiceCoverage pushes the assembly coverage down to each service
// entry. A covered entry's bytes come from a define that is itself a
// Services collection, so the entry has its own card and the residual view
// drops it. An uncovered entry comes from a mixed define that did not
// become a collection (%system-udev-services) or is written inline; it
// stays in the residual view. The per-entry scan is the same append scan
// that decided IsAssembly, so no second reference model is introduced.
func markServiceCoverage(m *Model) {
	for i := range m.Collections {
		c := &m.Collections[i]
		if !c.IsAssembly || c.Kind != Services || c.Node == nil {
			continue
		}
		scan := m.scanAppendValue(c.File, appendAnchor(c.Define, c.Kind), c.Node, 0, make(map[string]bool))
		if scan == nil {
			continue
		}
		covered := make([]bool, 0, len(c.Services))
		for j, k := range scan.kinds {
			if kindOfScan(k) != Services {
				continue
			}
			src := defineRef{}
			if j < len(scan.sources) {
				src = scan.sources[j]
			}
			covered = append(covered, src.name != "" && m.collectionOf(src.file, src.name, Services) != nil)
		}
		if len(covered) == len(c.Services) {
			c.ServiceCovered = covered
		}
	}
}
