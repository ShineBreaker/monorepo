// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"fmt"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// ShepherdServiceRecordType is the head of a shepherd-service record, the
// value a (simple-service …) entry extends its service type with. Field
// paths put it in the configType position: "service/<instance>/
// shepherd-service/<field>", or "shepherd-service[<n>]" for the n-th
// record when one entry registers several.
const ShepherdServiceRecordType = "shepherd-service"

// shepherdServiceFields is the fixed shape of Guix's shepherd-service
// record. It comes from define-record-type*, not define-configuration,
// so the channel index has no schema for it and the model carries the
// field list itself (Guix 1.4 and 1.5). A field outside the list is not
// read, and SetServiceField refuses it.
var shepherdServiceFields = map[string]bool{
	"provision":                     true,
	"requirement":                   true,
	"documentation":                 true,
	"start":                         true,
	"stop":                          true,
	"auto-start?":                   true,
	"one-shot?":                     true,
	"respawn?":                      true,
	"respawn-limit":                 true,
	"respawn-delay":                 true,
	"termination-actions":           true,
	"modules":                       true,
	"environment-variables":         true,
	"default-environment-variables": true,
}

// shepherdListFields are the shepherd-service fields whose value is a
// list of symbols. Their value may be written as bare names the way a
// symbol list field is edited, which normalizeShepherdValue turns into
// (list …).
var shepherdListFields = map[string]bool{
	"provision":   true,
	"requirement": true,
}

// shepherdServiceRecords returns the (shepherd-service …) records a
// (simple-service name type (list …)) entry registers, in document
// order. A value of another shape holds no record the model reads.
func shepherdServiceRecords(entry *sexp.Node) []*sexp.Node {
	if entry == nil || entry.Kind != sexp.List || entry.Head() != "simple-service" {
		return nil
	}
	forms := entry.Forms()
	if len(forms) < 4 {
		return nil
	}
	list := unwrapList(forms[3])
	if list == nil {
		return nil
	}
	var records []*sexp.Node
	for _, item := range dataNodes(list) {
		if item.Kind == sexp.List && item.Head() == ShepherdServiceRecordType {
			records = append(records, item)
		}
	}
	return records
}

// shepherdRecordType is the configType path segment of the n-th
// shepherd-service record of one entry: the bare head for the first,
// head[n] for the others.
func shepherdRecordType(index int) string {
	if index <= 0 {
		return ShepherdServiceRecordType
	}
	return fmt.Sprintf("%s[%d]", ShepherdServiceRecordType, index)
}

// splitRecordType reads a config type with an optional occurrence
// suffix, as Field.Path writes it: "openssh-configuration" or
// "shepherd-service[2]". A suffix that is not a non-negative integer, or
// a head that is not one bare symbol, is ErrValidation.
func splitRecordType(configType string) (string, int, error) {
	head, index := configType, 0
	if i := strings.IndexByte(configType, '['); i >= 0 {
		if !strings.HasSuffix(configType, "]") {
			return "", 0, fmt.Errorf("配置类型 %q 不是合法的符号: %w", configType, errs.ErrValidation)
		}
		n, err := strconv.Atoi(configType[i+1 : len(configType)-1])
		if err != nil || n < 0 {
			return "", 0, fmt.Errorf("配置类型 %q 的序号不合法: %w", configType, errs.ErrValidation)
		}
		head, index = configType[:i], n
	}
	if !validSchemeName(head) {
		return "", 0, fmt.Errorf("配置类型 %q 不是合法的符号: %w", configType, errs.ErrValidation)
	}
	return head, index, nil
}

// simpleServiceEntryForms lists every (simple-service …) in the parse
// tree in document order. A quoted form is a value, not an entry, so its
// subtree is not searched.
func simpleServiceEntryForms(root *sexp.Node) []*sexp.Node {
	var entries []*sexp.Node
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil {
			return
		}
		switch n.Kind {
		case sexp.File:
			for _, child := range n.Children {
				walk(child)
			}
		case sexp.List:
			forms := n.Forms()
			if len(forms) >= 2 && n.Head() == "simple-service" {
				entries = append(entries, n)
			}
			for _, child := range n.Children {
				walk(child)
			}
		}
	}
	walk(root)
	return entries
}

// simpleServiceOrdinals numbers the simple-service entries of each
// instance name in a file, from 0 in document order. The number is the
// occurrence suffix of a shepherd field's path, the way
// serviceEntryOrdinals numbers the entries of a service type.
func simpleServiceOrdinals(root *sexp.Node) map[*sexp.Node]int {
	ordinals := make(map[*sexp.Node]int)
	seen := make(map[string]int)
	for _, entry := range simpleServiceEntryForms(root) {
		name := serviceTarget(entry)
		ordinals[entry] = seen[name]
		seen[name]++
	}
	return ordinals
}

// shepherdFields reads the fields of the shepherd-service records one
// simple-service entry registers. Each record is a field group of its
// own: the path is service/<instance>/<record type>/<field>, where the
// record type carries the record's occurrence inside the entry.
func shepherdFields(file string, data []byte, entry *sexp.Node, ordinal int) []Field {
	instance := serviceTarget(entry)
	if instance == "" {
		return nil
	}
	target := servicePathTarget(instance, ordinal)
	var fields []Field
	for index, record := range shepherdServiceRecords(entry) {
		configType := shepherdRecordType(index)
		for _, setting := range record.Forms()[1:] {
			if setting.Kind != sexp.List || !shepherdServiceFields[setting.Head()] {
				continue
			}
			value := fieldValue(setting)
			if value == nil {
				continue
			}
			path := []string{"service", target, configType, setting.Head()}
			field := newField(file, path, value, data, nil)
			// (list name) and (list 'name) both name the daemons a
			// provision or a requirement lists, so both read as a
			// symbol list rather than as a computed form.
			if items, ok := shepherdSymbolList(value); ok && field.Type != SymbolList && !isGexpValue(value) {
				field.Type = SymbolList
				field.Value = joinSymbols(items)
			}
			if shepherdFieldOpaque(value) {
				field.Opaque = true
				if value.Kind == sexp.Quote || value.Kind == sexp.List {
					field.Type = String
				}
				field.Value = rawValueText(value, data)
			}
			fields = append(fields, field)
		}
	}
	return fields
}

// isGexpValue reports whether n is one of Guix's gexp read macros: #~(…),
// #$(…), #$@(…), $#(…). A gexp computes its value, so the model only
// shows it.
func isGexpValue(n *sexp.Node) bool {
	if n == nil || n.Kind != sexp.Quote {
		return false
	}
	switch n.Prefix {
	case "#~", "#$", "#$@", "$#":
		return true
	}
	return false
}

// rawValueText is the source text a read-only field shows.
func rawValueText(n *sexp.Node, data []byte) string {
	if n == nil || n.Start < 0 || n.End > len(data) || n.Start >= n.End {
		return ""
	}
	return strings.TrimSpace(string(data[n.Start:n.End]))
}

// shepherdFieldOpaque reports whether a shepherd-service field value is
// one the model only shows: a gexp such as #~(make-forkexec-constructor
// …), a call form, a bare symbol naming a variable, or any other list
// that is not a plain list of symbols or strings. Their edit is the
// source editor's.
func shepherdFieldOpaque(n *sexp.Node) bool {
	if n == nil {
		return true
	}
	switch n.Kind {
	case sexp.Bool, sexp.Number, sexp.String, sexp.Char:
		return false
	case sexp.Symbol:
		// A bare symbol names a variable, whose value the model cannot
		// see; quoting it would change the record.
		return true
	case sexp.Quote:
		if n.Prefix != "'" {
			return true
		}
		return !shepherdDataList(n)
	case sexp.List:
		return !shepherdDataList(n)
	}
	return true
}

// shepherdDataList reports whether n is a plain list of data: a list of
// symbols, quoted or built by list, or a list of strings.
func shepherdDataList(n *sexp.Node) bool {
	if _, ok := shepherdSymbolList(n); ok {
		return true
	}
	if _, err := n.Strings(); err == nil {
		return true
	}
	return false
}

// shepherdSymbolList returns the symbol elements of '(a b), (list a b)
// or (list 'a 'b), and whether the value is one of those shapes. Unlike
// symbolListItems it also reads a quoted element, because Guix writes
// the provision of a shepherd-service as (list 'name).
func shepherdSymbolList(n *sexp.Node) ([]*sexp.Node, bool) {
	if n == nil {
		return nil, false
	}
	var items []*sexp.Node
	switch n.Kind {
	case sexp.List:
		if n.Head() != "list" {
			return nil, false
		}
		items = dataNodes(n)
	case sexp.Quote:
		if n.Prefix != "'" || len(n.Children) != 1 {
			return nil, false
		}
		list := unwrapList(n.Children[0])
		if list == nil {
			return nil, false
		}
		items = list.Forms()
	default:
		return nil, false
	}
	if len(items) == 0 {
		return nil, false
	}
	out := make([]*sexp.Node, 0, len(items))
	for _, item := range items {
		if item.Kind == sexp.Quote && item.Prefix == "'" && len(item.Children) == 1 && item.Children[0].Kind == sexp.Symbol {
			out = append(out, item.Children[0])
			continue
		}
		if item.Kind != sexp.Symbol {
			return nil, false
		}
		out = append(out, item)
	}
	return out, true
}

// normalizeShepherdValue rewrites a list field value written as bare
// names, one per line or comma separated, into (list …): the interface
// sends a symbol list the way SetField reads it. A value that already
// starts a form is left as it is.
func normalizeShepherdValue(field, value string) string {
	if !shepherdListFields[field] {
		return value
	}
	text := strings.TrimSpace(value)
	if text == "" {
		return value
	}
	switch text[0] {
	case '(', '\'', '`', ',', '#':
		return value
	}
	items := splitStringList(text)
	if len(items) == 0 {
		return value
	}
	for _, item := range items {
		if !validSymbolValue(item) {
			return value
		}
	}
	return "(list " + strings.Join(items, " ") + ")"
}
