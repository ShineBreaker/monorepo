// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"errors"
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// defineSnippet is where a collection's source snippet lives: the file, the
// define node and the byte offset its doc comment block starts at.
type defineSnippet struct {
	file   *File
	target *sexp.Node
	start  int
}

// text is the snippet: the define verbatim from its doc comment block to its
// closing parenthesis, the blank lines after it cut to one newline.
func (s defineSnippet) text() string {
	return strings.TrimRight(string(s.file.Data[s.start:s.target.End]), "\n") + "\n"
}

// SourceSnippet 返回一个集合的「相关代码片段」：生成它的顶层 define 原文，
// 连同 define 上方紧邻的文档注释块（连续的独立 ;; 行）。
// 集合没有 define（环境级视图）时退化为值节点本身。
// collID 不是集合而是「文件#define」时，取该文件里这个顶层 define（包变量、
// 辅助函数、%system 这类非集合），要求它在文件内唯一。
func (m *Model) SourceSnippet(collID string) (string, error) {
	col, err := m.collection(collID)
	if err == nil {
		return m.collectionSnippet(col)
	}
	if !errors.Is(err, errs.ErrNotFound) {
		return "", err
	}
	_, _, loc, err := m.fileDefineSnippet(collID)
	if err != nil {
		return "", err
	}
	return loc.text(), nil
}

// collectionSnippet is SourceSnippet for a collection the model knows.
func (m *Model) collectionSnippet(col *Collection) (string, error) {
	f := m.Files[col.File]
	if f == nil || f.Src == nil {
		return "", errs.ErrNotFound
	}
	if col.Define == "" {
		if col.Node != nil {
			return string(f.Data[col.Node.Start:col.Node.End]), nil
		}
		return "", errs.ErrNotFound
	}
	loc, err := m.locateDefineSnippet(col)
	if err != nil {
		return "", err
	}
	return loc.text(), nil
}

// replaceSnippet replaces the whole source of the collection's define, the
// absorbed doc comment block included, with text. The text must be exactly
// one top-level define with the same name: a rename or a broken shape never
// reaches the file. A "file#define" that is not a collection is edited the
// same way.
func (m *Model) replaceSnippet(collID, text string) ([]Change, error) {
	file, define, loc, err := m.editableDefine(collID)
	if err != nil {
		return nil, err
	}
	body := strings.Trim(text, "\n")
	if err := validateSnapshot(body, define, loc.target); err != nil {
		return nil, err
	}
	updated := sexp.Replace(loc.file.Data, loc.start, loc.target.End, []byte(body))
	change, err := m.change(file, updated, "替换代码片段 "+define, collID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// editableDefine resolves the define a whole-define edit addresses: a
// collection's own define, or "file#define" naming any other top-level define
// of a managed file. A collection without a define is ErrUnsupportedShape.
// The returned file is where the change goes.
func (m *Model) editableDefine(id string) (file, define string, loc defineSnippet, err error) {
	col, cerr := m.collection(id)
	if cerr == nil {
		if col.Define == "" {
			return "", "", defineSnippet{}, fmt.Errorf("%s 没有顶层 define，不能整段替换: %w", id, errs.ErrUnsupportedShape)
		}
		loc, err := m.locateDefineSnippet(col)
		return col.File, col.Define, loc, err
	}
	if !errors.Is(cerr, errs.ErrNotFound) {
		return "", "", defineSnippet{}, cerr
	}
	file, define, loc, err = m.fileDefineSnippet(id)
	return file, define, loc, err
}

// fileDefineSnippet finds the top-level define that "file#define" names in a
// managed file: a package variable, a helper or %system, none of them a
// collection. The define must be unique in its file.
func (m *Model) fileDefineSnippet(id string) (file, define string, loc defineSnippet, err error) {
	file, define, ok := splitFileDefine(id)
	if !ok {
		return "", "", defineSnippet{}, fmt.Errorf("%s: %w", id, errs.ErrNotFound)
	}
	loc, err = locateDefineInFile(m.Files[file], define)
	if err != nil {
		return "", "", defineSnippet{}, err
	}
	return file, define, loc, nil
}

// splitFileDefine splits "file#define" on the last '#'. An id with no
// file or no define before and after it is not a target.
func splitFileDefine(id string) (file, define string, ok bool) {
	i := strings.LastIndexByte(id, '#')
	if i <= 0 || i == len(id)-1 {
		return "", "", false
	}
	return id[:i], id[i+1:], true
}

// SnippetDefineName parses an edited snippet and returns the name of its
// single top-level define. It is the validation half of ReplaceSnippet
// without the same-name rule, so callers can tell a rename apart from a
// broken shape before deciding what to do.
func SnippetDefineName(text string) (string, error) {
	if strings.TrimSpace(text) == "" {
		return "", fmt.Errorf("片段为空: %w", errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return "", fmt.Errorf("片段无法解析（括号或引号不平衡）: %v: %w", err, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return "", fmt.Errorf("片段必须恰好一个顶层 define（当前 %d 个 form）: %w", len(forms), errs.ErrValidation)
	}
	name, ok := forms[0].DefineName()
	if !ok {
		return "", fmt.Errorf("片段需要形如 (define 名称 …) 的顶层定义: %w", errs.ErrValidation)
	}
	if err := validDefineShape(forms[0]); err != nil {
		return "", err
	}
	return name, nil
}

// validDefineShape rejects the define forms that are not legal Scheme:
// a symbol target defines exactly one value, a procedure target at least
// one body form. define-syntax-rule is the (pattern template) pair.
func validDefineShape(form *sexp.Node) error {
	parts := form.Forms()
	if len(parts) < 2 {
		return fmt.Errorf("define 缺少目标: %w", errs.ErrValidation)
	}
	target := parts[1]
	if target.Kind == sexp.Symbol {
		if len(parts) != 3 {
			return fmt.Errorf("变量 define 需要恰好一个值（当前 %d 个 form）: %w", len(parts)-2, errs.ErrValidation)
		}
		return nil
	}
	if len(parts) < 3 {
		return fmt.Errorf("过程 define 需要至少一个函数体 form: %w", errs.ErrValidation)
	}
	return nil
}

// validateSnapshot checks the edited source of one define: it must parse,
// hold exactly one top-level form, and that form must be a define with the
// same name, so references into the define stay valid. A variable define
// may not become a procedure or syntax define: the references behind it
// expect a value, not a callable.
func validateSnapshot(text, define string, target *sexp.Node) error {
	name, err := SnippetDefineName(text)
	if err != nil {
		return err
	}
	if name != define {
		return fmt.Errorf("片段的 define 名 %q 与原 define %q 不同，改名走源码: %w", name, define, errs.ErrValidation)
	}
	if target == nil {
		return nil
	}
	if _, value := target.VariableDefinition(); value != nil {
		src, perr := sexp.Parse([]byte(text))
		if perr != nil {
			return fmt.Errorf("片段无法解析: %v: %w", perr, errs.ErrValidation)
		}
		forms := src.Root.Forms()
		if len(forms) == 1 {
			if _, newValue := forms[0].VariableDefinition(); newValue == nil {
				return fmt.Errorf("原 define %s 是变量定义，不能用过程或语法定义覆盖: %w", define, errs.ErrValidation)
			}
		}
	}
	return nil
}

// locateDefineSnippet finds the collection's define and the start of the
// doc comment block absorbed above it.
func (m *Model) locateDefineSnippet(col *Collection) (defineSnippet, error) {
	return locateDefineInFile(m.Files[col.File], col.Define)
}

// locateDefineInFile finds the one top-level define named defineName in f and
// the start of the doc comment block absorbed above it: the contiguous
// standalone ;; lines. No such define is ErrNotFound, several are
// ErrUnsupportedShape.
func locateDefineInFile(f *File, defineName string) (defineSnippet, error) {
	if f == nil || f.Src == nil {
		return defineSnippet{}, errs.ErrNotFound
	}
	root := f.Src.Root
	var target *sexp.Node
	for _, form := range root.Forms() {
		if name, ok := form.DefineName(); !ok || name != defineName {
			continue
		}
		if target != nil {
			return defineSnippet{}, fmt.Errorf("定义 %s 不唯一: %w", defineName, errs.ErrUnsupportedShape)
		}
		target = form
	}
	if target == nil {
		return defineSnippet{}, errs.ErrNotFound
	}
	start := target.Start
	if docs := root.LeadingComments(target, nil); len(docs) > 0 {
		start = docs[0].Start
	}
	return defineSnippet{file: f, target: target, start: start}, nil
}

// replaceFieldSnippet 替换一个字段的值区间，文本必须是恰好一个 form。
// 纯标量字段（布尔、数字、字符串、枚举）要求类型不变：布尔换成字符串是
// 手误不是编辑。Opaque 字段的值本来就是符号引用或计算形式（gexp、调用），
// 接受任何单 form。复合值（append/cons/cons*）整体替换会丢掉它组合的变量，
// 拒绝，走集合级片段。循环变量与机器引用的编辑各有自己的路径，这里同样拒绝。
func (m *Model) replaceFieldSnippet(fieldID, text string) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	if f.Node == nil {
		return nil, fmt.Errorf("%s 没有值节点: %w", fieldID, errs.ErrUnsupportedShape)
	}
	if f.LoopVar {
		return nil, fmt.Errorf("字段 %s 是循环变量，编辑请改实例清单: %w", fieldID, errs.ErrUnsupportedShape)
	}
	if f.Machine != nil {
		return nil, fmt.Errorf("字段 %s 是机器档案键的视图，编辑写档案那一处: %w", fieldID, errs.ErrUnsupportedShape)
	}
	if head := compositeHead(f.Node); head != "" {
		return nil, fmt.Errorf("字段 %s 的值是 (%s …) 复合形式，替换会丢掉它引用的变量: %w", fieldID, head, errs.ErrUnsupportedShape)
	}
	if strings.TrimSpace(text) == "" {
		return nil, fmt.Errorf("片段为空: %w", errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return nil, fmt.Errorf("片段无法解析（括号或引号不平衡）: %v: %w", err, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return nil, fmt.Errorf("片段必须恰好一个 form（当前 %d 个）: %w", len(forms), errs.ErrValidation)
	}
	if !f.Opaque {
		if got := inferValueType(forms[0], nil); got != f.Type {
			return nil, fmt.Errorf("片段的类型是 %s，字段是 %s: %w", got, f.Type, errs.ErrValidation)
		}
	}
	data := m.Files[f.File].Data
	updated := sexp.Replace(data, f.Node.Start, f.Node.End, []byte(strings.TrimSpace(text)))
	change, err := m.change(f.File, updated, "编辑字段片段 "+fieldID, fieldID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// ScanDefines lists every top-level define of a Scheme file in source order
// with 1-based lines, whatever file it is: the browser scrolls to one. A
// file that does not parse has no defines.
func ScanDefines(relPath string, data []byte) []DefineLocation {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil
	}
	return definesOfSource(relPath, src)
}

// definesOfSource is ScanDefines on a parsed file.
func definesOfSource(relPath string, src *sexp.Source) []DefineLocation {
	if src == nil {
		return nil
	}
	var locs []DefineLocation
	for _, form := range src.Root.Forms() {
		if name, ok := form.DefineName(); ok {
			locs = append(locs, locationOf(relPath, name, form, src))
		}
	}
	return locs
}

func (m *Model) fileDefines(relPath string) []DefineLocation {
	if m == nil {
		return nil
	}
	return definesOfSource(relPath, m.source(relPath))
}

func (m *Model) locateDefine(name string) (DefineLocation, bool) {
	if m == nil || name == "" {
		return DefineLocation{}, false
	}
	var loc DefineLocation
	found := false
	for _, rel := range m.LoadOrder {
		src := m.source(rel)
		if src == nil {
			continue
		}
		for _, form := range src.Root.Forms() {
			if got, ok := form.DefineName(); ok && got == name {
				loc = locationOf(rel, name, form, src)
				found = true
			}
		}
	}
	return loc, found
}

func (m *Model) locateCollection(collID string) (DefineLocation, bool) {
	if m == nil {
		return DefineLocation{}, false
	}
	col, err := m.collection(collID)
	if err == nil {
		src := m.source(col.File)
		if src == nil {
			return DefineLocation{}, false
		}
		if col.Define == "" {
			if col.Node == nil {
				return DefineLocation{}, false
			}
			return locationOf(col.File, "", col.Node, src), true
		}
		loc, err := locateDefineInFile(m.Files[col.File], col.Define)
		if err != nil {
			return DefineLocation{}, false
		}
		return locationOf(col.File, col.Define, loc.target, src), true
	}
	if !errors.Is(err, errs.ErrNotFound) {
		return DefineLocation{}, false
	}
	file, define, loc, err := m.fileDefineSnippet(collID)
	if err != nil {
		return DefineLocation{}, false
	}
	return locationOf(file, define, loc.target, loc.file.Src), true
}

func (m *Model) locateField(fieldID string) (DefineLocation, bool) {
	if m == nil {
		return DefineLocation{}, false
	}
	f, err := m.field(fieldID)
	if err != nil || f.Node == nil {
		return DefineLocation{}, false
	}
	src := m.source(f.File)
	if src == nil {
		return DefineLocation{}, false
	}
	return locationOf(f.File, "", f.Node, src), true
}

// source is the parsed form of a managed file, nil when it was not loaded or
// did not parse.
func (m *Model) source(relPath string) *sexp.Source {
	if f := m.Files[relPath]; f != nil {
		return f.Src
	}
	return nil
}

// locationOf is the 1-based line span of node in src. EndLine is the line of
// the node's last byte, so a closing parenthesis on its own line counts
// and nothing past it does.
func locationOf(relPath, name string, node *sexp.Node, src *sexp.Source) DefineLocation {
	last := node.End
	if last > node.Start {
		last--
	}
	line, _ := src.LineCol(node.Start)
	endLine, _ := src.LineCol(last)
	return DefineLocation{File: relPath, Define: name, Line: line, EndLine: endLine, Start: node.Start, End: node.End}
}
