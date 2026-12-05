// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Guix Center is the control center of a Guix System: see and edit the
// config, add packages and services from the online directory, deploy,
// diff two generations and roll back. The window is native UI of MyGo;
// the privileged helper lives in cmd/guix-center-helper.
package main

import (
	"context"
	"log"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/gui"
	_ "github.com/shinebreaker/guix-center/locales"
)

func main() {
	core := app.New()
	shell := gui.New(gui.NewAppSource(core))
	var themes *gui.ThemeManager
	// Open 的耗时在索引与快照采集的 goroutine 上；仓库解析本身是
	// 毫秒级，但失败不该挡住窗口出现，所以后台开。
	go func() {
		if err := core.Open(""); err != nil {
			log.Printf("open repository: %v", err)
		}
	}()
	mygo.App.WhenReady(func() {
		title := "Guix Center"
		if gui.DebugActive() {
			title = "Guix Center [dev]"
		}
		mode := core.Settings().Appearance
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
			Content: ui.View(func(c *ui.Context) {
				ui.Themed(c, themes.Theme()).Fill().Children(func() {
					shell.View(c)
				})
			}),
		})
		// A theme reload or a system appearance change redraws the window;
		// the next frame reads the new palette from the manager.
		themes.OnChange(func() { win.Update(func() {}) })
		mygo.Theme.OnUpdated(func() {
			themes.SetDark(mygo.Theme.IsDark())
			win.Update(func() {})
		})
		go themes.Watch(context.Background())
		// Events from the goroutines of the app layer redraw the window;
		// the shell reads the app's state again on the next frame.
		core.Notify = func(e app.Event) { win.Update(func() { shell.OnEvent(e) }) }
	})
	if err := mygo.App.Run(); err != nil {
		log.Fatal(err)
	}
}
