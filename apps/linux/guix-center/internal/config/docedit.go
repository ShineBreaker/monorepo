// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"bytes"
	"fmt"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// 文档注释契约：define 上方的 ;; 注释块至多两行，第一行是标题，
// 第二行是正文。写路径只接受单行文本；读路径 docAbove 原样返回行数，
// 界面把首行当标题、其余行当正文展示。

// docBlockRange 返回 form 上方 ;; 文档注释块的字节区间（不含块后的
// 空白），start < 0 表示没有文档块。扫描规则与 docAbove 一致：
// 单行空白不换行数上限；;; 注释续块，单 ; 注释与空行终止。
func docBlockRange(children []*sexp.Node, idx int) (start, end int) {
	start, end = -1, -1
	for i := idx - 1; i >= 0; i-- {
		child := children[i]
		switch child.Kind {
		case sexp.Whitespace:
			if strings.Count(child.Text, "\n") > 1 {
				return start, end
			}
		case sexp.Comment:
			if !strings.HasPrefix(child.Text, ";;") {
				return start, end
			}
			if end < 0 {
				end = child.End
			}
			start = child.Start
		default:
			return start, end
		}
	}
	return start, end
}

// docLinesOfBlock 生成文档块的行：标题必填，正文可空；两者都空表示删除
// 整块。每行前缀是缩进加 `;;` 加一个空格。
func docLinesOfBlock(indent, title, body string) []byte {
	var b strings.Builder
	b.WriteString(indent + ";; " + title + "\n")
	if body != "" {
		b.WriteString(indent + ";; " + body + "\n")
	}
	return []byte(b.String())
}

// validateDocLine 文档行是单行文本：换行与回车会破坏行结构。
func validateDocLine(which, s string) error {
	if strings.ContainsAny(s, "\r\n") {
		return fmt.Errorf("文档%s不能换行: %w", which, errs.ErrValidation)
	}
	return nil
}

// setCollectionDoc 把 collID 的 define 文档块改写为 title+body 两行
// （body 可空），两者都空时整块删除。返回的 Change 覆盖 define 所在文件。
func (m *Model) setCollectionDoc(collID, title, body string) ([]Change, error) {
	title = strings.TrimSpace(title)
	body = strings.TrimSpace(body)
	if err := validateDocLine("标题", title); err != nil {
		return nil, err
	}
	if err := validateDocLine("正文", body); err != nil {
		return nil, err
	}
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	// 文档属于集合自己的 define：不走 editCollection 的内联重定向，
	// 环境装配视图没有 define，失败关闭。
	if c.Define == "" {
		return nil, fmt.Errorf("%s 没有自己的 define，文档无处可写: %w", collID, errs.ErrUnsupportedShape)
	}
	data := m.Files[c.File].Data
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", c.File, err)
	}
	children := src.Root.Children
	idx := -1
	var form *sexp.Node
	for i, child := range children {
		if child.Head() == "define" || child.Head() == "define-public" {
			if forms := child.Forms(); len(forms) >= 2 && forms[1].Text == c.Define {
				idx, form = i, child
				break
			}
		}
	}
	if idx < 0 {
		return nil, fmt.Errorf("%s 里找不到 define %s: %w", c.File, c.Define, errs.ErrNotFound)
	}

	start, end := docBlockRange(children, idx)
	// 块与 define 之间的空白（通常是一个换行）保持不变：替换区间
	// 到 end 为止，新文本自带结尾换行。
	indent := lineIndentAt(data, form.Start)
	var updated []byte
	switch {
	case title == "" && body == "":
		// 删除整块：连同块前紧邻的缩进空白一起移除，define 的位置
		// 由块前的空行结构决定。
		if start < 0 {
			return nil, nil // 没有文档可删，幂等
		}
		// 块首向前吃掉同一行上的前导空白。
		del := start
		for del > 0 && data[del-1] != '\n' {
			del--
		}
		updated = bytes.Clone(data)
		updated = append(updated[:del], updated[end:]...)
	case start >= 0:
		repl := docLinesOfBlock(indent, title, body)
		// 已有块的缩进以实际为准，不以 define 为准重排。
		oldIndent := lineIndentAt(data, start)
		if oldIndent != indent {
			repl = docLinesOfBlock(oldIndent, title, body)
		}
		updated = sexp.Replace(data, start, end, repl[:len(repl)-1])
	default:
		// 没有块：在 define 前插入，缩进跟随 define。
		insert := docLinesOfBlock(indent, title, body)
		// 若 define 前行首有缩进空白，插到缩进之前并自带缩进。
		pos := form.Start
		lineStart := pos - len(lineIndentAt(data, pos))
		updated = sexp.Insert(data, lineStart, insert)
	}

	// round-trip：重新解析后读出的文档必须是写入的两行。
	if err := validateEdit(c.File, updated); err != nil {
		return nil, err
	}
	src2, err := sexp.Parse(updated)
	if err != nil {
		return nil, fmt.Errorf("写入后重新解析失败: %w", err)
	}
	var form2 *sexp.Node
	for _, child := range src2.Root.Children {
		if (child.Head() == "define" || child.Head() == "define-public") && len(child.Forms()) >= 2 && child.Forms()[1].Text == c.Define {
			form2 = child
			break
		}
	}
	if form2 == nil {
		return nil, fmt.Errorf("写入后找不到 define %s: %w", c.Define, errs.ErrValidation)
	}
	got := docAbove(src2, form2)
	want := title
	if body != "" {
		want = title + "\n" + body
	}
	if title == "" && body == "" {
		want = ""
	}
	if got != want {
		return nil, fmt.Errorf("写入后读到 %q，应为 %q: %w", got, want, errs.ErrValidation)
	}

	summary := "编辑说明 " + c.Define
	if title == "" && body == "" {
		summary = "删除说明 " + c.Define
	}
	change, err := m.change(c.File, updated, summary, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}
