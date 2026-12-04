// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"bytes"
	"fmt"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

func (m *Model) setServiceField(collID string, index int, configType, field, value string) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Services {
		return nil, fmt.Errorf("%s 不是服务集合: %w", collID, errs.ErrUnsupportedShape)
	}
	if index < 0 || index >= len(c.Services) {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", index, len(c.Services), errs.ErrNotFound)
	}
	configHead, recordIndex, err := splitRecordType(configType)
	if err != nil {
		return nil, err
	}
	if !validSchemeName(field) {
		return nil, fmt.Errorf("字段名 %q 不是合法的符号: %w", field, errs.ErrValidation)
	}

	entry := c.Services[index]
	if c.foreignNode(entry) {
		// 重定向：找出定义该条目的模块集合，在其内部按序号重新索引。
		target := serviceOwner(m, c, entry)
		if target == "" {
			return nil, fmt.Errorf("第 %d 个服务条目来自符号引用的模块集合，请在该 define 里编辑: %w", index, errs.ErrUnsupportedShape)
		}
		inner, err := m.collection(target)
		if err != nil {
			return nil, err
		}
		innerIndex := -1
		for i, se := range inner.Services {
			if se == entry {
				innerIndex = i
				break
			}
		}
		if innerIndex < 0 {
			return nil, fmt.Errorf("第 %d 个服务条目在 %s 里定位失败: %w", index, target, errs.ErrUnsupportedShape)
		}
		return m.SetServiceField(target, innerIndex, configType, field, value)
	}
	if entry.Head() == "simple-service" {
		return m.setShepherdServiceField(c, entry, configHead, recordIndex, field, value)
	}
	if configHead != configType {
		// 只有 shepherd-service 记录才允许序号后缀。
		return nil, fmt.Errorf("配置类型 %q 不是合法的符号: %w", configType, errs.ErrValidation)
	}
	forms := entry.Forms()
	if len(forms) < 2 || entry.Head() != "service" || forms[1].Kind != sexp.Symbol {
		return nil, fmt.Errorf("第 %d 个服务条目不是 (service TYPE …): %w", index, errs.ErrUnsupportedShape)
	}
	if len(forms) > 3 {
		return nil, fmt.Errorf("服务条目 %s 的参数多于一个配置记录: %w", forms[1].Text, errs.ErrUnsupportedShape)
	}
	valueNode, valueText, err := parseServiceFieldValue(value)
	if err != nil {
		return nil, err
	}

	f := m.Files[c.File]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	target := forms[1].Text
	ordinal := serviceEntryOrdinals(f.Src.Root)[entry]
	fieldID := c.File + "#service/" + servicePathTarget(target, ordinal) + "/" + configType + "/" + field

	// 机器引用字段的值在档案里：编辑重定向到那个键的点对，服务记录本身
	// 不动（引用是清单里的一行，值只有档案一处）。
	if i := m.fieldIndex(fieldID); i >= 0 {
		if m.Fields[i].Machine != nil {
			return m.setMachineRef(&m.Fields[i], value)
		}
	}

	var record *sexp.Node
	if len(forms) == 3 {
		record = forms[2]
		if record.Kind != sexp.List || record.Head() != configType {
			return nil, fmt.Errorf("服务条目 %s 的记录不是 %s: %w", target, configType, errs.ErrUnsupportedShape)
		}
	}

	data := f.Data
	summary := "设置 " + fieldID
	var updated []byte
	if record == nil {
		updated, err = appendServiceRecord(data, entry, configType, field, valueText)
		summary = "添加配置 " + configType
	} else {
		existing, settingsErr := serviceFieldNode(record, field)
		if settingsErr != nil {
			return nil, settingsErr
		}
		if existing == nil {
			item := "(" + field + " " + valueText + ")"
			updated, err = insertServiceRecordField(data, record, item)
			summary = "添加字段 " + fieldID
		} else {
			existingForms := existing.Forms()
			if len(existingForms) != 2 {
				return nil, fmt.Errorf("字段 %s 不是 (name value): %w", field, errs.ErrUnsupportedShape)
			}
			typ := inferValueType(existingForms[1], nil)
			var options []string
			if i := m.fieldIndex(fieldID); i >= 0 {
				typ = m.Fields[i].Type
				options = m.Fields[i].Options
			}
			if err := checkServiceFieldValue(valueNode, existingForms[1], typ, options); err != nil {
				return nil, err
			}
			updated = sexp.Replace(data, existingForms[1].Start, existingForms[1].End, []byte(valueText))
		}
	}
	if err != nil {
		return nil, err
	}
	if err := verifyServiceField(updated, target, ordinal, configType, field, valueText); err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, summary, fieldID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// setShepherdServiceField edits one field of the n-th shepherd-service
// record a (simple-service name type (list …)) entry registers. The
// record is the entry's extension data, so configType names it instead
// of naming a -configuration record; configHead is the head the record
// must carry and recordIndex picks the record among the entry's ones.
func (m *Model) setShepherdServiceField(c *Collection, entry *sexp.Node, configHead string, recordIndex int, field, value string) ([]Change, error) {
	instance := serviceTarget(entry)
	if configHead != ShepherdServiceRecordType {
		return nil, fmt.Errorf("simple-service %s 的记录不是 %s: %w", instance, configHead, errs.ErrUnsupportedShape)
	}
	if !shepherdServiceFields[field] {
		return nil, fmt.Errorf("%s 不是 shepherd-service 的字段: %w", field, errs.ErrUnsupportedShape)
	}
	records := shepherdServiceRecords(entry)
	if len(records) == 0 {
		return nil, fmt.Errorf("simple-service %s 没有 shepherd-service 记录: %w", instance, errs.ErrUnsupportedShape)
	}
	if recordIndex >= len(records) {
		return nil, fmt.Errorf("第 %d 个 shepherd-service 记录不存在（共 %d 个）: %w", recordIndex, len(records), errs.ErrNotFound)
	}
	record := records[recordIndex]
	valueNode, valueText, err := parseServiceFieldValue(normalizeShepherdValue(field, value))
	if err != nil {
		return nil, err
	}

	f := m.Files[c.File]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	ordinal := simpleServiceOrdinals(f.Src.Root)[entry]
	configType := shepherdRecordType(recordIndex)
	fieldID := c.File + "#service/" + servicePathTarget(instance, ordinal) + "/" + configType + "/" + field

	data := f.Data
	summary := "设置 " + fieldID
	var updated []byte
	existing, err := serviceFieldNode(record, field)
	if err != nil {
		return nil, err
	}
	if existing == nil {
		item := "(" + field + " " + valueText + ")"
		updated, err = insertServiceRecordField(data, record, item)
		summary = "添加字段 " + fieldID
	} else {
		existingForms := existing.Forms()
		if len(existingForms) != 2 {
			return nil, fmt.Errorf("字段 %s 不是 (name value): %w", field, errs.ErrUnsupportedShape)
		}
		if shepherdFieldOpaque(existingForms[1]) {
			return nil, fmt.Errorf("字段 %s 的值是 gexp 或计算形式，只读: %w", fieldID, errs.ErrUnsupportedShape)
		}
		typ := inferValueType(existingForms[1], nil)
		var options []string
		if i := m.fieldIndex(fieldID); i >= 0 {
			typ = m.Fields[i].Type
			options = m.Fields[i].Options
		}
		if err := checkServiceFieldValue(valueNode, existingForms[1], typ, options); err != nil {
			return nil, err
		}
		updated = sexp.Replace(data, existingForms[1].Start, existingForms[1].End, []byte(valueText))
	}
	if err != nil {
		return nil, err
	}
	if err := verifyShepherdField(updated, instance, ordinal, recordIndex, field, valueText); err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, summary, fieldID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// verifyShepherdField re-reads the edited bytes and checks that the same
// simple-service entry, counted by instance name, now carries the field
// with the value that was inserted or replaced.
func verifyShepherdField(data []byte, instance string, ordinal, recordIndex int, field, want string) error {
	src, err := sexp.Parse(data)
	if err != nil {
		return err
	}
	seen := 0
	var entry *sexp.Node
	for _, candidate := range simpleServiceEntryForms(src.Root) {
		if serviceTarget(candidate) != instance {
			continue
		}
		if seen == ordinal {
			entry = candidate
			break
		}
		seen++
	}
	if entry == nil {
		return fmt.Errorf("写入后找不到第 %d 个 %s 条目: %w", ordinal, instance, errs.ErrValidation)
	}
	records := shepherdServiceRecords(entry)
	if recordIndex >= len(records) {
		return fmt.Errorf("写入后找不到第 %d 个 shepherd-service 记录: %w", recordIndex, errs.ErrValidation)
	}
	setting, err := serviceFieldNode(records[recordIndex], field)
	if err != nil {
		return err
	}
	if setting == nil {
		return fmt.Errorf("写入后找不到字段 %s: %w", field, errs.ErrValidation)
	}
	forms := setting.Forms()
	if len(forms) != 2 {
		return fmt.Errorf("写入后的字段 %s 不是 (name value): %w", field, errs.ErrValidation)
	}
	got := strings.TrimSpace(string(data[forms[1].Start:forms[1].End]))
	if got != want {
		return fmt.Errorf("字段 %s 回读为 %q，期望 %q: %w", field, got, want, errs.ErrValidation)
	}
	return nil
}

// serviceFieldNode returns the record's direct (name value) form, nil
// when it has none. Any other element of the record is a shape the edit
// does not understand, so it is refused rather than skipped.
func serviceFieldNode(record *sexp.Node, field string) (*sexp.Node, error) {
	forms := record.Forms()
	if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
		return nil, fmt.Errorf("配置记录 %s 没有类型名: %w", record.Head(), errs.ErrUnsupportedShape)
	}
	var found *sexp.Node
	for _, form := range forms[1:] {
		if form.Kind != sexp.List || form.Head() == "" {
			return nil, fmt.Errorf("配置记录 %s 含非字段元素: %w", record.Head(), errs.ErrUnsupportedShape)
		}
		if form.Head() != field {
			continue
		}
		if found != nil {
			return nil, fmt.Errorf("配置记录 %s 的字段 %s 重复: %w", record.Head(), field, errs.ErrUnsupportedShape)
		}
		found = form
	}
	return found, nil
}

// insertServiceRecordField places item after the record's last field,
// before any comment lines that follow that field, and indents it like
// the first field line. A record without fields indents by two past its
// own line; a one-line record keeps its one-line style.
func insertServiceRecordField(src []byte, record *sexp.Node, item string) ([]byte, error) {
	forms := record.Forms()
	if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
		return nil, fmt.Errorf("配置记录 %s 没有类型名: %w", record.Head(), errs.ErrUnsupportedShape)
	}
	fields := forms[1:]
	for _, form := range fields {
		if form.Kind != sexp.List || form.Head() == "" {
			return nil, fmt.Errorf("配置记录 %s 含非字段元素: %w", record.Head(), errs.ErrUnsupportedShape)
		}
	}
	multiline := bytes.IndexByte(src[record.Open:record.Close], '\n') >= 0
	if len(fields) == 0 {
		indent := lineIndentAt(src, record.Start) + "  "
		if !multiline {
			return sexp.Insert(src, forms[0].End, []byte("\n"+indent+item)), nil
		}
		return insertOnFollowingLine(src, record, forms[0], indent, item), nil
	}
	if !multiline {
		return sexp.Insert(src, fields[len(fields)-1].End, []byte(" "+item)), nil
	}
	indent := lineIndentAt(src, fields[0].Start)
	return insertOnFollowingLine(src, record, fields[len(fields)-1], indent, item), nil
}

// insertOnFollowingLine inserts a line after anchor's line. Comments on
// anchor's line stay where they are; a comment block on the following
// lines keeps its position below the new line.
func insertOnFollowingLine(src []byte, parent, anchor *sexp.Node, indent, item string) []byte {
	if pos, ok := lineAfter(parent, anchor); ok {
		return sexp.Insert(src, pos, []byte(indent+item+"\n"))
	}
	return sexp.Insert(src, anchor.End, []byte("\n"+indent+item))
}

// lineAfter is the start of the line after anchor's line, skipping
// inline comments, or false when the parent's closing parenthesis is on
// the same line.
func lineAfter(parent, anchor *sexp.Node) (int, bool) {
	index := -1
	for i, child := range parent.Children {
		if child == anchor {
			index = i
			break
		}
	}
	if index < 0 {
		return 0, false
	}
	for _, child := range parent.Children[index+1:] {
		switch child.Kind {
		case sexp.Whitespace:
			if off := bytes.IndexByte([]byte(child.Text), '\n'); off >= 0 {
				return child.Start + off + 1, true
			}
		case sexp.Comment:
			continue
		default:
			return 0, false
		}
	}
	return 0, false
}

// appendServiceRecord adds a configuration record to a two-element
// service entry. Both the record and its first field follow the entry's
// column by two spaces each.
func appendServiceRecord(src []byte, entry *sexp.Node, configType, field, value string) ([]byte, error) {
	forms := entry.Forms()
	if len(forms) < 2 {
		return nil, fmt.Errorf("服务条目缺少类型: %w", errs.ErrUnsupportedShape)
	}
	anchor := forms[len(forms)-1]
	entryIndent := strings.Repeat(" ", columnAt(src, entry.Start))
	recordIndent := entryIndent + "  "
	fieldIndent := recordIndent + "  "
	item := "(" + configType + "\n" + fieldIndent + "(" + field + " " + value + "))"
	return sexp.Insert(src, anchor.End, []byte("\n"+recordIndent+item)), nil
}

// validSchemeName reports whether name is one bare Scheme symbol, the
// only shape that may be written into a head position.
func validSchemeName(name string) bool {
	if name == "" || strings.TrimSpace(name) != name {
		return false
	}
	src, err := sexp.Parse([]byte(name))
	if err != nil {
		return false
	}
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return false
	}
	node := forms[0]
	return node.Kind == sexp.Symbol && node.Start == 0 && node.End == len(name)
}

// serviceOwner names the inline collection one foreign entry belongs to:
// the first linked define whose collection holds the entry node itself.
func serviceOwner(m *Model, c *Collection, entry *sexp.Node) string {
	for _, ref := range c.linked {
		id := defineID(ref.file, ref.name)
		j := m.collectionIndex(id)
		if j < 0 {
			continue
		}
		for _, se := range m.Collections[j].Services {
			if se == entry {
				return id
			}
		}
	}
	return ""
}

// parseServiceFieldValue reads value as one Scheme form. The whole input
// must be that form, so trailing comments or a second form are refused.
func parseServiceFieldValue(value string) (*sexp.Node, string, error) {
	text := strings.TrimSpace(value)
	if text == "" {
		return nil, "", fmt.Errorf("值为空: %w", errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return nil, "", fmt.Errorf("%q 不是合法的 Scheme 值: %w", value, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 || forms[0].Start != 0 || forms[0].End != len(text) {
		return nil, "", fmt.Errorf("%q 不是一个 Scheme 值: %w", value, errs.ErrValidation)
	}
	return forms[0], text, nil
}

// checkServiceFieldValue keeps a replacement in the type the existing
// field already has, so an edit cannot turn (port 22) into (port "22").
// The model names both strings and symbols String; those keep their own
// family. A list it could not type accepts any single form, as an absent
// field does.
func checkServiceFieldValue(node, existing *sexp.Node, typ ValueType, options []string) error {
	switch typ {
	case Enum:
		if len(options) == 0 {
			return nil
		}
		text := serviceValueText(node)
		if !containsString(options, text) {
			return fmt.Errorf("%q 不在枚举 %v 中: %w", text, options, errs.ErrValidation)
		}
		return nil
	case Bool:
		if node.Kind != sexp.Bool {
			return serviceTypeMismatch()
		}
	case Int:
		if node.Kind != sexp.Number {
			return serviceTypeMismatch()
		}
		if _, err := strconv.Atoi(node.Text); err != nil {
			return serviceTypeMismatch()
		}
	case StringList:
		if _, err := node.Strings(); err != nil {
			return fmt.Errorf("值不是字符串列表: %w", errs.ErrValidation)
		}
	case SymbolList:
		if _, ok := shepherdSymbolList(node); !ok {
			return fmt.Errorf("值不是符号列表: %w", errs.ErrValidation)
		}
	case String:
		if existing == nil {
			return nil
		}
		if !sameValueFamily(existing, node) {
			return serviceTypeMismatch()
		}
	}
	return nil
}

func sameValueFamily(existing, next *sexp.Node) bool {
	switch existing.Kind {
	case sexp.String:
		return next.Kind == sexp.String
	case sexp.Symbol:
		return next.Kind == sexp.Symbol || next.Kind == sexp.Quote
	case sexp.Quote:
		return next.Kind == sexp.Quote || next.Kind == sexp.Symbol
	case sexp.Bool:
		return next.Kind == sexp.Bool
	case sexp.Number:
		return next.Kind == sexp.Number
	case sexp.Char:
		return next.Kind == sexp.Char
	default:
		return true
	}
}

func serviceTypeMismatch() error {
	return fmt.Errorf("值与现有字段的类型不符: %w", errs.ErrValidation)
}

func serviceValueText(node *sexp.Node) string {
	switch node.Kind {
	case sexp.String:
		if value, ok := node.Value(); ok {
			return value
		}
	case sexp.Quote:
		if len(node.Children) == 1 {
			return serviceValueText(node.Children[0])
		}
	}
	return node.Text
}

// verifyServiceField re-reads the edited bytes and checks that the same
// service entry, counted by type, now carries the field with the value
// that was inserted or replaced.
func verifyServiceField(data []byte, target string, ordinal int, configType, field, want string) error {
	src, err := sexp.Parse(data)
	if err != nil {
		return err
	}
	seen := 0
	var entry *sexp.Node
	for _, candidate := range serviceEntryForms(src.Root) {
		forms := candidate.Forms()
		if len(forms) < 2 || forms[1].Text != target {
			continue
		}
		if seen == ordinal {
			entry = candidate
			break
		}
		seen++
	}
	if entry == nil {
		return fmt.Errorf("写入后找不到第 %d 个 %s 条目: %w", ordinal, target, errs.ErrValidation)
	}
	var record *sexp.Node
	for _, form := range entry.Forms()[2:] {
		if form.Kind == sexp.List && form.Head() == configType {
			record = form
			break
		}
	}
	if record == nil {
		return fmt.Errorf("写入后找不到配置记录 %s: %w", configType, errs.ErrValidation)
	}
	setting, err := serviceFieldNode(record, field)
	if err != nil {
		return err
	}
	if setting == nil {
		return fmt.Errorf("写入后找不到字段 %s: %w", field, errs.ErrValidation)
	}
	forms := setting.Forms()
	if len(forms) != 2 {
		return fmt.Errorf("写入后的字段 %s 不是 (name value): %w", field, errs.ErrValidation)
	}
	got := strings.TrimSpace(string(data[forms[1].Start:forms[1].End]))
	if got != want {
		return fmt.Errorf("字段 %s 回读为 %q，期望 %q: %w", field, got, want, errs.ErrValidation)
	}
	return nil
}
