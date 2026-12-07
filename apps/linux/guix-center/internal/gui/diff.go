// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
	"github.com/shinebreaker/guix-center/internal/deploy"
)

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
