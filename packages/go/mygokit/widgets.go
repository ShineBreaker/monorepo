// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package mygokit

import (
	"fmt"
	"math"
	"strconv"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// StyleDialog 统一配置所有模态对话框的背景遮罩、视口边距、卡片底色、阴影、圆角与弹簧动效。
// 面板宽度采用 Fill + MaxWidth，高度封顶于视口内：常规窗口保持上限宽，窄窗口自动收缩不溢出。
func StyleDialog(backdrop, panel ui.Element, maxWidth float32, extra ...style.Attr) {
	backdrop.Style(style.Padding(PagePadding), style.Background(PalScrim), style.ZIndex(ZLayerDialog))
	attrs := make([]style.Attr, 0, 9+len(extra))
	attrs = append(attrs,
		style.Width(style.Fill),
		style.MaxWidth(maxWidth),
		style.MaxHeight(style.Fill),
		style.Padding(PadDialog),
		style.Gap(CardGap),
		style.Radius(DialogRadius),
		ElevDialog(),
		DialogMotion(),
	)
	attrs = append(attrs, extra...)
	panel.Style(attrs...)
}

// StyleFluidDialog 配置可随窗口与内容自适应伸展的宽模态（代码预览、片段编辑、向导等）：
// 在不超过 (maxW, maxH) 的前提下尽量铺开视口剩余空间，小窗口时随 backdrop 边距平滑收缩。
func StyleFluidDialog(backdrop, panel ui.Element, maxW, maxH float32, extra ...style.Attr) {
	attrs := make([]style.Attr, 0, 2+len(extra))
	attrs = append(attrs, style.Height(style.Fill), style.MaxHeight(maxH))
	attrs = append(attrs, extra...)
	StyleDialog(backdrop, panel, maxW, attrs...)
}

// CodeDialogPreferredSize 根据代码或纯文本的行宽（含 CJK 双列宽与制表符）与行数估算最舒适的弹窗上限尺寸。
func CodeDialogPreferredSize(text string, extraChromeHeight float32) (maxW, maxH float32) {
	lines := strings.Split(text, "\n")
	maxCols := 0
	for _, line := range lines {
		if cols := DisplayColumns(line); cols > maxCols {
			maxCols = cols
		}
	}
	wantW := float32(maxCols+8)*9.6 + 184
	wantH := float32(len(lines)+4)*22 + extraChromeHeight
	return ClampFloat32(wantW, DialogCodeMinWidth, DialogCodeMaxWidth),
		ClampFloat32(wantH, DialogCodeMinHeight, DialogCodeMaxHeight)
}

func DisplayColumns(line string) int {
	col := 0
	for _, r := range line {
		switch {
		case r == '\t':
			col += 4 - col%4
		case r == '\r':
			continue
		case IsWideRune(r):
			col += 2
		default:
			col++
		}
	}
	return col
}

func IsWideRune(r rune) bool {
	return (r >= 0x1100 && r <= 0x115F) ||
		(r >= 0x2E80 && r <= 0xA4CF) ||
		(r >= 0xAC00 && r <= 0xD7A3) ||
		(r >= 0xF900 && r <= 0xFAFF) ||
		(r >= 0xFE10 && r <= 0xFE6F) ||
		(r >= 0xFF00 && r <= 0xFF60) ||
		(r >= 0xFFE0 && r <= 0xFFE6) ||
		r >= 0x20000
}

func ClampFloat32(v, lo, hi float32) float32 {
	if v < lo {
		return lo
	}
	if v > hi {
		return hi
	}
	return v
}

// EditFrame 给行内编辑的输入控件画出形状：内陷填充、无描边，焦点时才出现
// accent 边框。平时靠填充与正文区分，不靠线；边框宽度恒为 1px，聚焦不跳动。
func EditFrame(e ui.Element) ui.Element {
	return e.Style(style.Padding(PadControlY, PadControlX), style.Radius(WellRadius), style.Background(FillWell), style.BorderWidth(BorderThin), style.BorderColor(style.Transparent), style.Focused(style.BorderColor(BorderFocus)), ui.Animate(TrEffect))
}

// InlineEditInput 是行内编辑单行输入框：直接使用 EditFrame 圆角，避免
// ValueInput 胶囊与 EditFrame 圆角的双重样式覆盖。
func InlineEditInput(v *ui.Signal[string]) *ui.TextInputElement {
	ti := ui.TextInput(v)
	ti.Element = EditFrame(ti.Element).Style(style.MinHeight(MinHeightControl))
	return ti
}

// OnSubmitSafe guards Enter submission against active CJK/IME preedit
// composition (MyGo editKey invokes submit without checking ed.composing).
func OnSubmitSafe(ti *ui.TextInputElement, fn func()) *ui.TextInputElement {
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

// ValueInput 是标准单行输入框：胶囊形、内陷填充、无描边。返回带类型的
// 元素，Placeholder、Password、OnSubmit 等仍可链式调用。
func ValueInput(v *ui.Signal[string]) *ui.TextInputElement {
	ti := ui.TextInput(v)
	ti.Element = ti.Element.Style(InputLook())
	return ti
}

// NumberStepper 是偏好行的数字控件：胶囊底栏内「− 值 ＋」三段，可直接
// 输入。mygo 的 NumberInput 自带 6px 方框描边与全站胶囊形状不一致。
func NumberStepper(value *ui.Signal[float64], lo, hi, step float64, onChange func(float64)) {
	clamp := func(v float64) float64 { return math.Max(lo, math.Min(hi, v)) }
	draft := ui.NewSignal(NumText(value.Peek()))
	ui.Watch(value.Get, func(v, _ float64) { draft.Set(NumText(v)) })
	step_ := func(delta float64) {
		v := clamp(value.Peek() + delta)
		if v != value.Peek() {
			value.Set(v)
			onChange(v)
		}
	}
	round := func(glyph, tip string, onClick func()) {
		btn := ui.ButtonBase().Label(tip).Tooltip(tip).Style(
			style.MinWidth(MinHeightControl),
			style.MinHeight(MinHeightControl),
			style.Align(style.Center),
			style.Justify(style.Center),
			style.Padding(PadControlY, GapTight),
			style.Radius(ButtonPillRadius),
			style.Hover(style.Background(StateHover)),
			style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
			ui.Animate(TrButton),
		).OnClick(onClick)
		btn.Children(func() {
			ui.Text(glyph).Style(TextStyleBodyMedium(), style.TextColor(TextSecondary))
		})
	}
	ui.Row().Style(style.Align(style.Center), style.Gap(GapAtom), style.Padding(Space0, PadControlY), style.Radius(PillRadius), style.Background(FillWell)).Children(func() {
		round("−", "减少", func() { step_(-step) })
		ti := ui.TextInput(draft)
		ti.Style(style.Width(48), style.MinHeight(MinHeightControl), style.Padding(Space0), style.Radius(ControlRadius), style.Background(style.Transparent), style.BorderWidth(BorderNone), style.TextAlign(style.Center), TabularNums())
		OnSubmitSafe(ti, func() {
			v, err := strconv.ParseFloat(strings.TrimSpace(draft.Peek()), 64)
			if err != nil {
				draft.Set(NumText(value.Peek()))
				return
			}
			v = clamp(v)
			draft.Set(NumText(v))
			if v != value.Peek() {
				value.Set(v)
				onChange(v)
			}
		})
		round("+", "增加", func() { step_(step) })
	})
}

func NumText(v float64) string { return strconv.FormatFloat(v, 'f', -1, 64) }

// SegmentedSelect renders 2..5 mutually exclusive options inline as an MD3E
// segmented control (docs/DESIGN.md §7).
func SegmentedSelect(selected *ui.Signal[string], options []string, onChange func(string)) ui.Element {
	row := ui.Row().Role(ui.RoleTabList).Style(
		style.Align(style.Center),
		style.Gap(SegGap),
		style.Padding(PadControlY),
		style.Radius(PillRadius),
		style.Background(FillWell),
		style.NoShrink(true),
	)
	row.Children(func() {
		for _, opt := range options {
			o := opt
			active := func() bool { return selected.Get() == o }
			btn := ui.ButtonBase().Role(ui.RoleTab).Style(
				style.MinHeight(MinHeightControl),
				style.Padding(PadControlY, PadControlX),
				style.Radius(PillRadius),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Background(func() style.Color {
					if active() {
						return PalSecondaryContainer()
					}
					return style.Transparent
				}),
				style.Hover(style.Background(StateHover)),
				style.Pressed(style.Radius(PressRadius), style.Scale(0.97)),
				ui.Animate(TrButton),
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
					TextStyleLabel(),
					style.NoWrap(true),
					style.FontWeight(style.Medium),
					style.TextColor(func() style.Color {
						if active() {
							return PalOnSecondaryContainer()
						}
						return TextSecondary()
					}),
				)
			})
		}
	})
	return row
}

// LoadingButton renders a tonal or filled button with locked width during
// loading: the label stays in layout transparently while a spinner overlays the
// center, preventing adjacent buttons from shifting (docs/DESIGN.md §9).
func LoadingButton(label string, filled bool, busy func() bool, disabled func() bool, onClick func()) ui.Element {
	bg := PalSecondaryContainer
	fg := PalOnSecondaryContainer
	hov := StateHover
	prs := StatePressed
	if filled {
		bg = PalPrimary
		fg = PalOnPrimary
		hov = StateAccentHover
		prs = StateAccentPressed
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
		style.MinHeight(MinHeightControl),
		style.Padding(PadControlY, PadPrimaryX),
		style.Radius(ButtonPillRadius),
		style.Background(bg),
		style.Align(style.Center),
		style.Justify(style.Center),
		style.Hover(style.Background(hov)),
		style.Pressed(style.Background(prs), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	).OnClick(func() {
		if !isBusy() && onClick != nil {
			onClick()
		}
	})
	btn.Children(func() {
		ui.Text(label).Style(
			TextStyleLabel(),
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
				style.Left(Space0),
				style.Top(Space0),
				style.Right(Space0),
				style.Bottom(Space0),
				style.Align(style.Center),
				style.Justify(style.Center),
			).Children(func() {
				ui.Spinner()
			})
		})
	})
	return btn
}

// DestructiveFilledButton is reserved exclusively for irreversible confirmation
// modals (docs/DESIGN.md §10), never for inline row actions.
func DestructiveFilledButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(PadRowY, PadPrimaryX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(PalError),
		style.TextColor(PalOnError),
		style.BorderWidth(BorderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Opacity(0.92)),
		style.Pressed(style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	)
}

// ConfirmDialog renders a unified MD3E modal confirmation dialog with
// bottom-right [Cancel left] [Confirm right]. For destructive operations the
// confirm button uses DestructiveFilledButton and Cancel receives default focus
// so pressing Enter cannot accidentally destroy data (docs/DESIGN.md §10).
func ConfirmDialog(open *ui.Signal[bool], title, message func() string, cancelLabel, confirmLabel string, destructive bool, onConfirm func()) {
	ui.DialogBase(open, func(backdrop, panel ui.Element) {
		StyleDialog(backdrop, panel, 460)
		ui.Text(title).Style(TextStyleDialogTitle())
		ui.Text(message).Style(TextStyleBody(), style.TextColor(TextSecondary), style.Wrap(true))
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Align(style.Center), style.Gap(GapTight), style.Padding(GapTight, Space0, Space0, Space0)).Children(func() {
			cancelBtn := TextButton(cancelLabel).OnClick(func() {
				open.Set(false)
			})
			if destructive {
				cancelBtn.AutoFocus()
				DestructiveFilledButton(confirmLabel).OnClick(func() {
					open.Set(false)
					if onConfirm != nil {
						onConfirm()
					}
				})
			} else {
				confirmBtn := FilledButton(confirmLabel).OnClick(func() {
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

// StyleMenu 给 PopoverMenuButton 菜单加 MD3E 卡片浮层与弹出动画。
// Menu.Style 通过 baseStyle 合入，颜色必须走 theme.go 的静态常量别名。
func StyleMenu(m *ui.Menu) {
	m.Style(
		style.Padding(PadPopover),
		style.Gap(SegGap),
		style.Radius(PopoverRadius),
		style.Background(ColorOverlayBg),
		style.BorderWidth(BorderThin),
		style.BorderColor(BorderHover),
		style.Shadow(ShadowPopover),
		MenuMotion(),
	)
	m.ItemStyle(
		style.Padding(PadRowY, PadControlX),
		style.Radius(ControlRadius),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Scale(0.98)),
		ui.Animate(TrNav),
	)
	m.SeparatorStyle(style.Height(Space1), style.Background(style.Transparent))
}

// ValueSelect 是带 MD3E 弹出动画与旋转箭头的下拉选择器。
func ValueSelect(selected *ui.Signal[string], options []string) ui.Element {
	open := ui.NewSignal(false)
	sel := ui.SelectBaseOpen(selected, open)
	el := sel.Trigger.Value(selected).Style(
		style.Direction(style.Horizontal),
		style.Align(style.Center),
		style.Justify(style.SpaceBetween),
		style.Gap(GapTight),
		style.Padding(PadControlY, PadControlX),
		style.MinHeight(MinHeightControl),
		style.MaxWidth(280),
		style.Radius(ControlRadius),
		style.Background(FillWell),
		style.BorderWidth(BorderThin),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(StateHover), style.BorderColor(BorderHover)),
		style.Focused(style.BorderColor(BorderFocus)),
		style.Pressed(style.Scale(0.98)),
		ui.Animate(TrButton),
	)
	el.Children(func() {
		ui.Text(selected).Style(
			style.SingleLine(true),
			style.MaxLines(1),
			style.Ellipsis("…"),
			TextStyleBody(),
			style.Grow(1),
			style.MinWidth(0),
		)
		ui.Icon(IconChevron).Style(
			IconSize(IconSM),
			style.TextColor(TextSecondary),
			style.Dynamic(func() style.Attr {
				if open.Get() {
					return style.Rotate(180)
				}
				return style.Rotate(0)
			}),
			ui.Animate(TrButton),
		)
	})
	sel.Popup(func(panel ui.Element) {
		panel.Style(
			style.Direction(style.Vertical),
			style.MinWidth(160),
			style.MaxHeight(300),
			style.Overflow(style.Scroll),
			style.Padding(PadPopover),
			style.Gap(SegGap),
			style.Radius(PopoverRadius),
			ElevPopover(),
			MenuMotion(),
		)
		for _, o := range options {
			opt := o
			sel.Item(opt).Label(opt).Style(
				style.Direction(style.Horizontal),
				style.Align(style.Center),
				style.Gap(GapTight),
				style.Padding(PadRowY, PadControlX),
				style.Radius(ControlRadius),
				style.Hover(style.Background(StateHover)),
				style.Focused(style.Background(StateHover)),
				style.Pressed(style.Scale(0.98)),
				style.Dynamic(func() style.Attr {
					if selected.Get() == opt {
						return style.Of(style.Background(PalSecondaryContainer), style.TextColor(PalOnSecondaryContainer))
					}
					return style.Of()
				}),
				ui.Animate(TrNav),
			).Children(func() {
				ui.Box().Style(IconSize(IconSM), style.Align(style.Center), style.Justify(style.Center)).Children(func() {
					ui.Show(func() bool { return selected.Get() == opt }, func() {
						ui.Icon(IconCheck).Style(IconSize(IconSM), style.TextColor(TextAccent))
					})
				})
				ui.Text(opt).Style(TextStyleBody(), style.SingleLine(true))
			})
		}
	})
	return el
}

// InputLook 是输入类控件的共享形状：胶囊、内陷填充、常态无描边，悬停才
// 出现 outlineVariant 细框，焦点 accent 细框。
func InputLook() style.Attr {
	return style.Of(
		style.Padding(PadControlY, PadPrimaryX),
		style.MinHeight(MinHeightControl),
		style.Radius(PillRadius),
		style.Background(FillWell),
		style.BorderWidth(BorderThin),
		style.BorderColor(style.Transparent),
		style.Hover(style.BorderColor(BorderHover)),
		style.Focused(style.BorderColor(BorderFocus)),
		ui.Animate(TrEffect),
	)
}

// FilledButton 是一页唯一的主操作：primary 底、onPrimary 字，全圆端，按下形变。
// 悬停 / 按下用主题的 StateAccentHover / StateAccentPressed（8% / 12% onPrimary 状态层）。
func FilledButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(PadRowY, PadPrimaryX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(PalPrimary),
		style.TextColor(PalOnPrimary),
		style.BorderWidth(BorderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(StateAccentHover)),
		style.Pressed(style.Background(StateAccentPressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	)
}

// TonalButton 是行内次级操作：secondary_container 底、onSecondaryContainer 字。
func TonalButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(PadControlY, PadPrimaryX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(PalSecondaryContainer),
		style.TextColor(PalOnSecondaryContainer),
		style.BorderWidth(BorderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	)
}

// TextButton 是弱操作：无底色、primary 字。
func TextButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(PadControlY, PadControlX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(style.Transparent),
		style.TextColor(TextAccent),
		style.BorderWidth(BorderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	)
}

// CardMutedButton renders an always-clickable quiet action inside a Card or
// list row: secondary text at rest to eliminate visual noise, smoothly
// lighting up to activeColor when its host Card/row or itself is hovered.
func CardMutedButton(label string, cardHovered *ui.Signal[bool], activeColor func() style.Color) ui.Element {
	btnHovered := ui.NewSignal(false)
	return ui.Button(label).Style(
		style.Padding(PadControlY, PadControlX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(style.Transparent),
		style.TextColor(func() style.Color {
			if (cardHovered != nil && cardHovered.Get()) || btnHovered.Get() {
				return activeColor()
			}
			return TextSecondary()
		}),
		style.BorderWidth(BorderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	).OnHover(func(in bool) { btnHovered.Set(in) })
}

// CardMutedIconButton 是带前置图标的常态静默按钮：静息态为 TextSecondary，
// 悬停宿主行/卡片或自身时点亮 activeColor，避免静息屏满眼亮蓝按钮抢焦。
func CardMutedIconButton(icon func() *ui.SVG, label string, cardHovered *ui.Signal[bool], activeColor func() style.Color, onClick func()) ui.Element {
	btnHovered := ui.NewSignal(false)
	colorFn := func() style.Color {
		if (cardHovered != nil && cardHovered.Get()) || btnHovered.Get() {
			return activeColor()
		}
		return TextSecondary()
	}
	btn := ui.ButtonBase().Label(label).Style(
		style.Padding(PadControlY, PadControlX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(style.Transparent),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	).OnHover(func(in bool) { btnHovered.Set(in) }).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(GapAtom)).Children(func() {
			ui.Icon(icon).Style(IconSize(IconSM), style.TextColor(colorFn))
			ui.Text(label).Style(TextStyleLabel(), style.TextColor(colorFn), style.NoWrap(true))
		})
	})
	return btn
}

// DangerTextButton 是破坏性的弱操作：无底色、error 字。
func DangerTextButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(
		style.Padding(PadControlY, PadControlX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(style.Transparent),
		style.TextColor(TextDanger),
		style.BorderWidth(BorderNone),
		style.BorderColor(style.Transparent),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	)
}

// IconTextButton 是带前置图标的弱操作按钮（DESIGN.md 规定无纯图标按钮）。
func IconTextButton(icon func() *ui.SVG, label string, onClick func()) ui.Element {
	btn := ui.ButtonBase().Style(
		style.Padding(PadControlY, PadControlX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(style.Transparent),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(GapAtom)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(IconSize(IconSM), style.TextColor(TextAccent))
			}
			ui.Text(label).Style(TextStyleLabel(), style.TextColor(TextAccent), style.NoWrap(true))
		})
	})
	return btn
}

// TonalIconButton 是带前置图标的次级 tonal 按钮。
func TonalIconButton(icon func() *ui.SVG, label string, onClick func()) ui.Element {
	btn := ui.ButtonBase().Style(
		style.Padding(PadControlY, PadPrimaryX),
		style.MinHeight(MinHeightControl),
		style.Radius(ButtonPillRadius),
		style.Background(PalSecondaryContainer),
		style.Hover(style.Background(StateHover)),
		style.Pressed(style.Background(StatePressed), style.Radius(PressRadius), style.Scale(0.96)),
		ui.Animate(TrButton),
	).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(GapAtom)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(IconSize(IconSM), style.TextColor(PalOnSecondaryContainer))
			}
			ui.Text(label).Style(TextStyleLabel(), style.TextColor(PalOnSecondaryContainer), style.NoWrap(true))
		})
	})
	return btn
}

// PageHeader 是全应用统一的页面标题栏：22px 粗体主标题、一句话说明与右侧动作区。
func PageHeader(title, subtitle string, right func()) {
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween), style.Gap(CardPadding), style.Padding(Space0, Space0, GapAtom, Space0)).Children(func() {
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(GapAtom)).Children(func() {
			ui.Text(title).Style(TextStylePageTitle())
			if subtitle != "" {
				ui.Text(subtitle).Style(TextStyleBody(), style.TextColor(TextSecondary))
			}
		})
		if right != nil {
			ui.Row().Style(style.Align(style.Center), style.Gap(GapTight), style.NoShrink(true)).Children(right)
		}
	})
}

// Card is a surface with a border and a title row; CardFill is one that
// takes the height of its parent, for bodies that fill (a diff, an editor).
func Card(title string, subtitle string, body func()) {
	CardSized(title, subtitle, false, body)
}

func CardFill(title string, subtitle string, body func()) {
	CardSized(title, subtitle, true, body)
}

func CardSized(title string, subtitle string, fill bool, body func()) {
	grow := style.Attr{}
	if fill {
		grow = style.Of(style.Grow(1), style.Height(style.Fill))
	}
	ui.Column().Style(style.Width(style.Fill), grow, style.Background(FillCard), style.Radius(CardRadius), style.Overflow(style.Clip)).Children(func() {
		bodyPad := style.Padding(CardPadding)
		if title != "" {
			ui.Row().Style(style.Width(style.Fill), style.Padding(CardPadding, CardPadding, GapTight, CardPadding), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
				ui.Column().Style(style.Gap(GapAtom)).Children(func() {
					ui.Text(title).Style(TextStyleCardTitle())
					if subtitle != "" {
						ui.Text(subtitle).Style(TextStyleLabelMuted())
					}
				})
			})
			bodyPad = style.Padding(GapAtom, CardPadding, CardPadding, CardPadding)
		}
		ui.Column().Style(style.Width(style.Fill), grow, bodyPad, style.Gap(RowGap)).Children(body)
	})
}

// ListCard 是 MD3E 分段列表区段：标题落在画布上，下方行块以 2px 画布缝隙分隔，
// 外容器裁剪 CardRadius 圆角，彻底取消水平分隔线。
func ListCard(title, subtitle string, rows func()) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(GapHeading)).Children(func() {
		if title != "" {
			ui.Column().Style(style.Width(style.Fill), style.Padding(Space0, GapAtom, GapAtom, GapAtom), style.Gap(GapAtom)).Children(func() {
				ui.Text(title).Style(TextStyleCardTitle())
				if subtitle != "" {
					ui.Text(subtitle).Style(TextStyleLabelMuted())
				}
			})
		}
		ui.Column().Style(style.Width(style.Fill), style.Gap(SegGap), style.Radius(CardRadius), style.Overflow(style.Clip)).Children(rows)
	})
}

// ListRow 是 ListCard 中的单行分段容器，最小高 44px、左右内边距 16px。
func ListRow(last bool, body func()) { ListRowHover(last, nil, body) }

// ListRowHover 是带悬停回调的 ListRow：调用点需要知道指针是否在本行
// 时（行内文档标记、行内操作显隐）传入 onHover。
func ListRowHover(last bool, onHover func(bool), body func()) {
	_ = last
	row := ui.Row().Style(
		style.Width(style.Fill),
		style.MinHeight(MinHeightRow),
		style.Padding(PadRowY, PadRowX),
		style.Align(style.Center),
		style.Gap(CardGap),
		style.Background(FillCard),
		style.Radius(SegInnerRadius),
		style.Hover(style.Background(StateHover)),
		ui.Animate(TrEffect),
	)
	if onHover != nil {
		row.OnHover(onHover)
	}
	row.Children(body)
}

// SectionTitle is a heading inside a page.
func SectionTitle(s string) {
	ui.Text(s).Style(TextStyleSection())
}

// Desc is a muted paragraph.
func Desc(s string) {
	ui.Text(s).Style(TextStyleBody(), style.TextColor(TextSecondary))
}

// StatTile is a small metric: label over a big value.
func StatTile(icon *ui.SVG, label, value, note string) {
	StatTileClickable(icon, label, value, note, nil)
}

// StatTileClickable 是可点击跳转的指标卡片：有 onClick 时整卡可交互并带悬停反馈与右箭头提示。
func StatTileClickable(icon *ui.SVG, label, value, note string, onClick func()) {
	body := func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(GapTight)).Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(GapTight)).Children(func() {
				if icon != nil {
					ui.Icon(icon).Style(IconSize(IconSM), style.TextColor(TextSecondary))
				}
				ui.Text(label).Style(TextStyleLabelMuted(), style.Grow(1), style.SingleLine(true))
				if onClick != nil {
					ui.Icon(IconChevronRight()).Style(IconSize(IconSM), style.TextColor(TextSecondary))
				}
			})
			ui.Text(value).Style(TextStyleMetric(), style.SingleLine(true))
			if note != "" {
				ui.Text(note).Style(TextStyleLabelMuted(), style.SingleLine(true))
			}
		})
	}
	if onClick == nil {
		ui.Column().Style(style.Grow(1), style.MinWidth(160), style.Padding(CardPadding), style.Background(FillCard), style.Radius(CardRadius), style.Overflow(style.Clip)).Children(body)
		return
	}
	btn := ui.ButtonBase().Style(
		style.Grow(1),
		style.MinWidth(160),
		style.Padding(CardPadding),
		style.Background(FillCard),
		style.Radius(CardRadius),
		style.Overflow(style.Clip),
		style.Hover(style.Background(StateHover), style.Shadow(ShadowRaised), style.Translate(0, -1)),
		style.Pressed(style.Background(StatePressed), style.Scale(0.985)),
		ui.Animate(TrCard),
	).OnClick(onClick)
	btn.Children(body)
}

// KbdBadge 是键盘快捷键的小型键帽徽标，用于侧栏、弹窗与快捷键一览。
func KbdBadge(keys string) {
	ui.Text(keys).Style(
		TextStyleCaption(),
		style.FontWeight(style.Medium),
		style.NoWrap(true),
		style.Padding(Space0, PadBadgeX),
		style.Radius(KbdRadius),
		style.Background(FillWell),
	)
}

// MiddleEllipsis 按字符数对长路径做中间省略（DESIGN.md 状态横条规范），
// 保留开头与末尾有辨识度的目录名，避免挤压右侧状态胶囊。
func MiddleEllipsis(s string, maxRunes int) string {
	runes := []rune(s)
	if maxRunes < 8 || len(runes) <= maxRunes {
		return s
	}
	head := (maxRunes - 1) / 2
	tail := maxRunes - 1 - head
	return string(runes[:head]) + "…" + string(runes[len(runes)-tail:])
}

// InlineBanner 是全应用统一的语义横幅（警告、错误、上下文解释、意图引导），
// 支持可选的右侧主动作按钮与关闭按钮。
func InlineBanner(tone, title, body, actionLabel string, onAction func(), onDismiss func()) {
	var actions []BannerAction
	if actionLabel != "" && onAction != nil {
		actions = append(actions, BannerAction{Label: actionLabel, OnClick: onAction})
	}
	InlineBannerActions(tone, title, body, actions, onDismiss)
}

type BannerAction struct {
	Label   string
	OnClick func()
}

func InlineBannerActions(tone, title, body string, actions []BannerAction, onDismiss func()) {
	ui.Row().Style(
		style.Width(style.Fill),
		style.Align(style.Center),
		style.Gap(CardGap),
		style.Padding(PadRowY, PadRowX),
		style.Radius(CardRadius),
		style.Background(func() style.Color { return ChipPair(tone)().Bg }),
		FadeMotion(),
	).Children(func() {
		ic := IconAlert
		if tone == "ok" {
			ic = IconCheck
		} else if tone == "accent" {
			ic = IconZap
		}
		ui.Icon(ic).Style(IconSize(IconMD), style.TextColor(func() style.Color { return ChipPair(tone)().Fg }))
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(GapAtom)).Children(func() {
			if title != "" {
				ui.Text(title).Style(TextStyleBodySemibold(), style.TextColor(func() style.Color { return ChipPair(tone)().Fg }))
			}
			if body != "" {
				ui.Text(body).Style(TextStyleLabel(), style.TextColor(func() style.Color { return ChipPair(tone)().Fg }), style.Wrap(true))
			}
		})
		for _, act := range actions {
			if act.Label == "" || act.OnClick == nil {
				continue
			}
			onClick := act.OnClick
			ui.Button(act.Label).Style(
				style.Padding(PadControlY, PadPrimaryX),
				style.Radius(ButtonPillRadius),
				style.Background(style.Transparent),
				style.TextColor(func() style.Color { return ChipPair(tone)().Fg }),
				style.BorderWidth(BorderNone),
				style.BorderColor(style.Transparent),
				style.Hover(style.Background(StateHover)),
				style.Pressed(style.Radius(PressRadius), style.Scale(0.96)),
				ui.Animate(TrButton),
			).OnClick(onClick)
		}
		if onDismiss != nil {
			TextButton("×").OnClick(onDismiss)
		}
	})
}

// Chip is a small status pill; tone is "accent", "warn", "danger", "ok" or "".
// Chip 的角色对按 tone 选，取色在属性求值时走 PaletteOf，主题切换重算。
func Chip(text, tone string) {
	ui.Text(text).Style(TextStyleLabel(), style.NoWrap(true), style.Padding(PadBadgeY, PadBadgeX), style.Radius(PillRadius),
		style.TextColor(func() style.Color { return ChipPair(tone)().Fg }),
		style.Background(func() style.Color { return ChipPair(tone)().Bg }))
}

// ClickableChip 是可点击的状态胶囊，用于顶部状态横条直达目标页面。
func ClickableChip(text, tone string, onClick func()) {
	ClickableChipTip(text, tone, "", onClick)
}

// ClickableChipTip 是带自解释 Tooltip 的可点击状态胶囊。
func ClickableChipTip(text, tone, tip string, onClick func()) {
	btn := ui.ButtonBase().Style(
		style.Padding(PadBadgeY, PadBadgeX),
		style.Radius(ButtonPillRadius),
		style.Background(func() style.Color { return ChipPair(tone)().Bg }),
		style.Hover(style.Opacity(0.88)),
		style.Pressed(style.Radius(PressRadius), style.Scale(0.97)),
		ui.Animate(TrButton),
	).OnClick(onClick)
	if tip != "" {
		btn.Tooltip(tip)
	}
	btn.Children(func() {
		ui.Text(text).Style(
			TextStyleLabel(),
			style.NoWrap(true),
			style.TextColor(func() style.Color { return ChipPair(tone)().Fg }),
		)
	})
}

// BoolStatusText 将布尔状态以通俗语言展示，替代面向新手不友好的 #t / #f。
func BoolStatusText(on bool) string {
	if on {
		return "已开启"
	}
	return "已关闭"
}

type ChipColors struct{ Fg, Bg style.Color }

// ChipPair 按 tone 取角色对。Warning uses the secondary container:
// tertiary is reserved for success so a warning and a deployed badge
// never look alike.
func ChipPair(tone string) func() ChipColors {
	return func() ChipColors {
		p := PaletteOf()
		switch tone {
		case "accent":
			return ChipColors{p.OnPrimaryContainer, p.PrimaryContainer}
		case "warn":
			return ChipColors{p.OnWarningContainer, p.WarningContainer}
		case "danger":
			return ChipColors{p.OnErrorContainer, p.ErrorContainer}
		case "ok":
			return ChipColors{p.OnSuccessContainer, p.SuccessContainer}
		default:
			return ChipColors{p.OnSurfaceVariant, p.SurfaceContainer}
		}
	}
}

// EmptyState fills a page with an icon, a line and a hint.
func EmptyState(icon *ui.SVG, title, hint string) {
	EmptyStateAction(icon, title, hint, "", nil, "", nil)
}

// EmptyStateAction 是可行动的空状态：除图标、主标题与解释文案外，提供 1–2 个直达下一步意图的按钮，
// 避免用户在空页面或空搜索结果前陷入死胡同。
func EmptyStateAction(icon *ui.SVG, title, hint, primaryLabel string, onPrimary func(), secondaryLabel string, onSecondary func()) {
	ui.Column().Style(style.Width(style.Fill), style.Padding(PadEmptyY, PagePadding), style.Align(style.Center), style.Justify(style.Center), style.Gap(CardGap)).Children(func() {
		if icon != nil {
			ui.Box().Style(
				style.Width(52),
				style.Height(52),
				style.Radius(PillRadius),
				style.Background(FillWell),
				style.Align(style.Center),
				style.Justify(style.Center),
			).Children(func() {
				ui.Icon(icon).Style(IconSize(IconLG), style.TextColor(TextSecondary))
			})
		}
		ui.Text(title).Style(TextStyleDialogTitle())
		if hint != "" {
			ui.Text(hint).Style(TextStyleBody(), style.TextColor(TextSecondary), style.Wrap(true))
		}
		if (primaryLabel != "" && onPrimary != nil) || (secondaryLabel != "" && onSecondary != nil) {
			ui.Row().Style(style.Align(style.Center), style.Gap(GapTight), style.Padding(GapTight, Space0, Space0, Space0)).Children(func() {
				if primaryLabel != "" && onPrimary != nil {
					TonalButton(primaryLabel).OnClick(onPrimary)
				}
				if secondaryLabel != "" && onSecondary != nil {
					TextButton(secondaryLabel).OnClick(onSecondary)
				}
			})
		}
	})
}

// Kv is a two-column row: a muted key and a value.
func Kv(key, value string) {
	ui.Row().Style(style.Width(style.Fill), style.Gap(CardGap), style.Align(style.Start)).Children(func() {
		ui.Text(key).Style(style.Width(140), style.TextColor(TextSecondary))
		ui.Text(value).Style(style.Grow(1))
	})
}

func BytesString(n uint64) string {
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

// PrefRow 是偏好行的实体容器：确定高度、左右内边距与底部分隔线，
// 标签列固定宽，控件区在行内垂直居中。设计依据 DESIGN.md「偏好行」一节：
// 标签与控件的对应关系由同一个行容器保证，不再依赖视觉漂移。
func PrefRow(last bool, label string, subtitle string, control func()) {
	PrefRowLayout(last, label, subtitle, false, nil, control)
}

// PrefRowCompact renders a preference row whose control is narrow (switch,
// stepper, segmented select, compact value pill + action) so the label and
// description column can expand cleanly without cramping.
func PrefRowCompact(last bool, label string, subtitle string, control func()) {
	PrefRowLayout(last, label, subtitle, true, nil, control)
}

// PrefRowDoc 是带可选文档入口的偏好行：当 onDoc 非空时在标签旁显示轻量
// 「说明」入口，点击即可在右侧文档抽屉打开对应章节。
func PrefRowDoc(last bool, label string, subtitle string, onDoc func(), control func()) {
	PrefRowLayout(last, label, subtitle, false, onDoc, control)
}

// PrefRowDocCompact combines PrefRowCompact with an inline documentation trigger.
func PrefRowDocCompact(last bool, label string, subtitle string, onDoc func(), control func()) {
	PrefRowLayout(last, label, subtitle, true, onDoc, control)
}

func PrefRowLayout(last bool, label, subtitle string, compactControl bool, onDoc func(), control func()) {
	_ = last
	labelColStyle := style.Of(style.Width(PrefLabelWidth), style.NoShrink(true), style.MinHeight(24), style.AlignSelf(style.Center), style.Gap(GapAtom))
	controlColStyle := style.Of(style.Grow(1), style.MinWidth(0), style.Align(style.End), style.AlignSelf(style.Center))
	if compactControl {
		labelColStyle = style.Of(style.Grow(1), style.MinWidth(PrefLabelWidth), style.MinHeight(24), style.AlignSelf(style.Center), style.Gap(GapAtom))
		controlColStyle = style.Of(style.NoShrink(true), style.Align(style.End), style.AlignSelf(style.Center))
	}
	ui.Row().Style(
		style.Width(style.Fill),
		style.MinHeight(MinHeightRow),
		style.Padding(PadInset, PadRowX),
		style.Align(style.Center),
		style.Gap(CardGap),
		style.Background(FillCard),
		style.Radius(SegInnerRadius),
		style.Hover(style.Background(StateHover)),
		ui.Animate(TrEffect),
	).Children(func() {
		ui.Column().Style(labelColStyle).Children(func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(GapAtom)).Children(func() {
				ui.Text(label).Style(TextStyleBodyMedium(), style.SingleLine(true))
				if onDoc != nil {
					btn := ui.ButtonBase().Label("文档").Tooltip("查看「"+label+"」文档").Style(
						style.MinWidth(JobStageCircleSize),
						style.MinHeight(JobStageCircleSize),
						style.Align(style.Center),
						style.Justify(style.Center),
						style.Radius(PillRadius),
						style.Background(style.Transparent),
						style.Hover(style.Background(StateHover)),
						style.Pressed(style.Background(StatePressed), style.Scale(0.94)),
						ui.Animate(TrButton),
					).OnClick(onDoc)
					btn.Children(func() {
						ui.Icon(IconHelp()).Style(IconSize(IconSM), style.TextColor(TextSecondary))
					})
				}
			})
			if subtitle != "" {
				ui.Text(subtitle).Style(TextStyleCaption(), style.MaxLines(3), style.Ellipsis("…"))
			}
		})
		// 控件区是列不是行：列宽被父行约束，内部的 FillWidth 子元素
		// 自然封顶；AlignItems(End) 让天然窄的控件（开关、按钮）右对齐。
		ui.Column().Style(controlColStyle).Children(control)
	})
}

// PrefGroup 是一组偏好行的 MD3E 分段容器：标题落在画布上，行块之间用
// 2px 画布缝隙隔开并由外层裁剪 CardRadius，彻底取消水平分隔线。
func PrefGroup(title string, rows func()) {
	PrefGroupRadius(title, CardRadius, rows)
}

// PrefGroupNested 是内嵌在展开卡片（如服务配置展开画布）里的偏好组，外角缩至
// ControlRadius（8px）以维持「卡片 16px > 内嵌画布 12px > 偏好组 8px > 行内角 4px」递减。
func PrefGroupNested(title string, rows func()) {
	PrefGroupRadius(title, ControlRadius, rows)
}

func PrefGroupRadius(title string, outerRadius float32, rows func()) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(GapHeading)).Children(func() {
		if title != "" {
			ui.Text(title).Style(TextStyleCaptionStrong(), style.Padding(Space0, Space0, Space0, GapAtom))
		}
		ui.Column().Style(style.Width(style.Fill), style.Gap(SegGap), style.Radius(outerRadius), style.Overflow(style.Clip)).Children(rows)
	})
}

// FieldValueKind 从词法推断字段值的形态：字符串字面、符号引用、gexp、
// 数字或布尔。它只决定编辑入口的形态，不影响写入语义——符号引用与 gexp
// 不能当字符串改写（I-18 的机器引用陷阱的通用形式）。
func FieldValueKind(value string) string {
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
