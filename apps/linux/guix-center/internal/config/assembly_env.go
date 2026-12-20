// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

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

// markServiceCoverage uses node identity to give each assembly member one
// display place. A computed expression can link back to its defining
// collection without acquiring a service index.
func markServiceCoverage(m *Model) {
	owners := make(map[*sexp.Node]string)
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Kind != Services || c.Define == "" || c.IsAssembly {
			continue
		}
		for _, node := range c.Services {
			if !c.foreignNode(node) {
				owners[node] = c.ID
			}
		}
		for _, expr := range c.Expressions {
			if !c.foreignNode(expr.Node) {
				owners[expr.Node] = c.ID
			}
		}
	}
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Kind != Services {
			continue
		}
		if c.IsAssembly {
			c.ServiceCovered = make([]bool, len(c.Services))
			for j, node := range c.Services {
				c.ServiceCovered[j] = owners[node] != ""
			}
		}
		visible := c.Expressions[:0]
		for _, expr := range c.Expressions {
			expr.CollectionID = owners[expr.Node]
			if !c.IsAssembly || expr.CollectionID == "" {
				visible = append(visible, expr)
			}
		}
		c.Expressions = visible
	}
}
