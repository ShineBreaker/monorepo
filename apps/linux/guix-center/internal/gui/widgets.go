// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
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
	p := paletteOf(c)
	return ui.ButtonBase(c).Padding(6, 14).Radius(controlRadius).Background(p.Primary).TextColor(p.OnPrimary).Children(func() {
		ui.Text(c, label).FontSize(13)
	})
}

// tonalButton is the row action: secondary_container on
// on_secondary_container.
func tonalButton(c *ui.Context, label string) ui.Element {
	p := paletteOf(c)
	return ui.ButtonBase(c).Padding(6, 12).Radius(controlRadius).Background(p.SecondaryContainer).TextColor(p.OnSecondaryContainer).Children(func() {
		ui.Text(c, label).FontSize(13)
	})
}

// textButton is the weak action: no fill, primary text.
func textButton(c *ui.Context, label string) ui.Element {
	p := paletteOf(c)
	return ui.ButtonBase(c).Padding(6, 10).Radius(controlRadius).TextColor(p.Primary).Children(func() {
		ui.Text(c, label).FontSize(13)
	})
}

// dangerTextButton is a destructive weak action: no fill, error text.
func dangerTextButton(c *ui.Context, label string) ui.Element {
	p := paletteOf(c)
	return ui.ButtonBase(c).Padding(6, 10).Radius(controlRadius).TextColor(p.Error).Children(func() {
		ui.Text(c, label).FontSize(13)
	})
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
// the last lines, and a cancel button.
func jobPanel(c *ui.Context, job *JobLine, open *bool, onCancel func()) {
	t := c.Theme()
	p := paletteOf(c)
	lines := jobLines(job)
	ui.Column(c).FillWidth().Background(p.SurfaceContainer).BorderWidth(1, 0, 0, 0).BorderColor(p.OutlineVariant).Children(func() {
		ui.Row(c).FillWidth().Padding(8, 20, 8, 20).AlignItems(ui.Center).Gap(12).Children(func() {
			switch job.State {
			case "running":
				ui.Spinner(c)
			case "done":
				ui.Icon(c, iconCheck).FontSize(14).TextColor(t.Success)
			case "failed":
				ui.Icon(c, iconAlert).FontSize(14).TextColor(t.Danger)
			default:
				ui.Icon(c, iconClock).FontSize(14).TextColor(t.TextMuted)
			}
			ui.Text(c, job.Title).Bold()
			if job.Detail != "" {
				ui.Text(c, job.Detail).FontSize(12).TextColor(t.TextMuted).SingleLine()
			}
			ui.Row(c).Grow(1)
			if job.State == "running" {
				if textButton(c, locales.ActionCancel()).Clicked() && onCancel != nil {
					onCancel()
				}
			}
			if textButton(c, map[bool]string{true: locales.JobHide(), false: locales.JobShow()}[*open]).Clicked() {
				*open = !*open
			}
		})
		if *open {
			ui.Scroll(c).FillWidth().Height(220).Children(func() {
				ui.Column(c).FillWidth().Padding(8, 20, 12, 20).Gap(2).Children(func() {
					for _, l := range lines {
						ui.Text(c, l).FontSize(12).Wrap()
					}
				})
			})
		}
	})
}

func jobLines(job *JobLine) []string {
	if job == nil {
		return nil
	}
	return job.Lines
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
// the lines for display.
type JobLine struct {
	Title  string
	State  string
	Detail string
	Lines  []string
}
