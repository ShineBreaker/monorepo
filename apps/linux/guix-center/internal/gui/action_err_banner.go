// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// actionErrBanner renders the config action error as a dismissable banner;
// nothing renders while the error is empty.
func (s *Shell) actionErrBanner() {
	ui.Show(func() bool { return s.config.actionErr.Get() != "" }, func() {
		ui.Dynamic(func() {
			msg := s.config.actionErr.Get()
			if msg == "" {
				return
			}
			ui.Box().Style(style.Width(style.Fill), style.Padding(gapTight, pagePadding, space0, pagePadding)).Children(func() {
				inlineBanner("danger", "操作未能完成", msg, "", nil, func() {
					s.config.actionErr.Set("")
				})
			})
		})
	})
}
