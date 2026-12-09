// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// inheritState holds the modal state when editing an inherited field from an
// (operating-system (inherit …) …) chain: the user chooses between overriding
// only on the current host or updating the shared base record.
type inheritState struct {
	open         *ui.Signal[bool]
	err          *ui.Signal[string]
	rev          *ui.Signal[int]
	field        Field
	pendingValue string
}

func defaultInheritState() inheritState {
	return inheritState{
		open: ui.NewSignal(false),
		err:  ui.NewSignal(""),
		rev:  ui.NewSignal(0),
	}
}

func (st *inheritState) reset() {
	if st.open != nil {
		st.open.Set(false)
	}
	if st.err != nil {
		st.err.Set("")
	}
	st.field = Field{}
	st.pendingValue = ""
}

func (s *Shell) openInheritDecision(f Field, newValue string) {
	s.inherit.field = f
	s.inherit.pendingValue = newValue
	s.inherit.err.Set("")
	s.inherit.rev.Update(func(n int) int { return n + 1 })
	s.inherit.open.Set(true)
}

// inheritBadge renders a compact clickable pill marking a field or collection
// inherited from a parent define; clicking opens Define Peek on that parent.
func (s *Shell) inheritBadge(parentSym string) {
	if parentSym == "" {
		return
	}
	btn := ui.ButtonBase().OnClick(func() {
		adv := s.adv()
		if adv == nil {
			return
		}
		if info, ok := adv.LookupSymbol("", parentSym); ok {
			s.openDefinePeek(info)
		} else {
			s.toastInfo("未在已加载文件中找到基类定义 "+parentSym, "")
		}
	}).Style(
		style.Padding(2, 8),
		style.Radius(controlRadius),
		style.Background(palSecondaryContainer),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
		style.Hover(style.Background(style.Palette.SurfaceHover)),
	)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(4)).Children(func() {
			ui.Icon(iconCode()).Style(style.Width(11), style.Height(11), style.TextColor(palOnSecondaryContainer))
			ui.Text("继承自 "+parentSym).Style(style.FontSize(11), style.TextColor(palOnSecondaryContainer), style.NoWrap(true))
		})
	})
}

// embeddedHomeBadge notes when the Home layer is embedded inside the system's
// guix-home-service-type rather than a standalone home.scm entry.
func (s *Shell) embeddedHomeBadge() {
	adv := s.adv()
	if adv == nil || !adv.EmbeddedHome() {
		return
	}
	ui.Row().Style(
		style.Width(style.Fill),
		style.Align(style.Center),
		style.Gap(8),
		style.Padding(6, 10),
		style.Radius(controlRadius),
		style.Background(palSurfaceContainerHigh),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
	).Children(func() {
		chip("内嵌 Home", "")
		ui.Text("通过 guix-home-service-type 嵌入系统服务，随系统重建自动生效，不单独执行 guix home reconfigure。").Style(
			style.FontSize(12),
			style.TextColor(palOnSurfaceVariant),
			style.Grow(1),
			style.MinWidth(0),
		)
	})
}

// hostSwitcherBar renders a compact multi-host selector at the top of the
// sidebar whenever guix-center/repo.scm declares multiple selectable hosts.
func (s *Shell) hostSwitcherBar() {
	ui.Dynamic(func() {
		_ = s.srcRev.Get()
		adv := s.adv()
		if adv == nil {
			return
		}
		hosts := adv.Hosts()
		if len(hosts) <= 1 {
			return
		}
		active := adv.ActiveHost()
		ui.Column().Style(
			style.Width(style.Fill),
			style.Padding(0, 12, 8, 12),
			style.Gap(4),
		).Children(func() {
			ui.Text("主机配置").Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant))
			ui.Row().Style(style.Width(style.Fill), style.Wrap(true), style.Gap(4)).Children(func() {
				for _, h := range hosts {
					host := h
					label := orDefault(host.Title, host.Name)
					isActive := host.Name == active
					bg := palSurfaceContainerLowest
					fg := palOnSurfaceVariant
					if isActive {
						bg = palPrimaryContainer
						fg = palOnPrimaryContainer
					}
					btn := ui.ButtonBase().OnClick(func() {
						if isActive {
							return
						}
						if err := adv.SelectHost(host.Name); err != nil {
							s.toastError("切换主机失败", err.Error())
							return
						}
						s.toastInfo("已切换主机配置: "+label, host.Entry)
					}).Style(
						style.Padding(4, 8),
						style.Radius(controlRadius),
						style.Background(bg),
						style.BorderWidth(1),
						style.BorderColor(palOutlineVariant),
						style.Hover(style.Background(style.Palette.SurfaceHover)),
					)
					btn.Children(func() {
						ui.Text(label).Style(style.FontSize(11), style.TextColor(fg), style.NoWrap(true))
					})
				}
			})
		})
	})
}

// inheritDecisionDialog asks whether an edit on an inherited field should
// override only the child host record or modify the shared base record.
func (s *Shell) inheritDecisionDialog() {
	ui.DialogBase(s.inherit.open, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(
			style.Width(540),
			style.Padding(pagePadding),
			style.Gap(14),
			style.Radius(dialogRadius),
			style.Background(palSurfaceContainerHigh),
			style.BorderWidth(1),
			style.BorderColor(palOutlineVariant),
		)
		ui.Dynamic(func() {
			_ = s.inherit.rev.Get()
			f := s.inherit.field
			newVal := s.inherit.pendingValue
			ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
				ui.Text("编辑继承字段 · "+f.Title).Style(style.FontSize(16), style.FontWeight(style.Bold))
				ui.Text("该字段来自基类 "+f.InheritedFrom+"。请选择只覆写当前主机，或同步修改共享基类：").Style(
					style.FontSize(13),
					style.TextColor(palOnSurfaceVariant),
				)
			})
			ui.Row().Style(
				style.Width(style.Fill),
				style.Align(style.Center),
				style.Gap(8),
				style.Padding(10, 12),
				style.Radius(controlRadius),
				style.Background(palSurfaceContainer),
			).Children(func() {
				ui.Text(orDefault(f.Value, "(空)")).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
				ui.Text("→").Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
				ui.Text(newVal).Style(style.FontSize(12), style.FontWeight(style.Bold))
			})
			ui.Show(func() bool { return s.inherit.err.Get() != "" }, func() {
				ui.Text(func() string { return s.inherit.err.Get() }).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
			})
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
				textButton("查看基类定义").OnClick(func() {
					parent := f.InheritedFrom
					s.inherit.open.Set(false)
					if adv := s.adv(); adv != nil {
						if info, ok := adv.LookupSymbol("", parent); ok {
							s.openDefinePeek(info)
						}
					}
				})
				ui.Row().Style(style.Grow(1))
				textButton("取消").OnClick(func() {
					s.inherit.open.Set(false)
				})
				tonalButton("修改基类 " + f.InheritedFrom).OnClick(func() {
					a := s.act()
					if a == nil {
						s.inherit.err.Set("当前数据源为只读")
						return
					}
					if err := s.recordUndoable("修改基类字段 "+f.Title, func() error {
						return a.SetField(f.ID, newVal)
					}); err != nil {
						s.inherit.err.Set(err.Error())
						return
					}
					s.inherit.open.Set(false)
				})
				filledButton("仅在当前主机覆写").OnClick(func() {
					adv := s.adv()
					if adv == nil {
						s.inherit.err.Set("当前数据源不支持覆写")
						return
					}
					if err := s.recordUndoable("在当前主机覆写 "+f.Title, func() error {
						return adv.OverrideInheritedField(f.ID, newVal)
					}); err != nil {
						s.inherit.err.Set(err.Error())
						return
					}
					s.inherit.open.Set(false)
				})
			})
		})
	})
}
