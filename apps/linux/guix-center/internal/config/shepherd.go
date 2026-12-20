// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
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

// shepherdFields reads the fields of the shepherd-service records one
// simple-service entry registers. Each record is a field group of its
// own: the path is service/<instance>/<record type>/<field>, where the
// record type carries the record's occurrence inside the entry. The
// record comes from define-record-type*, not define-configuration, so the
// channel index has no schema for it: every direct (field value) form is a
// field, and the head only decides how the value reads.
func shepherdFields(file string, data []byte, entry *sexp.Node, ordinal int) []Field {
	instance := ServiceInstanceName(entry)
	if instance == "" {
		return nil
	}
	target := servicePathTarget(instance, ordinal)
	var fields []Field
	for index, record := range shepherdServiceRecords(entry) {
		configType := shepherdRecordType(index)
		for _, setting := range record.Forms()[1:] {
			if setting.Kind != sexp.List || setting.Head() == "" {
				continue
			}
			value := fieldValue(setting)
			if value == nil {
				continue
			}
			path := []string{"service", target, configType, setting.Head()}
			field := newField(file, path, value, data, nil)
			field.serviceEntry = entry
			field.ServiceType = ServiceTypeName(entry)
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

// addShepherdServiceRecord appends a minimal (shepherd-service …) record to
// the (list …) value of an existing simple-service entry. The value must be
// a list the model can grow; a computed value is refused rather than
// rewritten. The record carries a provision, a start and a stop, the three
// fields shepherd needs to load it.
func (m *Model) addShepherdServiceRecord(collID string, index int, provision string) ([]Change, error) {
	if !validSchemeName(provision) {
		return nil, fmt.Errorf("服务名 %q 不是合法的符号: %w", provision, errs.ErrValidation)
	}
	c, index, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil, err
	}
	f := m.Files[c.File]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	entry := c.Services[index]
	forms := entry.Forms()
	if entry.Head() != "simple-service" || len(forms) < 4 {
		return nil, fmt.Errorf("第 %d 个服务条目没有 shepherd-service 记录列表: %w", index, errs.ErrUnsupportedShape)
	}
	list := forms[3]
	if list.Kind != sexp.List || list.Prefix != "" || list.Head() != "list" {
		return nil, fmt.Errorf("simple-service 的值不是可追加的 (list …): %w", errs.ErrUnsupportedShape)
	}
	item := shepherdRecordSkeleton(f, list, provision)
	data, err := appendElement(f.Data, list, item)
	if err != nil {
		return nil, err
	}
	want := len(shepherdServiceRecords(entry)) + 1
	ordinal := serviceEntryOrdinals(f.Src.Root)[entry]
	if err := verifyShepherdRecordCount(data, entry, ordinal, want); err != nil {
		return nil, err
	}
	change, err := m.change(c.File, data, "添加 shepherd-service 记录", c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// shepherdRecordSkeleton renders the minimal record appendElement inserts.
// A list that spans several lines gets one field per line, indented two
// spaces past its existing elements; a one-line list keeps one line.
func shepherdRecordSkeleton(f *File, list *sexp.Node, provision string) string {
	fields := []string{
		"(provision '(" + provision + "))",
		"(start #~(const #t))",
		"(stop #~(const #f))",
	}
	if !bytes.Contains(f.Data[list.Open:list.Close], []byte("\n")) {
		return "(shepherd-service " + strings.Join(fields, " ") + ")"
	}
	elems := dataNodes(list)
	indent := "  "
	if len(elems) > 0 {
		indent = lineIndentAt(f.Data, elems[len(elems)-1].Start) + "  "
	}
	return "(shepherd-service\n" + indent + strings.Join(fields, "\n"+indent) + ")"
}

// verifyShepherdRecordCount re-reads the edited bytes and checks that the
// same simple-service entry now holds want records.
func verifyShepherdRecordCount(data []byte, entry *sexp.Node, ordinal, want int) error {
	src, err := sexp.Parse(data)
	if err != nil {
		return err
	}
	after := serviceOccurrence(src.Root, "simple-service", ServiceInstanceName(entry), ordinal)
	if after == nil {
		return fmt.Errorf("写入后找不到 simple-service %s: %w", ServiceInstanceName(entry), errs.ErrValidation)
	}
	if got := len(shepherdServiceRecords(after)); got != want {
		return fmt.Errorf("写入后 shepherd-service 记录为 %d 个，期望 %d 个: %w", got, want, errs.ErrValidation)
	}
	return nil
}
