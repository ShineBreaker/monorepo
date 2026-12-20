// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

// fileSystemEnv binds a statically expanded map's lambda parameters to the
// values of one element of its literal list.
type fileSystemEnv map[string]string

// collectFileSystems walks a FileSystems collection's value and builds the
// mount records: literal (file-system …) forms, lists and appends of them,
// symbols resolving to defines, and maps whose lambda and literal list can
// be expanded without evaluating arbitrary Scheme. A shape it cannot read
// is skipped, not guessed.
func (m *Model) collectFileSystems(file, define string, node *sexp.Node, seen map[string]bool, out *[]FileSystemEntry, index *int) {
	if node == nil {
		return
	}
	if node.Kind == sexp.Quote {
		if len(node.Children) == 1 {
			m.collectFileSystems(file, define, node.Children[0], seen, out, index)
		}
		return
	}
	if node.Kind == sexp.Symbol {
		name := node.Text
		if seen[name] {
			return
		}
		site, ok := m.resolveSite(file, name)
		if !ok {
			return
		}
		seen[name] = true
		m.collectFileSystems(site.file, define, site.value, seen, out, index)
		return
	}
	if node.Kind != sexp.List {
		return
	}
	switch node.Head() {
	case "file-system":
		*out = append(*out, m.literalFileSystem(file, define, node, index))
	case "list", "append":
		for _, item := range dataNodes(node) {
			m.collectFileSystems(file, define, item, seen, out, index)
		}
	case "map":
		m.expandFileSystemMap(file, define, node, out, index)
	default:
		if node.Head() == "" {
			for _, item := range node.Forms() {
				m.collectFileSystems(file, define, item, seen, out, index)
			}
		}
	}
}

// literalFileSystem reads one (file-system …) record. Every (field value)
// pair becomes an ordinary Field with the usual type and machine-reference
// inference; the summary values are the readable form of the four fields the
// storage card shows.
func (m *Model) literalFileSystem(file, define string, form *sexp.Node, index *int) FileSystemEntry {
	data := m.Files[file].Data
	entry := FileSystemEntry{Fields: make([]Field, 0, len(form.Forms())), Node: form}
	for _, setting := range form.Forms()[1:] {
		forms := setting.Forms()
		if len(forms) != 2 || forms[0].Kind != sexp.Symbol {
			continue
		}
		name, value := forms[0].Text, forms[1]
		display := m.fileSystemValue(file, value, nil)
		switch name {
		case "mount-point":
			entry.MountPoint = display
		case "device":
			entry.Device = display
		case "type":
			entry.Type = display
		case "options":
			entry.Options = display
		}
		path := []string{"file-system", define, strconv.Itoa(*index), name}
		field := newField(file, path, value, data, nil)
		field.Title = name
		m.Fields = append(m.Fields, field)
		entry.Fields = append(entry.Fields, field)
	}
	*index++
	return entry
}

// expandFileSystemMap expands (map LAMBDA LIST) when LAMBDA has a simple
// symbol parameter list and LIST is a literal list (or a symbol resolving to
// one). Each generated record is read-only: it belongs to the template and
// the list, not to one editable form.
func (m *Model) expandFileSystemMap(file, define string, form *sexp.Node, out *[]FileSystemEntry, index *int) {
	forms := form.Forms()
	if len(forms) != 3 {
		return
	}
	params, body, ok := mapLambda(forms[1])
	if !ok || body == nil || body.Head() != "file-system" {
		return
	}
	elements, ok := m.literalMapElements(file, forms[2])
	if !ok {
		return
	}
	for _, element := range elements {
		env, ok := m.bindMapElement(file, params, element)
		if !ok {
			continue
		}
		*out = append(*out, m.generatedFileSystem(file, body, env))
	}
}

// mapLambda returns the parameters and body of a (lambda (a b) body) or a
// single-clause (match-lambda ((a b) body)).
func mapLambda(n *sexp.Node) ([]string, *sexp.Node, bool) {
	if n == nil || n.Kind != sexp.List {
		return nil, nil, false
	}
	forms := n.Forms()
	switch n.Head() {
	case "lambda":
		if len(forms) != 3 || forms[1].Kind != sexp.List {
			return nil, nil, false
		}
		params, ok := symbolList(forms[1])
		return params, forms[2], ok
	case "match-lambda":
		if len(forms) != 2 {
			return nil, nil, false
		}
		clause := forms[1].Forms()
		if len(clause) != 2 || clause[0].Kind != sexp.List {
			return nil, nil, false
		}
		params, ok := symbolList(clause[0])
		return params, clause[1], ok
	}
	return nil, nil, false
}

func symbolList(n *sexp.Node) ([]string, bool) {
	var out []string
	for _, form := range n.Forms() {
		if form.Kind != sexp.Symbol {
			return nil, false
		}
		out = append(out, form.Text)
	}
	return out, len(out) > 0
}

// literalMapElements resolves the list a map walks: a quoted literal list or
// a symbol naming one.
func (m *Model) literalMapElements(file string, n *sexp.Node) ([]*sexp.Node, bool) {
	if n == nil {
		return nil, false
	}
	// A machine archive list (data-dirs) is as literal as a quoted list:
	// the archive is loaded before collections are inferred.
	if n.Kind == sexp.List {
		if key, _, _, ok := machineRefOf(n, m.fileData(file)); ok {
			if arch := m.machineArchive(); arch != nil {
				if i, ok := machinePairIndex(arch, key); ok {
					return listItems(arch.Pairs[i].Value.Node)
				}
			}
		}
	}
	if n.Kind == sexp.Symbol {
		site, ok := m.resolveSite(file, n.Text)
		if !ok {
			return nil, false
		}
		return m.literalMapElements(site.file, site.value)
	}
	return listItems(n)
}

// listItems is the element list of a quoted or plain data list, false when
// n is not a list or is empty.
func listItems(n *sexp.Node) ([]*sexp.Node, bool) {
	list := unwrapList(n)
	if list == nil {
		return nil, false
	}
	items := dataNodes(list)
	if len(items) == 0 {
		return nil, false
	}
	return items, true
}

// bindMapElement binds the lambda parameters to one literal element. A
// one-parameter lambda over strings takes the string itself; a multi-parameter
// lambda over a literal list binds positionally.
func (m *Model) bindMapElement(file string, params []string, element *sexp.Node) (fileSystemEnv, bool) {
	env := make(fileSystemEnv, len(params))
	if len(params) == 1 {
		value, ok := m.fileSystemString(file, element, env)
		if !ok {
			return nil, false
		}
		env[params[0]] = value
		return env, true
	}
	if element == nil || element.Kind != sexp.List {
		return nil, false
	}
	items := dataNodes(element)
	if len(items) != len(params) {
		return nil, false
	}
	for i, param := range params {
		value, ok := m.fileSystemString(file, items[i], env)
		if !ok {
			return nil, false
		}
		env[param] = value
	}
	return env, true
}

// generatedFileSystem reads a template file-system form with its map
// parameters bound. The fields are display-only: the values live in the
// template and in the list the map walks.
func (m *Model) generatedFileSystem(file string, form *sexp.Node, env fileSystemEnv) FileSystemEntry {
	entry := FileSystemEntry{ReadOnly: true}
	for _, setting := range form.Forms()[1:] {
		forms := setting.Forms()
		if len(forms) != 2 || forms[0].Kind != sexp.Symbol {
			continue
		}
		name, value := forms[0].Text, forms[1]
		display := m.fileSystemValue(file, value, env)
		switch name {
		case "mount-point":
			entry.MountPoint = display
		case "device":
			entry.Device = display
		case "type":
			entry.Type = display
		case "options":
			entry.Options = display
		}
		entry.Fields = append(entry.Fields, Field{
			Title:  name,
			Value:  display,
			Type:   String,
			Opaque: true,
		})
	}
	return entry
}

// fileSystemValue is the readable form of a file-system setting: strings
// lose their quotes, string-append of literals and map parameters is
// evaluated, a machine-key value keeps the key's name, and any other form
// falls back to its source text.
func (m *Model) fileSystemValue(file string, n *sexp.Node, env fileSystemEnv) string {
	if value, ok := m.fileSystemString(file, n, env); ok {
		return value
	}
	if f := m.Files[file]; f != nil {
		return valueText(n, f.Data)
	}
	return ""
}

// fileSystemString evaluates the small string subset the records use.
func (m *Model) fileSystemString(file string, n *sexp.Node, env fileSystemEnv) (string, bool) {
	if n == nil {
		return "", false
	}
	switch n.Kind {
	case sexp.String:
		return n.Value()
	case sexp.Symbol:
		if env != nil {
			if value, ok := env[n.Text]; ok {
				return value, true
			}
		}
		if site, ok := m.resolveSite(file, n.Text); ok {
			return m.fileSystemString(site.file, site.value, env)
		}
		return "", false
	case sexp.List:
		forms := n.Forms()
		switch n.Head() {
		case "string-append":
			var b strings.Builder
			for _, arg := range forms[1:] {
				value, ok := m.fileSystemString(file, arg, env)
				if !ok {
					return "", false
				}
				b.WriteString(value)
			}
			return b.String(), true
		case "file-system-label":
			if len(forms) == 2 {
				if key, _, _, ok := machineRefOf(forms[1], m.fileData(file)); ok {
					if value, ok := m.machineKeyValue(key); ok {
						return "label:" + value, true
					}
					return "label:" + key, true
				}
				if value, ok := m.fileSystemString(file, forms[1], env); ok {
					return "label:" + value, true
				}
			}
		case "uuid":
			if len(forms) >= 2 {
				id := ""
				if key, _, _, ok := machineRefOf(forms[1], m.fileData(file)); ok {
					if value, ok := m.machineKeyValue(key); ok {
						id = value
					} else {
						id = key
					}
				} else if value, ok := m.fileSystemString(file, forms[1], env); ok {
					id = value
				}
				if id != "" {
					if len(forms) >= 3 {
						kind := forms[2].Text
						if forms[2].Kind == sexp.Quote && len(forms[2].Children) == 1 {
							kind = forms[2].Children[0].Text
						}
						if kind != "" {
							return "uuid:" + id + "(" + kind + ")", true
						}
					}
					return "uuid:" + id, true
				}
			}
		case "machine-ref", "machine-required":
			if key, _, def, ok := machineRefOf(n, m.fileData(file)); ok {
				if value, ok := m.machineKeyValue(key); ok {
					return value, true
				}
				if def != "" {
					return def, true
				}
				return "machine:" + key, true
			}
		}
	}
	return "", false
}

// machineKeyValue is the archive's display text for key, false when the
// archive lacks the key.
func (m *Model) machineKeyValue(key string) (string, bool) {
	arch := m.machineArchive()
	if arch == nil {
		return "", false
	}
	i, ok := machinePairIndex(arch, key)
	if !ok {
		return "", false
	}
	return arch.Pairs[i].Value.Value, true
}

func (m *Model) fileData(file string) []byte {
	if f := m.Files[file]; f != nil {
		return f.Data
	}
	return nil
}
