// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"

	"github.com/shinebreaker/guix-center/internal/channeldb"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// modifyServicesCollection reads a define whose value is one
// (modify-services BASE CLAUSE…) form. The clauses are the editable
// surface: a (delete TYPE) clause keeps the type out of the composed
// list and deleting it restores the type; a (TYPE config => VALUE)
// clause replaces the type's configuration and its record fields edit
// like a service entry's.
func modifyServicesCollection(rel, define string, list *sexp.Node, doc string) (*Collection, bool) {
	forms := list.Forms()
	if len(forms) < 2 || forms[1].Kind != sexp.Symbol {
		return nil, false
	}
	c := &Collection{
		ID:     defineID(rel, define),
		Kind:   ModifyServices,
		File:   rel,
		Define: define,
		Node:   list,
		Title:  titleFor(doc, define),
		Doc:    doc,
		Modify: &ModifyServicesSpec{Base: forms[1].Text},
	}
	for _, clause := range forms[2:] {
		if clause.Kind != sexp.List {
			return nil, false
		}
		cf := clause.Forms()
		if len(cf) == 2 && cf[0].Kind == sexp.Symbol && cf[0].Text == "delete" && cf[1].Kind == sexp.Symbol {
			c.Modify.Clauses = append(c.Modify.Clauses, ModifyClause{
				Kind: ModifyDelete, TypeName: cf[1].Text, Node: clause,
			})
			continue
		}
		// (TYPE config => VALUE)：三个裸符号后接替换表达式。
		if len(cf) == 4 && cf[0].Kind == sexp.Symbol && cf[1].Kind == sexp.Symbol &&
			cf[1].Text == "config" && cf[2].Kind == sexp.Symbol && cf[2].Text == "=>" {
			mc := ModifyClause{Kind: ModifyReplace, TypeName: cf[0].Text, Node: clause, Value: cf[3]}
			if isRecordConstructor(cf[3]) {
				mc.Record = cf[3]
			}
			c.Modify.Clauses = append(c.Modify.Clauses, mc)
			continue
		}
		// 子句形状不在词表内整个 define 都不收：半解析比不解析更危险，
		// 界面会漏掉它认不出的子句。
		return nil, false
	}
	return c, true
}

// isRecordConstructor reports whether node is a plain (*-configuration
// (field value)…) record constructor. An (inherit config) form is not a
// field and does not disqualify it.
func isRecordConstructor(node *sexp.Node) bool {
	if node == nil || node.Kind != sexp.List || !strings.HasSuffix(node.Head(), "-configuration") {
		return false
	}
	for _, form := range node.Forms()[1:] {
		if form.Kind != sexp.List {
			return false
		}
		if form.Head() == "inherit" {
			continue
		}
		if fieldValue(form) == nil {
			return false
		}
	}
	return true
}

// modifyReplaceFields scans the record fields of one replacement clause.
// The (inherit config) form is skipped: it is wiring, not a value. The
// field ids carry the clause position, so deleting a clause invalidates
// them the way removing a service entry invalidates its fields.
func modifyReplaceFields(file string, data []byte, collID string, clause *ModifyClause, clauseIndex int) []Field {
	if clause.Record == nil {
		return nil
	}
	configHead := clause.Record.Head()
	var fields []Field
	for _, form := range clause.Record.Forms()[1:] {
		if form.Kind != sexp.List || form.Head() == "inherit" {
			continue
		}
		value := fieldValue(form)
		if value == nil {
			continue
		}
		path := []string{"modify", clause.TypeName, configHead, form.Head()}
		field := newField(file, path, value, data, nil)
		field.ID = fmt.Sprintf("%s#mc%d/%s", collID, clauseIndex, form.Head())
		fields = append(fields, field)
	}
	return fields
}

// removeModifyDelete writes the define without one (delete TYPE) clause:
// the type returns to the implicit base list. The removal refuses a
// clause that is not a delete: removing a replacement is not restoring
// anything, it drops the user's configuration.
func (m *Model) removeModifyDelete(collID string, clauseIndex int) ([]Change, error) {
	c, err := m.Collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Modify == nil || clauseIndex < 0 || clauseIndex >= len(c.Modify.Clauses) {
		return nil, fmt.Errorf("子句 %d: %w", clauseIndex, errs.ErrNotFound)
	}
	clause := c.Modify.Clauses[clauseIndex]
	if clause.Kind != ModifyDelete {
		return nil, fmt.Errorf("子句 %d 是配置替换不是删除，移除会丢掉配置: %w", clauseIndex, errs.ErrUnsupportedShape)
	}
	f := m.Files[c.File]
	if f == nil {
		return nil, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	updated, err := removeNode(f.Data, c.Node, clause.Node)
	if err != nil {
		return nil, err
	}
	if err := validateEdit(c.File, updated); err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "恢复 "+clause.TypeName, collID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// --- 隐式基准的枚举：频道 checkout 的静态解析 ---

// implicitServicesOf resolves the base list of a modify-services define
// against the channel checkout the lock file names, and lists the service
// types the base list statically spells out. Every step is best-effort:
// the enumeration is a read-only annotation, so a miss leaves it empty
// rather than failing the load.
var implicitServicesCache sync.Map // key: checkout + "\x00" + base -> []ImplicitService

func (m *Model) implicitServicesOf(base string) []ImplicitService {
	if base != "%desktop-services" && base != "%base-services" {
		return nil
	}
	checkout := channeldb.CheckoutForRevision(guixstate.ChannelRevision(m.LockedChannels, "guix"))
	if checkout == "" {
		return nil
	}
	dir := filepath.Join(checkout, "gnu", "services")
	var stamp strings.Builder
	stamp.WriteString(checkout)
	stamp.WriteByte(0)
	stamp.WriteString(base)
	for _, name := range []string{"desktop.scm", "base.scm"} {
		if info, err := os.Stat(filepath.Join(dir, name)); err == nil {
			fmt.Fprintf(&stamp, "\x00%s:%d:%d", name, info.Size(), info.ModTime().UnixNano())
		} else {
			fmt.Fprintf(&stamp, "\x00%s:-", name)
		}
	}
	cacheKey := stamp.String()
	if cached, ok := implicitServicesCache.Load(cacheKey); ok {
		return slices.Clone(cached.([]ImplicitService))
	}
	entries := parseImplicitServices(checkout, base)
	implicitServicesCache.Store(cacheKey, slices.Clone(entries))
	return entries
}

func parseImplicitServices(checkout, base string) []ImplicitService {
	dir := filepath.Join(checkout, "gnu", "services")
	var entries []ImplicitService
	if base == "%desktop-services" {
		src, def := implicitDefinition(filepath.Join(dir, "desktop.scm"), "desktop-services-for-system")
		forms := def.Forms()
		if len(forms) < 3 || (def.Head() != "define*" && def.Head() != "define" && def.Head() != "define-public") || forms[1].Kind != sexp.List {
			return nil
		}
		body := forms[len(forms)-1]
		if body.Kind != sexp.List || body.Prefix != "" {
			return nil
		}
		args := body.Forms()
		switch body.Head() {
		case "list":
			return implicitEntries(src, args[1:])
		case "cons", "cons*":
			if len(args) < 2 || (body.Head() == "cons" && len(args) != 3) {
				return nil
			}
			tail := args[len(args)-1]
			entries = implicitEntries(src, args[1:len(args)-1])
			if tail.Kind != sexp.Symbol || tail.Text != "%base-services" {
				return append(entries, ImplicitService{TypeName: "?", Note: "未解析形状"})
			}
		default:
			return nil
		}
	}

	src, def := implicitDefinition(filepath.Join(dir, "base.scm"), "%base-services")
	_, value := def.VariableDefinition()
	if !value.IsList("list") || value.Prefix != "" {
		return entries
	}
	return append(entries, implicitEntries(src, value.Forms()[1:])...)
}

// implicitDefinition reads one top-level definition in the locked checkout.
func implicitDefinition(path, name string) (*sexp.Source, *sexp.Node) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, nil
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, nil
	}
	return src, src.Root.Define(name)
}

func implicitEntries(src *sexp.Source, items []*sexp.Node) []ImplicitService {
	var out []ImplicitService
	for _, item := range items {
		out = append(out, implicitEntry(src, item))
	}
	return out
}

// implicitEntry reads one construction argument: a plain (service TYPE …)
// entry, a simple-service, a module-level variable, or a conditional.
func implicitEntry(src *sexp.Source, item *sexp.Node) ImplicitService {
	if item.Kind == sexp.Symbol {
		// 模块级变量（polkit-wheel-service 等）：内容在同文件别处，
		// 不展开，名字照实列出。
		return ImplicitService{TypeName: item.Text, Note: "变量"}
	}
	if item.Kind != sexp.List || item.Prefix != "" {
		return ImplicitService{TypeName: "?", Note: "未解析形状"}
	}
	switch item.Head() {
	case "service":
		forms := item.Forms()
		if len(forms) >= 2 && forms[1].Kind == sexp.Symbol {
			return ImplicitService{TypeName: forms[1].Text}
		}
		return ImplicitService{TypeName: "?", Note: "未解析形状"}
	case "simple-service":
		// (simple-service 'name TYPE value)：类型在第三位。
		forms := item.Forms()
		if len(forms) >= 3 && forms[2].Kind == sexp.Symbol {
			return ImplicitService{TypeName: forms[2].Text, Note: "simple-service"}
		}
		return ImplicitService{TypeName: "?", Note: "未解析形状"}
	case "if":
		forms := item.Forms()
		if len(forms) == 3 || len(forms) == 4 {
			cond := string(src.Data[forms[1].Start:forms[1].End])
			var names []string
			for _, branch := range forms[2:] {
				names = append(names, implicitEntry(src, branch).TypeName)
			}
			return ImplicitService{TypeName: strings.Join(names, "/"), Note: "条件分支: " + cond}
		}
	}
	return ImplicitService{TypeName: "?", Note: "未解析形状"}
}
