// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/locales"
)

// 密码框：提权兜底时 app 层通过 PrivilegedAsk 挂起一个请求，外壳弹出
// 对话框，答案经 Answer 回去。对话框在 View 的末尾画，盖住整个窗口。

// PrivilegedAsk 是数据源可选的接口：查询与回答密码请求。
type PrivilegedAsk interface {
	PasswordRequest() (argv []string, reason string, pending bool)
	AnswerPassword(password string)
}

// passwordDialog draws the modal while a request is pending.
func (s *Shell) passwordDialog(c *ui.Context) {
	ask, ok := s.src.(PrivilegedAsk)
	if !ok {
		return
	}
	argv, reason, pending := ask.PasswordRequest()
	if !pending {
		s.passwordOpen = false
		return
	}
	s.passwordOpen = true
	t := c.Theme()
	ui.DialogBase(c, &s.passwordOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(ui.RGBA(0, 0, 0, 0.45))
		panel.Width(440).Padding(24).Radius(14).Background(t.Background).Border(1, t.Border)
		ui.Text(c, locales.PasswordTitle()).Bold().FontSize(16)
		if reason != "" {
			ui.Text(c, locales.PasswordReason()).FontSize(12).TextColor(t.TextMuted)
		}
		if len(argv) > 0 {
			ui.Text(c, strings.Join(argv, " ")).FontSize(12).TextColor(t.Warning).NoWrap().Ellipsis("…")
		}
		ui.TextInput(c, &s.passwordText).Password().AutoFocus().FillWidth()
		ui.Row(c).Gap(8).Justify(ui.End).Padding(12, 0, 0, 0).Children(func() {
			if ui.Button(c, locales.PasswordCancel()).Clicked() {
				s.passwordText = ""
				ask.AnswerPassword("")
				s.passwordOpen = false
			}
			confirm := ui.PrimaryButton(c, locales.PasswordConfirm())
			if confirm.Clicked() {
				pw := s.passwordText
				s.passwordText = ""
				ask.AnswerPassword(pw)
				s.passwordOpen = false
			}
		})
	})
	if !s.passwordOpen {
		// Escape 或点击外面：取消
		if pending {
			ask.AnswerPassword("")
		}
	}
}

// landingState 是一次添加的落点选择。
type landingState struct {
	open    bool
	kind    string
	result  CatalogResult
	options []LandingOption
	pick    int
}

// landingDialog 是"加到哪里"的选择对话框。
func (s *Shell) landingDialog(c *ui.Context) {
	if !s.landing.open {
		return
	}
	t := c.Theme()
	ui.DialogBase(c, &s.landing.open, func(backdrop, panel ui.Element) {
		backdrop.Background(ui.RGBA(0, 0, 0, 0.45))
		panel.Width(480).Padding(24).Radius(14).Background(t.Background).Border(1, t.Border)
		ui.Text(c, locales.LandingTitle()).Bold().FontSize(16)
		ui.Text(c, locales.LandingHint(s.landing.result.Name)).FontSize(12).TextColor(t.TextMuted)
		ui.Column(c).Gap(4).Padding(8, 0, 8, 0).Children(func() {
			for i, opt := range s.landing.options {
				pick := s.landing.pick == i
				row := ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Padding(8, 10, 8, 10).Radius(8)
				if pick {
					row.Background(t.Accent)
				}
				row.Children(func() {
					ui.Column(c).Grow(1).Gap(1).Children(func() {
						ui.Text(c, opt.Title)
						detail := locales.LayerName(opt.Layer)
						if opt.Channel != "" {
							detail += " · " + opt.Channel
							if opt.Category != "" {
								detail += "/" + opt.Category
							}
						}
						ui.Text(c, detail).FontSize(12).TextColor(t.TextMuted)
					})
					if pick {
						ui.Icon(c, iconCheck).FontSize(14).TextColor(t.AccentText)
					}
				})
				if row.Clicked() {
					s.landing.pick = i
				}
			}
		})
		ui.Row(c).Gap(8).Justify(ui.End).Padding(12, 0, 0, 0).Children(func() {
			if ui.Button(c, locales.PasswordCancel()).Clicked() {
				s.landing.open = false
			}
			if ui.PrimaryButton(c, locales.ActionAdd()).Disabled(s.landing.pick < 0).Clicked() {
				opt := s.landing.options[s.landing.pick]
				s.addToCollection(s.landing.kind, opt.CollectionID, s.landing.result)
				s.landing.open = false
			}
		})
	})
}

// rollbackDialog 在历史页确认回滚；回滚经 polkit，确认后才举手。
func (s *Shell) rollbackDialog(c *ui.Context) {
	if !s.rollbackOpen {
		return
	}
	switch ui.AlertDialog(c, &s.rollbackOpen,
		locales.RollbackTitle(fmtInt(s.rollbackTo)),
		locales.RollbackMessage(),
		locales.PasswordCancel(), locales.RollbackConfirm()) {
	case 1:
		s.confirmRollback()
	}
}
