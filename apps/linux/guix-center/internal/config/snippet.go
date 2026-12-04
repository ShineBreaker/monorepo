// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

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
	root := f.Src.Root
	if root == nil {
		return "", errs.ErrNotFound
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
		return "", errs.ErrNotFound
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
				goto done
			}
		default:
			goto done
		}
	}
done:
	return strings.TrimRight(string(f.Data[start:target.End]), "\n") + "\n", nil
}
