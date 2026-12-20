// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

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

// insertDocBefore starts an attached block on its own line, including when
// the form originally shared a line with another expression.
func insertDocBefore(data []byte, pos int, block []byte) []byte {
	start := lineStartAt(data, pos)
	indent := lineIndentAt(data, pos)
	if start+len(indent) == pos {
		return sexp.Insert(data, start, block)
	}
	lines := append([]byte{'\n'}, block...)
	return sexp.Insert(data, pos, append(lines, indent...))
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
	loc, err := m.locateDefineSnippet(c)
	if err != nil {
		return nil, err
	}
	data, form := loc.file.Data, loc.target
	docs := loc.file.Src.Root.LeadingComments(form, nil)
	indent := lineIndentAt(data, form.Start)
	var updated []byte
	switch {
	case title == "" && body == "":
		// 删除整块：连同块前紧邻的缩进空白一起移除，define 的位置
		// 由块前的空行结构决定。
		if len(docs) == 0 {
			return nil, nil // 没有文档可删，幂等
		}
		// 块首向前吃掉同一行上的前导空白。
		del := lineStartAt(data, docs[0].Start)
		updated = bytes.Clone(data)
		updated = append(updated[:del], updated[docs[len(docs)-1].End:]...)
	case len(docs) > 0:
		start, end := docs[0].Start, docs[len(docs)-1].End
		oldIndent := lineIndentAt(data, start)
		repl := docLinesOfBlock(oldIndent, title, body)
		updated = sexp.Replace(data, start-len(oldIndent), end, repl[:len(repl)-1])
	default:
		// 没有块：在 define 前插入，缩进跟随 define。
		insert := docLinesOfBlock(indent, title, body)
		updated = insertDocBefore(data, form.Start, insert)
	}

	// round-trip：重新解析后读出的文档必须是写入的两行。
	if err := validateEdit(c.File, updated); err != nil {
		return nil, err
	}
	src2, err := sexp.Parse(updated)
	if err != nil {
		return nil, fmt.Errorf("写入后重新解析失败: %w", err)
	}
	form2 := src2.Root.Define(c.Define)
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
