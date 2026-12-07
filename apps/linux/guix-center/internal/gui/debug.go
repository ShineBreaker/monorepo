// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"os"
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// Debug gates the development affordances. GUIX_CENTER_DEBUG=1 turns them
// all on; individual flags in GUIX_CENTER_FLAGS (comma-separated) turn on
// one each: stats, routes, fake.
type Debug struct {
	On     bool
	Stats  bool // the debug page with model statistics
	Routes bool // log every navigation
}

// DebugActive reports whether any debug flag is on, for the window title.
func DebugActive() bool { return debugOn().On }

// debugOn reports the flags the environment asks for.
func debugOn() Debug {
	d := Debug{}
	if os.Getenv("GUIX_CENTER_DEBUG") != "" {
		d.On, d.Stats, d.Routes = true, true, true
	}
	for _, f := range strings.Split(os.Getenv("GUIX_CENTER_FLAGS"), ",") {
		switch strings.TrimSpace(f) {
		case "stats":
			d.Stats = true
		case "routes":
			d.Routes = true
		}
	}
	if d.Stats || d.Routes {
		d.On = true
	}
	return d
}

// pageDebug is the debug console: model statistics, collection census and
// the issue list, all in one page reachable only with the debug flag.
func (s *Shell) pageDebug() {
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			card("模型统计", "真实仓库的集合、字段与问题计数", func() {
				cols := s.src.Collections()
				var services, packages, stringsCount, alist, items int
				for _, col := range cols {
					switch col.Kind {
					case "services":
						services++
					case "packages":
						packages++
					case "strings":
						stringsCount++
					case "alist":
						alist++
					}
					for _, g := range col.Groups {
						items += len(g.Items)
					}
				}
				kv("集合总数", itoa(len(cols)))
				kv("服务/软件/字符串/键值", fmt.Sprintf("%d / %d / %d / %d", services, packages, stringsCount, alist))
				kv("条目总数", itoa(items))
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if sh, ok := s.src.(interface{ Stats() string }); ok {
					ui.Text(sh.Stats()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				}
			})
			card("问题清单", "模型解析时记下的不支持形状与失败", func() {
				list := s.src.Issues()
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if len(list) == 0 {
					ui.Text("无").Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
				}
				// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				for _, is := range list {
					ui.Text(is.File + ":" + itoa(is.Line) + " " + is.Message).Style(style.FontSize(12))
				}
			})
			card("环境", "调试开关与版本", func() {
				kv("调试开关", os.Getenv("GUIX_CENTER_DEBUG")+os.Getenv("GUIX_CENTER_FLAGS"))
			})
			ui.Column().Style(style.Height(20))
		})
	})
}
