// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/shinebreaker/guix-center/internal/deploy"
)

// diffView shows two texts side by side with Scheme highlighting; the
// state is kept on the shell and rebuilt when either text changes.
// 1.0 里视图只跑一次：两侧文本变了就换一个 DiffState，查看器随调用方
// 的重建换新；文本没变就沿用同一个状态，滚动位置不丢。
func (s *Shell) diffView(pair deploy.Comparison) {
	oldText, newText := pair.Old.Text, pair.New.Text
	if s.diff == nil || s.diffOld != oldText || s.diffNew != newText {
		s.diff = diffStateFor(oldText, newText)
		s.diffOld, s.diffNew = oldText, newText
	}

	ui.Column().Style(style.Grow(1), style.Height(style.Fill), style.Gap(6)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.SpaceBetween)).Children(func() {
			ui.Text(pair.Old.Path).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
			ui.Text(pair.New.Path).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
		})
		editor.DiffView(s.diff).Style(style.Width(style.Fill), style.Grow(1), style.Height(style.Fill))
	})
}
