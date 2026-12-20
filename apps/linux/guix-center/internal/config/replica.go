// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// replicaCollection reads a (map (lambda (VAR) BODY) LIST) define as a
// collection: BODY decides the kind and is the one template every
// instance shares, LIST is the literal instance list. Any other shape is
// not a collection, because there is nothing to edit in it then: a
// (match-lambda …) or a map over a variable walks a list this repository
// does not spell out.
func replicaCollection(rel, define string, list *sexp.Node, doc string) (*Collection, bool) {
	forms := list.Forms()
	if len(forms) != 3 {
		return nil, false
	}
	fn := forms[1]
	if fn.Kind != sexp.List || fn.Head() != "lambda" {
		return nil, false
	}
	lambda := fn.Forms()
	if len(lambda) != 3 || lambda[1].Kind != sexp.List || lambda[2].Kind != sexp.List {
		return nil, false
	}
	params := lambda[1].Forms()
	if len(params) != 1 || params[0].Kind != sexp.Symbol {
		return nil, false
	}
	template := lambda[2]
	kind, ok := replicaKind(template)
	if !ok {
		return nil, false
	}
	instances, items, ok := replicaInstanceList(forms[2])
	if !ok {
		return nil, false
	}
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   kind,
		File:   rel,
		Define: define,
		Node:   instances,
		Items:  items,
		Title:  titleFor(doc, define),
		Doc:    doc,
		Replica: &ReplicaSpec{
			Var:      params[0].Text,
			Template: template,
			List:     instances,
		},
	}
	c.Groups = groupsFor(instances)
	return c, true
}

// replicaKind is the collection kind a template form generates: a
// service entry makes services, a file-system record makes file-systems.
func replicaKind(template *sexp.Node) (Kind, bool) {
	if template == nil || template.Kind != sexp.List {
		return "", false
	}
	switch template.Head() {
	case "service", "simple-service":
		return Services, true
	case "file-system":
		return FileSystems, true
	}
	return "", false
}

// replicaInstanceList reads the literal instance list of a map loop: a
// (list …) or a quoted list whose elements are names, strings or
// symbols. It returns the list node the edits land in, the names in
// order, and whether the value is such a list.
func replicaInstanceList(value *sexp.Node) (*sexp.Node, []sexp.Item, bool) {
	quoted := value != nil && value.Kind == sexp.Quote
	list := unwrapList(value)
	if list == nil {
		return nil, nil, false
	}
	var elements []*sexp.Node
	switch {
	case quoted:
		elements = list.Forms()
	case list.Head() == "list":
		elements = dataNodes(list)
	default:
		return nil, nil, false
	}
	names := make([]sexp.Item, 0, len(elements))
	for _, item := range elements {
		switch item.Kind {
		case sexp.String:
			value, ok := item.Value()
			if !ok {
				return nil, nil, false
			}
			names = append(names, sexp.Item{Value: value, Node: item})
		case sexp.Symbol:
			names = append(names, sexp.Item{Value: item.Text, Node: item})
		default:
			return nil, nil, false
		}
	}
	return list, names, true
}

// inferReplicaFields adds the template fields the replica collections
// carry: the fields of the configuration record the template holds. The
// path leads with "replica/<define>" instead of "service/<target>", so a
// template field never collides with a real service entry's field.
func inferReplicaFields(m *Model) {
	for ci := range m.Collections {
		c := &m.Collections[ci]
		if c.Replica == nil || c.Kind != Services {
			continue
		}
		f := m.Files[c.File]
		if f == nil || f.Src == nil {
			continue
		}
		m.Fields = append(m.Fields, replicaFields(c, f.Data)...)
	}
}

func replicaFields(c *Collection, data []byte) []Field {
	template := c.Replica.Template
	forms := template.Forms()
	if template.Head() != "service" || len(forms) < 3 || forms[1].Kind != sexp.Symbol {
		return nil
	}
	target := forms[1].Text
	var fields []Field
	for _, form := range forms[2:] {
		if form.Kind != sexp.List || !strings.HasSuffix(form.Head(), "-configuration") {
			continue
		}
		configType := form.Head()
		for _, setting := range form.Forms()[1:] {
			value := fieldValue(setting)
			if value == nil || setting.Head() == "" {
				continue
			}
			path := []string{"replica", c.Define, configType, setting.Head()}
			field := newField(c.File, path, value, data, nil)
			field.ServiceType = target
			if replicaUsesVar(value, c.Replica.Var) {
				field.LoopVar = true
				field.Opaque = true
			}
			fields = append(fields, field)
		}
		break
	}
	return fields
}

// replicaUsesVar reports whether the value reads the map lambda's
// parameter, directly as tty or inside a form that builds the value from
// it. Such a value differs per instance, so it is the loop slot rather
// than a field to set once.
func replicaUsesVar(n *sexp.Node, name string) bool {
	if n == nil || name == "" {
		return false
	}
	if n.Kind == sexp.Symbol {
		return n.Text == name
	}
	for _, child := range n.Children {
		if replicaUsesVar(child, name) {
			return true
		}
	}
	return false
}

// replicaFieldID is the id of a template field, the same path Load gives
// it.
func replicaFieldID(file, define, configType, field string) string {
	return file + "#" + strings.Join([]string{"replica", define, configType, field}, "/")
}

func (m *Model) setReplicaField(collID, configType, field, value string) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Replica == nil {
		return nil, fmt.Errorf("%s 不是循环生成的集合: %w", collID, errs.ErrUnsupportedShape)
	}
	if !validSchemeName(configType) {
		return nil, fmt.Errorf("配置类型 %q 不是合法的符号: %w", configType, errs.ErrValidation)
	}
	if !validSchemeName(field) {
		return nil, fmt.Errorf("字段名 %q 不是合法的符号: %w", field, errs.ErrValidation)
	}
	id := replicaFieldID(c.File, c.Define, configType, field)
	f, err := m.field(id)
	if err != nil {
		return nil, fmt.Errorf("%s 不在模板 %s 里: %w", field, c.Replica.Template.Head(), errs.ErrNotFound)
	}
	if f.LoopVar {
		return nil, fmt.Errorf("字段 %s 是循环变量，编辑请改实例清单: %w", id, errs.ErrUnsupportedShape)
	}
	if f.Opaque || f.Append {
		return nil, fmt.Errorf("字段 %s 的值是计算或复合形式，只读: %w", id, errs.ErrUnsupportedShape)
	}
	valueNode, text, err := parseServiceFieldValue(value)
	if err != nil {
		return nil, err
	}
	if err := checkServiceFieldValue(valueNode, f.Node, f.Type, f.Options); err != nil {
		return nil, err
	}
	data := m.Files[c.File].Data
	updated := sexp.Replace(data, f.Node.Start, f.Node.End, []byte(text))
	if err := validateEdit(c.File, updated); err != nil {
		return nil, err
	}
	if err := verifyReplicaField(updated, f, text); err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "设置 "+f.ID, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// verifyReplicaField re-reads the edited bytes and checks that the value
// node at the field's span now reads as the text that was written.
func verifyReplicaField(data []byte, f *Field, want string) error {
	src, err := sexp.Parse(data)
	if err != nil {
		return err
	}
	node := nodeAtSpan(src.Root, f.Node.Start, f.Node.Start+len(want))
	if node == nil {
		return fmt.Errorf("字段 %s 写入后找不到值节点: %w", f.ID, errs.ErrValidation)
	}
	got := strings.TrimSpace(string(data[node.Start:node.End]))
	if got != want {
		return fmt.Errorf("字段 %s 回读为 %q，期望 %q: %w", f.ID, got, want, errs.ErrValidation)
	}
	return nil
}
