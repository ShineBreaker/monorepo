// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"math"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/locales"
)

// styleDialog 统一配置所有模态对话框的背景遮罩、视口边距、卡片底色、阴影、圆角与弹簧动效。
// 面板宽度采用 Fill + MaxWidth，高度封顶于视口内：常规窗口保持上限宽，窄窗口自动收缩不溢出。
func styleDialog(backdrop, panel ui.Element, maxWidth float32, extra ...style.Attr) {
	backdrop.Style(style.Padding(pagePadding), style.Background(palScrim), style.ZIndex(zLayerDialog))
	attrs := make([]style.Attr, 0, 9+len(extra))
	attrs = append(attrs,
		style.Width(style.Fill),
		style.MaxWidth(maxWidth),
		style.MaxHeight(style.Fill),
		style.Padding(padDialog),
		style.Gap(cardGap),
		style.Radius(dialogRadius),
		elevDialog(),
		dialogMotion(),
	)
	attrs = append(attrs, extra...)
	panel.Style(attrs...)
}

// styleFluidDialog 配置可随窗口与内容自适应伸展的宽模态（代码预览、片段编辑、向导等）：
// 在不超过 (maxW, maxH) 的前提下尽量铺开视口剩余空间，小窗口时随 backdrop 边距平滑收缩。
func styleFluidDialog(backdrop, panel ui.Element, maxW, maxH float32, extra ...style.Attr) {
	attrs := make([]style.Attr, 0, 2+len(extra))
	attrs = append(attrs, style.Height(style.Fill), style.MaxHeight(maxH))
	attrs = append(attrs, extra...)
	styleDialog(backdrop, panel, maxW, attrs...)
}

// codeDialogPreferredSize 根据代码或纯文本的行宽（含 CJK 双列宽与制表符）与行数估算最舒适的弹窗上限尺寸。
func codeDialogPreferredSize(text string, extraChromeHeight float32) (maxW, maxH float32) {
	lines := strings.Split(text, "\n")
	maxCols := 0
	for _, line := range lines {
		if cols := displayColumns(line); cols > maxCols {
			maxCols = cols
		}
	}
	wantW := float32(maxCols+8)*9.6 + 184
	wantH := float32(len(lines)+4)*22 + extraChromeHeight
	return clampFloat32(wantW, dialogCodeMinWidth, dialogCodeMaxWidth),
		clampFloat32(wantH, dialogCodeMinHeight, dialogCodeMaxHeight)
}

func displayColumns(line string) int {
	col := 0
	for _, r := range line {
		switch {
		case r == '\t':
			col += 4 - col%4
		case r == '\r':
			continue
		case isWideRune(r):
			col += 2
		default:
			col++
		}
	}
	return col
}

func isWideRune(r rune) bool {
	return (r >= 0x1100 && r <= 0x115F) ||
		(r >= 0x2E80 && r <= 0xA4CF) ||
		(r >= 0xAC00 && r <= 0xD7A3) ||
		(r >= 0xF900 && r <= 0xFAFF) ||
		(r >= 0xFE10 && r <= 0xFE6F) ||
		(r >= 0xFF00 && r <= 0xFF60) ||
		(r >= 0xFFE0 && r <= 0xFFE6) ||
		r >= 0x20000
}

func clampFloat32(v, lo, hi float32) float32 {
	if v < lo {
		return lo
	}
	if v > hi {
		return hi
	}
	return v
}

// editFrame 给行内编辑的输入控件画出形状：内陷填充、无描边，焦点时才出现
// accent 边框。平时靠填充与正文区分，不靠线；边框宽度恒为 1px，聚焦不跳动。
func editFrame(e ui.Element) ui.Element {
	return e.Style(style.Padding(padControlY, padControlX), style.Radius(wellRadius), style.Background(fillWell), style.BorderWidth(borderThin), style.BorderColor(style.Transparent), style.Focused(style.BorderColor(borderFocus)), ui.Animate(trEffect))
}

// inlineEditInput 是行内编辑单行输入框：直接使用 editFrame 圆角，避免
// valueInput 胶囊与 editFrame 圆角的双重样式覆盖。
func inlineEditInput(v *ui.Signal[string]) *ui.TextInputElement {
	ti := ui.TextInput(v)
	ti.Element = editFrame(ti.Element).Style(style.MinHeight(minHeightControl))
	return ti
}

// onSubmitSafe guards Enter submission against active CJK/IME preedit
// composition (MyGo editKey invokes submit without checking ed.composing).
func onSubmitSafe(ti *ui.TextInputElement, fn func()) *ui.TextInputElement {
	if ti == nil || fn == nil {
		return ti
	}
	return ti.OnSubmit(func() {
		if ti.Composing() {
			return
		}
		fn()
	})
}

// valueInput 是标准单行输入框：胶囊形、内陷填充、无描边。返回带类型的
// 元素，Placeholder、Password、OnSubmit 等仍可链式调用。
func valueInput(v *ui.Signal[string]) *ui.TextInputElement {
	ti := ui.TextInput(v)
	ti.Element = ti.Element.Style(inputLook())
	return ti
}

// numberStepper 是偏好行的数字控件：胶囊底栏内「− 值 ＋」三段，可直接
// 输入。mygo 的 NumberInput 自带 6px 方框描边与全站胶囊形状不一致。
func numberStepper(value *ui.Signal[float64], lo, hi, step float64, onChange func(float64)) {
	clamp := func(v float64) float64 { return math.Max(lo, math.Min(hi, v)) }
	draft := ui.NewSignal(numText(value.Peek()))
	ui.Watch(value.Get, func(v, _ float64) { draft.Set(numText(v)) })
	step_ := func(delta float64) {
		v := clamp(value.Peek() + delta)
		if v != value.Peek() {
			value.Set(v)
			onChange(v)
		}
	}
	round := func(glyph, tip string, onClick func()) {
		btn := ui.ButtonBase().Label(tip).Tooltip(tip).Style(
			style.MinWidth(minHeightControl),
			style.MinHeight(minHeightControl),
			style.Align(style.Center),
			style.Justify(style.Center),
			style.Padding(padControlY, gapTight),
			style.Radius(buttonPillRadius),
			style.Hover(style.Background(stateHover)),
			style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
			ui.Animate(trButton),
		).OnClick(onClick)
		btn.Children(func() {
			ui.Text(glyph).Style(textStyleBodyMedium(), style.TextColor(textSecondary))
		})
	}
	ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom), style.Padding(space0, padControlY), style.Radius(pillRadius), style.Background(fillWell)).Children(func() {
		round("−", "减少", func() { step_(-step) })
		ti := ui.TextInput(draft)
		ti.Style(style.Width(48), style.MinHeight(minHeightControl), style.Padding(space0), style.Radius(controlRadius), style.Background(style.Transparent), style.BorderWidth(borderNone), style.TextAlign(style.Center), tabularNums())
		onSubmitSafe(ti, func() {
			v, err := strconv.ParseFloat(strings.TrimSpace(draft.Peek()), 64)
			if err != nil {
				draft.Set(numText(value.Peek()))
				return
			}
			v = clamp(v)
			draft.Set(numText(v))
			if v != value.Peek() {
				value.Set(v)
				onChange(v)
			}
		})
		round("+", "增加", func() { step_(step) })
	})
}

func numText(v float64) string { return strconv.FormatFloat(v, 'f', -1, 64) }

// segmentedSelect renders 2..5 mutually exclusive options inline as an MD3E
// segmented control (docs/DESIGN.md §7).
func segmentedSelect(selected *ui.Signal[string], options []string, onChange func(string)) ui.Element {
	row := ui.Row().Role(ui.RoleTabList).Style(
		style.Align(style.Center),
		style.Gap(segGap),
		style.Padding(padControlY),
		style.Radius(pillRadius),
		style.Background(fillWell),
		style.NoShrink(true),
	)
	row.Children(func() {
		for _, opt := range options {
			o := opt
			active := func() bool { return selected.Get() == o }
			btn := ui.ButtonBase().Role(ui.RoleTab).Style(
				style.MinHeight(minHeightControl),
				style.Padding(padControlY, padControlX),
				style.Radius(pillRadius),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Background(func() style.Color {
					if active() {
						return palSecondaryContainer()
					}
					return style.Transparent
				}),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Radius(pressRadius), style.Scale(0.97)),
				ui.Animate(trButton),
			).OnClick(func() {
				if selected.Peek() == o {
					return
				}
				selected.Set(o)
				if onChange != nil {
					onChange(o)
				}
			})
			btn.Children(func() {
				ui.Text(o).Style(
					textStyleLabel(),
					style.NoWrap(true),
					style.FontWeight(func() style.Weight {
						if active() {
							return style.Semibold
						}
						return style.Medium
					}),
					style.TextColor(func() style.Color {
						if active() {
							return palOnSecondaryContainer()
						}
						return textPrimary()
					}),
				)
			})
		}
	})
	return row
}

// loadingButton renders a tonal or filled button with locked width during
// loading: the label stays in layout transparently while a spinner overlays the
// center, preventing adjacent buttons from shifting (docs/DESIGN.md §9).
func loadingButton(label string, filled bool, busy func() bool, disabled func() bool, onClick func()) ui.Element {
	bg := palSecondaryContainer
	fg := palOnSecondaryContainer
	hov := stateHover
	prs := statePressed
	if filled {
		bg = palPrimary
		fg = palOnPrimary
		hov = stateAccentHover
		prs = stateAccentPressed
	}
	isBusy := func() bool { return busy != nil && busy() }
	isDisabled := func() bool {
		if isBusy() {
			return true
		}
		return disabled != nil && disabled()
	}
	btn := ui.ButtonBase().Disabled(isDisabled).Style(
		style.Position(style.Relative),
		style.MinHeight(minHeightControl),
		style.Padding(padControlY, padPrimaryX),
		style.Radius(buttonPillRadius),
		style.Background(bg),
		style.Align(style.Center),
		style.Justify(style.Center),
		style.Hover(style.Background(hov)),
		style.Pressed(style.Background(prs), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	).OnClick(func() {
		if !isBusy() && onClick != nil {
			onClick()
		}
	})
	btn.Children(func() {
		ui.Text(label).Style(
			textStyleLabel(),
			style.NoWrap(true),
			style.TextColor(fg),
			style.Opacity(func() float32 {
				if isBusy() {
					return 0
				}
				return 1
			}),
		)
		ui.Show(isBusy, func() {
			ui.Row().Style(
				style.Position(style.Absolute),
				style.Left(space0),
				style.Top(space0),
				style.Right(space0),
				style.Bottom(space0),
				style.Align(style.Center),
				style.Justify(style.Center),
			).Children(func() {
				ui.Spinner()
			})
		})
	})
	return btn
}

// destructiveFilledButton is reserved exclusively for irreversible confirmation
// modals (docs/DESIGN.md §10), never for inline row actions.
func destructiveFilledButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(padRowY, padPrimaryX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(palError),
		style.TextColor(palOnError),
		style.BorderWidth(borderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Opacity(0.92)),
		style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	)
}

// confirmDialog renders a unified MD3E modal confirmation dialog with
// bottom-right [Cancel left] [Confirm right]. For destructive operations the
// confirm button uses destructiveFilledButton and Cancel receives default focus
// so pressing Enter cannot accidentally destroy data (docs/DESIGN.md §10).
func confirmDialog(open *ui.Signal[bool], title, message func() string, cancelLabel, confirmLabel string, destructive bool, onConfirm func()) {
	ui.DialogBase(open, func(backdrop, panel ui.Element) {
		styleDialog(backdrop, panel, 460)
		ui.Text(title).Style(textStyleDialogTitle())
		ui.Text(message).Style(textStyleBody(), style.TextColor(textSecondary), style.Wrap(true))
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Align(style.Center), style.Gap(gapTight), style.Padding(gapTight, space0, space0, space0)).Children(func() {
			cancelBtn := textButton(cancelLabel).OnClick(func() {
				open.Set(false)
			})
			if destructive {
				cancelBtn.AutoFocus()
				destructiveFilledButton(confirmLabel).OnClick(func() {
					open.Set(false)
					if onConfirm != nil {
						onConfirm()
					}
				})
			} else {
				confirmBtn := filledButton(confirmLabel).OnClick(func() {
					open.Set(false)
					if onConfirm != nil {
						onConfirm()
					}
				})
				confirmBtn.AutoFocus()
			}
		})
	})
}

// styleMenu 给 PopoverMenuButton 菜单加 MD3E 卡片浮层与弹出动画。
// Menu.Style 通过 baseStyle 合入，颜色必须走 theme.go 的静态常量别名。
func styleMenu(m *ui.Menu) {
	m.Style(
		style.Padding(padPopover),
		style.Gap(segGap),
		style.Radius(popoverRadius),
		style.Background(colorOverlayBg),
		style.BorderWidth(borderThin),
		style.BorderColor(borderHover),
		style.Shadow(shadowPopover),
		menuMotion(),
	)
	m.ItemStyle(
		style.Padding(padRowY, padControlX),
		style.Radius(controlRadius),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Scale(0.98)),
		ui.Animate(trNav),
	)
	m.SeparatorStyle(style.Height(space1), style.Background(style.Transparent))
}

// valueSelect 是带 MD3E 弹出动画与旋转箭头的下拉选择器。
func valueSelect(selected *ui.Signal[string], options []string) ui.Element {
	open := ui.NewSignal(false)
	sel := ui.SelectBaseOpen(selected, open)
	el := sel.Trigger.Value(selected).Style(
		style.Direction(style.Horizontal),
		style.Align(style.Center),
		style.Justify(style.SpaceBetween),
		style.Gap(gapTight),
		style.Padding(padControlY, padControlX),
		style.MinHeight(minHeightControl),
		style.MaxWidth(280),
		style.Radius(controlRadius),
		style.Background(fillWell),
		style.BorderWidth(borderThin),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(stateHover), style.BorderColor(borderHover)),
		style.Focused(style.BorderColor(borderFocus)),
		style.Pressed(style.Scale(0.98)),
		ui.Animate(trButton),
	)
	el.Children(func() {
		ui.Text(selected).Style(
			style.SingleLine(true),
			style.MaxLines(1),
			style.Ellipsis("…"),
			textStyleBody(),
			style.Grow(1),
			style.MinWidth(0),
		)
		ui.Icon(iconChevron).Style(
			iconSize(iconSM),
			style.TextColor(textSecondary),
			style.Dynamic(func() style.Attr {
				if open.Get() {
					return style.Rotate(180)
				}
				return style.Rotate(0)
			}),
			ui.Animate(trButton),
		)
	})
	sel.Popup(func(panel ui.Element) {
		panel.Style(
			style.Direction(style.Vertical),
			style.MinWidth(160),
			style.MaxHeight(300),
			style.Overflow(style.Scroll),
			style.Padding(padPopover),
			style.Gap(segGap),
			style.Radius(popoverRadius),
			elevPopover(),
			menuMotion(),
		)
		for _, o := range options {
			opt := o
			sel.Item(opt).Label(opt).Style(
				style.Direction(style.Horizontal),
				style.Align(style.Center),
				style.Gap(gapTight),
				style.Padding(padRowY, padControlX),
				style.Radius(controlRadius),
				style.Hover(style.Background(stateHover)),
				style.Focused(style.Background(stateHover)),
				style.Pressed(style.Scale(0.98)),
				style.Dynamic(func() style.Attr {
					if selected.Get() == opt {
						return style.Of(style.Background(palSecondaryContainer), style.TextColor(palOnSecondaryContainer))
					}
					return style.Of()
				}),
				ui.Animate(trNav),
			).Children(func() {
				ui.Box().Style(iconSize(iconSM), style.Align(style.Center), style.Justify(style.Center)).Children(func() {
					ui.Show(func() bool { return selected.Get() == opt }, func() {
						ui.Icon(iconCheck).Style(iconSize(iconSM), style.TextColor(textAccent))
					})
				})
				ui.Text(opt).Style(textStyleBody(), style.SingleLine(true))
			})
		}
	})
	return el
}

// inputLook 是输入类控件的共享形状：胶囊、内陷填充、常态无描边，悬停才
// 出现 outlineVariant 细框，焦点 accent 细框。
func inputLook() style.Attr {
	return style.Of(
		style.Padding(padControlY, padPrimaryX),
		style.MinHeight(minHeightControl),
		style.Radius(pillRadius),
		style.Background(fillWell),
		style.BorderWidth(borderThin),
		style.BorderColor(style.Transparent),
		style.Hover(style.BorderColor(borderHover)),
		style.Focused(style.BorderColor(borderFocus)),
		ui.Animate(trEffect),
	)
}

// filledButton 是一页唯一的主操作：primary 底、onPrimary 字，全圆端，按下形变。
// 悬停 / 按下用主题的 stateAccentHover / stateAccentPressed（8% / 12% onPrimary 状态层）。
func filledButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(padRowY, padPrimaryX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(palPrimary),
		style.TextColor(palOnPrimary),
		style.BorderWidth(borderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(stateAccentHover)),
		style.Pressed(style.Background(stateAccentPressed), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	)
}

// tonalButton 是行内次级操作：secondary_container 底、onSecondaryContainer 字。
func tonalButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(padControlY, padPrimaryX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(palSecondaryContainer),
		style.TextColor(palOnSecondaryContainer),
		style.BorderWidth(borderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	)
}

// textButton 是弱操作：无底色、primary 字。
func textButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(padControlY, padControlX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(style.Transparent),
		style.TextColor(textAccent),
		style.BorderWidth(borderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	)
}

// cardMutedButton renders an always-clickable quiet action inside a card or
// list row: secondary text at rest to eliminate visual noise, smoothly
// lighting up to activeColor when its host card/row or itself is hovered.
func cardMutedButton(label string, cardHovered *ui.Signal[bool], activeColor func() style.Color) ui.Element {
	btnHovered := ui.NewSignal(false)
	return ui.Button(label).Style(
		style.Padding(padControlY, padControlX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(style.Transparent),
		style.TextColor(func() style.Color {
			if (cardHovered != nil && cardHovered.Get()) || btnHovered.Get() {
				return activeColor()
			}
			return textSecondary()
		}),
		style.BorderWidth(borderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	).OnHover(func(in bool) { btnHovered.Set(in) })
}

// dangerTextButton 是破坏性的弱操作：无底色、error 字。
func dangerTextButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(padControlY, padControlX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(style.Transparent),
		style.TextColor(textDanger),
		style.BorderWidth(borderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	)
}

// iconTextButton 是带前置图标的弱操作按钮（DESIGN.md 规定无纯图标按钮）。
func iconTextButton(icon func() *ui.SVG, label string, onClick func()) ui.Element {
	btn := ui.ButtonBase().Style(
		style.Padding(padControlY, padControlX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(style.Transparent),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(iconSize(iconSM), style.TextColor(textAccent))
			}
			ui.Text(label).Style(textStyleLabel(), style.TextColor(textAccent), style.NoWrap(true))
		})
	})
	return btn
}

// tonalIconButton 是带前置图标的次级 tonal 按钮。
func tonalIconButton(icon func() *ui.SVG, label string, onClick func()) ui.Element {
	btn := ui.ButtonBase().Style(
		style.Padding(padControlY, padPrimaryX),
		style.MinHeight(minHeightControl),
		style.Radius(buttonPillRadius),
		style.Background(palSecondaryContainer),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
		ui.Animate(trButton),
	).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(iconSize(iconSM), style.TextColor(palOnSecondaryContainer))
			}
			ui.Text(label).Style(textStyleLabel(), style.TextColor(palOnSecondaryContainer), style.NoWrap(true))
		})
	})
	return btn
}

// pageHeader 是全应用统一的页面标题栏：22px 粗体主标题、一句话说明与右侧动作区。
func pageHeader(title, subtitle string, right func()) {
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween), style.Gap(cardPadding), style.Padding(space0, space0, gapAtom, space0)).Children(func() {
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(gapAtom)).Children(func() {
			ui.Text(title).Style(textStylePageTitle())
			if subtitle != "" {
				ui.Text(subtitle).Style(textStyleBody(), style.TextColor(textSecondary))
			}
		})
		if right != nil {
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight), style.NoShrink(true)).Children(right)
		}
	})
}

// card is a surface with a border and a title row; cardFill is one that
// takes the height of its parent, for bodies that fill (a diff, an editor).
func card(title string, subtitle string, body func()) {
	cardSized(title, subtitle, false, body)
}

func cardFill(title string, subtitle string, body func()) {
	cardSized(title, subtitle, true, body)
}

func cardSized(title string, subtitle string, fill bool, body func()) {
	grow := style.Attr{}
	if fill {
		grow = style.Of(style.Grow(1), style.Height(style.Fill))
	}
	ui.Column().Style(style.Width(style.Fill), grow, style.Background(fillCard), style.Radius(cardRadius), style.Overflow(style.Clip)).Children(func() {
		bodyPad := style.Padding(cardPadding)
		if title != "" {
			ui.Row().Style(style.Width(style.Fill), style.Padding(cardPadding, cardPadding, gapTight, cardPadding), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
				ui.Column().Style(style.Gap(gapAtom)).Children(func() {
					ui.Text(title).Style(textStyleCardTitle())
					if subtitle != "" {
						ui.Text(subtitle).Style(textStyleLabelMuted())
					}
				})
			})
			bodyPad = style.Padding(gapAtom, cardPadding, cardPadding, cardPadding)
		}
		ui.Column().Style(style.Width(style.Fill), grow, bodyPad, style.Gap(rowGap)).Children(body)
	})
}

// listCard 是 MD3E 分段列表区段：标题落在画布上，下方行块以 2px 画布缝隙分隔，
// 外容器裁剪 cardRadius 圆角，彻底取消水平分隔线。
func listCard(title, subtitle string, rows func()) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapHeading)).Children(func() {
		if title != "" {
			ui.Column().Style(style.Width(style.Fill), style.Padding(space0, gapAtom, gapAtom, gapAtom), style.Gap(gapAtom)).Children(func() {
				ui.Text(title).Style(textStyleCardTitle())
				if subtitle != "" {
					ui.Text(subtitle).Style(textStyleLabelMuted())
				}
			})
		}
		ui.Column().Style(style.Width(style.Fill), style.Gap(segGap), style.Radius(cardRadius), style.Overflow(style.Clip)).Children(rows)
	})
}

// listRow 是 listCard 中的单行分段容器，最小高 44px、左右内边距 16px。
func listRow(last bool, body func()) { listRowHover(last, nil, body) }

// listRowHover 是带悬停回调的 listRow：调用点需要知道指针是否在本行
// 时（行内文档标记、行内操作显隐）传入 onHover。
func listRowHover(last bool, onHover func(bool), body func()) {
	_ = last
	row := ui.Row().Style(
		style.Width(style.Fill),
		style.MinHeight(minHeightRow),
		style.Padding(padRowY, padRowX),
		style.Align(style.Center),
		style.Gap(cardGap),
		style.Background(fillCard),
		style.Radius(segInnerRadius),
		style.Hover(style.Background(stateHover)),
		ui.Animate(trEffect),
	)
	if onHover != nil {
		row.OnHover(onHover)
	}
	row.Children(body)
}

// sectionTitle is a heading inside a page.
func sectionTitle(s string) {
	ui.Text(s).Style(textStyleSection())
}

// desc is a muted paragraph.
func desc(s string) {
	ui.Text(s).Style(textStyleBody(), style.TextColor(textSecondary))
}

// statTile is a small metric: label over a big value.
func statTile(icon *ui.SVG, label, value, note string) {
	statTileClickable(icon, label, value, note, nil)
}

// statTileClickable 是可点击跳转的指标卡片：有 onClick 时整卡可交互并带悬停反馈与右箭头提示。
func statTileClickable(icon *ui.SVG, label, value, note string, onClick func()) {
	body := func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				if icon != nil {
					ui.Icon(icon).Style(iconSize(iconSM), style.TextColor(textSecondary))
				}
				ui.Text(label).Style(textStyleLabelMuted(), style.Grow(1), style.SingleLine(true))
				if onClick != nil {
					ui.Icon(iconChevronRight()).Style(iconSize(iconSM), style.TextColor(textSecondary))
				}
			})
			ui.Text(value).Style(textStyleMetric(), style.SingleLine(true))
			if note != "" {
				ui.Text(note).Style(textStyleLabelMuted(), style.SingleLine(true))
			}
		})
	}
	if onClick == nil {
		ui.Column().Style(style.Grow(1), style.MinWidth(180), style.Padding(cardPadding), style.Background(fillCard), style.Radius(cardRadius), style.Overflow(style.Clip)).Children(body)
		return
	}
	btn := ui.ButtonBase().Style(
		style.Grow(1),
		style.MinWidth(180),
		style.Padding(cardPadding),
		style.Background(fillCard),
		style.Radius(cardRadius),
		style.Overflow(style.Clip),
		style.Hover(style.Background(stateHover), style.Shadow(shadowRaised), style.Translate(0, -1)),
		style.Pressed(style.Background(statePressed), style.Scale(0.985)),
		ui.Animate(trCard),
	).OnClick(onClick)
	btn.Children(body)
}

// kbdBadge 是键盘快捷键的小型键帽徽标，用于侧栏、弹窗与快捷键一览。
func kbdBadge(keys string) {
	ui.Text(keys).Style(
		textStyleCaption(),
		style.FontWeight(style.Medium),
		style.NoWrap(true),
		style.Padding(space0, padBadgeX),
		style.Radius(kbdRadius),
		style.Background(fillWell),
	)
}

// middleEllipsis 按字符数对长路径做中间省略（DESIGN.md 状态横条规范），
// 保留开头与末尾有辨识度的目录名，避免挤压右侧状态胶囊。
func middleEllipsis(s string, maxRunes int) string {
	runes := []rune(s)
	if maxRunes < 8 || len(runes) <= maxRunes {
		return s
	}
	head := (maxRunes - 1) / 2
	tail := maxRunes - 1 - head
	return string(runes[:head]) + "…" + string(runes[len(runes)-tail:])
}

// inlineBanner 是全应用统一的语义横幅（警告、错误、上下文解释、意图引导），
// 支持可选的右侧主动作按钮与关闭按钮。
func inlineBanner(tone, title, body, actionLabel string, onAction func(), onDismiss func()) {
	ui.Row().Style(
		style.Width(style.Fill),
		style.Align(style.Center),
		style.Gap(cardGap),
		style.Padding(padRowY, padRowX),
		style.Radius(cardRadius),
		style.Background(func() style.Color { return chipPair(tone)().bg }),
		fadeMotion(),
	).Children(func() {
		ic := iconAlert
		if tone == "ok" {
			ic = iconCheck
		} else if tone == "accent" {
			ic = iconZap
		}
		ui.Icon(ic).Style(iconSize(iconMD), style.TextColor(func() style.Color { return chipPair(tone)().fg }))
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(gapAtom)).Children(func() {
			if title != "" {
				ui.Text(title).Style(textStyleBodySemibold(), style.TextColor(func() style.Color { return chipPair(tone)().fg }))
			}
			if body != "" {
				ui.Text(body).Style(textStyleLabel(), style.TextColor(func() style.Color { return chipPair(tone)().fg }), style.Wrap(true))
			}
		})
		if actionLabel != "" && onAction != nil {
			ui.Button(actionLabel).Style(
				style.Padding(padControlY, padPrimaryX),
				style.Radius(buttonPillRadius),
				style.Background(style.Transparent),
				style.TextColor(func() style.Color { return chipPair(tone)().fg }),
				style.BorderWidth(borderNone),
				style.BorderColor(style.Transparent),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
				ui.Animate(trButton),
			).OnClick(onAction)
		}
		if onDismiss != nil {
			textButton("×").OnClick(onDismiss)
		}
	})
}

// chip is a small status pill; tone is "accent", "warn", "danger", "ok" or "".
// chip 的角色对按 tone 选，取色在属性求值时走 paletteOf，主题切换重算。
func chip(text, tone string) {
	ui.Text(text).Style(textStyleLabel(), style.NoWrap(true), style.Padding(padBadgeY, padBadgeX), style.Radius(pillRadius),
		style.TextColor(func() style.Color { return chipPair(tone)().fg }),
		style.Background(func() style.Color { return chipPair(tone)().bg }))
}

// clickableChip 是可点击的状态胶囊，用于顶部状态横条直达目标页面。
func clickableChip(text, tone string, onClick func()) {
	clickableChipTip(text, tone, "", onClick)
}

// clickableChipTip 是带自解释 Tooltip 的可点击状态胶囊。
func clickableChipTip(text, tone, tip string, onClick func()) {
	btn := ui.ButtonBase().Style(
		style.Padding(padBadgeY, padBadgeX),
		style.Radius(buttonPillRadius),
		style.Background(func() style.Color { return chipPair(tone)().bg }),
		style.Hover(style.Opacity(0.88)),
		style.Pressed(style.Radius(pressRadius), style.Scale(0.97)),
		ui.Animate(trButton),
	).OnClick(onClick)
	if tip != "" {
		btn.Tooltip(tip)
	}
	btn.Children(func() {
		ui.Text(text).Style(
			textStyleLabel(),
			style.NoWrap(true),
			style.TextColor(func() style.Color { return chipPair(tone)().fg }),
		)
	})
}

// boolStatusText 将布尔状态以通俗语言展示，替代面向新手不友好的 #t / #f。
func boolStatusText(on bool) string {
	if on {
		return "已开启"
	}
	return "已关闭"
}

type chipColors struct{ fg, bg style.Color }

// chipPair 按 tone 取角色对。Warning uses the secondary container:
// tertiary is reserved for success so a warning and a deployed badge
// never look alike.
func chipPair(tone string) func() chipColors {
	return func() chipColors {
		p := paletteOf()
		switch tone {
		case "accent":
			return chipColors{p.OnPrimaryContainer, p.PrimaryContainer}
		case "warn":
			return chipColors{p.OnWarningContainer, p.WarningContainer}
		case "danger":
			return chipColors{p.OnErrorContainer, p.ErrorContainer}
		case "ok":
			return chipColors{p.OnSuccessContainer, p.SuccessContainer}
		default:
			return chipColors{p.OnSurfaceVariant, p.SurfaceContainer}
		}
	}
}

// emptyState fills a page with an icon, a line and a hint.
func emptyState(icon *ui.SVG, title, hint string) {
	emptyStateAction(icon, title, hint, "", nil, "", nil)
}

// emptyStateAction 是可行动的空状态：除图标、主标题与解释文案外，提供 1–2 个直达下一步意图的按钮，
// 避免用户在空页面或空搜索结果前陷入死胡同。
func emptyStateAction(icon *ui.SVG, title, hint, primaryLabel string, onPrimary func(), secondaryLabel string, onSecondary func()) {
	ui.Column().Style(style.Width(style.Fill), style.Padding(padEmptyY, pagePadding), style.Align(style.Center), style.Justify(style.Center), style.Gap(cardGap)).Children(func() {
		if icon != nil {
			ui.Box().Style(
				style.Width(52),
				style.Height(52),
				style.Radius(pillRadius),
				style.Background(fillWell),
				style.Align(style.Center),
				style.Justify(style.Center),
			).Children(func() {
				ui.Icon(icon).Style(iconSize(iconLG), style.TextColor(textSecondary))
			})
		}
		ui.Text(title).Style(textStyleDialogTitle())
		if hint != "" {
			ui.Text(hint).Style(textStyleBody(), style.TextColor(textSecondary), style.Wrap(true))
		}
		if (primaryLabel != "" && onPrimary != nil) || (secondaryLabel != "" && onSecondary != nil) {
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight), style.Padding(gapTight, space0, space0, space0)).Children(func() {
				if primaryLabel != "" && onPrimary != nil {
					tonalButton(primaryLabel).OnClick(onPrimary)
				}
				if secondaryLabel != "" && onSecondary != nil {
					textButton(secondaryLabel).OnClick(onSecondary)
				}
			})
		}
	})
}

// kv is a two-column row: a muted key and a value.
func kv(key, value string) {
	ui.Row().Style(style.Width(style.Fill), style.Gap(cardGap), style.Align(style.Start)).Children(func() {
		ui.Text(key).Style(style.Width(140), style.TextColor(textSecondary))
		ui.Text(value).Style(style.Grow(1))
	})
}

// jobPanel is the bottom strip of the window: the running job, its state,
// a log view, and a cancel button. The log area is the unified logView
// (textview.go), which renders the job's line stream in a read-only
// editor: soft-wrapped, scrollable, following the tail. 行内容在
// Dynamic 里随作业数据重建；日志编辑器实例在 Shell 常驻，重建的只是
// 挂载点。
func (s *Shell) jobPanel() {
	cancel, canCancel := s.src.(interface{ Cancel(id string) })
	ui.Column().Style(style.Width(style.Fill), style.Background(fillRail)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Padding(padRowY, pagePadding), style.Align(style.Center), style.Gap(cardGap)).Children(func() {
			// 头部各控件挂载一次：状态图标、标题、详情、页签与操作都走
			// 绑定刷新，JobLines / 树快照事件只改内容，不重建按钮，
			// 悬停与按压缩放动画因此不会在事件到来时重头播放。
			ui.DynamicOn(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if j := s.currentJob(); j != nil {
					return j.State
				}
				return ""
			}, func(state string) {
				switch state {
				case "running":
					ui.Spinner()
				case "done":
					ui.Icon(iconCheck()).Style(iconSize(iconSM), style.TextColor(textSuccess))
				case "failed":
					ui.Icon(iconAlert()).Style(iconSize(iconSM), style.TextColor(textDanger))
				default:
					ui.Icon(iconClock()).Style(iconSize(iconSM), style.TextColor(textSecondary))
				}
			})
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if j := s.currentJob(); j != nil {
					return j.Title
				}
				return ""
			}).Style(style.FontWeight(style.Bold))
			ui.Show(func() bool {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				return j != nil && j.Detail != ""
			}, func() {
				ui.Text(func() string {
					_ = s.srcRev.Get()
					_ = s.job.Get()
					if j := s.currentJob(); j != nil {
						return j.Detail
					}
					return ""
				}).Style(textStyleLabelMuted(), style.SingleLine(true))
			})
			ui.Show(func() bool {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				return j != nil && j.Tree != nil
			}, func() {
				for _, tab := range []struct{ key, label string }{{"tree", "构建树"}, {"log", "日志"}} {
					key, label := tab.key, tab.label
					ui.Button(label).Style(
						style.MinHeight(minHeightControl),
						style.BorderWidth(borderNone),
						style.BorderColor(style.Transparent),
						style.Hover(style.Background(stateHover)),
						style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
						style.Dynamic(func() style.Attr {
							tab := s.jobTab.Get()
							if tab == key || (tab == "" && key == "tree") {
								return style.Of(
									style.Padding(padControlY, padPrimaryX),
									style.Radius(buttonPillRadius),
									style.Background(palSecondaryContainer),
									style.TextColor(palOnSecondaryContainer),
								)
							}
							return style.Of(
								style.Padding(padControlY, padPrimaryX),
								style.Radius(buttonPillRadius),
								style.Background(style.Transparent),
								style.TextColor(textAccent),
							)
						}),
						ui.Animate(trButton),
					).OnClick(func() { s.jobTab.Set(key) })
				}
			})
			ui.Row().Style(style.Grow(1))
			ui.DynamicOn(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				switch {
				case j == nil:
					return ""
				case j.State == "running" && canCancel:
					return "cancel"
				case j.State != "running":
					return "close"
				}
				return ""
			}, func(action string) {
				switch action {
				case "cancel":
					textButton(locales.ActionCancel()).OnClick(func() {
						if j := s.currentJob(); j != nil {
							cancel.Cancel(j.ID)
						}
					})
				case "close":
					btn := textButton("关闭").OnClick(func() {
						j := s.currentJob()
						if j == nil {
							return
						}
						if j.ID != "" {
							s.jobDismissedID.Set(j.ID)
						} else {
							s.job.Set(nil)
						}
					})
					btn.Tooltip("隐藏已结束的作业面板（Ctrl+J 可重新打开）")
				}
			})
			textButton(func() string {
				if s.jobOpen.Get() {
					return locales.JobHide()
				}
				return locales.JobShow()
			}).OnClick(func() {
				s.jobOpen.Set(!s.jobOpen.Peek())
			})
		})
		// 失败必须被看见，也要说清下一步看哪里：构建失败的树点名失败的派生物
		// 与它们的 Guix 构建日志（原因在那份日志里），其余作业的错误就是最后
		// 一行；作业自己的完整输出另给一行路径。
		ui.DynamicOn(func() jobFailureView {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			j := s.currentJob()
			if j == nil || j.State != "failed" {
				return jobFailureView{}
			}
			return jobFailure(j)
		}, func(v jobFailureView) {
			if v.title == "" {
				return
			}
			var onCopy func()
			if v.clipboard != "" {
				onCopy = func() {
					if err := copyText(v.clipboard); err != nil {
						s.toastError(locales.JobCopyFailed(), err.Error())
						return
					}
					s.toastInfo(locales.JobLogCopied(), "")
				}
			}
			ui.Box().Style(style.Width(style.Fill), style.Padding(space0, pagePadding, gapTight, pagePadding)).Children(func() {
				inlineBanner("danger", v.title, v.body, locales.JobCopyLog(), onCopy, nil)
			})
		})
		ui.Show(func() bool { return s.jobOpen.Get() }, func() {
			ui.Box().Style(style.Width(style.Fill), style.NoShrink(true), style.Padding(space0, pagePadding, padInset, pagePadding), expandMotion(),
				style.Dynamic(func() style.Attr {
					_ = s.srcRev.Get()
					_ = s.job.Get()
					_ = s.jobTab.Get()
					if j := s.currentJob(); j != nil && j.Tree != nil && s.jobTab.Peek() != "log" {
						return style.Height(280)
					}
					return style.Height(220)
				}),
			).Children(func() {
				ui.Box().Style(style.Width(style.Fill), style.Height(style.Fill), style.Radius(wellRadius), style.Background(fillWell), style.Padding(padRowY, padInset)).Children(func() {
					ui.DynamicOn(func() string {
						_ = s.srcRev.Get()
						_ = s.job.Get()
						_ = s.jobTab.Get()
						if j := s.currentJob(); j != nil && j.Tree != nil && s.jobTab.Peek() != "log" {
							return "tree"
						}
						return "log"
					}, func(key string) {
						if key == "tree" {
							s.jobTreeView()
							return
						}
						s.viewLog()
					})
				})
			})
		})
	})
}

// relativeTime is a compact "3 分钟前" for the UI.
func relativeTime(t time.Time, now time.Time) string {
	d := now.Sub(t)
	switch {
	case d < time.Minute:
		return locales.JustNow()
	case d < time.Hour:
		return locales.MinutesAgo(int(d.Minutes()))
	case d < 24*time.Hour:
		return locales.HoursAgo(int(d.Hours()))
	default:
		return t.Format("2006-01-02 15:04")
	}
}

func bytesString(n uint64) string {
	const unit = 1024
	if n < unit {
		return fmt.Sprintf("%d B", n)
	}
	div, exp := uint64(unit), 0
	for m := n / unit; m >= unit; m /= unit {
		div *= unit
		exp++
	}
	return fmt.Sprintf("%.1f %cB", float64(n)/float64(div), "KMGTPE"[exp])
}

// JobLine is a job as the panel shows it; it mirrors app.Job but keeps
// the lines for display. ID identifies the line stream for the log
// view: empty for the fake jobs page actions start, keyed by title.
// LogPath is the job's whole log; the failed nodes of Tree each carry
// their own Guix build log.
type JobLine struct {
	ID       string
	Title    string
	State    string
	Detail   string
	Lines    []string
	LinesSeq uint64
	Tree     *buildtree.Snapshot // 构建作业的树快照，nil 为普通作业
	LogPath  string
}

// jobFailureView 是失败作业横幅的内容。title 为空即没有横幅：没有失败
// 的作业。clipboard 是「复制日志路径」放进剪贴板的文本，空则不出该按钮。
type jobFailureView struct {
	title, body, clipboard string
}

// jobFailure 算出失败作业横幅的内容。构建失败的树点名失败的派生物与
// 它们的 Guix 构建日志，剪贴板收的是那些路径；其余作业的错误就是最后
// 一行，剪贴板收作业完整日志的路径。
func jobFailure(j *JobLine) jobFailureView {
	v := jobFailureView{title: strings.TrimPrefix(j.Detail, "! ")}
	if v.title == "" {
		v.title = locales.JobFailed()
	}
	var buildLogs []string
	if failed := failedBuilds(j.Tree); len(failed) > 0 {
		v.title = locales.JobBuildFailed()
		for _, n := range failed {
			v.body += n.Name + "\n"
			if n.LogFile == "" {
				v.body += locales.JobBuildLogMissing() + "\n"
				continue
			}
			v.body += locales.JobBuildLogAt(n.LogFile) + "\n"
			buildLogs = append(buildLogs, n.LogFile)
		}
	}
	if j.LogPath != "" {
		v.body += locales.JobFullLogAt(j.LogPath) + "\n"
	}
	switch {
	case len(buildLogs) > 0:
		v.clipboard = strings.Join(buildLogs, "\n")
	case j.LogPath != "":
		v.clipboard = j.LogPath
	}
	v.body = strings.TrimSuffix(v.body, "\n")
	return v
}

// failedBuilds 是构建树里失败的派生物，按名字排序：map 的迭代顺序不稳
// 定，横幅的内容不能随帧抖动。
func failedBuilds(tree *buildtree.Snapshot) []buildtree.NodeView {
	if tree == nil {
		return nil
	}
	var out []buildtree.NodeView
	for _, n := range tree.Nodes {
		if n.Status == buildtree.Failed {
			out = append(out, n)
		}
	}
	slices.SortFunc(out, func(a, b buildtree.NodeView) int { return strings.Compare(a.Name, b.Name) })
	return out
}

// prefRow 是偏好行的实体容器：确定高度、左右内边距与底部分隔线，
// 标签列固定宽，控件区在行内垂直居中。设计依据 DESIGN.md「偏好行」一节：
// 标签与控件的对应关系由同一个行容器保证，不再依赖视觉漂移。
func prefRow(last bool, label string, subtitle string, control func()) {
	prefRowLayout(last, label, subtitle, false, nil, control)
}

// prefRowCompact renders a preference row whose control is narrow (switch,
// stepper, segmented select, compact value pill + action) so the label and
// description column can expand cleanly without cramping.
func prefRowCompact(last bool, label string, subtitle string, control func()) {
	prefRowLayout(last, label, subtitle, true, nil, control)
}

// prefRowDoc 是带可选文档入口的偏好行：当 onDoc 非空时在标签旁显示轻量
// 「说明」入口，点击即可在右侧文档抽屉打开对应章节。
func prefRowDoc(last bool, label string, subtitle string, onDoc func(), control func()) {
	prefRowLayout(last, label, subtitle, false, onDoc, control)
}

// prefRowDocCompact combines prefRowCompact with an inline documentation trigger.
func prefRowDocCompact(last bool, label string, subtitle string, onDoc func(), control func()) {
	prefRowLayout(last, label, subtitle, true, onDoc, control)
}

func prefRowLayout(last bool, label, subtitle string, compactControl bool, onDoc func(), control func()) {
	_ = last
	labelColStyle := style.Of(style.Width(prefLabelWidth), style.NoShrink(true), style.MinHeight(24), style.AlignSelf(style.Center), style.Gap(gapAtom))
	controlColStyle := style.Of(style.Grow(1), style.MinWidth(0), style.Align(style.End), style.AlignSelf(style.Center))
	switch {
	case compactControl:
		labelColStyle = style.Of(style.Grow(1), style.MinWidth(prefLabelWidth), style.MinHeight(24), style.AlignSelf(style.Center), style.Gap(gapAtom))
		controlColStyle = style.Of(style.NoShrink(true), style.Align(style.End), style.AlignSelf(style.Center))
	case subtitle != "":
		labelColStyle = style.Of(style.Grow(1), style.MinWidth(prefLabelWidth), style.MinHeight(24), style.AlignSelf(style.Center), style.Gap(gapAtom))
		controlColStyle = style.Of(style.Grow(1), style.MinWidth(prefControlMinWidth), style.MaxWidth(prefControlMaxWidth), style.Align(style.End), style.AlignSelf(style.Center))
	}
	ui.Row().Style(
		style.Width(style.Fill),
		style.MinHeight(minHeightRow),
		style.Padding(padInset, padRowX),
		style.Align(style.Center),
		style.Gap(cardGap),
		style.Background(fillCard),
		style.Radius(segInnerRadius),
		style.Hover(style.Background(stateHover)),
		ui.Animate(trEffect),
	).Children(func() {
		ui.Column().Style(labelColStyle).Children(func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
				ui.Text(label).Style(textStyleBodySemibold(), style.SingleLine(true))
				if onDoc != nil {
					btn := ui.ButtonBase().Style(
						style.Padding(space0, padBadgeX),
						style.Radius(buttonPillRadius),
						style.Background(fillTint),
						style.Hover(style.Background(stateSelected)),
						style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
						ui.Animate(trButton),
					).OnClick(onDoc)
					btn.Children(func() {
						ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
							ui.Icon(iconHelp()).Style(iconSize(iconXS), style.TextColor(textAccent))
							ui.Text("文档").Style(textStyleCaption(), style.TextColor(textAccent), style.NoWrap(true))
						})
					})
				}
			})
			if subtitle != "" {
				ui.Text(subtitle).Style(textStyleCaption(), style.MaxLines(3), style.Ellipsis("…"))
			}
		})
		// 控件区是列不是行：列宽被父行约束，内部的 FillWidth 子元素
		// 自然封顶；AlignItems(End) 让天然窄的控件（开关、按钮）右对齐。
		ui.Column().Style(controlColStyle).Children(control)
	})
}

// prefGroup 是一组偏好行的 MD3E 分段容器：标题落在画布上，行块之间用
// 2px 画布缝隙隔开并由外层裁剪 cardRadius，彻底取消水平分隔线。
func prefGroup(title string, rows func()) {
	prefGroupRadius(title, cardRadius, rows)
}

// prefGroupNested 是内嵌在展开卡片（如服务配置展开画布）里的偏好组，外角缩至
// controlRadius（8px）以维持「卡片 16px > 内嵌画布 12px > 偏好组 8px > 行内角 4px」递减。
func prefGroupNested(title string, rows func()) {
	prefGroupRadius(title, controlRadius, rows)
}

func prefGroupRadius(title string, outerRadius float32, rows func()) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapHeading)).Children(func() {
		if title != "" {
			ui.Text(title).Style(textStyleCaptionStrong(), style.Padding(space0, space0, space0, gapAtom))
		}
		ui.Column().Style(style.Width(style.Fill), style.Gap(segGap), style.Radius(outerRadius), style.Overflow(style.Clip)).Children(rows)
	})
}

// fieldValueKind 从词法推断字段值的形态：字符串字面、符号引用、gexp、
// 数字或布尔。它只决定编辑入口的形态，不影响写入语义——符号引用与 gexp
// 不能当字符串改写（I-18 的机器引用陷阱的通用形式）。
func fieldValueKind(value string) string {
	v := strings.TrimSpace(value)
	switch {
	case strings.HasPrefix(v, "#~") || strings.HasPrefix(v, "#$"):
		return "gexp"
	case strings.HasPrefix(v, "\""):
		return "string"
	case v == "#t" || v == "#f" || v == "#true" || v == "#false":
		return "bool"
	case len(v) > 0 && (v[0] >= '0' && v[0] <= '9' || v[0] == '-' || v[0] == '+'):
		return "number"
	case v == "":
		return "string"
	default:
		// 模型给出的字符串已剥引号。裸 token（无空白无括号，Scheme 符号
		// 字符集）才按符号引用对待；含空白的散文是字符串值。
		for _, r := range v {
			if r == ' ' || r == '\t' || r == '\n' || r == '(' || r == ')' {
				return "string"
			}
		}
		return "symbol"
	}
}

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
