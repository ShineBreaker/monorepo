// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"os"
	"strings"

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
func (s *Shell) pageDebug(c *ui.Context) {
	t := c.Theme()
	ui.Scroll(c).Fill().Children(func() {
		ui.Column(c).FillWidth().Padding(pagePadding).Gap(cardGap).Children(func() {
			card(c, "模型统计", "真实仓库的集合、字段与问题计数", func() {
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
				kv(c, "集合总数", itoa(len(cols)))
				kv(c, "服务/软件/字符串/键值", fmt.Sprintf("%d / %d / %d / %d", services, packages, stringsCount, alist))
				kv(c, "条目总数", itoa(items))
				if sh, ok := s.src.(interface{ Stats() string }); ok {
					ui.Text(c, sh.Stats()).FontSize(12).TextColor(t.TextMuted).Wrap()
				}
			})
			card(c, "问题清单", "模型解析时记下的不支持形状与失败", func() {
				list := s.src.Issues()
				if len(list) == 0 {
					ui.Text(c, "无").FontSize(12).TextColor(t.TextMuted)
				}
				for _, is := range list {
					ui.Text(c, is.File+":"+itoa(is.Line)+" "+is.Message).FontSize(12).Wrap()
				}
			})
			card(c, "环境", "调试开关与版本", func() {
				kv(c, "调试开关", os.Getenv("GUIX_CENTER_DEBUG")+os.Getenv("GUIX_CENTER_FLAGS"))
			})
			ui.Column(c).Height(20)
		})
	})
}
