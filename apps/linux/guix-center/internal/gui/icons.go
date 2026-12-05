// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"sync"

	"github.com/egoist/mygo/ui"
)

// 图标来自 Lucide（https://lucide.dev，ISC 许可），取 24×24、描边 2 的路径。
// 颜色烘焙进 SVG 而不是 currentColor：mygo 的 SidebarItem 把图标色与
// 选中态颜色绑在同一个 Accent 通道（macOS 风格假设），MD3 导航抽屉无法
// 表达。烘焙后图标是恒定的 on-surface-variant 灰，选中态不变色，与
// Finder、Windows 设置同类；明暗两套由 bakeIcons 随主题切换。

func lucide(body string) *ui.SVG {
	return ui.MustParseSVG([]byte(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#45464F" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">` + body + `</svg>`))
}

func lucideDark(body string) *ui.SVG {
	return ui.MustParseSVG([]byte(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#C5C6D0" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">` + body + `</svg>`))
}

// 图标路径体是单一事实源，明暗两套 SVG 都从它派生。
const (
	deployBody   = `<path d="M12 2v8"/><path d="m4.5 10.5 7.5-7.5 7.5 7.5"/><path d="M4 14v6a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6"/>`
	configBody   = `<line x1="4" x2="4" y1="21" y2="14"/><line x1="4" x2="4" y1="10" y2="3"/><line x1="12" x2="12" y1="21" y2="12"/><line x1="12" x2="12" y1="8" y2="3"/><line x1="20" x2="20" y1="21" y2="16"/><line x1="20" x2="20" y1="12" y2="3"/><line x1="2" x2="6" y1="14" y2="14"/><line x1="10" x2="14" y1="8" y2="8"/><line x1="18" x2="22" y1="16" y2="16"/>`
	filesBody    = `<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>`
	gearBody     = `<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>`
	clockBody    = `<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>`
	gitBody      = `<line x1="6" x2="6" y1="3" y2="15"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/>`
	boxBody      = `<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>`
	serverBody   = `<rect width="20" height="8" x="2" y="2" rx="2" ry="2"/><rect width="20" height="8" x="2" y="14" rx="2" ry="2"/><line x1="6" x2="6.01" y1="6" y2="6"/><line x1="6" x2="6.01" y1="18" y2="18"/>`
	cpuBody      = `<rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/><path d="M15 2v2"/><path d="M15 20v2"/><path d="M2 15h2"/><path d="M2 9h2"/><path d="M20 15h2"/><path d="M20 9h2"/><path d="M9 2v2"/><path d="M9 20v2"/>`
	radioBody    = `<path d="M4.9 19.1C1 15.2 1 8.8 4.9 4.9"/><path d="M7.8 16.2c-2.3-2.3-2.3-6.1 0-8.5"/><circle cx="12" cy="12" r="2"/><path d="M16.2 7.8c2.3 2.3 2.3 6.1 0 8.5"/><path d="M19.1 4.9C23 8.8 23 15.1 19.1 19"/>`
	diskBody     = `<line x1="22" x2="2" y1="12" y2="12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><line x1="6" x2="6.01" y1="16" y2="16"/><line x1="10" x2="10.01" y1="16" y2="16"/>`
	searchBody   = `<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>`
	checkBody    = `<path d="M20 6 9 17l-5-5"/>`
	alertBody    = `<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>`
	plusBody     = `<path d="M5 12h14"/><path d="M12 5v14"/>`
	refreshBody  = `<path d="M21 12a9 9 0 1 1-3-6.7"/><polyline points="21 3 21 9 15 9"/>`
	terminalBody = `<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>`
	homeBody     = `<path d="m3 9 9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><polyline points="9 22 9 12 15 12 15 22"/>`
	lockBody     = `<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>`
)

var (
	iconDeploy   = lucide(deployBody)
	iconConfig   = lucide(configBody)
	iconFiles    = lucide(filesBody)
	iconGear     = lucide(gearBody)
	iconClock    = lucide(clockBody)
	iconGit      = lucide(gitBody)
	iconBox      = lucide(boxBody)
	iconServer   = lucide(serverBody)
	iconCpu      = lucide(cpuBody)
	iconRadio    = lucide(radioBody)
	iconDisk     = lucide(diskBody)
	iconSearch   = lucide(searchBody)
	iconCheck    = lucide(checkBody)
	iconAlert    = lucide(alertBody)
	iconPlus     = lucide(plusBody)
	iconRefresh  = lucide(refreshBody)
	iconTerminal = lucide(terminalBody)
	iconHome     = lucide(homeBody)
	iconLock     = lucide(lockBody)
)

// bakeIcons re-parses every icon in the gray of the appearance. The
// ThemeManager calls it when the effective appearance changes; views
// rebuild every frame, so the next frame reads the new SVGs. The theme
// watch goroutine may trigger it off the view thread, so writes go
// through the mutex; readers meet them a frame later, after the window's
// update serialization.
var iconMu sync.Mutex

func bakeIcons(dark bool) {
	iconMu.Lock()
	defer iconMu.Unlock()
	make := lucide
	if dark {
		make = lucideDark
	}
	iconDeploy = make(deployBody)
	iconConfig = make(configBody)
	iconFiles = make(filesBody)
	iconGear = make(gearBody)
	iconClock = make(clockBody)
	iconGit = make(gitBody)
	iconBox = make(boxBody)
	iconServer = make(serverBody)
	iconCpu = make(cpuBody)
	iconRadio = make(radioBody)
	iconDisk = make(diskBody)
	iconSearch = make(searchBody)
	iconCheck = make(checkBody)
	iconAlert = make(alertBody)
	iconPlus = make(plusBody)
	iconRefresh = make(refreshBody)
	iconTerminal = make(terminalBody)
	iconHome = make(homeBody)
	iconLock = make(lockBody)
}

// pluginIcon maps a plugin declaration's icon name to an icon; an unknown
// name falls back to files, the plugin default.
func pluginIcon(name string) *ui.SVG {
	switch name {
	case "box":
		return iconBox
	case "server":
		return iconServer
	case "cpu":
		return iconCpu
	case "radio":
		return iconRadio
	case "disk":
		return iconDisk
	case "terminal":
		return iconTerminal
	case "home":
		return iconHome
	case "settings":
		return iconGear
	case "lock":
		return iconLock
	}
	return iconFiles
}
