// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package mygokit

import (
	"github.com/egoist/mygo/ui"
)

// 图标来自 Lucide（https://Lucide.dev，ISC 许可），取 24×24、描边 2 的路径。
// ui.Icon 把 SVG 形状画成继承的文本色，内部 stroke 颜色不参与显示，
// 所以一份 SVG 足够；返回函数形态只是顺 ui.Icon 的 SVGValue 契约
// （函数值会被跟踪求值），图标本身不随主题换内容。
func Lucide(body string) func() *ui.SVG {
	svg := ui.MustParseSVG([]byte(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">` + body + `</svg>`))
	return func() *ui.SVG { return svg }
}

// 图标路径体是单一事实源，明暗两套 SVG 都从它派生。
const (
	DeployBody = `<path d="M12 2v8"/><path d="m4.5 10.5 7.5-7.5 7.5 7.5"/><path d="M4 14v6a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-6"/>`
	ConfigBody = `<line x1="4" x2="4" y1="21" y2="14"/><line x1="4" x2="4" y1="10" y2="3"/><line x1="12" x2="12" y1="21" y2="12"/><line x1="12" x2="12" y1="8" y2="3"/><line x1="20" x2="20" y1="21" y2="16"/><line x1="20" x2="20" y1="12" y2="3"/><line x1="2" x2="6" y1="14" y2="14"/><line x1="10" x2="14" y1="8" y2="8"/><line x1="18" x2="22" y1="16" y2="16"/>`
	FilesBody  = `<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>`
	GearBody   = `<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>`
	ClockBody  = `<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>`
	GitBody    = `<line x1="6" x2="6" y1="3" y2="15"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/>`
	BoxBody    = `<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>`
	ServerBody = `<rect width="20" height="8" x="2" y="2" rx="2" ry="2"/><rect width="20" height="8" x="2" y="14" rx="2" ry="2"/><line x1="6" x2="6.01" y1="6" y2="6"/><line x1="6" x2="6.01" y1="18" y2="18"/>`
	CpuBody    = `<rect x="4" y="4" width="16" height="16" rx="2"/><rect x="9" y="9" width="6" height="6"/><path d="M15 2v2"/><path d="M15 20v2"/><path d="M2 15h2"/><path d="M2 9h2"/><path d="M20 15h2"/><path d="M20 9h2"/><path d="M9 2v2"/><path d="M9 20v2"/>`
	RadioBody  = `<path d="M4.9 19.1C1 15.2 1 8.8 4.9 4.9"/><path d="M7.8 16.2c-2.3-2.3-2.3-6.1 0-8.5"/><circle cx="12" cy="12" r="2"/><path d="M16.2 7.8c2.3 2.3 2.3 6.1 0 8.5"/><path d="M19.1 4.9C23 8.8 23 15.1 19.1 19"/>`
	DiskBody   = `<line x1="22" x2="2" y1="12" y2="12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><line x1="6" x2="6.01" y1="16" y2="16"/><line x1="10" x2="10.01" y1="16" y2="16"/>`

	CheckBody    = `<path d="M20 6 9 17l-5-5"/>`
	DownloadBody = `<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/>`
	LoaderBody   = `<path d="M21 12a9 9 0 1 1-6.219-8.56"/>`
	AlertBody    = `<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>`

	TerminalBody = `<polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/>`
	HomeBody     = `<path d="m3 9 9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><polyline points="9 22 9 12 15 12 15 22"/>`
	LockBody     = `<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>`
	ChevronBody  = `<polyline points="6 9 12 15 18 9"/>`

	BookBody         = `<path d="M12 7v14"/><path d="M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z"/>`
	SearchBody       = `<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>`
	HelpBody         = `<circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/>`
	CloseBody        = `<path d="M18 6 6 18"/><path d="m6 6 12 12"/>`
	BackBody         = `<path d="m15 18-6-6 6-6"/>`
	ForwardBody      = `<path d="m9 18 6-6-6-6"/>`
	ExternalBody     = `<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>`
	GlobeBody        = `<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>`
	CompassBody      = `<circle cx="12" cy="12" r="10"/><polygon points="16.24 7.76 14.12 14.12 7.76 16.24 9.88 9.88 16.24 7.76"/>`
	CodeBody         = `<polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/>`
	UndoBody         = `<path d="M3 7v6h6"/><path d="M21 17a9 9 0 0 0-9-9 9 9 0 0 0-6 2.3L3 13"/>`
	KeyboardBody     = `<rect width="20" height="16" x="2" y="4" rx="2"/><path d="M6 8h.01"/><path d="M10 8h.01"/><path d="M14 8h.01"/><path d="M18 8h.01"/><path d="M8 12h.01"/><path d="M12 12h.01"/><path d="M16 12h.01"/><path d="M7 16h10"/>`
	ZapBody          = `<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>`
	RefreshBody      = `<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>`
	ChevronRightBody = `<path d="m9 18 6-6-6-6"/>`
	ChevronUpBody    = `<polyline points="18 15 12 9 6 15"/>`
	FilterBody       = `<polygon points="22 3 2 3 10 12.46 10 19 14 21 14 12.46 22 3"/>`
	FolderOpenBody   = `<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>`
	FileTextBody     = `<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>`
)

var (
	IconDeploy   = Lucide(DeployBody)
	IconConfig   = Lucide(ConfigBody)
	IconFiles    = Lucide(FilesBody)
	IconGear     = Lucide(GearBody)
	IconClock    = Lucide(ClockBody)
	IconDownload = Lucide(DownloadBody)
	IconLoader   = Lucide(LoaderBody)
	IconGit      = Lucide(GitBody)
	IconBox      = Lucide(BoxBody)
	IconServer   = Lucide(ServerBody)
	IconCpu      = Lucide(CpuBody)
	IconRadio    = Lucide(RadioBody)
	IconDisk     = Lucide(DiskBody)

	IconCheck = Lucide(CheckBody)
	IconAlert = Lucide(AlertBody)

	IconTerminal = Lucide(TerminalBody)
	IconHome     = Lucide(HomeBody)
	IconLock     = Lucide(LockBody)
	IconChevron  = Lucide(ChevronBody)

	IconBook         = Lucide(BookBody)
	IconSearch       = Lucide(SearchBody)
	IconHelp         = Lucide(HelpBody)
	IconClose        = Lucide(CloseBody)
	IconBack         = Lucide(BackBody)
	IconForward      = Lucide(ForwardBody)
	IconExternal     = Lucide(ExternalBody)
	IconGlobe        = Lucide(GlobeBody)
	IconCompass      = Lucide(CompassBody)
	IconCode         = Lucide(CodeBody)
	IconUndo         = Lucide(UndoBody)
	IconKeyboard     = Lucide(KeyboardBody)
	IconZap          = Lucide(ZapBody)
	IconRefresh      = Lucide(RefreshBody)
	IconChevronRight = Lucide(ChevronRightBody)
	IconChevronUp    = Lucide(ChevronUpBody)
	IconFilter       = Lucide(FilterBody)
	IconFolder       = IconFiles
	IconFolderOpen   = Lucide(FolderOpenBody)
	IconFileText     = Lucide(FileTextBody)
)
