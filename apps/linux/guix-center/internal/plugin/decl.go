// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package plugin

import (
	"fmt"
	"strconv"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

// ProtocolVersion is the only declared protocol version understood. A
// declaration with another version fails closed: guessing the shape of a
// newer protocol would silently misrender a plugin page.
const ProtocolVersion = 1

// ParseDeclaration reads plugin.scm. Every failure names the field it is
// about so a plugin author can fix the declaration without reading Go.
func ParseDeclaration(data []byte) (Declaration, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return Declaration{}, fmt.Errorf("plugin.scm 无法解析: %w", err)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 || forms[0].Head() != "guix-center-plugin" {
		return Declaration{}, fmt.Errorf("plugin.scm 必须恰好是一个 (guix-center-plugin …) 形式")
	}
	var d Declaration
	for _, f := range forms[0].Forms()[1:] {
		if f.Kind != sexp.List {
			continue
		}
		switch f.Head() {
		case "id":
			d.ID = symbolOf(field(f))
		case "version":
			v, err := intOf(field(f))
			if err != nil {
				return Declaration{}, fmt.Errorf("version: %w", err)
			}
			d.Version = v
		case "title":
			d.Title = titleOf(f)
		case "icon":
			d.Icon = stringOf(field(f))
		case "page":
			child := field(f)
			if child == nil || child.Kind == sexp.Bool && child.Text == "#f" {
				d.Page = false
				continue
			}
			d.Page = true
			order := child
			if child.Head() != "order" {
				order = child.Find("order")
			}
			if order != nil {
				if n, err := intOf(field(order)); err == nil {
					d.Order = n
				}
			}
		case "scan":
			d.Scan = execOf(field(f))
		case "actions":
			list := field(f)
			if list == nil {
				continue
			}
			for _, a := range list.WithHead("action") {
				act := Action{
					ID:    symbolOf(field(a.Find("id"))),
					Title: titleOf(a.Find("title")),
					Exec:  execOf(a.Find("exec")),
				}
				d.Actions = append(d.Actions, act)
			}
		}
	}
	if d.ID == "" {
		return Declaration{}, fmt.Errorf("缺少 (id '…)")
	}
	if d.Version == 0 {
		return Declaration{}, fmt.Errorf("缺少 (version %d)", ProtocolVersion)
	}
	if d.Version != ProtocolVersion {
		return Declaration{}, fmt.Errorf("未知协议版本 %d（支持 %d）", d.Version, ProtocolVersion)
	}
	if d.Scan == "" {
		return Declaration{}, fmt.Errorf("缺少 (scan (exec \"…\"))")
	}
	for _, a := range d.Actions {
		if a.ID == "" {
			return Declaration{}, fmt.Errorf("(action …) 缺少 (id '…)")
		}
		if a.Exec == "" {
			return Declaration{}, fmt.Errorf("动作 %s 缺少 (exec \"…\")", a.ID)
		}
	}
	return d, nil
}

// field is the single argument of a declaration clause, nil when the
// clause is empty.
func field(n *sexp.Node) *sexp.Node {
	forms := n.Forms()
	if len(forms) < 2 {
		return nil
	}
	return forms[1]
}

// symbolOf reads a bare symbol or a quoted one ('stow), "" otherwise.
func symbolOf(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	if n.Kind == sexp.Quote && len(n.Children) == 1 {
		n = n.Children[0]
	}
	if n.Kind != sexp.Symbol {
		return ""
	}
	return n.Text
}

// stringOf reads a string literal.
func stringOf(n *sexp.Node) string {
	if n == nil || n.Kind != sexp.String {
		return ""
	}
	if v, ok := n.Value(); ok {
		return v
	}
	return ""
}

// intOf reads a number.
func intOf(n *sexp.Node) (int, error) {
	if n == nil || n.Kind != sexp.Number {
		return 0, fmt.Errorf("需要数字")
	}
	v, err := strconv.Atoi(n.Text)
	if err != nil {
		return 0, fmt.Errorf("%q 不是整数", n.Text)
	}
	return v, nil
}

// execOf reads (exec "name") into its name.
func execOf(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	if n.Head() == "exec" {
		return stringOf(field(n))
	}
	return stringOf(n)
}

// titleOf reads (title (zh-CN "…") (en "…")): either locale may be absent.
func titleOf(n *sexp.Node) Title {
	var t Title
	if n == nil {
		return t
	}
	if n.Kind == sexp.String {
		t.ZhCN = stringOf(n)
		return t
	}
	for _, f := range n.Forms() {
		if f.Kind != sexp.List {
			continue
		}
		switch f.Head() {
		case "zh-CN":
			t.ZhCN = stringOf(field(f))
		case "en":
			t.En = stringOf(field(f))
		}
	}
	return t
}
