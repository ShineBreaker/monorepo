// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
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
func (m *Model) implicitServicesOf(base string) []ImplicitService {
	if base != "%desktop-services" && base != "%base-services" {
		return nil
	}
	checkout := m.guixCheckout()
	if checkout == "" {
		return nil
	}
	var types []ImplicitService
	if base == "%base-services" {
		types = scanBaseServicesFile(filepath.Join(checkout, "gnu", "services", "base.scm"))
	} else {
		types = scanDesktopServicesFile(filepath.Join(checkout, "gnu", "services", "desktop.scm"))
		types = append(types, scanBaseServicesFile(filepath.Join(checkout, "gnu", "services", "base.scm"))...)
	}
	return types
}

// guixCheckout finds the channel checkout of the guix channel matching
// the lock file's commit. It returns "" when the repository has no lock,
// the lock names no guix commit, or no checkout of ~/.cache/guix/checkouts
// is at that commit. The checkouts are full git clones, so the commit is
// read from .git/HEAD and its refs without shelling out.
func (m *Model) guixCheckout() string {
	if m.Repo == nil || m.Repo.Lock == "" {
		return ""
	}
	data, err := os.ReadFile(m.Repo.abs(m.Repo.Lock))
	if err != nil {
		return ""
	}
	commit := lockGuixCommit(data)
	if commit == "" {
		return ""
	}
	pattern := filepath.Join(os.Getenv("HOME"), ".cache", "guix", "checkouts", "*")
	for _, dir := range globDirs(pattern) {
		if checkoutHead(dir) == commit {
			return dir
		}
	}
	return ""
}

func globDirs(pattern string) []string {
	matches, err := filepath.Glob(pattern)
	if err != nil {
		return nil
	}
	var dirs []string
	for _, match := range matches {
		if info, err := os.Stat(match); err == nil && info.IsDir() {
			dirs = append(dirs, match)
		}
	}
	return dirs
}

// lockGuixCommit reads the commit of the guix channel from a lock file:
// the (commit "…") pair inside the (channel (name 'guix) …) form. The
// parse is structural; a file the reader cannot parse has no commit.
func lockGuixCommit(data []byte) string {
	src, err := sexp.Parse(data)
	if err != nil {
		return ""
	}
	for _, node := range src.Root.Forms() {
		if node.Kind != sexp.List || node.Head() != "list" {
			continue
		}
		for _, ch := range node.Forms()[1:] {
			if ch.Kind != sexp.List || ch.Head() != "channel" {
				continue
			}
			if channelFieldString(ch, "name") != "'guix" && channelName(ch) != "guix" {
				continue
			}
			if commit := channelFieldString(ch, "commit"); commit != "" {
				return commit
			}
		}
	}
	return ""
}

// channelName reads the quoted symbol of the (name 'x) pair.
func channelName(ch *sexp.Node) string {
	name := channelFieldString(ch, "name")
	return strings.TrimPrefix(name, "'")
}

// channelFieldString reads the raw text of one pair's value inside a
// (channel …) form: (KEY VALUE) with KEY a bare symbol.
func channelFieldString(ch *sexp.Node, key string) string {
	for _, form := range ch.Forms()[1:] {
		if form.Kind != sexp.List || form.Head() != key {
			continue
		}
		forms := form.Forms()
		if len(forms) != 2 {
			return ""
		}
		v := forms[1]
		if v.Kind == sexp.String {
			if s, ok := v.Value(); ok {
				return s
			}
			return ""
		}
		if v.Kind == sexp.Quote && len(v.Children) == 1 {
			return "'" + v.Children[0].Text
		}
		return v.Text
	}
	return ""
}

// checkoutHead reads the commit a git checkout's HEAD points at, walking
// refs manually: a loose ref file, then packed-refs. A detached HEAD is
// the commit itself.
func checkoutHead(dir string) string {
	head, err := os.ReadFile(filepath.Join(dir, ".git", "HEAD"))
	if err != nil {
		return ""
	}
	text := strings.TrimSpace(string(head))
	if !strings.HasPrefix(text, "ref: ") {
		if len(text) >= 40 {
			return text
		}
		return ""
	}
	ref := strings.TrimPrefix(text, "ref: ")
	if data, err := os.ReadFile(filepath.Join(dir, ".git", filepath.FromSlash(ref))); err == nil {
		return strings.TrimSpace(string(data))
	}
	packed, err := os.ReadFile(filepath.Join(dir, ".git", "packed-refs"))
	if err != nil {
		return ""
	}
	for _, line := range strings.Split(string(packed), "\n") {
		if strings.HasPrefix(line, "#") || strings.HasPrefix(line, "^") {
			continue
		}
		parts := strings.Fields(line)
		if len(parts) == 2 && parts[1] == ref {
			return parts[0]
		}
	}
	return ""
}

// scanBaseServicesFile lists the service types of the (list …) value of
// %base-services. The list is plain data in every channel so far; a
// different shape yields nothing rather than a guess.
func scanBaseServicesFile(path string) []ImplicitService {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil
	}
	def := src.Root.Define("%base-services")
	if def == nil {
		return nil
	}
	value := defineValue(def)
	list := unwrapList(value)
	if list == nil {
		return nil
	}
	return scanImplicitList(list)
}

// scanDesktopServicesFile lists the service types of the body of
// desktop-services-for-system: a (cons* …) construction whose tail is
// %base-services. Conditional entries carry their branch condition; a
// form that is not a service entry keeps the enumeration incomplete but
// honest, one Unparsed note per shape.
func scanDesktopServicesFile(path string) []ImplicitService {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil
	}
	var body *sexp.Node
	for _, node := range src.Root.Forms() {
		if node.Kind != sexp.List {
			continue
		}
		head := node.Head()
		if head != "define*" && head != "define" {
			continue
		}
		forms := node.Forms()
		if len(forms) < 3 {
			continue
		}
		sig := forms[1]
		if sig.Kind != sexp.List || len(sig.Forms()) == 0 || sig.Forms()[0].Text != "desktop-services-for-system" {
			continue
		}
		body = forms[len(forms)-1]
	}
	if body == nil {
		return nil
	}
	list := unwrapList(body)
	if list == nil {
		return nil
	}
	return scanImplicitCons(list)
}

// scanImplicitList reads the elements of a (list …) or quoted list of
// service entries.
func scanImplicitList(list *sexp.Node) []ImplicitService {
	var out []ImplicitService
	for _, item := range dataNodes(list) {
		out = append(out, implicitEntry(item))
	}
	return out
}

// scanImplicitCons reads a (cons* …) construction: every argument but
// the last is an entry, the last is the tail list's variable.
func scanImplicitCons(list *sexp.Node) []ImplicitService {
	if list.Head() != "cons*" && list.Head() != "cons" {
		return scanImplicitList(list)
	}
	args := dataNodes(list)
	if len(args) == 0 {
		return nil
	}
	entries := args
	if list.Head() == "cons*" {
		entries = args[:len(args)-1]
	}
	var out []ImplicitService
	for _, item := range entries {
		out = append(out, implicitEntry(item))
	}
	return out
}

// implicitEntry reads one construction argument: a plain (service TYPE …)
// entry, a simple-service, a module-level variable, or a conditional.
func implicitEntry(item *sexp.Node) ImplicitService {
	if item.Kind == sexp.Symbol {
		// 模块级变量（polkit-wheel-service 等）：内容在同文件别处，
		// 不展开，名字照实列出。
		return ImplicitService{TypeName: item.Text, Note: "变量"}
	}
	if item.Kind != sexp.List {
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
		if len(forms) >= 3 {
			cond := implicitCondText(forms[1])
			var names []string
			for _, branch := range forms[2:] {
				if s := implicitEntry(branch); s.TypeName != "?" {
					names = append(names, s.TypeName)
				}
			}
			return ImplicitService{TypeName: strings.Join(names, "/"), Note: "条件分支: " + cond}
		}
	}
	return ImplicitService{TypeName: "?", Note: "未解析形状"}
}

// implicitCondText renders a condition form compactly, as
// (target-64bit? system).
func implicitCondText(n *sexp.Node) string {
	if n.Kind == sexp.List {
		parts := make([]string, 0, len(n.Forms()))
		for _, f := range n.Forms() {
			parts = append(parts, f.Text)
		}
		return "(" + strings.Join(parts, " ") + ")"
	}
	return n.Text
}

// defineValue returns the value form of a define node: the third form of
// (define NAME VALUE), or the body tail of (define (NAME ARGS…) BODY).
func defineValue(def *sexp.Node) *sexp.Node {
	forms := def.Forms()
	if len(forms) < 3 {
		return nil
	}
	return forms[len(forms)-1]
}
