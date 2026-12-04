// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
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

// SourceSnippet 返回一个集合的「相关代码片段」：生成它的顶层 define 原文，
// 连同 define 上方紧邻的文档注释块（;; 行，允许空行内的注释连续）。
// 集合没有 define（环境级视图）时退化为值节点本身。
func (m *Model) SourceSnippet(collID string) (string, error) {
	col, err := m.collection(collID)
	if err != nil {
		return "", err
	}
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
	return strings.TrimRight(string(loc.file.Data[loc.start:loc.target.End]), "\n") + "\n", nil
}

// replaceSnippet replaces the whole source of the collection's define, the
// absorbed doc comment block included, with text. The text must be exactly
// one top-level define with the same name: a rename or a broken shape never
// reaches the file.
func (m *Model) replaceSnippet(collID, text string) ([]Change, error) {
	col, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if col.Define == "" {
		return nil, fmt.Errorf("%s 没有顶层 define，不能整段替换: %w", collID, errs.ErrUnsupportedShape)
	}
	body := strings.Trim(text, "\n")
	if err := validateSnapshot(body, col.Define); err != nil {
		return nil, err
	}
	loc, err := m.locateDefineSnippet(col)
	if err != nil {
		return nil, err
	}
	updated := sexp.Replace(loc.file.Data, loc.start, loc.target.End, []byte(body))
	change, err := m.change(col.File, updated, "替换代码片段 "+col.Define, col.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// validateSnapshot checks the edited source of one define: it must parse,
// hold exactly one top-level form, and that form must be a define with the
// same name, so references into the define stay valid.
func validateSnapshot(text, define string) error {
	if strings.TrimSpace(text) == "" {
		return fmt.Errorf("片段为空: %w", errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return fmt.Errorf("片段无法解析（括号或引号不平衡）: %v: %w", err, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return fmt.Errorf("片段必须恰好一个顶层 define（当前 %d 个 form）: %w", len(forms), errs.ErrValidation)
	}
	if forms[0].Kind != sexp.List || forms[0].Head() != "define" {
		return fmt.Errorf("片段的头不是 define: %w", errs.ErrValidation)
	}
	name, ok := defineName(forms[0])
	if !ok {
		return fmt.Errorf("片段的头不是 define: %w", errs.ErrValidation)
	}
	if name != define {
		return fmt.Errorf("片段的 define 名 %q 与原 define %q 不同，改名走源码: %w", name, define, errs.ErrValidation)
	}
	return nil
}

// locateDefineSnippet finds the collection's define and the start of the
// doc comment block absorbed above it.
func (m *Model) locateDefineSnippet(col *Collection) (defineSnippet, error) {
	f := m.Files[col.File]
	if f == nil || f.Src == nil {
		return defineSnippet{}, errs.ErrNotFound
	}
	root := f.Src.Root
	if root == nil {
		return defineSnippet{}, errs.ErrNotFound
	}
	// 找顶层 define 节点与其在文件 child 序列里的下标。
	var target *sexp.Node
	idx := -1
	for i, n := range root.Children {
		if n.Kind != sexp.List {
			continue
		}
		forms := n.Forms()
		if len(forms) >= 2 && forms[0].Text == "define" && forms[1].Text == col.Define {
			target = n
			idx = i
			break
		}
	}
	if target == nil {
		return defineSnippet{}, errs.ErrNotFound
	}
	// 向前收编紧邻的注释块：注释之间只允许空白（含单个空行）；
	// 遇到非注释节点或两个以上连续换行就停。
	start := target.Start
	for j := idx - 1; j >= 0; j-- {
		n := root.Children[j]
		switch n.Kind {
		case sexp.Comment:
			start = n.Start
		case sexp.Whitespace:
			text := string(f.Data[n.Start:n.End])
			if strings.Count(text, "\n") > 2 {
				// 空行隔开的注释不属于这个 define。
				return defineSnippet{file: f, target: target, start: start}, nil
			}
		default:
			return defineSnippet{file: f, target: target, start: start}, nil
		}
	}
	return defineSnippet{file: f, target: target, start: start}, nil
}
