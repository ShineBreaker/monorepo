// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"path"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// ArgvValue is one element of a forkexec constructor's argv. Text is the
// readable form, Editable is true only for a string literal (the only
// element the model rewrites), and Kind names a reference: string,
// file-append, local-file, symbol, gexp or list.
type ArgvValue struct {
	Text     string
	Editable bool
	Kind     string
	Node     *sexp.Node

	// container 是这个元素所在的直接父列表：增删参数要移除节点连同
	// 空白，removeNode 校验目标是容器的直接元素。#$@(list …) 展开的
	// 元素的容器是内层 list，位置参数的容器是构造函数 form 自身。
	container *sexp.Node
}

// ForkexecArgv is the program and arguments of a
// #~(make-forkexec-constructor …) start. It is nil when the start value
// has another shape; the field then stays one opaque value.
type ForkexecArgv struct {
	Program ArgvValue
	Args    []ArgvValue
}

// forkexecArgvOf reads a gexp start of the shape
// #~(make-forkexec-constructor <argv> #:keyword …). <argv> is either one
// (list …) positional argument or the positional arguments themselves.
// A (list #$@(list …)) splice is flattened, so G4's converged services
// read as program + arguments. Anything else is not parsed.
func forkexecArgvOf(n *sexp.Node, data []byte) *ForkexecArgv {
	if n == nil || n.Kind != sexp.Quote || n.Prefix != "#~" || len(n.Children) != 1 {
		return nil
	}
	form := n.Children[0]
	if form == nil || form.Kind != sexp.List || form.Head() != "make-forkexec-constructor" {
		return nil
	}
	forms := form.Forms()
	positional := make([]*sexp.Node, 0, len(forms))
	for _, arg := range forms[1:] {
		if arg.Kind == sexp.Symbol && strings.HasPrefix(arg.Text, "#:") {
			break
		}
		positional = append(positional, arg)
	}
	if len(positional) == 0 {
		return nil
	}
	type argvElem struct {
		node      *sexp.Node
		container *sexp.Node
	}
	var argv []argvElem
	first := positional[0]
	if first.Kind == sexp.List && first.Head() == "list" {
		for _, item := range dataNodes(first) {
			if isSplice(item) {
				for _, elem := range dataNodes(item.Children[0]) {
					argv = append(argv, argvElem{node: elem, container: item.Children[0]})
				}
				continue
			}
			argv = append(argv, argvElem{node: item, container: first})
		}
	} else {
		for _, p := range positional {
			argv = append(argv, argvElem{node: p, container: form})
		}
	}
	if len(argv) == 0 || !argvProgramOK(argv[0].node) {
		return nil
	}
	out := &ForkexecArgv{Program: argvValue(argv[0].node, data)}
	out.Program.container = argv[0].container
	for _, arg := range argv[1:] {
		v := argvValue(arg.node, data)
		v.container = arg.container
		out.Args = append(out.Args, v)
	}
	return out
}

// argvProgramOK keeps a computed program expression fail-closed: a
// program is a string, a symbol, a #$ gexp, a file-append or a local-file.
// Anything else leaves the start field opaque.
func argvProgramOK(n *sexp.Node) bool {
	if n == nil {
		return false
	}
	switch n.Kind {
	case sexp.String, sexp.Symbol:
		return true
	case sexp.Quote:
		return true
	case sexp.List:
		switch n.Head() {
		case "file-append", "local-file":
			return true
		}
	}
	return false
}

// isSplice reports a #$@(list …) argument, which contributes the list's
// elements to the surrounding argv.
func isSplice(n *sexp.Node) bool {
	if n == nil || n.Kind != sexp.Quote || n.Prefix != "#$@" || len(n.Children) != 1 {
		return false
	}
	list := unwrapList(n.Children[0])
	return list != nil && list.Head() == "list"
}

// argvValue classifies one argv element. Only a string literal is
// writable; every reference, interpolation and computed form is read-only.
func argvValue(n *sexp.Node, data []byte) ArgvValue {
	if n == nil {
		return ArgvValue{Kind: "list"}
	}
	switch n.Kind {
	case sexp.String:
		if text, ok := n.Value(); ok {
			return ArgvValue{Text: text, Editable: true, Kind: "string", Node: n}
		}
		return ArgvValue{Text: rawValueText(n, data), Kind: "string", Node: n}
	case sexp.Symbol:
		return ArgvValue{Text: n.Text, Kind: "symbol", Node: n}
	case sexp.Quote:
		// #$(file-append …) and #$(local-file …) are references with a
		// readable form; other interpolations stay opaque gexps.
		if n.Prefix == "#$" && len(n.Children) == 1 && n.Children[0].Kind == sexp.List {
			inner := n.Children[0]
			switch inner.Head() {
			case "file-append":
				return ArgvValue{Text: fileAppendText(inner, data), Kind: "file-append", Node: n}
			case "local-file":
				return ArgvValue{Text: localFileText(inner, data), Kind: "local-file", Node: n}
			}
		}
		return ArgvValue{Text: rawValueText(n, data), Kind: "gexp", Node: n}
	case sexp.List:
		switch n.Head() {
		case "file-append":
			return ArgvValue{Text: fileAppendText(n, data), Kind: "file-append", Node: n}
		case "local-file":
			return ArgvValue{Text: localFileText(n, data), Kind: "local-file", Node: n}
		}
		return ArgvValue{Text: rawValueText(n, data), Kind: "list", Node: n}
	}
	return ArgvValue{Text: rawValueText(n, data), Kind: "list", Node: n}
}

// fileAppendText renders (file-append pkg "/bin/x") as pkg/bin/x when the
// package is one symbol and the added parts are strings; any other shape
// keeps its source text.
func fileAppendText(n *sexp.Node, data []byte) string {
	forms := n.Forms()
	if len(forms) < 3 || forms[1].Kind != sexp.Symbol {
		return rawValueText(n, data)
	}
	parts := []string{forms[1].Text}
	for _, form := range forms[2:] {
		if form.Kind != sexp.String {
			return rawValueText(n, data)
		}
		value, ok := form.Value()
		if !ok {
			return rawValueText(n, data)
		}
		parts = append(parts, value)
	}
	joined := path.Join(parts...)
	return joined
}

// localFileText renders a (local-file PATH) argument by its source path.
func localFileText(n *sexp.Node, data []byte) string {
	forms := n.Forms()
	if len(forms) >= 2 && forms[1].Kind == sexp.String {
		if value, ok := forms[1].Value(); ok {
			return value
		}
	}
	return rawValueText(n, data)
}

// setForkexecArg replaces one string argument of a start field. The node
// is inside the #~ gexp, but sexp.Replace rewrites the same file bytes at
// its absolute range, so no gexp-specific write path is needed. A
// reference argument, the program, and a start of another shape are
// refused.
func (m *Model) setForkexecArg(fieldID string, index int, value string) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	if f.Argv == nil {
		return nil, fmt.Errorf("字段 %s 不是 forkexec 构造函数: %w", fieldID, errs.ErrUnsupportedShape)
	}
	if index < 0 || index >= len(f.Argv.Args) {
		return nil, fmt.Errorf("字段 %s 没有第 %d 个参数: %w", fieldID, index, errs.ErrNotFound)
	}
	arg := f.Argv.Args[index]
	if !arg.Editable || arg.Kind != "string" || arg.Node == nil {
		return nil, fmt.Errorf("启动参数 %d 是引用，不能行内编辑: %w", index, errs.ErrUnsupportedShape)
	}
	data := m.Files[f.File].Data
	updated := sexp.Replace(data, arg.Node.Start, arg.Node.End, []byte(sexp.QuoteString(value)))
	change, err := m.change(f.File, updated, "设置启动参数 "+f.ID, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// addForkexecArg 在最后一个参数之后插入一个字符串参数。空 argv 时插在
// 程序之后。插入点是节点的字节区间：空格分隔在 Scheme 里处处合法，
// 多行布局的缩进不动。
func (m *Model) addForkexecArg(fieldID, value string) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	if f.Argv == nil {
		return nil, fmt.Errorf("字段 %s 不是 forkexec 构造函数: %w", fieldID, errs.ErrUnsupportedShape)
	}
	anchor := f.Argv.Program
	if n := len(f.Argv.Args); n > 0 {
		anchor = f.Argv.Args[n-1]
	}
	if anchor.Node == nil {
		return nil, fmt.Errorf("字段 %s 的 argv 没有锚点节点: %w", fieldID, errs.ErrUnsupportedShape)
	}
	data := m.Files[f.File].Data
	updated := sexp.Insert(data, anchor.Node.End, []byte(" "+sexp.QuoteString(value)))
	change, err := m.change(f.File, updated, "添加启动参数 "+f.ID, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// removeForkexecArg 移除一个参数：程序不能删，引用参数也能删（移除不按
// 值编辑，字节区间与可编辑性无关）。容器是解析时记录的直接父列表。
func (m *Model) removeForkexecArg(fieldID string, index int) ([]Change, error) {
	f, err := m.field(fieldID)
	if err != nil {
		return nil, err
	}
	if f.Argv == nil {
		return nil, fmt.Errorf("字段 %s 不是 forkexec 构造函数: %w", fieldID, errs.ErrUnsupportedShape)
	}
	if index < 0 || index >= len(f.Argv.Args) {
		return nil, fmt.Errorf("字段 %s 没有第 %d 个参数: %w", fieldID, index, errs.ErrNotFound)
	}
	arg := f.Argv.Args[index]
	if arg.Node == nil || arg.container == nil {
		return nil, fmt.Errorf("启动参数 %d 没有容器节点: %w", index, errs.ErrUnsupportedShape)
	}
	data := m.Files[f.File].Data
	updated, err := removeNode(data, arg.container, arg.Node)
	if err != nil {
		return nil, err
	}
	change, err := m.change(f.File, updated, "移除启动参数 "+f.ID, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
