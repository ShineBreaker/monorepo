// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
	"github.com/shinebreaker/guix-center/locales"
)

// 密码框：提权兜底时 app 层通过 PrivilegedAsk 挂起一个请求，外壳弹出
// 对话框，答案经 Answer 回去。对话框在 View 的末尾画，盖住整个窗口。

// PrivilegedAsk 是数据源可选的接口：查询与回答密码请求。
type PrivilegedAsk interface {
	PasswordRequest() *app.PasswordRequest
	AnswerPassword(req *app.PasswordRequest, password string)
}

// passwordDialog draws the modal while a request is pending.
func (s *Shell) passwordDialog() {
	ask, ok := s.src.(PrivilegedAsk)
	if !ok {
		return
	}
	req := ask.PasswordRequest()
	if req != s.passwordRequest {
		s.passwordText = ""
		s.passwordRequest = req
	}
	if req == nil {
		s.passwordOpen = false
		return
	}
	s.passwordOpen = true

	p := paletteOf()
	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep s.passwordOpen in a *ui.Signal and pass it
	ui.DialogBase(&s.passwordOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf().Scrim)
		panel.Width(440).Padding(24).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(locales.PasswordTitle()).Style(style.FontWeight(style.Bold), style.FontSize(16))
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if req.Reason != "" {
			ui.Text(locales.PasswordReason()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		}
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if len(req.Argv) > 0 {
			ui.Text(strings.Join(req.Argv, " ")).Style(style.FontSize(12), style.TextColor(style.Palette.Warning))
		}
		// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep s.passwordText in a *ui.Signal and pass it
		ui.TextInput(&s.passwordText).Password(true).AutoFocus().Style(style.Width(style.Fill))
		ui.Row().Style(style.Gap(8), style.Justify(style.End), style.Padding(12, 0, 0, 0)).Children(func() {
			// TODO(mygo 1.0): this handler changes s.passwordText, s.passwordOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			textButton(locales.PasswordCancel()).OnClick(func() {
				s.passwordText = ""
				ask.AnswerPassword(req, "")
				s.passwordOpen = false
			})
			confirm := filledButton(locales.PasswordConfirm())
			confirm.OnClick(func() {
				pw := s.passwordText
				s.passwordText = ""
				ask.AnswerPassword(req, pw)
				s.passwordOpen = false
			})
		})
	})
	if !s.passwordOpen {
		// Escape 或点击外面：取消
		s.passwordText = ""
		ask.AnswerPassword(req, "")
	}
}

// landingState 是一次添加的落点选择。
type landingState struct {
	open    bool
	kind    config.Kind
	result  CatalogResult
	options []config.LandingOption
	pick    int
}

// landingDialog 是"加到哪里"的选择对话框。
func (s *Shell) landingDialog() {
	if !s.landing.open {
		return
	}

	p := paletteOf()
	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep s.landing.open in a *ui.Signal and pass it
	ui.DialogBase(&s.landing.open, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf().Scrim)
		panel.Width(480).Padding(24).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Text(locales.LandingTitle()).Style(style.FontWeight(style.Bold), style.FontSize(16))
		ui.Text(locales.LandingHint(s.landing.result.Name)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		// 落点清单可能很长（服务集合几十个）：限高加滚动，
		// 不然超出的行画出面板外还点不到。
		ui.ScrollView().Style(style.MaxHeight(420)).Children(func() {
			ui.Column().Style(style.Gap(4), style.Padding(8, 0, 8, 0)).Children(func() {
				// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				for i, opt := range s.landing.options {
					pick := s.landing.pick == i
					row := ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(8, 10, 8, 10), style.Radius(8))
					if pick {
						// TODO(mygo 1.0): .Background is an attribute now: put s.Background(…) in the element's Style, given a signal or a function of the state
						row.Background(style.Palette.Accent)
					}
					row.Children(func() {
						ui.Column().Style(style.Grow(1), style.Gap(1)).Children(func() {
							title := opt.Title
							if opt.CollectionID == "" {
								title = locales.LandingCreate(opt.Title)
							}
							ui.Text(title)
							detail := locales.LayerName(string(opt.Layer))
							if opt.Channel != "" {
								detail += " · " + opt.Channel
								if opt.Category != "" {
									detail += "/" + opt.Category
								}
							}
							ui.Text(detail).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						})
						if pick {
							ui.Icon(iconCheck()).Style(style.FontSize(14), style.TextColor(style.Palette.AccentText))
						}
					})
					// TODO(mygo 1.0): this handler changes s.landing.pick, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
					row.OnClick(func() {
						s.landing.pick = i
					})
				}
			})
		})
		ui.Row().Style(style.Gap(8), style.Justify(style.End), style.Padding(12, 0, 0, 0)).Children(func() {
			// TODO(mygo 1.0): this handler changes s.landing.open, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			textButton(locales.PasswordCancel()).OnClick(func() {
				s.landing.open = false
			})
			filledButton(locales.ActionAdd()).Disabled(s.landing.pick < 0).OnClick(func() {
				opt := s.landing.options[s.landing.pick]
				if a := s.act(); a != nil {
					s.runOrReport(a.AddCatalogItem(s.landing.kind, opt, s.landing.result))
				}
				s.landing.open = false
			})
		})
	})
}

// rollbackDialog 在历史页确认回滚；回滚经 polkit，确认后才举手。
func (s *Shell) rollbackDialog() {
	if !s.rollbackOpen {
		return
	}
	// TODO(mygo 1.0): ui.AlertDialog takes a signal in 1.0, not a pointer: keep s.rollbackOpen in a *ui.Signal and pass it
	// TODO(mygo 1.0): ui.AlertDialog returns nothing in 1.0: each button is a ui.AlertButton{Label, Destructive, OnClick} that runs what it does; Escape closes the alert, running none
	// TODO(mygo 1.0): this switch runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	switch ui.AlertDialog(&s.rollbackOpen,
		locales.RollbackTitle(fmtInt(s.rollbackTo)),
		locales.RollbackMessage()+"\n"+strings.Join(s.rollbackJob.Argv, " "),
		locales.PasswordCancel(), locales.RollbackConfirm()) {
	case 1:
		s.confirmRollback()
	}
}

// restoreDialog 确认恢复到编辑历史的一个点。恢复本身入链，
// 确认框的文案就把这层可逆性说死。
func (s *Shell) restoreDialog() {
	if !s.deploy.restoreOpen {
		return
	}
	// TODO(mygo 1.0): ui.AlertDialog takes a signal in 1.0, not a pointer: keep s.deploy.restoreOpen in a *ui.Signal and pass it
	// TODO(mygo 1.0): ui.AlertDialog returns nothing in 1.0: each button is a ui.AlertButton{Label, Destructive, OnClick} that runs what it does; Escape closes the alert, running none
	// TODO(mygo 1.0): this switch runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	switch ui.AlertDialog(&s.deploy.restoreOpen,
		locales.RestoreTitle(),
		locales.RestoreMessage(),
		locales.PasswordCancel(), locales.RestoreConfirm()) {
	case 1:
		s.confirmRestore()
	}
}

// formatAllDialog 确认整文件格式化：这是唯一的文件级格式化入口，
// 确认框说明重写范围与可恢复性。
func (s *Shell) formatAllDialog() {
	if !s.formatAllOpen {
		return
	}
	// TODO(mygo 1.0): ui.AlertDialog takes a signal in 1.0, not a pointer: keep s.formatAllOpen in a *ui.Signal and pass it
	// TODO(mygo 1.0): ui.AlertDialog returns nothing in 1.0: each button is a ui.AlertButton{Label, Destructive, OnClick} that runs what it does; Escape closes the alert, running none
	// TODO(mygo 1.0): this switch runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	switch ui.AlertDialog(&s.formatAllOpen,
		locales.FormatAllTitle(),
		locales.FormatAllMessage(),
		locales.PasswordCancel(), locales.FormatAllConfirm()) {
	case 1:
		s.formatAll()
	}
}

// packageDialog 是包「详细」的对话框：频道索引里的元数据全文。
func (s *Shell) packageDialog() {
	if !s.config.detailOpen {
		return
	}

	p := paletteOf()
	name := s.config.detailPackage
	info := s.src.PackageDetails(name)
	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep s.config.detailOpen in a *ui.Signal and pass it
	ui.DialogBase(&s.config.detailOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf().Scrim)
		panel.Width(560).Padding(24).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if src := s.src.PackageIcon(name); src != nil {
				ui.Image(src).Style(style.Width(48), style.Height(48), style.NoShrink(true))
			}
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
				ui.Text(name).Style(style.FontWeight(style.Bold), style.FontSize(17), style.SingleLine(true))
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if info != nil && info.Synopsis != "" {
					ui.Text(info.Synopsis).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				}
			})
		})
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if info == nil {
			ui.Text(locales.PackageNoInfo()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.Padding(12, 0, 0, 0))
			return
		}
		ui.Column().Style(style.Gap(6), style.Padding(14, 0, 0, 0)).Children(func() {
			row := func(label, value string) {
				if value == "" {
					return
				}
				ui.Row().Style(style.Width(style.Fill), style.Gap(12)).Children(func() {
					ui.Column().Style(style.Width(96), style.NoShrink(true)).Children(func() {
						ui.Text(label).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					})
					ui.Column().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
						ui.Text(value).Style(style.FontSize(12))
					})
				})
			}
			row(locales.ColVersion(), info.Version)
			row(locales.ColChannels(), info.Channel+"  "+info.Module)
			row(locales.MetaLicense(), info.License)
			row(locales.MetaHomePage(), info.HomePage)
			row(locales.MetaLocation(), info.Location)
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if info.Description != "" {
				ui.Text(info.Description).Style(style.FontSize(12), style.Padding(6, 0, 0, 0))
			}
			if len(info.Inputs) > 0 {
				row(locales.MetaInputs(), itoa(len(info.Inputs)))
			}
		})
	})
}

// registerDialog 把选中条目所在的未注册集合写进一本说明书：顶部选
// 模块，每行一个集合，标题行内编辑，服务集合可选领域。应用时走
// config 层的最小字节插入；失败留在对话框里显示。
func (s *Shell) registerDialog() {
	if !s.config.registerOpen {
		return
	}

	p := paletteOf()
	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep s.config.registerOpen in a *ui.Signal and pass it
	ui.DialogBase(&s.config.registerOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf().Scrim)
		panel.Width(680).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
			ui.Text(locales.BatchRegister()).Style(style.FontWeight(style.Bold), style.FontSize(15))
			ui.Row().Style(style.Grow(1))
			// TODO(mygo 1.0): this handler changes s.config.registerOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			textButton(locales.ActionCancel()).OnClick(func() {
				s.config.registerOpen = false
			})
			filledButton(locales.ActionSnippetApply()).OnClick(func() {
				s.registerSelected()
			})
		})
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Text(locales.BatchRegisterHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep s.config.registerModule in a *ui.Signal and pass it
			// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if ui.Select(&s.config.registerModule, s.registerTargets()).Changed() {
			}
		})
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if s.config.registerErr != "" {
			ui.Text(s.config.registerErr).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		}
		ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
			ui.Column().Style(style.Gap(8)).Children(func() {
				// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				for _, id := range s.config.registerColls {
					rowID := id
					// TODO(mygo 1.0): .Border(p.OutlineVariant) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Border(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
					ui.Column().Style(style.Width(style.Fill), style.Padding(10), style.Radius(12), style.BorderWidth(1), style.BorderColor(p.OutlineVariant), style.Gap(6)).Children(func() {
						ui.Text(rowID).Style(style.FontSize(11), style.Font("monospace"), style.TextColor(style.Palette.TextMuted))
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
							title := s.config.registerTitles[rowID]
							// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep title in a *ui.Signal and pass it
							input := ui.TextInput(&title).Style(style.Grow(1), style.MinWidth(0))
							// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
							if input.Changed() {
								s.config.registerTitles[rowID] = title
							}
							kind := ""
							for _, col := range s.src.Collections() {
								if col.ID == rowID {
									kind = col.Kind
									break
								}
							}
							if kind == "services" {
								domain := s.config.registerDomains[rowID]
								options := []string{"", "network", "desktop", "system"}
								labels := make([]string, len(options))
								copy(labels, options)
								labels[0] = locales.RegisterDomainNone()
								pick := domain
								if pick == "" {
									pick = labels[0]
								}
								// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep pick in a *ui.Signal and pass it
								// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
								if ui.Select(&pick, labels).Changed() {
									if pick == labels[0] {
										s.config.registerDomains[rowID] = ""
									} else {
										s.config.registerDomains[rowID] = pick
									}
								}
							}
						})
					})
				}
			})
		})
	})
}

// snippetEditor 是片段对话框的编辑器，懒构造：对话框打开时以
// snippetText 为初始内容建一份；文本的权威在编辑器的缓冲里，应用与
// 格式化时从缓冲读回（snippetDraft）。关闭对话框时丢弃。
func (s *Shell) snippetEditor() *editor.State {
	if s.config.snippetEd == nil {
		s.config.snippetEd = newCodeEditor(s.config.snippetText)
	}
	return s.config.snippetEd
}

// snippetDraft 读回编辑器里的当前文本。
func (s *Shell) snippetDraft() string {
	if ed := s.config.snippetEd; ed != nil && ed.Buffer != nil {
		return editorSource(ed)
	}
	return s.config.snippetText
}

// snippetDialog 是「代码片段」：可编辑集合 define 原文（含文档注释）。
// 编辑器是统一的 newCodeEditor（textview.go）：Scheme 高亮、行号、括号
// 自动缩进都是编辑器自带；工具栏的「格式化」用 read-print 派格式化器
// 规整整段文本。应用时整段替换原 define，校验在 config 层；失败留在
// 对话框里显示。
func (s *Shell) snippetDialog() {
	if !s.config.snippetOpen {
		s.config.snippetEd = nil
		return
	}

	p := paletteOf()
	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep s.config.snippetOpen in a *ui.Signal and pass it
	ui.DialogBase(&s.config.snippetOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(paletteOf().Scrim)
		panel.Width(760).Height(620).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
			ui.Text(s.config.snippetTitle).Style(style.FontWeight(style.Bold), style.FontSize(15))
			ui.Row().Style(style.Grow(1))
			textButton(locales.ActionFormat()).OnClick(func() {
				s.formatSnippetDraft()
			})
			// TODO(mygo 1.0): this handler changes s.config.snippetOpen, s.config.snippetEd, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			textButton(locales.ActionCancel()).OnClick(func() {
				s.config.snippetOpen = false
				s.config.snippetEd = nil
			})
			filledButton(locales.ActionSnippetApply()).OnClick(func() {
				s.applySnippet()
			})
		})
		hint := locales.SnippetHint()
		if s.config.snippetField != "" {
			hint = locales.SnippetFieldHint()
		}
		ui.Text(hint).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
		// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		if s.config.snippetErr != "" {
			ui.Text(locales.SnippetInvalid()+"："+s.config.snippetErr).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		}
		ui.Box().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(4, 0, 0, 0)).Children(func() {
			editor.View(s.snippetEditor()).Fill()
		})
	})
}

// formatSnippetDraft 用格式化器规整对话框里的文本，失败把错误留在
// 对话框而不是动文本。
func (s *Shell) formatSnippetDraft() {
	text := s.snippetDraft()
	formatted, err := sexp.FormatRange([]byte(text), 0, len(text), 0)
	if err != nil {
		s.config.snippetErr = err.Error()
		return
	}
	s.config.snippetEd.Buffer.Set(string(formatted))
}

// applySnippet stages the edited define and keeps the model's validation
// error in the dialog, so a broken shape never closes it silently.
func (s *Shell) applySnippet() {
	a := s.act()
	if a == nil {
		s.config.snippetErr = locales.SnippetNoSource()
		return
	}
	// 自动格式化开着就先规整草稿：格式化失败不动文本，
	// 校验错误照常留在对话框里。
	if s.src.Settings().AutoFormat {
		s.formatSnippetDraft()
	}
	text := s.snippetDraft()
	var err error
	switch {
	case s.config.snippetField != "":
		err = a.ReplaceFieldSnippet(s.config.snippetField, text)
	case s.config.snippetSvcColl != "":
		err = a.ReplaceServiceConfigPairValue(s.config.snippetSvcColl, s.config.snippetSvcIndex, s.config.snippetSvcPair, text)
	default:
		// define 名变了不是错误，是改名意图：先弹确认窗说明
		// 会同步重写所有引用，确认后再写入。
		if name, nerr := config.SnippetDefineName(text); nerr == nil {
			if cur, err := config.SnippetDefineName(s.config.snippetText); err == nil && name != cur {
				s.config.renameOld = cur
				s.config.renameNew = name
				s.config.renameOpen = true
				return
			}
		}
		err = a.ReplaceSnippetRenaming(s.config.snippetColl, text)
	}
	if err != nil {
		s.config.snippetErr = err.Error()
		return
	}
	s.config.snippetErr = ""
	s.config.snippetOpen = false
}

// collectionDefine 查集合当前的 define 名；查不到返回空串，
// 改名检测退化为普通替换。
// renameDialog 确认 define 改名：片段里的名字与原名不同时弹出，
// 说明所有引用会被同步重写。
func (s *Shell) renameDialog() {
	if !s.config.renameOpen {
		return
	}
	// TODO(mygo 1.0): ui.AlertDialog takes a signal in 1.0, not a pointer: keep s.config.renameOpen in a *ui.Signal and pass it
	// TODO(mygo 1.0): ui.AlertDialog returns nothing in 1.0: each button is a ui.AlertButton{Label, Destructive, OnClick} that runs what it does; Escape closes the alert, running none
	// TODO(mygo 1.0): this switch runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	switch ui.AlertDialog(&s.config.renameOpen,
		locales.RenameTitle(s.config.renameOld, s.config.renameNew),
		locales.RenameMessage(),
		locales.PasswordCancel(), locales.RenameConfirm()) {
	case 1:
		a := s.act()
		if a == nil {
			return
		}
		if err := a.ReplaceSnippetRenaming(s.config.snippetColl, s.snippetDraft()); err != nil {
			s.config.snippetErr = err.Error()
			return
		}
		s.config.snippetErr = ""
		s.config.snippetOpen = false
	}
}

// gitInitDialog 在非 git 仓库打开后提示一次：编辑历史依赖 git 快照链，
// 初始化是用户点头的动作，程序不擅自执行。「暂不」本会话内不再问。
func (s *Shell) gitInitDialog() {
	if s.gitInitDismissed {
		return
	}
	gb, ok := s.src.(GitBacked)
	if !ok || gb.RepoIsGit() {
		return
	}
	open := true
	// TODO(mygo 1.0): ui.AlertDialog takes a signal in 1.0, not a pointer: keep open in a *ui.Signal and pass it
	// TODO(mygo 1.0): ui.AlertDialog returns nothing in 1.0: each button is a ui.AlertButton{Label, Destructive, OnClick} that runs what it does; Escape closes the alert, running none
	// TODO(mygo 1.0): this switch runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	switch ui.AlertDialog(&open,
		locales.GitInitTitle(),
		locales.GitInitMessage(),
		locales.GitInitLater(), locales.GitInitConfirm()) {
	case 1:
		if a := s.act(); a != nil {
			if err := a.InitGit(); err != nil {
				s.eventErr = err
			}
		}
		s.gitInitDismissed = true
	case 0:
		s.gitInitDismissed = true
	}
}
