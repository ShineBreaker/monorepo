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

	"github.com/shinebreaker/guix-center/internal/gui"
	_ "github.com/shinebreaker/guix-center/locales"
)

func main() {
	shell := gui.New(nil)
	mygo.App.WhenReady(func() {
		mygo.NewWindow(mygo.WindowOptions{
			Title:           "Guix Center",
			Width:           1100,
			Height:          720,
			MinWidth:        860,
			MinHeight:       560,
			BackgroundColor: "light-dark(#f6f7f9, #0f1115)",
			StateKey:        "main",
			Content:         ui.View(shell.View),
		})
	})
	if err := mygo.App.Run(); err != nil {
		log.Fatal(err)
	}
}
