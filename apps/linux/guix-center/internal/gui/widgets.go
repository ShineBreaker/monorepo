// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"strings"
	"time"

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

// filledButton is the one primary action of a page: primary on
// on_primary. The MD3 filled button, not the theme's accent button, because
// Accent is the sidebar's primary_container pill.
func filledButton(c *ui.Context, label string) ui.Element {
	return ui.PrimaryButton(c, label)
}

// tonalButton is the row action: secondary_container on
// on_secondary_container.
func tonalButton(c *ui.Context, label string) ui.Element {
	p := paletteOf(c)
	return ui.Button(c, label).Padding(6, 12).Radius(controlRadius).Background(p.SecondaryContainer).TextColor(p.OnSecondaryContainer)
}

// textButton is the weak action: no fill, primary text.
func textButton(c *ui.Context, label string) ui.Element {
	p := paletteOf(c)
	return ui.Button(c, label).Padding(6, 10).Radius(controlRadius).Background(ui.Transparent).Border(0, ui.Transparent).TextColor(p.Primary)
}

// dangerTextButton is a destructive weak action: no fill, error text.
func dangerTextButton(c *ui.Context, label string) ui.Element {
	p := paletteOf(c)
	return ui.Button(c, label).Padding(6, 10).Radius(controlRadius).Background(ui.Transparent).Border(0, ui.Transparent).TextColor(p.Error)
}

// card is a surface with a border and a title row; cardFill is one that
// takes the height of its parent, for bodies that fill (a diff, an editor).
func card(c *ui.Context, title string, subtitle string, body func()) {
	cardSized(c, title, subtitle, false, body)
}

func cardFill(c *ui.Context, title string, subtitle string, body func()) {
	cardSized(c, title, subtitle, true, body)
}

func cardSized(c *ui.Context, title string, subtitle string, fill bool, body func()) {
	t := c.Theme()
	p := paletteOf(c)
	box := ui.Column(c).FillWidth().Background(p.SurfaceContainer).Border(1, p.OutlineVariant).Radius(cardRadius)
	if fill {
		box = box.Fill()
	}
	box.Children(func() {
		if title != "" {
			ui.Row(c).FillWidth().Padding(16, 16, 4, 16).AlignItems(ui.Center).Justify(ui.SpaceBetween).Children(func() {
				ui.Column(c).Children(func() {
					ui.Text(c, title).FontSize(15).Bold()
					if subtitle != "" {
						ui.Text(c, subtitle).FontSize(12).TextColor(t.TextMuted).Wrap()
					}
				})
			})
		}
		inner := ui.Column(c).FillWidth().Padding(cardPadding, cardPadding, cardPadding, cardPadding)
		if fill {
			inner = inner.Grow(1).FillHeight()
		}
		inner.Children(body)
	})
}

// sectionTitle is a heading inside a page.
func sectionTitle(c *ui.Context, s string) {
	ui.Text(c, s).FontSize(18).Bold()
}

// desc is a muted paragraph.
func desc(c *ui.Context, s string) {
	ui.Text(c, s).FontSize(13).TextColor(c.Theme().TextMuted).Wrap()
}

// statTile is a small metric: label over a big value.
func statTile(c *ui.Context, icon *ui.SVG, label, value, note string) {
	t := c.Theme()
	p := paletteOf(c)
	ui.Column(c).Grow(1).MinWidth(180).Padding(16).Gap(6).Background(p.SurfaceContainer).Border(1, p.OutlineVariant).Radius(cardRadius).Children(func() {
		ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
			if icon != nil {
				ui.Icon(c, icon).FontSize(15).TextColor(t.TextMuted)
			}
			ui.Text(c, label).FontSize(12).TextColor(t.TextMuted)
		})
		ui.Text(c, value).FontSize(20).Bold().SingleLine()
		if note != "" {
			ui.Text(c, note).FontSize(12).TextColor(t.TextMuted).SingleLine()
		}
	})
}

// chip is a small status pill; tone is "accent", "warn", "danger", "ok" or "".
func chip(c *ui.Context, text, tone string) {
	p := paletteOf(c)
	fg, bg := p.OnSurfaceVariant, p.SurfaceContainerLow
	switch tone {
	case "accent":
		fg, bg = p.OnPrimaryContainer, p.PrimaryContainer
	case "warn":
		// Warning uses the secondary container: tertiary is reserved for
		// success so a warning and a deployed badge never look alike.
		fg, bg = p.OnSecondaryContainer, p.SecondaryContainer
	case "danger":
		fg, bg = p.OnErrorContainer, p.ErrorContainer
	case "ok":
		fg, bg = p.OnTertiaryContainer, p.TertiaryContainer
	}
	ui.Text(c, text).FontSize(12).NoWrap().TextColor(fg).Padding(2, 8, 2, 8).Background(bg).Radius(pillRadius)
}

// emptyState fills a page with an icon, a line and a hint.
func emptyState(c *ui.Context, icon *ui.SVG, title, hint string) {
	t := c.Theme()
	ui.Column(c).Fill().Center().Gap(10).Children(func() {
		if icon != nil {
			ui.Icon(c, icon).FontSize(40).TextColor(t.TextMuted)
		}
		ui.Text(c, title).FontSize(18).Bold()
		if hint != "" {
			ui.Text(c, hint).FontSize(13).TextColor(t.TextMuted).Wrap()
		}
	})
}

// kv is a two-column row: a muted key and a value.
func kv(c *ui.Context, key, value string) {
	t := c.Theme()
	ui.Row(c).FillWidth().Gap(12).AlignItems(ui.Start).Children(func() {
		ui.Text(c, key).Width(140).TextColor(t.TextMuted)
		ui.Text(c, value).Grow(1).Wrap()
	})
}

// jobPanel is the bottom strip of the window: the running job, its state,
// a log view, and a cancel button. The log area is the unified logView
// (textview.go), which renders the job's line stream in a read-only
// editor: soft-wrapped, scrollable, following the tail.
func (s *Shell) jobPanel(c *ui.Context, job *JobLine) {
	t := c.Theme()
	p := paletteOf(c)
	open := &s.jobOpen
	cancel, canCancel := s.src.(interface{ Cancel(id string) })
	if s.logs == nil {
		s.logs = newLogView()
	}
	s.logs.syncJob(job)
	ui.Column(c).FillWidth().Background(p.SurfaceContainer).BorderWidth(1, 0, 0, 0).BorderColor(p.OutlineVariant).Children(func() {
		ui.Row(c).FillWidth().Padding(8, 20, 8, 20).AlignItems(ui.Center).Gap(12).Children(func() {
			switch job.State {
			case "running":
				ui.Spinner(c)
			case "done":
				ui.Icon(c, iconCheck(c)).FontSize(14).TextColor(t.Success)
			case "failed":
				ui.Icon(c, iconAlert(c)).FontSize(14).TextColor(t.Danger)
			default:
				ui.Icon(c, iconClock(c)).FontSize(14).TextColor(t.TextMuted)
			}
			ui.Text(c, job.Title).Bold()
			if job.Detail != "" {
				ui.Text(c, job.Detail).FontSize(12).TextColor(t.TextMuted).SingleLine()
			}
			ui.Row(c).Grow(1)
			if job.State == "running" {
				if textButton(c, locales.ActionCancel()).Clicked() && canCancel {
					cancel.Cancel(job.ID)
				}
			}
			if textButton(c, map[bool]string{true: locales.JobHide(), false: locales.JobShow()}[*open]).Clicked() {
				*open = !*open
			}
		})
		if *open {
			ui.Box(c).FillWidth().Height(220).Padding(4, 12, 4, 20).Children(func() {
				s.logs.view(c).Fill()
			})
		}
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
func prefRow(c *ui.Context, last bool, label string, subtitle string, control func()) {
	p := paletteOf(c)
	ui.Column(c).FillWidth().Children(func() {
		// 内边距四边一致（上下 8 左右 16）。多行内容时标签钉在左上
		// （AlignItems Start），单行时标签列在 40px 行高内自居中
		// （AlignSelf Center）——单行与多行的标签基线因此一致。
		ui.Row(c).FillWidth().MinHeight(40).Padding(8, 16, 8, 16).AlignItems(ui.Start).Gap(12).Children(func() {
			ui.Column(c).Width(200).Shrink(0).MinHeight(24).AlignSelf(ui.Center).Gap(1).Children(func() {
				ui.Text(c, label).FontSize(13).SingleLine()
				if subtitle != "" {
					ui.Text(c, subtitle).FontSize(12).TextColor(p.OnSurfaceVariant).MaxLines(2).Ellipsis("…")
				}
			})
			// 控件区是列不是行：列宽被父行约束，内部的 FillWidth 子元素
			// 自然封顶；AlignItems(End) 让天然窄的控件（开关、按钮）右对齐。
			// 用 Row+Justify(End) 时内部宽行不受约束会向右溢出卡片。
			ui.Column(c).Grow(1).MinWidth(0).AlignItems(ui.End).Children(control)
		})
		if !last {
			ui.Box(c).FillWidth().Height(1).Background(p.OutlineVariant)
		}
	})
}

// prefGroup 是一组偏好行的分组容器：细边框圆角，行间的分隔由 prefRow 自带。
func prefGroup(c *ui.Context, title string, rows func()) {
	p := paletteOf(c)
	ui.Column(c).FillWidth().Gap(6).Children(func() {
		if title != "" {
			ui.Text(c, title).FontSize(12).Bold().TextColor(p.OnSurfaceVariant).Padding(0, 0, 4, 4)
		}
		ui.Column(c).FillWidth().Radius(12).Border(1, p.OutlineVariant).Children(rows)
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
func (s *Shell) actionErrBanner(c *ui.Context) {
	if s.config.actionErr == "" {
		return
	}
	t := c.Theme()
	p := paletteOf(c)
	ui.Box(c).FillWidth().Padding(8, 12).Radius(cardRadius).Background(p.ErrorContainer).Children(func() {
		ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
			ui.Text(c, s.config.actionErr).FontSize(12).TextColor(p.OnErrorContainer).Wrap().Grow(1)
			if textButton(c, "×").Clicked() {
				s.config.actionErr = ""
			}
		})
		_ = t
	})
}

// schemeValueEditor 渲染一个 Scheme 字面量值的编辑控件，并管理它的
// 草稿与提交节奏。单行值用单行输入框、Enter 提交；多行值用随内容长高
// 的 TextArea（1 到 12 行，超出滚动），Enter 在框内换行，Ctrl+Enter
// 提交。单行输入框装不下换行值，第二行溢出框外被裁掉一半，servers
// 字段的「半行字」就是这么来的。drafts 是调用方的草稿表（按 key 存），
// editable 为假时控件禁用。
func schemeValueEditor(c *ui.Context, drafts map[string]string, key, value string, editable bool, commit func(string)) {
	if _, ok := drafts[key]; !ok {
		drafts[key] = value
	}
	draft := drafts[key]
	if strings.Contains(draft, "\n") {
		ui.Column(c).Grow(1).MinWidth(0).Gap(2).Children(func() {
			area := ui.TextArea(c, &draft).Grow(1).MinWidth(0).Lines(1, 12).Disabled(!editable)
			if area.Changed() {
				drafts[key] = draft
			}
			if area.Shortcut(ui.Ctrl, ui.KeyEnter) {
				drafts[key] = draft
				if draft != value {
					commit(draft)
				}
			}
			area.KeyShortcuts(ui.Ctrl, ui.KeyEnter)
			ui.Text(c, locales.HintCtrlEnterCommit()).FontSize(11).TextColor(c.Theme().TextMuted)
		})
		return
	}
	input := ui.TextInput(c, &draft).Grow(1).MinWidth(0).Disabled(!editable)
	if input.Changed() {
		drafts[key] = draft
	}
	if input.Submitted() && draft != value {
		drafts[key] = draft
		commit(draft)
	}
}
