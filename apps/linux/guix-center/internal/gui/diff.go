// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"
)

// diffView shows two texts side by side with Scheme highlighting; the
// state is kept on the shell and rebuilt when either text changes.
func (s *Shell) diffView(c *ui.Context, oldTitle, newTitle, oldText, newText string) {
	if s.diff == nil || s.diffOld != oldText || s.diffNew != newText {
		lang := schemeLanguage()
		ob, nb := editor.NewBuffer(oldText), editor.NewBuffer(newText)
		ob.SetLanguage(lang)
		nb.SetLanguage(lang)
		s.diff = &editor.DiffState{Old: ob, New: nb}
		s.diffOld, s.diffNew = oldText, newText
	}
	t := c.Theme()
	ui.Column(c).Grow(1).FillHeight().Gap(6).Children(func() {
		ui.Row(c).FillWidth().Justify(ui.SpaceBetween).Children(func() {
			ui.Text(c, oldTitle).FontSize(12).TextColor(t.TextMuted).Ellipsis("…")
			ui.Text(c, newTitle).FontSize(12).TextColor(t.TextMuted).Ellipsis("…")
		})
		editor.DiffView(c, s.diff).Grow(1).FillWidth()
	})
}
