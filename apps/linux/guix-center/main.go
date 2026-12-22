// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Guix Center is the control center of a Guix System: see and edit the
// config, add packages and services from the online directory, deploy,
// diff two generations and roll back. The window is native UI of MyGo;
// the privileged helper lives in cmd/guix-center-helper.
package main

import (
	"context"
	"log"
	"os"

	"github.com/egoist/mygo"
	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/cli"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/gui"
	_ "github.com/shinebreaker/guix-center/locales"
)

func main() {
	// 命令行分流在一切图形初始化之前：GTK 是运行期 dlopen 的，
	// 不带参数才进窗口路径，命令行在纯终端与 SSH 会话里可用。
	if len(os.Args) > 1 {
		os.Exit(cli.Run(os.Args[1:], os.Stdout, os.Stderr))
	}
	core := app.New()
	shell := gui.New(gui.NewAppSource(core))
	var themes *gui.ThemeManager
	mygo.App.WhenReady(func() {
		title := "Guix Center"
		if gui.DebugActive() {
			title = "Guix Center [dev]"
		}
		st := core.Settings()
		mygo.App.SetLocale(st.Language)
		mode := st.Appearance
		if mode == "" {
			mode = "system"
		}
		themes = gui.NewThemeManager(gui.DefaultThemePath(), func() bool { return mygo.Theme.IsDark() }, mode)
		shell.AttachThemes(themes)
		win := mygo.NewWindow(mygo.WindowOptions{
			Title:     title,
			Width:     1180,
			Height:    760,
			MinWidth:  900,
			MinHeight: 600,
			StateKey:  "main",
			Content: ui.View(func() {
				// 主题经信号进入子树：文件热重载、深浅色切换都重算,
				// 不需要重建视图。信号在挂载前已由 SyncSignals 初始化。
				ui.Themed(gui.ThemeSignal()).Style(s.Width(s.Fill), s.Height(s.Fill)).Children(func() {
					shell.View()
				})
			}),
		})
		shell.SetWindow(win)
		shell.SetPost(func(fn func()) { win.Update(fn) })
		// 主题的初始发布与后续变化都在窗口线程推进信号；reload 本身可能
		// 在 Watch 的 goroutine 里跑，不能在那里写信号。
		themes.SyncSignals()
		// reload 的回调跑在触发它的线程上（Watch 轮询 goroutine 或
		// SetDark 的窗口线程），信号写必须回到窗口线程。
		themes.OnChange(func() { win.Update(func() { themes.SyncSignals() }) })
		mygo.Theme.OnUpdated(func() {
			win.Update(func() { themes.SetDark(mygo.Theme.IsDark()) })
		})
		go themes.Watch(context.Background())
		// 应用层的事件在窗口线程落地：壳的信号在这里写，绑定自然醒来。
		core.Notify = func(e app.Event) { win.Update(func() { shell.OnEvent(e) }) }
		go func() {
			if err := core.Open(""); err != nil {
				log.Printf("open repository: %v", err)
			}
		}()
	})
	if err := mygo.App.Run(); err != nil {
		log.Fatal(err)
	}
}
