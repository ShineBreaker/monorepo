// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/shinebreaker/guix-center/internal/deploy"
)

// diffStateFor 构造一对文本的对比状态：Scheme 高亮、行号（默认开）、
// 单行显示加横向滚动（不换行，与代码编辑器一致）。行号与换行不在
// 调用点改：git 更改与配置对比的唯一构造处在这里，需要调整时改这
// 里一处（见 textview.go 的统一约定）。
func diffStateFor(oldText, newText string) *editor.DiffState {
	lang := schemeLanguage()
	ob, nb := editor.NewBuffer(oldText), editor.NewBuffer(newText)
	ob.SetLanguage(lang)
	nb.SetLanguage(lang)
	return &editor.DiffState{Old: ob, New: nb, KeepScrollbars: true}
}

// diffView shows two texts side by side with Scheme highlighting; the
// state is kept on the shell and rebuilt when either text changes.
func (s *Shell) diffView(c *ui.Context, pair deploy.Comparison) {
	oldText, newText := pair.Old.Text, pair.New.Text
	if s.diff == nil || s.diffOld != oldText || s.diffNew != newText {
		s.diff = diffStateFor(oldText, newText)
		s.diffOld, s.diffNew = oldText, newText
	}
	t := c.Theme()
	ui.Column(c).Grow(1).FillHeight().Gap(6).Children(func() {
		ui.Row(c).FillWidth().Justify(ui.SpaceBetween).Children(func() {
			ui.Text(c, pair.Old.Path).FontSize(12).TextColor(t.TextMuted).SingleLine()
			ui.Text(c, pair.New.Path).FontSize(12).TextColor(t.TextMuted).SingleLine()
		})
		editor.DiffView(c, s.diff).Grow(1).FillWidth()
	})
}
