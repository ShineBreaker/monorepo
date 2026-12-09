// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"strings"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/locales"
)

// 布局常量：4px 基数网格，页面留白 24、区段间距 20、卡片内边距 16、卡片间距 12。
const (
	pagePadding    = 24
	sectionGap     = 20
	cardPadding    = 16
	cardGap        = 12
	rowGap         = 8
	cardRadius     = 12
	controlRadius  = 8
	dialogRadius   = 16
	pillRadius     = 999
	sidebarWidth   = 240
	prefLabelWidth = 200
)

// editFrame 给行内编辑的输入控件画出形状：填充色与边框。行内编辑默认
// 是无边框输入框（文档行与集合条目用 Base 变体），一进入编辑就与四周正文
// 无法区分，用户看不出这里在改。填充取 SurfaceContainerLowest——亮暗两种
// 模式下它都与卡片（SurfaceContainer）反差最大；主题的 Surface 就是卡片色，
// 用 Surface 框就隐形。边框平时取 Outline（比 OutlineVariant 深一档，在浅色
// 卡片上看得见），焦点时换成 Accent——与 ui.TextInput 的 inputBorder 同款。
//
// 用法：元素是调用点创建的 TextInputBase/TextAreaBase，editFrame 接管它
// 的填充与边框；调用点不再设背景。
func editFrame(e ui.Element) ui.Element {
	return e.Style(style.Padding(4, 8), style.Radius(controlRadius), style.Background(palSurfaceContainerLowest), style.BorderWidth(1), style.BorderColor(palOutline))
}

// filledButton is the one primary action of a page: primary on
// on_primary. The MD3 filled button, not the theme's accent button, because
// Accent is the sidebar's primary_container pill.
func filledButton[V ui.StringValue](label V) ui.Element {
	return ui.PrimaryButton(label)
}

// tonalButton is the row action: secondary_container on
// on_secondary_container.
func tonalButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(style.Padding(6, 12), style.Radius(controlRadius), style.Background(palSecondaryContainer), style.TextColor(palOnSecondaryContainer))
}

// textButton is the weak action: no fill, primary text.
func textButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(style.Padding(6, 10), style.Radius(controlRadius), style.Background(style.Transparent), style.BorderWidth(0), style.BorderColor(style.Transparent), style.TextColor(palPrimary))
}

// dangerTextButton is a destructive weak action: no fill, error text.
func dangerTextButton[V ui.StringValue](label V) ui.Element {
	return ui.Button(label).Style(style.Padding(6, 10), style.Radius(controlRadius), style.Background(style.Transparent), style.BorderWidth(0), style.BorderColor(style.Transparent), style.TextColor(palError))
}

// iconTextButton 是带前置图标的轻量文本按钮（DESIGN.md 规定无纯图标按钮）。
func iconTextButton(icon func() *ui.SVG, label string, onClick func()) ui.Element {
	btn := ui.ButtonBase().Style(
		style.Padding(6, 10),
		style.Radius(controlRadius),
		style.Background(style.Transparent),
		style.Hover(style.Background(style.Palette.SurfaceHover)),
		style.Pressed(style.Background(style.Palette.SurfacePressed)),
	).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(style.Width(14), style.Height(14), style.TextColor(palPrimary))
			}
			ui.Text(label).Style(style.FontSize(12), style.FontWeight(style.Medium), style.TextColor(palPrimary), style.NoWrap(true))
		})
	})
	return btn
}

// tonalIconButton 是带前置图标的次级 tonal 按钮。
func tonalIconButton(icon func() *ui.SVG, label string, onClick func()) ui.Element {
	btn := ui.ButtonBase().Style(
		style.Padding(6, 12),
		style.Radius(controlRadius),
		style.Background(palSecondaryContainer),
		style.Hover(style.Background(style.Palette.SurfacePressed)),
	).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(style.Width(14), style.Height(14), style.TextColor(palOnSecondaryContainer))
			}
			ui.Text(label).Style(style.FontSize(12), style.FontWeight(style.Medium), style.TextColor(palOnSecondaryContainer), style.NoWrap(true))
		})
	})
	return btn
}

// pageHeader 是全应用统一的页面标题栏：22px 粗体主标题、一句话说明与右侧动作区。
func pageHeader(title, subtitle string, right func()) {
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween), style.Gap(16), style.Padding(0, 0, 4, 0)).Children(func() {
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(3)).Children(func() {
			ui.Text(title).Style(style.FontSize(22), style.FontWeight(style.Bold))
			if subtitle != "" {
				ui.Text(subtitle).Style(style.FontSize(13), style.TextColor(palOnSurfaceVariant))
			}
		})
		if right != nil {
			ui.Row().Style(style.Align(style.Center), style.Gap(8), style.NoShrink(true)).Children(right)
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
	ui.Column().Style(style.Width(style.Fill), grow, style.Background(palSurfaceContainer), style.BorderWidth(1), style.BorderColor(palOutlineVariant), style.Radius(cardRadius)).Children(func() {
		bodyPad := style.Padding(cardPadding)
		if title != "" {
			ui.Row().Style(style.Width(style.Fill), style.Padding(16, 16, 8, 16), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
				ui.Column().Style(style.Gap(2)).Children(func() {
					ui.Text(title).Style(style.FontSize(15), style.FontWeight(style.Bold))
					if subtitle != "" {
						ui.Text(subtitle).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
					}
				})
			})
			bodyPad = style.Padding(4, cardPadding, cardPadding, cardPadding)
		}
		ui.Column().Style(style.Width(style.Fill), grow, bodyPad, style.Gap(rowGap)).Children(body)
	})
}

// listCard 是带统一外框的分组列表卡片，适用于行间带 1px 分隔线的紧凑列表
// （如最近作业、编辑历史、设置分组），消除单条独立成卡的冗余边距。
func listCard(title, subtitle string, rows func()) {
	ui.Column().Style(style.Width(style.Fill), style.Background(palSurfaceContainer), style.BorderWidth(1), style.BorderColor(palOutlineVariant), style.Radius(cardRadius)).Children(func() {
		if title != "" {
			ui.Column().Style(style.Width(style.Fill), style.Padding(14, 16, 12, 16), style.Gap(2)).Children(func() {
				ui.Text(title).Style(style.FontSize(15), style.FontWeight(style.Bold))
				if subtitle != "" {
					ui.Text(subtitle).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
				}
			})
			ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
		}
		ui.Column().Style(style.Width(style.Fill)).Children(rows)
	})
}

// listRow 是 listCard 中的单行容器，最小高 44px、左右内边距 16px，末行不画分隔线。
func listRow(last bool, body func()) {
	ui.Column().Style(style.Width(style.Fill)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.MinHeight(44), style.Padding(10, 16), style.Align(style.Center), style.Gap(12), style.Hover(style.Background(style.Palette.SurfaceHover))).Children(body)
		if !last {
			ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
		}
	})
}

// sectionTitle is a heading inside a page.
func sectionTitle(s string) {
	ui.Text(s).Style(style.FontSize(18), style.FontWeight(style.Bold))
}

// desc is a muted paragraph.
func desc(s string) {
	ui.Text(s).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
}

// statTile is a small metric: label over a big value.
func statTile(icon *ui.SVG, label, value, note string) {
	statTileClickable(icon, label, value, note, nil)
}

// statTileClickable 是可点击跳转的指标卡片：有 onClick 时整卡可交互并带悬停反馈与右箭头提示。
func statTileClickable(icon *ui.SVG, label, value, note string, onClick func()) {
	body := func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
				if icon != nil {
					ui.Icon(icon).Style(style.FontSize(15), style.TextColor(palOnSurfaceVariant))
				}
				ui.Text(label).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.Grow(1), style.SingleLine(true))
				if onClick != nil {
					ui.Icon(iconChevronRight()).Style(style.Width(13), style.Height(13), style.TextColor(palOnSurfaceVariant))
				}
			})
			ui.Text(value).Style(style.FontSize(20), style.FontWeight(style.Bold), style.SingleLine(true))
			if note != "" {
				ui.Text(note).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
			}
		})
	}
	if onClick == nil {
		ui.Column().Style(style.Grow(1), style.MinWidth(180), style.Padding(16), style.Background(palSurfaceContainer), style.BorderWidth(1), style.BorderColor(palOutlineVariant), style.Radius(cardRadius)).Children(body)
		return
	}
	btn := ui.ButtonBase().Style(
		style.Grow(1),
		style.MinWidth(180),
		style.Padding(16),
		style.Background(palSurfaceContainer),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
		style.Radius(cardRadius),
		style.Hover(style.Background(style.Palette.SurfaceHover)),
		style.Pressed(style.Background(style.Palette.SurfacePressed)),
	).OnClick(onClick)
	btn.Children(body)
}

// kbdBadge 是键盘快捷键的小型键帽徽标，用于侧栏、弹窗与快捷键一览。
func kbdBadge(keys string) {
	ui.Text(keys).Style(
		style.FontSize(11),
		style.FontWeight(style.Medium),
		style.NoWrap(true),
		style.TextColor(palOnSurfaceVariant),
		style.Padding(2, 6),
		style.Radius(4),
		style.Background(palSurfaceContainerLow),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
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
		style.Gap(12),
		style.Padding(10, 14),
		style.Radius(cardRadius),
		style.Background(func() style.Color { return chipPair(tone)().bg }),
		style.BorderWidth(1),
		style.BorderColor(palOutlineVariant),
	).Children(func() {
		ic := iconAlert
		if tone == "ok" {
			ic = iconCheck
		} else if tone == "accent" {
			ic = iconZap
		}
		ui.Icon(ic).Style(style.Width(16), style.Height(16), style.NoShrink(true), style.TextColor(func() style.Color { return chipPair(tone)().fg }))
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
			if title != "" {
				ui.Text(title).Style(style.FontSize(13), style.FontWeight(style.Semibold), style.TextColor(func() style.Color { return chipPair(tone)().fg }))
			}
			if body != "" {
				ui.Text(body).Style(style.FontSize(12), style.TextColor(func() style.Color { return chipPair(tone)().fg }), style.Wrap(true))
			}
		})
		if actionLabel != "" && onAction != nil {
			ui.Button(actionLabel).Style(
				style.Padding(6, 12),
				style.Radius(controlRadius),
				style.Background(palSurfaceContainerLowest),
				style.TextColor(palOnSurface),
				style.BorderWidth(1),
				style.BorderColor(palOutlineVariant),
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
	ui.Text(text).Style(style.FontSize(12), style.FontWeight(style.Medium), style.NoWrap(true), style.Padding(3, 10, 3, 10), style.Radius(pillRadius),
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
		style.Padding(3, 10, 3, 10),
		style.Radius(pillRadius),
		style.Background(func() style.Color { return chipPair(tone)().bg }),
		style.Hover(style.Opacity(0.88)),
	).OnClick(onClick)
	if tip != "" {
		btn.Tooltip(tip)
	}
	btn.Children(func() {
		ui.Text(text).Style(
			style.FontSize(12),
			style.FontWeight(style.Medium),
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
			return chipColors{p.OnSecondaryContainer, p.SecondaryContainer}
		case "danger":
			return chipColors{p.OnErrorContainer, p.ErrorContainer}
		case "ok":
			return chipColors{p.OnTertiaryContainer, p.TertiaryContainer}
		default:
			return chipColors{p.OnSurfaceVariant, p.SurfaceContainerLow}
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
	ui.Column().Style(style.Width(style.Fill), style.Padding(28, 24), style.Align(style.Center), style.Justify(style.Center), style.Gap(10)).Children(func() {
		if icon != nil {
			ui.Box().Style(
				style.Width(52),
				style.Height(52),
				style.Radius(dialogRadius),
				style.Background(palSurfaceContainerLow),
				style.BorderWidth(1),
				style.BorderColor(palOutlineVariant),
				style.Align(style.Center),
				style.Justify(style.Center),
			).Children(func() {
				ui.Icon(icon).Style(style.Width(24), style.Height(24), style.TextColor(palOnSurfaceVariant))
			})
		}
		ui.Text(title).Style(style.FontSize(16), style.FontWeight(style.Bold))
		if hint != "" {
			ui.Text(hint).Style(style.FontSize(13), style.TextColor(palOnSurfaceVariant), style.Wrap(true))
		}
		if (primaryLabel != "" && onPrimary != nil) || (secondaryLabel != "" && onSecondary != nil) {
			ui.Row().Style(style.Align(style.Center), style.Gap(8), style.Padding(6, 0, 0, 0)).Children(func() {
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
	ui.Row().Style(style.Width(style.Fill), style.Gap(12), style.Align(style.Start)).Children(func() {
		ui.Text(key).Style(style.Width(140), style.TextColor(style.Palette.TextMuted))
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
	ui.Column().Style(style.Width(style.Fill), style.Background(palSurfaceContainer), style.BorderColor(palOutlineVariant), style.BorderWidth(1, 0, 0, 0)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Padding(8, pagePadding, 8, pagePadding), style.Align(style.Center), style.Gap(12)).Children(func() {
			// 头部整块在 Dynamic 里随 srcRev 与假作业信号重建：
			// 状态图标、标题、详情、取消按钮都读当帧的最新作业。
			// 重建的是文本与图标，不含任何有状态控件。
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				job := s.currentJob()
				if job == nil {
					return
				}
				switch job.State {
				case "running":
					ui.Spinner()
				case "done":
					ui.Icon(iconCheck()).Style(style.FontSize(14), style.TextColor(style.Palette.Success))
				case "failed":
					ui.Icon(iconAlert()).Style(style.FontSize(14), style.TextColor(style.Palette.Danger))
				default:
					ui.Icon(iconClock()).Style(style.FontSize(14), style.TextColor(style.Palette.TextMuted))
				}
				ui.Text(job.Title).Style(style.FontWeight(style.Bold))
				if job.Detail != "" {
					ui.Text(job.Detail).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
				}
				ui.Row().Style(style.Grow(1))
				if job.State == "running" && canCancel {
					textButton(locales.ActionCancel()).OnClick(func() {
						cancel.Cancel(job.ID)
					})
				}
				if job.State != "running" {
					btn := textButton("关闭").OnClick(func() {
						if job.ID != "" {
							s.jobDismissedID.Set(job.ID)
						} else {
							s.job.Set(nil)
						}
					})
					btn.Tooltip("隐藏已结束的作业面板（Ctrl+J 可重新打开）")
				}
			})
			ui.Button(func() string {
				if s.jobOpen.Get() {
					return locales.JobHide()
				}
				return locales.JobShow()
			}).Style(style.Padding(6, 10), style.Radius(controlRadius), style.Background(style.Transparent), style.BorderWidth(0), style.BorderColor(style.Transparent), style.TextColor(palPrimary)).OnClick(func() {
				s.jobOpen.Set(!s.jobOpen.Peek())
			})
		})
		ui.Show(func() bool { return s.jobOpen.Get() }, func() {
			ui.Box().Style(style.Width(style.Fill), style.Height(220), style.Padding(0, pagePadding, 12, pagePadding)).Children(func() {
				ui.Box().Style(style.Width(style.Fill), style.Height(style.Fill), style.Radius(controlRadius), style.BorderWidth(1), style.BorderColor(palOutlineVariant), style.Background(palSurfaceContainerLowest), style.Padding(6, 10)).Children(func() {
					s.viewLog()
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
type JobLine struct {
	ID     string
	Title  string
	State  string
	Detail string
	Lines  []string
}

// prefRow 是偏好行的实体容器：确定高度、左右内边距与底部分隔线，
// 标签列固定宽，控件区在行内垂直居中。设计依据 DESIGN.md「偏好行」一节：
// 标签与控件的对应关系由同一个行容器保证，不再依赖视觉漂移。
func prefRow(last bool, label string, subtitle string, control func()) {
	prefRowDoc(last, label, subtitle, nil, control)
}

// prefRowDoc 是带可选文档入口的偏好行：当 onDoc 非空时在标签旁显示轻量
// 「说明」入口，点击即可在右侧文档抽屉打开对应章节。
func prefRowDoc(last bool, label string, subtitle string, onDoc func(), control func()) {
	ui.Column().Style(style.Width(style.Fill)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.MinHeight(44), style.Padding(10, 16, 10, 16), style.Align(style.Start), style.Gap(12), style.Hover(style.Background(style.Palette.SurfaceHover))).Children(func() {
			ui.Column().Style(style.Width(prefLabelWidth), style.NoShrink(true), style.MinHeight(24), style.AlignSelf(style.Center), style.Gap(2)).Children(func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
					ui.Text(label).Style(style.FontSize(13), style.FontWeight(style.Medium), style.SingleLine(true))
					if onDoc != nil {
						btn := ui.ButtonBase().Style(
							style.Padding(1, 5),
							style.Radius(pillRadius),
							style.Background(palSurfaceContainerLow),
							style.Hover(style.Background(style.Palette.Selection)),
						).OnClick(onDoc)
						btn.Children(func() {
							ui.Row().Style(style.Align(style.Center), style.Gap(2)).Children(func() {
								ui.Icon(iconHelp()).Style(style.Width(11), style.Height(11), style.TextColor(palPrimary))
								ui.Text("文档").Style(style.FontSize(11), style.TextColor(palPrimary), style.NoWrap(true))
							})
						})
					}
				})
				if subtitle != "" {
					ui.Text(subtitle).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.MaxLines(4), style.Ellipsis("…"))
				}
			})
			// 控件区是列不是行：列宽被父行约束，内部的 FillWidth 子元素
			// 自然封顶；AlignItems(End) 让天然窄的控件（开关、按钮）右对齐。
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Align(style.End), style.AlignSelf(style.Center)).Children(control)
		})
		if !last {
			ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
		}
	})
}

// prefGroup 是一组偏好行的分组容器：细边框圆角与 SurfaceContainer 卡片底色，
// 行间的分隔由 prefRow 自带。
func prefGroup(title string, rows func()) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
		if title != "" {
			ui.Text(title).Style(style.FontSize(12), style.FontWeight(style.Bold), style.TextColor(palOnSurfaceVariant), style.Padding(0, 0, 2, 4))
		}
		ui.Column().Style(style.Width(style.Fill), style.Background(palSurfaceContainer), style.Radius(cardRadius), style.BorderWidth(1), style.BorderColor(palOutlineVariant)).Children(rows)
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
			ui.Box().Style(style.Width(style.Fill), style.Padding(8, pagePadding, 0, pagePadding)).Children(func() {
				inlineBanner("danger", "操作未能完成", msg, "", nil, func() {
					s.config.actionErr.Set("")
				})
			})
		})
	})
}
