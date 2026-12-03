// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package gui draws the window of Guix Center with MyGo's native UI.
// Pages are thin: they read the App's state and call its methods; all
// work happens below internal/app. The shell here has the sidebar, the
// router and placeholder pages; real pages arrive with W6 and W7.
package gui

import (
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/locales"
)

// Shell is the window's state: the router and what the pages keep.
type Shell struct {
	router *ui.Router
}

// New makes the shell of a window, showing the deploy page first.
func New() *Shell { return &Shell{router: ui.NewRouter("/deploy")} }

// View builds the window for a frame.
func (s *Shell) View(c *ui.Context) {
	ui.Row(c).Fill().AlignItems(ui.Stretch).Children(func() {
		s.sidebar(c)
		s.router.View(c, func(r *ui.Route) {
			switch {
			case r.Match("/deploy"):
				r.Title(locales.NavDeploy())
				placeholder(c)
			case r.Match("/config"):
				r.Title(locales.NavConfig())
				placeholder(c)
			case r.Match("/files"):
				r.Title(locales.NavFiles())
				placeholder(c)
			case r.Match("/settings"):
				r.Title(locales.NavSettings())
				placeholder(c)
			default:
				r.Title(locales.AppName())
				placeholder(c)
			}
		})
	})
}

func (s *Shell) sidebar(c *ui.Context) {
	page := s.router.Path()
	if ui.Sidebar(c, &page, func() {
		ui.SidebarItem(c, "/deploy", nil, locales.NavDeploy())
		ui.SidebarItem(c, "/config", nil, locales.NavConfig())
		ui.SidebarItem(c, "/files", nil, locales.NavFiles())
		ui.SidebarItem(c, "/settings", nil, locales.NavSettings())
	}).Width(220).Changed() {
		s.router.Push(page)
	}
}

func placeholder(c *ui.Context) {
	ui.Column(c).Fill().Center().Gap(12).Children(func() {
		ui.Text(c, locales.AppName()).FontSize(28).Bold()
		ui.Text(c, locales.PageNotImplemented()).TextColor(c.Theme().TextMuted)
	})
}
