// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Guix Center is the control center of a Guix System: see and edit the
// config, add packages and services from the online directory, deploy,
// diff two generations and roll back. The window is native UI of MyGo;
// the privileged helper lives in cmd/guix-center-helper.
package main

import (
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
	// Open 的耗时在索引与快照采集的 goroutine 上；仓库解析本身是
	// 毫秒级，但失败不该挡住窗口出现，所以后台开。
	go func() {
		if err := core.Open(""); err != nil {
			log.Printf("open repository: %v", err)
		}
	}()
	mygo.App.WhenReady(func() {
		win := mygo.NewWindow(mygo.WindowOptions{
			Title:           "Guix Center",
			Width:           1180,
			Height:          760,
			MinWidth:        900,
			MinHeight:       600,
			BackgroundColor: "light-dark(#f6f7f9, #0f1115)",
			StateKey:        "main",
			Content:         ui.View(shell.View),
		})
		// Events from the goroutines of the app layer redraw the window;
		// the shell reads the app's state again on the next frame.
		core.Notify = func(e app.Event) { win.Update(func() { shell.OnEvent(e) }) }
	})
	if err := mygo.App.Run(); err != nil {
		log.Fatal(err)
	}
}
