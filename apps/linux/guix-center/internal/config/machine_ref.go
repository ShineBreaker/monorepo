// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// machineRefsIn lists the machine archive keys a composite value reads, in
// document order and without duplicates. It stops descending at a matching
// call so the key's own quoted argument is not scanned as data. A value that
// is not a call yields nil.
func machineRefsIn(n *sexp.Node, data []byte) []string {
	if n == nil {
		return nil
	}
	var out []string
	seen := make(map[string]bool)
	var walk func(*sexp.Node)
	walk = func(node *sexp.Node) {
		if node == nil {
			return
		}
		if key, _, _, ok := machineRefOf(node, data); ok {
			if !seen[key] {
				seen[key] = true
				out = append(out, key)
			}
			return
		}
		for _, child := range node.Children {
			walk(child)
		}
	}
	walk(n)
	return out
}

// machineListCount is the number of items in a machine archive list value,
// 0 for a missing value or one that is not a list.
func machineListCount(n *sexp.Node) int {
	list := unwrapList(n)
	if list == nil {
		return 0
	}
	return len(dataNodes(list))
}

// machineArchive returns the %machine alist collection of the selected
// machine file, nil when the repository has none. Load reads the archive
// from the file the machine selector computes (W26); a repository without
// a selector, or with a selector the model cannot fold, has no archive.
func (m *Model) machineArchive() *Collection {
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Kind == Alist && c.Define == machineDefine && len(c.Pairs) > 0 {
			return c
		}
	}
	return nil
}

// machinePairIndex returns the index of key in the archive's pairs.
func machinePairIndex(c *Collection, key string) (int, bool) {
	if c == nil {
		return 0, false
	}
	for i, pair := range c.Pairs {
		if pair.Key.Value == key {
			return i, true
		}
	}
	return 0, false
}

// resolveMachineRefs fills every machine-ref field from the machine archive:
// whether the archive holds the key, the value it shows, its kind and item
// count. The field keeps the reference itself in the source file, so the
// value only exists in the archive. A repository without an archive leaves
// the fields as they were, and a field whose key is missing shows as such.
func resolveMachineRefs(m *Model) {
	arch := m.machineArchive()
	for i := range m.Fields {
		f := &m.Fields[i]
		if f.Machine == nil {
			continue
		}
		if arch == nil {
			continue
		}
		f.Machine.File = arch.File
		i, ok := machinePairIndex(arch, f.Machine.Key)
		if !ok {
			continue
		}
		f.Machine.Found = true
		value := arch.Pairs[i].Value
		f.Machine.Kind = machineValueKind(value.Node)
		switch f.Machine.Kind {
		case "list", "quote":
			// A nested list or alist is structure the pair editor cannot
			// replace whole: the row shows its size and stays read-only.
			f.Machine.Count = len(dataNodes(unwrapList(value.Node)))
			f.Value = value.Value
		default:
			f.Value = value.Value
			f.Type = machineValueType(f.Machine.Kind)
		}
	}
	// An append anchor that reads a machine key as a list is a read-only
	// slice of the field value, not an editable element list.
	for i := range m.Fields {
		f := &m.Fields[i]
		if len(f.Anchors) == 0 {
			continue
		}
		file := m.Files[f.File]
		if file == nil {
			continue
		}
		for j := range f.Anchors {
			a := &f.Anchors[j]
			key, required, _, ok := machineRefOf(a.Node, file.Data)
			if !ok {
				continue
			}
			slice := &MachineSlice{Key: key, Required: required}
			if arch != nil {
				slice.File = arch.File
				if pi, ok := machinePairIndex(arch, key); ok {
					slice.Found = true
					slice.Count = machineListCount(arch.Pairs[pi].Value.Node)
				}
			}
			a.Machine = slice
		}
	}
	// Append arguments that read a machine key as a list are not items: the
	// interface shows their size and leaves them out of the item edits.
	for ci := range m.Collections {
		c := &m.Collections[ci]
		for i := range c.MachineSlices {
			slice := &c.MachineSlices[i]
			if arch == nil {
				continue
			}
			slice.File = arch.File
			pi, ok := machinePairIndex(arch, slice.Key)
			if !ok {
				continue
			}
			slice.Found = true
			slice.Count = machineListCount(arch.Pairs[pi].Value.Node)
		}
	}
}

// machineValueKind names the archive value the way the interface names alist
// values: string, symbol, number, bool, list or quote. It is empty for an
// archive entry whose value is missing.
func machineValueKind(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	switch n.Kind {
	case sexp.String:
		return "string"
	case sexp.Symbol:
		return "symbol"
	case sexp.Number:
		return "number"
	case sexp.Bool:
		return "bool"
	case sexp.List:
		return "list"
	case sexp.Quote:
		return "quote"
	}
	return ""
}

// machineValueType maps an archive value's kind to the field type the
// interface edits: a switch for a boolean, a number field for a number, a
// text field for the rest. A list keeps the string type and stays read-only.
func machineValueType(kind string) ValueType {
	switch kind {
	case "bool":
		return Bool
	case "number":
		return Int
	}
	return String
}
