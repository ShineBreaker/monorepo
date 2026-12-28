// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"github.com/egoist/mygo/ui"

	kit "github.com/shinebreaker/monorepo/packages/go/mygokit"
)

// pluginIcon maps a plugin declaration's icon name to an icon; an unknown
// name falls back to files, the plugin default.
func pluginIcon(name string) *ui.SVG {
	switch name {
	case "box":
		return kit.IconBox()
	case "server":
		return kit.IconServer()
	case "cpu":
		return kit.IconCpu()
	case "radio":
		return kit.IconRadio()
	case "disk":
		return kit.IconDisk()
	case "terminal":
		return kit.IconTerminal()
	case "home":
		return kit.IconHome()
	case "settings":
		return kit.IconGear()
	case "lock":
		return kit.IconLock()
	}
	return kit.IconFiles()
}
