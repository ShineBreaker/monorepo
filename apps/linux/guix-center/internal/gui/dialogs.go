// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"errors"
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
// 请求的出现与消失由 Effect 驱动 open 信号：请求来了开框，请求没了
// （已回答或撤消）关框。Escape 与点外面把 open 置假，由 Watch 补一个
// 取消回答——确认按钮在回答前先标记 passwordAnswered，Watch 就不重复答。
func (s *Shell) passwordDialog() {
	ask, ok := s.src.(PrivilegedAsk)
	if !ok {
		return
	}
	ui.Watch(func() int { return s.srcRev.Get() }, func(_, _ int) {
		// Watch 的 apply 不在跟踪域，写信号合法。
		req := ask.PasswordRequest()
		if req != s.passwordRequest {
			s.passwordText.Set("")
			s.passwordRequest = req
			s.passwordAnswered = false
		}
		open := req != nil && !s.passwordAnswered
		if s.passwordOpen.Peek() != open {
			s.passwordOpen.Set(open)
		}
	})
	// 关闭善后：open 从真变假且本次未回答，补发取消。
	ui.Watch(func() bool { return s.passwordOpen.Get() }, func(open, was bool) {
		if was && !open && s.passwordRequest != nil && !s.passwordAnswered {
			req := s.passwordRequest
			s.passwordText.Set("")
			ask.AnswerPassword(req, "")
		}
	})
	ui.DialogBase(s.passwordOpen, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(style.Width(440), style.Padding(pagePadding), style.Gap(cardGap), style.Radius(dialogRadius), style.Background(palSurfaceContainerHigh), style.BorderWidth(1), style.BorderColor(palOutlineVariant))
		ui.Text(locales.PasswordTitle()).Style(style.FontWeight(style.Bold), style.FontSize(16))
		ui.Dynamic(func() {
			_ = s.passwordOpen.Get()
			req := s.passwordRequest
			if req == nil {
				return
			}
			if req.Reason != "" {
				ui.Text(locales.PasswordReason()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			}
			if len(req.Argv) > 0 {
				ui.Text(strings.Join(req.Argv, " ")).Style(style.FontSize(12), style.TextColor(style.Palette.Warning))
			}
		})
		// 提交闭包同时挂在输入框的 Enter 与确认按钮上：输完密码不必抬手
		// 去找鼠标。
		submitPassword := func() {
			req := s.passwordRequest
			if req == nil {
				s.passwordOpen.Set(false)
				return
			}
			pw := s.passwordText.Peek()
			s.passwordAnswered = true
			s.passwordText.Set("")
			ask.AnswerPassword(req, pw)
			s.passwordOpen.Set(false)
		}
		cancelPassword := func() {
			if req := s.passwordRequest; req != nil && !s.passwordAnswered {
				s.passwordAnswered = true
				s.passwordText.Set("")
				ask.AnswerPassword(req, "")
			}
			s.passwordOpen.Set(false)
		}
		ui.TextInput(s.passwordText).Password(true).OnSubmit(submitPassword).AutoFocus().Style(style.Width(style.Fill))
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(12, 0, 0, 0)).Children(func() {
			// 键位提示在按钮行左侧：这个框的两个动作都有键盘走法。
			ui.Row().Style(style.Grow(1), style.Align(style.Center), style.Gap(6)).Children(func() {
				kbdBadge("Enter")
				ui.Text("确认").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
				kbdBadge("Esc")
				ui.Text("取消").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			})
			textButton(locales.PasswordCancel()).OnClick(cancelPassword)
			filledButton(locales.PasswordConfirm()).OnClick(submitPassword)
		})
	})
}

// landingState 是一次添加的落点选择。open 与 pick 是信号：对话框
// 显示与否直接由 open 决定，行选中高亮随 pick 重算。
type landingState struct {
	open         *ui.Signal[bool]
	kind         config.Kind
	result       CatalogResult
	options      []config.LandingOption
	pick         *ui.Signal[int]
	suggested    int
	hasSuggested bool
}

// landingSignals 懒初始化落点对话框的信号：landingState 在仓库切换时
// 整体重置为零值，信号在首次使用时补建。
func (s *Shell) landingSignals() (*ui.Signal[bool], *ui.Signal[int]) {
	if s.landing.open == nil {
		s.landing.open = ui.NewSignal(false)
		s.landing.pick = ui.NewSignal(-1)
	}
	return s.landing.open, s.landing.pick
}

// landingDialog 是"加到哪里"的选择对话框。
func (s *Shell) landingDialog() {
	open, pick := s.landingSignals()
	ui.DialogBase(open, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(style.Width(480), style.Padding(pagePadding), style.Gap(cardGap), style.Radius(dialogRadius), style.Background(palSurfaceContainerHigh), style.BorderWidth(1), style.BorderColor(palOutlineVariant))
		// Enter 就是底部的「添加」：键盘选好落点后不必再去点按钮。
		ui.Shortcut(0, ui.KeyEnter, s.confirmLanding)
		ui.Text(locales.LandingTitle()).Style(style.FontWeight(style.Bold), style.FontSize(16))
		ui.Text(func() string { return locales.LandingHint(s.landing.result.Name) }).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
		defaultPick := pick.Peek()
		if s.landing.hasSuggested {
			defaultPick = s.landing.suggested
		}
		// 落点清单可能很长（服务集合几十个）：限高加滚动，
		// 不然超出的行画出面板外还点不到。
		ui.ScrollView().Style(style.MaxHeight(420)).Children(func() {
			ui.Column().Style(style.Gap(4), style.Padding(4, 0, 4, 0)).Children(func() {
				for i, opt := range s.landing.options {
					i, opt := i, opt
					selected := func() bool { return pick.Get() == i }
					ui.Row().Style(
						style.Width(style.Fill),
						style.Align(style.Center),
						style.Gap(8),
						style.Padding(8, 12),
						style.Radius(controlRadius),
						style.Background(func() style.Color {
							if selected() {
								return palPrimaryContainer()
							}
							return style.Transparent
						}),
						style.Hover(style.Background(style.Palette.SurfaceHover)),
					).Children(func() {
						ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
							title := opt.Title
							if opt.CollectionID == "" {
								title = locales.LandingCreate(opt.Title)
							}
							ui.Text(title).Style(
								style.FontSize(13),
								style.FontWeight(func() style.Weight {
									if selected() {
										return style.Semibold
									}
									return style.Regular
								}),
								style.TextColor(func() style.Color {
									if selected() {
										return palOnPrimaryContainer()
									}
									return palOnSurface()
								}),
							)
							detail := locales.LayerName(string(opt.Layer))
							if opt.Channel != "" {
								detail += " · " + opt.Channel
								if opt.Category != "" {
									detail += "/" + opt.Category
								}
							}
							ui.Text(detail).Style(style.FontSize(12), style.TextColor(func() style.Color {
								if selected() {
									return palOnPrimaryContainer()
								}
								return palOnSurfaceVariant()
							}))
						})
						ui.Show(selected, func() {
							ui.Icon(iconCheck()).Style(style.Width(14), style.Height(14), style.TextColor(palOnPrimaryContainer))
						})
						ui.Show(func() bool { return i == defaultPick }, func() {
							chip("推荐", "ok")
						})
					}).OnClick(func() {
						pick.Set(i)
					})
				}
			})
		})
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(4, 0, 0, 0)).Children(func() {
			ui.Row().Style(style.Grow(1), style.Align(style.Center), style.Gap(6)).Children(func() {
				kbdBadge("Enter")
				ui.Text("添加").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			})
			textButton(locales.PasswordCancel()).OnClick(func() {
				open.Set(false)
			})
			filledButton(locales.ActionAdd()).Disabled(func() bool { return pick.Get() < 0 }).OnClick(s.confirmLanding)
		})
	})
}

// confirmLanding 确认落点：把目录条目加进选中的集合，写入经 recordUndoable
// 挂撤销入口，然后关框。落点越界（清单变短或还没选）时什么都不做，
// 框留开着让用户重选。
func (s *Shell) confirmLanding() {
	open, pick := s.landingSignals()
	i := pick.Peek()
	if i < 0 || i >= len(s.landing.options) {
		return
	}
	opt := s.landing.options[i]
	r := s.landing.result
	kind := string(s.landing.kind)
	if a := s.act(); a != nil {
		s.optimistic.markAdded(kind, r.Name)
		err := s.recordUndoable("已添加 "+r.Name, func() error {
			return a.AddCatalogItem(s.landing.kind, opt, r)
		})
		if err != nil {
			s.optimistic.unmarkAdded(kind, r.Name)
		}
		s.runOrReport(err)
	}
	open.Set(false)
}

// rollbackDialog 在历史页确认回滚；回滚经 polkit，确认后才举手。
// 标题与正文用读 open 的闭包：rollbackTo 与 rollbackJob 是普通字段，
// 在 open 置真前写好，闭包靠 open 的信号变化重取，不会冻在挂载一刻。
func (s *Shell) rollbackDialog() {
	ui.AlertDialog(s.rollbackOpen,
		func() string {
			_ = s.rollbackOpen.Get()
			return locales.RollbackTitle(fmtInt(s.rollbackTo))
		},
		func() string {
			_ = s.rollbackOpen.Get()
			return locales.RollbackMessage() + "\n" + strings.Join(s.rollbackJob.Argv, " ")
		},
		ui.AlertButton{Label: locales.PasswordCancel()},
		ui.AlertButton{Label: locales.RollbackConfirm(), OnClick: func() { s.confirmRollback() }})
}

// restoreDialog 确认恢复到编辑历史的一个点。恢复本身入链，
// 确认框的文案就把这层可逆性说死。
func (s *Shell) restoreDialog() {
	ui.AlertDialog(s.deploy.restoreOpen,
		locales.RestoreTitle(),
		locales.RestoreMessage(),
		ui.AlertButton{Label: locales.PasswordCancel()},
		ui.AlertButton{Label: locales.RestoreConfirm(), OnClick: func() { s.confirmRestore() }})
}

// formatAllDialog 确认整文件格式化：这是唯一的文件级格式化入口，
// 确认框说明重写范围与可恢复性。
func (s *Shell) formatAllDialog() {
	ui.AlertDialog(s.formatAllOpen,
		locales.FormatAllTitle(),
		locales.FormatAllMessage(),
		ui.AlertButton{Label: locales.PasswordCancel()},
		ui.AlertButton{Label: locales.FormatAllConfirm(), OnClick: func() { s.formatAll() }})
}

// removeItemDialog 确认删除配置条目：集合行的删除、目录结果行的删除
// 与批量删除共用这一个框，文案列出人话条目名，确认后逆序执行。
func (s *Shell) removeItemDialog() {
	ui.AlertDialog(s.config.removeOpen,
		locales.RemoveConfirmTitle(),
		func() string {
			_ = s.config.removeOpen.Get()
			var labels []string
			for _, it := range s.config.removeItems {
				labels = append(labels, it.label)
			}
			return locales.RemoveConfirmMessage(fmtInt(len(labels)), strings.Join(labels, "、"))
		},
		ui.AlertButton{Label: locales.PasswordCancel()},
		ui.AlertButton{Label: locales.ActionRemove(), OnClick: func() { s.confirmRemove() }})
}

// subscribeDialog 询问要不要为在线命中的包订阅它所属的频道：同意后
// 先写频道声明再走正常的落点流程。
func (s *Shell) subscribeDialog() {
	ui.AlertDialog(s.config.subscribeOpen,
		func() string {
			_ = s.config.subscribeOpen.Get()
			return locales.SubscribeConfirmTitle(s.config.subscribeResult.Channel)
		},
		func() string {
			_ = s.config.subscribeOpen.Get()
			r := s.config.subscribeResult
			return locales.SubscribeConfirmMessage(r.Channel, r.Name)
		},
		ui.AlertButton{Label: locales.PasswordCancel()},
		ui.AlertButton{Label: locales.ActionAdd(), OnClick: func() { s.confirmSubscribe() }})
}

// packageDialog 是包「详细」的对话框：频道索引里的元数据全文、按需展开的
// 构建依赖，以及一排按意图分流的动作。内容在 Dynamic 里随 open 重取：
// detailPackage 在 open 置真前写好。
func (s *Shell) packageDialog() {
	open := s.config.detailOpen
	ui.DialogBase(open, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(style.Width(560), style.Padding(pagePadding), style.Gap(cardGap), style.Radius(dialogRadius), style.Background(palSurfaceContainerHigh), style.BorderWidth(1), style.BorderColor(palOutlineVariant))
		ui.Dynamic(func() {
			_ = open.Get()
			name := s.config.detailPackage
			info := s.src.PackageDetails(name)
			// 依赖展开是打开一次就归零的草稿：面板每次打开重建，信号随它新建。
			inputsOpen := ui.NewSignal(false)
			ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
				ui.Dynamic(func() {
					if src := s.src.PackageIcon(name); src != nil {
						ui.Image(func() ui.ImageSource { return src }).Style(style.Width(48), style.Height(48), style.NoShrink(true))
					}
				})
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
					ui.Text(name).Style(style.FontWeight(style.Bold), style.FontSize(17), style.SingleLine(true))
					if info != nil && info.Synopsis != "" {
						ui.Text(info.Synopsis).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					}
				})
			})
			if info == nil {
				ui.Text(locales.PackageNoInfo()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.Padding(12, 0, 0, 0))
			} else {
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
					if info.Description != "" {
						ui.Text(info.Description).Style(style.FontSize(12), style.Padding(6, 0, 0, 0))
					}
					if len(info.Inputs) > 0 {
						packageInputsDisclosure(info.Inputs, inputsOpen)
					}
				})
			}
			// 动作栏按「这个包现在能不能装」分流：已在配置里给移除，不在给
			// 添加，手册与关闭常驻。
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(12, 0, 0, 0)).Children(func() {
				iconTextButton(iconBook, "查看手册", func() {
					open.Set(false)
					s.openDocSymbol(name, true)
				})
				ui.Row().Style(style.Grow(1))
				if s.src.InConfig("packages")[name] {
					chip("已在配置中", "ok")
					dangerTextButton(locales.ActionRemove()).OnClick(func() {
						open.Set(false)
						s.removeConfigured("packages", CatalogResult{Name: name})
					})
				} else if info != nil {
					filledButton(locales.ActionAdd()).OnClick(func() {
						open.Set(false)
						s.addCatalogEntry("packages", CatalogResult{
							Name:     name,
							Version:  info.Version,
							Synopsis: info.Synopsis,
							Channel:  info.Channel,
							Module:   info.Module,
						})
					})
				}
				textButton("关闭").OnClick(func() { open.Set(false) })
			})
		})
	})
}

// packageInputsDisclosure 是构建依赖的渐进式披露：默认一行带数量的展开
// 按钮，展开后最多列 40 个包名，超出只报总数。
func packageInputsDisclosure(inputs []string, open *ui.Signal[bool]) {
	label := func() string {
		if open.Get() {
			return "构建依赖 (" + itoa(len(inputs)) + ") ▴"
		}
		return "构建依赖 (" + itoa(len(inputs)) + ") ▾"
	}
	textButton(label).OnClick(func() {
		open.Set(!open.Peek())
	})
	ui.Show(func() bool { return open.Get() }, func() {
		const limit = 40
		shown := inputs
		if len(shown) > limit {
			shown = shown[:limit]
		}
		ui.Text(strings.Join(shown, "  ")).Style(style.FontSize(11), style.Font("monospace"), style.TextColor(style.Palette.TextMuted), style.Wrap(true))
		if rest := len(inputs) - len(shown); rest > 0 {
			ui.Text("等共 "+itoa(len(inputs))+" 项").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
		}
	})
}

// registerDialog 把选中条目所在的未注册集合写进一本说明书：顶部选
// 模块，每行一个集合，标题行内编辑，服务集合可选领域。应用时走
// config 层的最小字节插入；失败留在对话框里显示。
func (s *Shell) registerDialog() {
	ui.DialogBase(s.config.registerOpen, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(style.Width(680), style.Padding(pagePadding), style.Gap(cardGap), style.Radius(dialogRadius), style.Background(palSurfaceContainerHigh), style.BorderWidth(1), style.BorderColor(palOutlineVariant))
		ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
			ui.Text(locales.BatchRegister()).Style(style.FontWeight(style.Bold), style.FontSize(16))
			ui.Row().Style(style.Grow(1))
			textButton(locales.ActionCancel()).OnClick(func() {
				s.config.registerOpen.Set(false)
			})
			filledButton(locales.ActionSnippetApply()).OnClick(func() {
				s.registerSelected()
			})
		})
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			ui.Text(locales.BatchRegisterHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
			ui.Select(s.config.registerModule, s.registerTargets())
		})
		ui.Show(func() bool { return s.config.registerErr.Get() != "" }, func() {
			ui.Text(func() string { return s.config.registerErr.Get() }).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		})
		ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
			ui.Column().Style(style.Gap(8)).Children(func() {
				for _, id := range s.config.registerColls {
					rowID := id
					title := s.config.registerTitles[rowID]
					ui.Column().Style(style.Width(style.Fill), style.Padding(10), style.Radius(12), style.BorderWidth(1), style.BorderColor(palOutlineVariant), style.Gap(6)).Children(func() {
						ui.Text(rowID).Style(style.FontSize(11), style.Font("monospace"), style.TextColor(style.Palette.TextMuted))
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
							ui.TextInput(title).Style(style.Grow(1), style.MinWidth(0))
							kind := ""
							for _, col := range s.src.Collections() {
								if col.ID == rowID {
									kind = col.Kind
									break
								}
							}
							if kind == "services" {
								s.registerDomainSelect(rowID)
							}
						})
					})
				}
			})
		})
	})
}

// registerDomainSelect 是注册行上的领域选择：选「无」写空串，其余写
// 领域名。选中态是行草稿信号，选项中只有第一项是本地化文案。
func (s *Shell) registerDomainSelect(rowID string) {
	domain := s.config.registerDomains[rowID]
	options := []string{"", "network", "desktop", "system"}
	labels := make([]string, len(options))
	copy(labels, options)
	labels[0] = locales.RegisterDomainNone()
	seed := labels[0]
	if d := domain.Peek(); d != "" {
		seed = d
	}
	pick := s.config.draftValue("regdom#"+rowID, seed)
	ui.Select(pick, labels).OnChange(func() {
		if v := pick.Peek(); v == labels[0] {
			domain.Set("")
		} else {
			domain.Set(v)
		}
	})
}

// snippetEditor 是片段对话框的编辑器，懒构造：对话框打开时以
// snippetText 为初始内容建一份；文本的权威在编辑器的缓冲里，应用与
// 格式化时从缓冲读回（snippetDraft）。关闭对话框时丢弃。
func (s *Shell) snippetEditor() *editor.State {
	if s.config.snippetEd == nil {
		st := newCodeEditor(s.config.snippetText)
		// 编辑器键位表不认 Ctrl+S 与 Ctrl+Shift+F：在 OnInput 里先吃掉，
		// 返回 true 后事件不再下落，焦点在编辑器里时快捷键同样生效。
		st.OnInput = func(ev editor.InputEvent) bool {
			if ev.Kind != editor.InputKeyDown {
				return false
			}
			switch {
			case ev.Mods == ui.Ctrl && ev.Key == ui.KeyS:
				s.applySnippet()
				return true
			case ev.Mods == ui.Ctrl|ui.Shift && ev.Key == ui.KeyF:
				s.formatSnippetDraft()
				return true
			}
			return false
		}
		s.config.snippetEd = st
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
	// 对话框关闭即弃编辑器：真→假时清掉，下一次打开重建。
	ui.Watch(func() bool { return s.config.snippetOpen.Get() }, func(open, was bool) {
		if was && !open {
			s.config.snippetEd = nil
		}
	})
	ui.DialogBase(s.config.snippetOpen, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(style.Width(760), style.Height(620), style.Padding(pagePadding), style.Gap(cardGap), style.Radius(dialogRadius), style.Background(palSurfaceContainerHigh), style.BorderWidth(1), style.BorderColor(palOutlineVariant))
		// 焦点在编辑器里时由 OnInput 先吃键，在标题或按钮上时落到这两条。
		ui.Shortcut(ui.Ctrl, ui.KeyS, s.applySnippet)
		ui.Shortcut(ui.Ctrl|ui.Shift, ui.KeyF, s.formatSnippetDraft)
		ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
			ui.Text(s.config.snippetTitle).Style(style.FontWeight(style.Bold), style.FontSize(16))
			ui.Row().Style(style.Grow(1))
			if loc, ok := s.currentSnippetLocation(); ok {
				iconTextButton(iconFiles, "定位文件", func() {
					s.config.snippetOpen.Set(false)
					s.openFileAtLine(loc.File, loc.Line)
				})
			}
			textButton(locales.ActionFormat()).OnClick(func() {
				s.formatSnippetDraft()
			})
			textButton(locales.ActionCancel()).OnClick(func() {
				s.config.snippetOpen.Set(false)
			})
			filledButton(locales.ActionSnippetApply()).OnClick(func() {
				s.applySnippet()
			})
		})
		hint := locales.SnippetHint()
		if s.config.snippetField != "" {
			hint = locales.SnippetFieldHint()
		} else if s.config.snippetEntryColl != "" {
			hint = "仅替换当前服务条目自身字节区间，不触碰集合内其余条目。"
		}
		ui.Text(hint).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
		ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
			kbdBadge("Ctrl+S")
			ui.Text("应用").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			ui.Text("·").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			kbdBadge("Ctrl+Shift+F")
			ui.Text("格式化").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			ui.Text("·").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			kbdBadge("Esc")
			ui.Text("取消").Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted))
			ui.Row().Style(style.Grow(1))
			if s.adv() != nil && s.currentSnippetFile() != "" {
				textButton("检查缺失导入").OnClick(func() {
					s.checkSnippetMissingImports()
				})
			}
		})
		ui.Dynamic(func() {
			_ = s.config.rev.Get()
			mods := s.config.snippetMissingMods
			if len(mods) == 0 {
				return
			}
			file := s.currentSnippetFile()
			inlineBanner("warn", "检测到可能缺失的模块导入", "("+strings.Join(mods, ") (")+")", "一键补齐 use-modules", func() {
				if adv := s.adv(); adv != nil && file != "" {
					if err := s.recordUndoable("补齐模块导入 "+file, func() error {
						return adv.EnsureFileModules(file, mods)
					}); err != nil {
						s.config.snippetErr.Set(err.Error())
						return
					}
					s.config.snippetMissingMods = nil
					s.config.touch()
					s.toastInfo("已补齐 use-modules", file)
				}
			}, nil)
		})
		ui.Show(func() bool { return s.config.snippetErr.Get() != "" }, func() {
			ui.Text(func() string { return locales.SnippetInvalid() + "：" + s.config.snippetErr.Get() }).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
		})
		ui.Box().Style(
			style.Width(style.Fill),
			style.Height(style.Fill),
			style.Radius(controlRadius),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
			style.Background(palSurfaceContainerLowest),
			style.Overflow(style.Clip),
		).Children(func() {
			editor.View(s.snippetEditor()).Style(style.Width(style.Fill), style.Height(style.Fill))
		})
	})
}

// formatSnippetDraft 用格式化器规整对话框里的文本，失败把错误留在
// 对话框而不是动文本。
func (s *Shell) currentSnippetLocation() (config.DefineLocation, bool) {
	cl, ok := s.src.(CodeLocator)
	if !ok {
		return config.DefineLocation{}, false
	}
	switch {
	case s.config.snippetField != "":
		return cl.LocateField(s.config.snippetField)
	case s.config.snippetEntryColl != "":
		return cl.LocateCollection(s.config.snippetEntryColl)
	case s.config.snippetSvcColl != "":
		return cl.LocateCollection(s.config.snippetSvcColl)
	case s.config.snippetColl != "":
		return cl.LocateCollection(s.config.snippetColl)
	default:
		return config.DefineLocation{}, false
	}
}

func (s *Shell) currentSnippetFile() string {
	if s.config.snippetEntryFile != "" {
		return s.config.snippetEntryFile
	}
	if loc, ok := s.currentSnippetLocation(); ok && loc.File != "" {
		return loc.File
	}
	return ""
}

func (s *Shell) checkSnippetMissingImports() {
	adv := s.adv()
	file := s.currentSnippetFile()
	if adv == nil || file == "" {
		return
	}
	s.config.snippetMissingMods = adv.SuggestMissingImports(file, s.snippetDraft())
	s.config.touch()
	if len(s.config.snippetMissingMods) == 0 {
		s.toastInfo("导入检查通过", "未发现缺失的已知模块导入")
	}
}

func (s *Shell) formatSnippetDraft() {
	text := s.snippetDraft()
	formatted, err := sexp.FormatRange([]byte(text), 0, len(text), 0)
	if err != nil {
		s.config.snippetErr.Set(err.Error())
		return
	}
	s.config.snippetEd.Buffer.Set(string(formatted))
}

// applySnippet stages the edited define and keeps the model's validation
// error in the dialog, so a broken shape never closes it silently.
func (s *Shell) applySnippet() {
	a := s.act()
	if a == nil {
		s.config.snippetErr.Set(locales.SnippetNoSource())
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
	case s.config.snippetEntryColl != "":
		adv := s.adv()
		if adv == nil {
			err = errors.New(locales.SnippetNoSource())
		} else {
			err = s.recordUndoable("编辑服务条目 "+s.config.snippetTitle, func() error {
				return adv.ReplaceServiceEntrySnippet(s.config.snippetEntryColl, s.config.snippetEntryIndex, text)
			})
		}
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
				s.config.renameNew.Set(name)
				s.config.renameOpen.Set(true)
				return
			}
		}
		err = a.ReplaceSnippetRenaming(s.config.snippetColl, text)
	}
	if err != nil {
		s.config.snippetErr.Set(err.Error())
		return
	}
	s.config.snippetErr.Set("")
	s.config.snippetOpen.Set(false)
	s.toastInfo("已保存代码片段修改", s.config.snippetTitle)
}

// collectionDefine 查集合当前的 define 名；查不到返回空串，
// 改名检测退化为普通替换。
// renameDialog 确认 define 改名：片段里的名字与原名不同时弹出，
// 说明所有引用会被同步重写。
func (s *Shell) renameDialog() {
	ui.AlertDialog(s.config.renameOpen,
		func() string {
			_ = s.config.renameOpen.Get()
			return locales.RenameTitle(s.config.renameOld, s.config.renameNew.Peek())
		},
		locales.RenameMessage(),
		ui.AlertButton{Label: locales.PasswordCancel()},
		ui.AlertButton{Label: locales.RenameConfirm(), OnClick: func() {
			a := s.act()
			if a == nil {
				return
			}
			if err := a.ReplaceSnippetRenaming(s.config.snippetColl, s.snippetDraft()); err != nil {
				s.config.snippetErr.Set(err.Error())
				return
			}
			s.config.snippetErr.Set("")
			s.config.snippetOpen.Set(false)
		}},
	)
}

// gitInitDialog 在非 git 仓库打开后提示一次：编辑历史依赖 git 快照链，
// 初始化是用户点头的动作，程序不擅自执行。「暂不」本会话内不再问。
// 出现条件由 Effect 驱动：数据源版本变化时重判，用户答过（无论哪种）
// 或仓库已是 git 就不再开。
func (s *Shell) gitInitDialog() {
	ui.Watch(func() int { return s.srcRev.Get() }, func(_, _ int) {
		// Watch 的 apply 不在跟踪域，写信号合法。
		gb, ok := s.src.(GitBacked)
		want := ok && !gb.RepoIsGit() && !s.gitInitDismissed.Peek()
		if s.gitInitOpen.Peek() != want {
			s.gitInitOpen.Set(want)
		}
	})
	ui.AlertDialog(s.gitInitOpen,
		locales.GitInitTitle(),
		locales.GitInitMessage(),
		ui.AlertButton{Label: locales.GitInitLater(), OnClick: func() {
			s.gitInitDismissed.Set(true)
		}},
		ui.AlertButton{Label: locales.GitInitConfirm(), OnClick: func() {
			if a := s.act(); a != nil {
				if err := a.InitGit(); err != nil {
					s.eventErr.Set(err.Error())
				}
			}
			s.gitInitDismissed.Set(true)
		}})
}
