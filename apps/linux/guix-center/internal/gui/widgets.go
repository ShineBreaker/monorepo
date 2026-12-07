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

// 布局常量：Windows 11 设置的节奏，内容区 20 的边距、卡片 16 的内边距。
const (
	pagePadding   = 24
	cardPadding   = 16
	cardGap       = 12
	cardRadius    = 12
	controlRadius = 8
	dialogRadius  = 16
	pillRadius    = 999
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
		if title != "" {
			ui.Row().Style(style.Width(style.Fill), style.Padding(16, 16, 4, 16), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
				ui.Column().Children(func() {
					ui.Text(title).Style(style.FontSize(15), style.FontWeight(style.Bold))
					if subtitle != "" {
						ui.Text(subtitle).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					}
				})
			})
		}
		ui.Column().Style(style.Width(style.Fill), grow, style.Padding(cardPadding, cardPadding, cardPadding, cardPadding)).Children(body)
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
	ui.Column().Style(style.Grow(1), style.MinWidth(180), style.Padding(16), style.Gap(6), style.Background(palSurfaceContainer), style.BorderWidth(1), style.BorderColor(palOutlineVariant), style.Radius(cardRadius)).Children(func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(style.FontSize(15), style.TextColor(style.Palette.TextMuted))
			}
			ui.Text(label).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
		})
		ui.Text(value).Style(style.FontSize(20), style.FontWeight(style.Bold), style.SingleLine(true))
		if note != "" {
			ui.Text(note).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
		}
	})
}

// chip is a small status pill; tone is "accent", "warn", "danger", "ok" or "".
// chip 的角色对按 tone 选，取色在属性求值时走 paletteOf，主题切换重算。
func chip(text, tone string) {
	ui.Text(text).Style(style.FontSize(12), style.NoWrap(true), style.Padding(2, 8, 2, 8), style.Radius(pillRadius),
		style.TextColor(func() style.Color { return chipPair(tone)().fg }),
		style.Background(func() style.Color { return chipPair(tone)().bg }))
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
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Align(style.Center), style.Justify(style.Center), style.Gap(10)).Children(func() {
		if icon != nil {
			ui.Icon(icon).Style(style.FontSize(40), style.TextColor(style.Palette.TextMuted))
		}
		ui.Text(title).Style(style.FontSize(18), style.FontWeight(style.Bold))
		if hint != "" {
			ui.Text(hint).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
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
		ui.Row().Style(style.Width(style.Fill), style.Padding(8, 20, 8, 20), style.Align(style.Center), style.Gap(12)).Children(func() {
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
			ui.Box().Style(style.Width(style.Fill), style.Height(220), style.Padding(4, 12, 4, 20)).Children(func() {
				s.viewLog()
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
	ui.Column().Style(style.Width(style.Fill)).Children(func() {
		// 内边距四边一致（上下 8 左右 16）。多行内容时标签钉在左上
		// （AlignItems Start），单行时标签列在 40px 行高内自居中
		// （AlignSelf Center）——单行与多行的标签基线因此一致。
		ui.Row().Style(style.Width(style.Fill), style.MinHeight(40), style.Padding(8, 16, 8, 16), style.Align(style.Start), style.Gap(12)).Children(func() {
			ui.Column().Style(style.Width(200), style.NoShrink(true), style.MinHeight(24), style.AlignSelf(style.Center), style.Gap(1)).Children(func() {
				ui.Text(label).Style(style.FontSize(13), style.SingleLine(true))
				if subtitle != "" {
					ui.Text(subtitle).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.MaxLines(2), style.Ellipsis("…"))
				}
			})
			// 控件区是列不是行：列宽被父行约束，内部的 FillWidth 子元素
			// 自然封顶；AlignItems(End) 让天然窄的控件（开关、按钮）右对齐。
			// 用 Row+Justify(End) 时内部宽行不受约束会向右溢出卡片。
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Align(style.End)).Children(control)
		})
		if !last {
			ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
		}
	})
}

// prefGroup 是一组偏好行的分组容器：细边框圆角，行间的分隔由 prefRow 自带。
func prefGroup(title string, rows func()) {
	ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
		if title != "" {
			ui.Text(title).Style(style.FontSize(12), style.FontWeight(style.Bold), style.TextColor(palOnSurfaceVariant), style.Padding(0, 0, 4, 4))
		}
		ui.Column().Style(style.Width(style.Fill), style.Radius(12), style.BorderWidth(1), style.BorderColor(palOutlineVariant)).Children(rows)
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
		ui.Box().Style(style.Width(style.Fill), style.Padding(8, 12), style.Radius(cardRadius), style.Background(palErrorContainer)).Children(func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Text(func() string { return s.config.actionErr.Get() }).Style(style.FontSize(12), style.TextColor(palOnErrorContainer), style.Grow(1))
				textButton("×").OnClick(func() {
					s.config.actionErr.Set("")
				})
			})
		})
	})
}
