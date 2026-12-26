// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"errors"
	"strings"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/guixstate"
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
		styleDialog(backdrop, panel, 440)
		ui.Text(locales.PasswordTitle()).Style(textStyleDialogTitle())
		ui.Dynamic(func() {
			_ = s.passwordOpen.Get()
			req := s.passwordRequest
			if req == nil {
				return
			}
			if req.Reason != "" {
				ui.Text(locales.PasswordReason()).Style(textStyleLabelMuted())
			}
			if len(req.Argv) > 0 {
				ui.Column().Style(
					style.Width(style.Fill),
					style.Padding(padRowY, padInset),
					style.Radius(wellRadius),
					style.Background(fillWell),
					style.Gap(gapAtom),
				).Children(func() {
					ui.Text("将执行的系统特权命令").Style(textStyleCaptionStrong())
					ui.Text(strings.Join(req.Argv, " ")).Style(textStyleCaption(), style.Font("monospace"), style.Wrap(true))
				})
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
		valueInput(s.passwordText).Password(true).OnSubmit(submitPassword).AutoFocus().Style(style.Width(style.Fill))
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(rowGap), style.Padding(padInset, space0, space0, space0)).Children(func() {
			// 键位提示在按钮行左侧：这个框的两个动作都有键盘走法。
			ui.Row().Style(style.Grow(1), style.Align(style.Center), style.Gap(rowGap)).Children(func() {
				kbdBadge("Enter")
				ui.Text("确认").Style(textStyleCaption())
				kbdBadge("Esc")
				ui.Text("取消").Style(textStyleCaption())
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
		styleDialog(backdrop, panel, 480)
		// Enter 就是底部的「添加」：键盘选好落点后不必再去点按钮。
		ui.Shortcut(0, ui.KeyEnter, s.confirmLanding)
		ui.Text(locales.LandingTitle()).Style(textStyleDialogTitle())
		ui.Text(func() string { return locales.LandingHint(s.landing.result.Name) }).Style(textStyleLabelMuted())
		defaultPick := pick.Peek()
		if s.landing.hasSuggested {
			defaultPick = s.landing.suggested
		}
		// 落点清单可能很长（服务集合几十个）：限高加滚动，
		// 不然超出的行画出面板外还点不到。
		ui.ScrollView().Style(style.MaxHeight(420)).Children(func() {
			ui.Column().Style(style.Gap(gapAtom), style.Padding(gapAtom, space0, gapAtom, space0)).Children(func() {
				for i, opt := range s.landing.options {
					i, opt := i, opt
					selected := func() bool { return pick.Get() == i }
					title := opt.Title
					if opt.CollectionID == "" {
						title = locales.LandingCreate(opt.Title)
					}
					rowBtn := ui.ButtonBase().Label(title).Style(
						style.Width(style.Fill),
						style.Padding(padRowY, padInset),
						style.Radius(controlRadius),
						style.Background(func() style.Color {
							if selected() {
								return palPrimaryContainer()
							}
							return style.Transparent
						}),
						style.Hover(style.Background(stateHover)),
					).OnClick(func() {
						pick.Set(i)
					})
					rowBtn.Children(func() {
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(rowGap)).Children(func() {
							ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(spaceSeg)).Children(func() {
								ui.Text(title).Style(
									textStyleBody(),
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
										return textPrimary()
									}),
								)
								detail := locales.LayerName(string(opt.Layer))
								if opt.Channel != "" {
									detail += " · " + opt.Channel
									if opt.Category != "" {
										detail += "/" + opt.Category
									}
								}
								ui.Text(detail).Style(textStyleLabel(), style.TextColor(func() style.Color {
									if selected() {
										return palOnPrimaryContainer()
									}
									return textSecondary()
								}))
							})
							ui.Show(selected, func() {
								ui.Icon(iconCheck()).Style(iconSize(iconSM), style.TextColor(palOnPrimaryContainer))
							})
							ui.Show(func() bool { return i == defaultPick }, func() {
								chip("推荐", "ok")
							})
						})
					})
				}
			})
		})
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(rowGap), style.Padding(gapAtom, space0, space0, space0)).Children(func() {
			ui.Row().Style(style.Grow(1), style.Align(style.Center), style.Gap(rowGap)).Children(func() {
				kbdBadge("Enter")
				ui.Text("添加").Style(textStyleCaption())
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
// 主体优先展示清晰人话说明，将执行的特权命令收在柔和次级区块内供核对。
func (s *Shell) rollbackDialog() {
	ui.DialogBase(s.rollbackOpen, func(backdrop, panel ui.Element) {
		styleDialog(backdrop, panel, 480)
		ui.Text(func() string {
			_ = s.rollbackOpen.Get()
			return locales.RollbackTitle(fmtInt(s.rollbackTo))
		}).Style(textStyleDialogTitle())
		ui.Text(locales.RollbackMessage()).Style(textStyleBody(), style.TextColor(textSecondary), style.Wrap(true))
		ui.Dynamic(func() {
			_ = s.rollbackOpen.Get()
			if len(s.rollbackJob.Argv) == 0 {
				return
			}
			ui.Column().Style(
				style.Width(style.Fill),
				style.Padding(padRowY, padInset),
				style.Radius(wellRadius),
				style.Background(fillWell),
				style.Gap(gapAtom),
			).Children(func() {
				ui.Text("将执行的系统特权命令").Style(textStyleCaptionStrong())
				ui.Text(strings.Join(s.rollbackJob.Argv, " ")).Style(textStyleCaption(), style.Font("monospace"), style.Wrap(true))
			})
		})
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Gap(gapTight), style.Padding(gapAtom, space0, space0, space0)).Children(func() {
			textButton(locales.PasswordCancel()).AutoFocus().OnClick(func() {
				s.rollbackOpen.Set(false)
			})
			destructiveFilledButton(locales.RollbackConfirm()).OnClick(func() {
				s.rollbackOpen.Set(false)
				s.confirmRollback()
			})
		})
	})
}

// pruneDialog confirms irreversible deletion of generations older than 30 days.
func (s *Shell) pruneDialog() {
	confirmDialog(s.deploy.pruneOpen,
		func() string { return locales.ActionPrune() },
		func() string {
			_ = s.deploy.pruneOpen.Get()
			cutoff := time.Now().Add(-30 * 24 * time.Hour)
			oldCount := 0
			for _, g := range s.src.History(guixstate.System) {
				if !g.Current && !g.Time.IsZero() && g.Time.Before(cutoff) {
					oldCount++
				}
			}
			for _, g := range s.src.History(guixstate.Home) {
				if !g.Current && !g.Time.IsZero() && g.Time.Before(cutoff) {
					oldCount++
				}
			}
			if oldCount > 0 {
				return "将永久删除约 " + itoa(oldCount) + " 个早于 30 天的旧世代（不可回滚），并需要管理员认证。"
			}
			return "将永久删除所有早于 30 天的旧世代（不可回滚），并需要管理员认证。"
		},
		locales.ActionCancel(),
		"清理旧世代",
		true,
		func() { s.prune() })
}

// restoreDialog 确认恢复到编辑历史的一个点。恢复本身入链，
// 确认框的文案就把这层可逆性说死。
func (s *Shell) restoreDialog() {
	confirmDialog(s.deploy.restoreOpen,
		func() string { return locales.RestoreTitle() },
		func() string { return locales.RestoreMessage() },
		locales.PasswordCancel(),
		locales.RestoreConfirm(),
		false,
		func() { s.confirmRestore() })
}

// formatAllDialog 确认整文件格式化：这是唯一的文件级格式化入口，
// 确认框说明重写范围与可恢复性。
func (s *Shell) formatAllDialog() {
	confirmDialog(s.formatAllOpen,
		func() string { return locales.FormatAllTitle() },
		func() string { return locales.FormatAllMessage() },
		locales.PasswordCancel(),
		locales.FormatAllConfirm(),
		false,
		func() { s.formatAll() })
}

// removeItemDialog 确认移除配置条目：集合行的移除、目录结果行的移除
// 与批量移除共用这一个框，文案列出人话条目名，确认后逆序执行。
func (s *Shell) removeItemDialog() {
	confirmDialog(s.config.removeOpen,
		func() string { return locales.RemoveConfirmTitle() },
		func() string {
			_ = s.config.removeOpen.Get()
			var labels []string
			for _, it := range s.config.removeItems {
				labels = append(labels, it.label)
			}
			return locales.RemoveConfirmMessage(fmtInt(len(labels)), strings.Join(labels, "、"))
		},
		locales.PasswordCancel(),
		locales.ActionRemove(),
		true,
		func() { s.confirmRemove() })
}

// removeChannelDialog 确认移除频道声明：没有快照链可撤销时弹出，
// 确认后从 channels.scm 删除该 (channel …) 声明。
func (s *Shell) removeChannelDialog() {
	confirmDialog(s.deploy.chanRemoveOpen,
		func() string { return locales.RemoveConfirmTitle() },
		func() string {
			_ = s.deploy.chanRemoveOpen.Get()
			return locales.ChannelRemoveConfirmMessage(s.deploy.chanRemoveName)
		},
		locales.PasswordCancel(),
		locales.ActionRemove(),
		true,
		func() { s.confirmRemoveChannel() })
}

// subscribeDialog 询问要不要为在线命中的包订阅它所属的频道：同意后
// 先写频道声明再走正常的落点流程。
func (s *Shell) subscribeDialog() {
	confirmDialog(s.config.subscribeOpen,
		func() string {
			_ = s.config.subscribeOpen.Get()
			return locales.SubscribeConfirmTitle(s.config.subscribeResult.Channel)
		},
		func() string {
			_ = s.config.subscribeOpen.Get()
			r := s.config.subscribeResult
			return locales.SubscribeConfirmMessage(r.Channel, r.Name)
		},
		locales.PasswordCancel(),
		locales.ActionAdd(),
		false,
		func() { s.confirmSubscribe() })
}

// packageDialog 是包「详细」的对话框：频道索引里的元数据全文、按需展开的
// 构建依赖，以及一排按意图分流的动作。内容在 Dynamic 里随 open 重取：
// detailPackage 在 open 置真前写好。
func (s *Shell) packageDialog() {
	open := s.config.detailOpen
	ui.DialogBase(open, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim), style.ZIndex(zLayerDialog), style.Justify(style.End), style.Align(style.Stretch), style.Padding(space0))
		panel.Style(
			style.Width(style.Fill),
			style.MaxWidth(480),
			style.Height(style.Fill),
			style.Padding(padDialog),
			style.Gap(cardGap),
			style.Background(fillOverlay),
			elevDrawer(),
			style.ZIndex(zLayerDialog),
			style.Overflow(style.Clip),
		)
		ui.Dynamic(func() {
			_ = open.Get()
			name := s.config.detailPackage
			info := s.src.PackageDetails(name)
			// 依赖展开是打开一次就归零的草稿：面板每次打开重建，信号随它新建。
			inputsOpen := ui.NewSignal(false)
			ui.Row().Style(style.Align(style.Center), style.Gap(cardGap)).Children(func() {
				ui.Dynamic(func() {
					if src := s.src.PackageIcon(name); src != nil {
						ui.Image(func() ui.ImageSource { return src }).Style(style.Width(48), style.Height(48), style.NoShrink(true))
					}
				})
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(spaceSeg)).Children(func() {
					ui.Text(name).Style(textStyleDialogTitle(), style.SingleLine(true))
					if info != nil && info.Synopsis != "" {
						ui.Text(info.Synopsis).Style(textStyleLabelMuted())
					}
				})
			})
			if info == nil {
				ui.Text(locales.PackageNoInfo()).Style(textStyleLabelMuted(), style.Padding(padInset, space0, space0, space0))
			} else {
				ui.Column().Style(style.Gap(rowGap), style.Padding(cardPadding, space0, space0, space0)).Children(func() {
					row := func(label, value string) {
						if value == "" {
							return
						}
						ui.Row().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
							ui.Column().Style(style.Width(96), style.NoShrink(true)).Children(func() {
								ui.Text(label).Style(textStyleLabelMuted())
							})
							ui.Column().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
								ui.Text(value).Style(textStyleLabel())
							})
						})
					}
					row(locales.ColVersion(), info.Version)
					row(locales.ColChannels(), info.Channel+"  "+info.Module)
					row(locales.MetaLicense(), info.License)
					row(locales.MetaHomePage(), info.HomePage)
					row(locales.MetaLocation(), info.Location)
					if info.Description != "" {
						ui.Text(info.Description).Style(textStyleLabel(), style.LineHeight(lhBody), style.Padding(rowGap, space0, space0, space0))
					}
					if len(info.Inputs) > 0 {
						packageInputsDisclosure(info.Inputs, inputsOpen)
					}
				})
			}
			// 动作栏按「这个包现在能不能装」分流：已在配置里给移除，不在给
			// 添加，手册与关闭常驻。
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(rowGap), style.Padding(padInset, space0, space0, space0)).Children(func() {
				iconTextButton(iconBook, "查看手册", func() {
					open.Set(false)
					s.openDocSymbol(name, true)
				})
				if s.src.InConfig("packages")[name] {
					chip("已在配置中", "ok")
				}
				ui.Row().Style(style.Grow(1))
				textButton("关闭").OnClick(func() { open.Set(false) })
				if s.src.InConfig("packages")[name] {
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
		ui.Text(strings.Join(shown, "  ")).Style(textStyleCaption(), style.Font("monospace"), style.Wrap(true))
		if rest := len(inputs) - len(shown); rest > 0 {
			ui.Text("等共 " + itoa(len(inputs)) + " 项").Style(textStyleCaption())
		}
	})
}

// registerDialog 把选中条目所在的未注册集合写进一本说明书：顶部选
// 模块，每行一个集合，标题行内编辑，服务集合可选领域。应用时走
// config 层的最小字节插入；失败留在对话框里显示。
func (s *Shell) registerDialog() {
	ui.DialogBase(s.config.registerOpen, func(backdrop, panel ui.Element) {
		styleDialog(backdrop, panel, 680)
		ui.Text(locales.BatchRegister()).Style(textStyleDialogTitle())
		ui.Row().Style(style.Align(style.Center), style.Gap(rowGap)).Children(func() {
			ui.Text(locales.BatchRegisterHint()).Style(textStyleLabelMuted())
			valueSelect(s.config.registerModule, s.registerTargets())
		})
		ui.Show(func() bool { return s.config.registerErr.Get() != "" }, func() {
			ui.Text(func() string { return s.config.registerErr.Get() }).Style(textStyleLabelDanger())
		})
		ui.ScrollView().Style(style.Width(style.Fill), style.Grow(1), style.MaxHeight(460)).Children(func() {
			ui.Column().Style(style.Gap(rowGap)).Children(func() {
				for _, id := range s.config.registerColls {
					rowID := id
					title := s.config.registerTitles[rowID]
					ui.Column().Style(style.Width(style.Fill), style.Padding(padInset), style.Radius(wellRadius), style.Background(fillWell), style.Gap(rowGap)).Children(func() {
						ui.Text(rowID).Style(textStyleCaption(), style.Font("monospace"))
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(rowGap)).Children(func() {
							valueInput(title).Style(style.Grow(1), style.MinWidth(0))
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
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Gap(gapTight)).Children(func() {
			textButton(locales.ActionCancel()).OnClick(func() {
				s.config.registerOpen.Set(false)
			})
			filledButton(locales.ActionSnippetApply()).OnClick(func() {
				s.registerSelected()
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
	segmentedSelect(pick, labels, func(v string) {
		if v == labels[0] {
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
	// 对话框关闭即弃编辑器并收起内联改名确认条：真→假时清掉，下一次打开重建。
	ui.Watch(func() bool { return s.config.snippetOpen.Get() }, func(open, was bool) {
		if was && !open {
			s.config.snippetEd = nil
			s.config.renameOpen.Set(false)
		}
	})
	ui.DialogBase(s.config.snippetOpen, func(backdrop, panel ui.Element) {
		maxW, maxH := codeDialogPreferredSize(s.config.snippetText, 248)
		styleFluidDialog(backdrop, panel, maxW, maxH)
		// 焦点在编辑器里时由 OnInput 先吃键，在标题或按钮上时落到这两条。
		ui.Shortcut(ui.Cmd, ui.KeyS, s.applySnippet)
		ui.Shortcut(ui.Cmd|ui.Shift, ui.KeyF, s.formatSnippetDraft)
		hint := locales.SnippetHint()
		if s.config.snippetField != "" {
			hint = locales.SnippetFieldHint()
		} else if s.config.snippetEntryColl != "" {
			hint = "仅替换当前服务条目自身字节区间，不触碰集合内其余条目。"
		}
		ui.Column().Style(style.Width(style.Fill), style.Gap(gapAtom)).Children(func() {
			ui.Text(s.config.snippetTitle).Tooltip(s.config.snippetTitle).Style(
				textStyleDialogTitle(),
				style.SingleLine(true),
				style.Ellipsis("…"),
			)
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Wrap(true)).Children(func() {
				ui.Text(hint).Style(textStyleCaption())
				ui.Text("·").Style(textStyleCaption())
				kbdBadge(ui.ShortcutText(ui.Cmd, ui.KeyS))
				ui.Text("应用").Style(textStyleCaption())
				ui.Text("·").Style(textStyleCaption())
				kbdBadge(ui.ShortcutText(ui.Cmd|ui.Shift, ui.KeyF))
				ui.Text("格式化").Style(textStyleCaption())
				ui.Text("·").Style(textStyleCaption())
				kbdBadge("Esc")
				ui.Text("取消").Style(textStyleCaption())
			})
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
			ui.Text(func() string { return locales.SnippetInvalid() + "：" + s.config.snippetErr.Get() }).Style(textStyleLabelDanger(), style.Wrap(true))
		})
		ui.Box().Style(
			style.Width(style.Fill),
			style.Grow(1),
			style.MinHeight(200),
			style.Radius(wellRadius),
			style.Background(fillWell),
			style.Overflow(style.Clip),
		).Children(func() {
			mountDialogEditor(panel, s.snippetEditor())
		})
		// define 改名确认改为弹窗内联确认条，消除模态套模态。
		ui.Show(func() bool { return s.config.renameOpen.Get() }, func() {
			ui.Dynamic(func() {
				_ = s.config.renameOpen.Get()
				oldName := s.config.renameOld
				newName := s.config.renameNew.Get()
				refs := 0
				for _, c := range s.src.Collections() {
					if c.Define == oldName {
						refs++
					}
				}
				body := locales.RenameMessage()
				if refs > 0 {
					body += "（当前检测到约 " + itoa(refs) + " 处相关集合引用）"
				}
				inlineBannerActions("warn", locales.RenameTitle(oldName, newName), body, []bannerAction{
					{
						label: locales.PasswordCancel(),
						onClick: func() {
							s.config.renameOpen.Set(false)
						},
					},
					{
						label: locales.RenameConfirm(),
						onClick: func() {
							s.confirmSnippetRename()
						},
					},
				}, nil)
			})
		})
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(gapAtom, space0, space0, space0)).Children(func() {
			if loc, ok := s.currentSnippetLocation(); ok {
				iconTextButton(iconFiles, "定位文件", func() {
					s.config.snippetOpen.Set(false)
					s.openFileAtLine(loc.File, loc.Line)
				})
			}
			textButton(locales.ActionFormat()).OnClick(func() {
				s.formatSnippetDraft()
			})
			if s.adv() != nil && s.currentSnippetFile() != "" {
				textButton("检查缺失导入").OnClick(func() {
					s.checkSnippetMissingImports()
				})
			}
			ui.Row().Style(style.Grow(1))
			textButton(locales.ActionCancel()).OnClick(func() {
				s.config.snippetOpen.Set(false)
			})
			filledButton(locales.ActionSnippetApply()).Disabled(func() bool {
				return s.config.renameOpen.Get()
			}).OnClick(func() {
				s.applySnippet()
			})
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
	entryColl, entryIdx := s.config.snippetEntryColl, s.config.snippetEntryIndex
	field, svcColl, svcIdx, svcPair := s.config.snippetField, s.config.snippetSvcColl, s.config.snippetSvcIndex, s.config.snippetSvcPair
	coll, title := s.config.snippetColl, s.config.snippetTitle
	if entryColl == "" && field == "" && svcColl == "" {
		if name, nerr := config.SnippetDefineName(text); nerr == nil {
			if cur, cerr := config.SnippetDefineName(s.config.snippetText); cerr == nil && name != cur {
				s.config.renameOld = cur
				s.config.renameNew.Set(name)
				s.config.renameOpen.Set(true)
				return
			}
		}
	}
	adv := s.adv()
	if entryColl != "" && adv == nil {
		s.config.snippetErr.Set(errors.New(locales.SnippetNoSource()).Error())
		return
	}
	s.config.snippetErr.Set("")
	s.config.snippetOpen.Set(false)
	s.recordUndoableAsync("已应用片段 "+title, func() {
		s.config.snippetOpen.Set(true)
	}, func() error {
		switch {
		case entryColl != "":
			return adv.ReplaceServiceEntrySnippet(entryColl, entryIdx, text)
		case field != "":
			return a.ReplaceFieldSnippet(field, text)
		case svcColl != "":
			return a.ReplaceServiceConfigPairValue(svcColl, svcIdx, svcPair, text)
		default:
			return a.ReplaceSnippetRenaming(coll, text)
		}
	})
	s.toastInfo("已保存代码片段修改", s.config.snippetTitle)
}

// confirmSnippetRename 在片段弹窗内联确认条点击「确认重命名」后执行重写。
func (s *Shell) confirmSnippetRename() {
	s.config.renameOpen.Set(false)
	a := s.act()
	if a == nil {
		return
	}
	draft := s.snippetDraft()
	coll := s.config.snippetColl
	s.config.snippetErr.Set("")
	s.config.snippetOpen.Set(false)
	s.recordUndoableAsync("已重命名 "+s.config.renameOld, func() {
		s.config.snippetOpen.Set(true)
	}, func() error {
		return a.ReplaceSnippetRenaming(coll, draft)
	})
}
