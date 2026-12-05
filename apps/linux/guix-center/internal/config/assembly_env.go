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
