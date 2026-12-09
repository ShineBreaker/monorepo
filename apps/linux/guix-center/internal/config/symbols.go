// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// symbolIndex holds all top-level definitions and reverse references.
type symbolIndex struct{}

// defineSite is one top-level (define NAME VALUE) form of a loaded file.
type defineSite struct {
	file  string
	name  string
	value *sexp.Node
}

// defineRef names the top-level define one file holds.
type defineRef struct {
	file string
	name string
}

// symbolDepthLimit stops a chain of symbol references. Guile has no such
// limit, but a repository that nests collections deeper than this is not
// a shape the model edits.
const symbolDepthLimit = 8

// indexDefines collects the top-level defines of the loaded files in
// LoadOrder order and in document order within a file. Only a define
// whose target is a symbol is a site: a procedure define names no value a
// collection reference could stand for.
func indexDefines(m *Model) {
	m.defines = make(map[string][]defineSite)
	for _, rel := range m.LoadOrder {
		f := m.Files[rel]
		if f == nil || f.Src == nil {
			continue
		}
		for _, form := range f.Src.Root.Forms() {
			name, value := form.VariableDefinition()
			if value != nil {
				m.defines[name.Text] = append(m.defines[name.Text], defineSite{file: rel, name: name.Text, value: value})
			}
		}
	}
}

// resolveSite is Resolve with the defining file: a define in file wins,
// otherwise the last define of the load order does.
func (m *Model) resolveSite(file, symbol string) (defineSite, bool) {
	if m == nil || symbol == "" {
		return defineSite{}, false
	}
	sites := m.defines[symbol]
	var local defineSite
	ok := false
	for _, site := range sites {
		if site.file == file {
			local = site
			ok = true
		}
	}
	if ok {
		return local, true
	}
	if len(sites) == 0 {
		return defineSite{}, false
	}
	return sites[len(sites)-1], true
}

func (m *Model) resolve(file, symbol string) *sexp.Node {
	site, ok := m.resolveSite(file, symbol)
	if !ok {
		return nil
	}
	return site.value
}

func (m *Model) lookupSymbol(file, name string) (SymbolInfo, bool) {
	return SymbolInfo{}, false
}

func (m *Model) symbolReferences(name string) []SymbolRef {
	return nil
}

func (m *Model) localBindingsAt(file string, offset int) []SymbolInfo {
	return nil
}

func (m *Model) symbolsInNode(file string, n *sexp.Node) []SymbolInfo {
	return nil
}

func (m *Model) replaceLocalBinding(file string, start, end int, text string) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}

func freeSymbols(text string) []string {
	return nil
}
