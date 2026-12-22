// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/command"

	"github.com/shinebreaker/guix-center/internal/guixdoc"
	"github.com/shinebreaker/guix-center/locales"
)

// bindGlobalShortcuts 在窗口根作用域注册全应用快捷键（用 ui.Shortcut 而非
// root.OnShortcut，因为后者会覆写同一元素的单个 OnKey 处理器，且不响应无焦点状态）。
func (s *Shell) bindGlobalShortcuts() {
	ui.Shortcut(ui.Cmd, ui.KeyK, func() {
		s.palette.Open.Set(!s.palette.Open.Peek())
	})
	ui.Shortcut(0, ui.KeySlash, func() {
		if s.ctx != nil && s.ctx.FocusTakesText() {
			return
		}
		switch s.router.Path() {
		case "/config/software":
			if el, ok := s.config.searchInputs["packages"]; ok {
				el.Focus()
			}
		case "/config/services":
			if el, ok := s.config.searchInputs["services"]; ok {
				el.Focus()
			}
		}
	})
	ui.Shortcut(0, ui.KeyF1, func() {
		s.toggleDocDrawer()
	})
	ui.Shortcut(ui.Cmd, ui.KeyZ, func() {
		s.undoLast()
	})
	ui.Shortcut(ui.Cmd, ui.KeyR, func() {
		s.refreshWithFeedback()
	})
	ui.Shortcut(0, ui.KeyF5, func() {
		s.refreshWithFeedback()
	})
	ui.Shortcut(ui.Cmd, ui.KeyJ, func() {
		s.toggleJobPanel()
	})
	ui.Shortcut(ui.Cmd, ui.KeyComma, func() {
		s.navigateTo("/settings")
	})
	ui.Shortcut(ui.Cmd, ui.KeySlash, func() {
		s.shortcutsOpen.Set(!s.shortcutsOpen.Peek())
	})
	ui.Shortcut(ui.Alt, ui.KeyLeft, func() {
		if s.router.CanGoBack() {
			s.router.Back()
		}
	})
	ui.Shortcut(ui.Alt, ui.KeyRight, func() {
		if s.router.CanGoForward() {
			s.router.Forward()
		}
	})
	navKeys := []struct {
		key  ui.Key
		path string
	}{
		{ui.Key1, "/deploy"},
		{ui.Key2, "/config/software"},
		{ui.Key3, "/config/services"},
		{ui.Key4, "/config/system"},
		{ui.Key5, "/config/network"},
		{ui.Key6, "/config/desktop"},
		{ui.Key7, "/config/files"},
	}
	for _, nk := range navKeys {
		target := nk.path
		ui.Shortcut(ui.Cmd, nk.key, func() {
			s.navigateTo(s.sidebarTarget(target))
		})
	}
}

func (s *Shell) navigateTo(target string) {
	if target != "" && target != s.router.Path() {
		s.router.Push(target)
	}
}

// setHighlight 标记跨页跳转后的目标行锚点，让用户的视线在页面切换后有明确落点。
func (s *Shell) setHighlight(key string) {
	if s.highlightKey != nil {
		s.highlightKey.Set(key)
	}
}

// isHighlighted 报告某个行键是否是最近一次跳转的目标（订阅 highlightKey）。
func (s *Shell) isHighlighted(key string) bool {
	if s.highlightKey == nil || key == "" {
		return false
	}
	return s.highlightKey.Get() == key
}

// toggleJobPanel 切换底部作业日志条：若当前无作业则提示，若上次完成作业已关闭则重新展开。
func (s *Shell) toggleJobPanel() {
	job := s.currentJob()
	if job == nil {
		s.toastInfo("当前没有运行中或最近的作业", "")
		return
	}
	if s.jobDismissedID.Peek() == job.ID && job.ID != "" {
		s.jobDismissedID.Set("")
		s.jobOpen.Set(true)
		return
	}
	s.jobOpen.Set(!s.jobOpen.Peek())
}

// toggleAppearance 在浅色与深色显示模式间快速切换，并给出即时提示。
func (s *Shell) toggleAppearance() {
	dark := paletteOf().Dark
	next := "dark"
	label := "已切换至深色外观"
	if dark {
		next = "light"
		label = "已切换至浅色外观"
	}
	s.setAppearance(locales.AppearanceName(next))
	s.toastInfo(label, "可在设置中切回跟随系统")
}

// commandPalette 挂载上下文感知的全局搜索与可执行指令面板（Ctrl+K 与侧栏入口共享）。
// 上下文推荐指令置顶（可撤销操作、待应用部署、未提交改动、频道锁定），
// 随后是带快捷键提示的页面导航、集合、包、服务、字段、源码文件与离线手册。
func (s *Shell) commandPalette() {
	items := func() []command.Item {
		_ = s.srcRev.Get()
		if s.undoRev != nil {
			_ = s.undoRev.Get()
		}
		ov := s.src.Overview()
		q := strings.TrimSpace(s.palette.Query.Get())
		var out []command.Item
		seen := make(map[string]bool, 64)
		add := func(it command.Item) {
			if it.ID == "" || seen[it.ID] {
				return
			}
			seen[it.ID] = true
			out = append(out, it)
		}

		// 1. 上下文感知的推荐指令（按当前状态动态置顶）
		if s.canUndo() {
			add(command.Item{
				ID:       "cmd:undo",
				Title:    "撤销上次更改：" + s.undoSummary(),
				Detail:   "快捷指令 · 通过编辑快照链无损恢复",
				Keywords: "undo revert restore 撤销 回退 恢复",
				Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.KeyZ},
			})
		}
		if ov.PendingCount > 0 {
			add(command.Item{
				ID:       "cmd:apply",
				Title:    "应用待部署更改（" + itoa(ov.PendingCount) + " 层有变化）",
				Detail:   "快捷指令 · 打开部署确认并预览语义差异",
				Keywords: "apply deploy reconfigure rebuild 应用 部署 重建",
			})
			add(command.Item{
				ID:       "cmd:apply-home",
				Title:    "仅应用 Home 更改",
				Detail:   "快捷指令 · 仅重建用户 Home 环境",
				Keywords: "apply home reconfigure 仅应用 用户",
			})
		}
		if ov.Uncommitted > 0 {
			add(command.Item{
				ID:       "cmd:commit",
				Title:    "提交 Git 改动（" + itoa(ov.Uncommitted) + " 个文件）",
				Detail:   "快捷指令 · 查看差异或直接提交已暂存改动",
				Keywords: "git commit save stage 提交 保存 暂存",
			})
		}
		if ov.GuixRevisionDiffers {
			add(command.Item{
				ID:       "cmd:lock-channels",
				Title:    "锁定当前频道版本（写入 channel.lock）",
				Detail:   "快捷指令 · 使锁文件与当前运行世代保持一致",
				Keywords: "lock channels pin 锁定 频道 锁",
			})
		}

		// 2. 常用页面导航（附带数字快捷键标注）
		navItems := []command.Item{
			{ID: "nav:/deploy", Title: locales.NavDeploy(), Detail: "部署总览、意图引导与最近作业", Keywords: "deploy overview apply rebuild 部署 当前 应用", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.Key1}},
			{ID: "nav:/config/software", Title: locales.NavSoftware(), Detail: "搜索并管理软件包集合", Keywords: "software packages apps 软件 软件包", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.Key2}},
			{ID: "nav:/config/services", Title: locales.NavServices(), Detail: "管理与配置系统及 Home 服务", Keywords: "services shepherd daemon 服务", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.Key3}},
			{ID: "nav:/config/system", Title: locales.NavSystem(), Detail: "主机名、时区、内核、引导与文件系统", Keywords: "system hostname timezone kernel bootloader 系统 主机名 时区", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.Key4}},
			{ID: "nav:/config/network", Title: locales.NavNetwork(), Detail: "网络配置与网络服务", Keywords: "network wifi ssh vpn firewall 网络", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.Key5}},
			{ID: "nav:/config/desktop", Title: locales.NavDesktop(), Detail: "桌面环境、显示与音频服务", Keywords: "desktop wayland xorg audio font 桌面", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.Key6}},
			{ID: "nav:/config/files", Title: locales.NavFiles(), Detail: "查看配置源码、Git 改动与待应用差异", Keywords: "files git diff source 文件 源码 差异", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.Key7}},
			{ID: "nav:/deploy/history", Title: locales.TabHistory(), Detail: "编辑快照与系统/Home 世代对比回滚", Keywords: "history generation rollback snapshot 历史 世代 回滚"},
			{ID: "nav:/deploy/channels", Title: locales.TabChannels(), Detail: "查看、更新与锁定频道", Keywords: "channels pull lock 频道 锁"},
			{ID: "nav:/deploy/maintenance", Title: locales.TabMaintenance(), Detail: "清理存储、删除旧世代与代码格式化", Keywords: "gc prune format 维护 清理 格式化"},
			{ID: "nav:/docs", Title: "Guix 手册", Detail: "离线阅读 GNU Guix 参考手册与 Cookbook", Keywords: "docs manual info help cookbook 手册 文档 帮助 新手"},
			{ID: "nav:/settings", Title: locales.NavSettings(), Detail: "仓库路径、提权方式、外观与语言", Keywords: "settings appearance theme language 设置 外观 主题 语言", Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.KeyComma}},
		}
		for _, it := range navItems {
			add(it)
		}

		// 3. 常驻可执行指令
		if adv := s.adv(); adv != nil {
			hosts := adv.Hosts()
			active := adv.ActiveHost()
			if len(hosts) > 1 {
				for _, h := range hosts {
					label := orDefault(h.Title, h.Name)
					detail := "切换多主机配置 · " + h.Entry
					if h.Name == active {
						detail += "（当前激活）"
					}
					add(command.Item{
						ID:       "host:" + h.Name,
						Title:    "切换主机配置: " + label,
						Detail:   detail,
						Keywords: "host switch machine entry 主机 切换 入口 " + h.Name + " " + label,
					})
				}
			}
		}
		add(command.Item{
			ID:       "cmd:service-wizard",
			Title:    "添加自定义 / 扩展服务（simple-service 向导）",
			Detail:   "快捷指令 · 文件映射、环境变量、Shepherd 守护/定时任务、udev、激活钩子、镜像源、Hosts",
			Keywords: "simple-service wizard custom service etc shepherd udev activation 向导 自定义 扩展服务",
		})
		add(command.Item{
			ID:       "cmd:refresh",
			Title:    "刷新仓库与系统状态",
			Detail:   "快捷指令 · 重新扫描配置仓库、Git 状态与世代信息",
			Keywords: "refresh reload sync 刷新 重载 同步",
			Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.KeyR},
		})
		add(command.Item{
			ID:       "cmd:pull",
			Title:    "更新 Guix 频道（guix pull）",
			Detail:   "快捷指令 · 拉取最新频道提交并重建索引",
			Keywords: "pull update channels 更新 拉取 频道",
		})
		add(command.Item{
			ID:       "cmd:gc",
			Title:    "清理 /gnu/store 垃圾（GC）",
			Detail:   "快捷指令 · 回收不再被引用的存储构建产物",
			Keywords: "gc garbage collect store clean 垃圾回收 清理 空间",
		})
		add(command.Item{
			ID:       "cmd:toggle-theme",
			Title:    "切换浅色 / 深色外观",
			Detail:   "快捷指令 · 立即在浅色与深色配色间切换",
			Keywords: "theme dark light appearance 主题 深色 浅色 夜间 外观",
		})
		add(command.Item{
			ID:       "cmd:toggle-job",
			Title:    "展开 / 折叠作业日志面板",
			Detail:   "快捷指令 · 查看最近或运行中的命令输出",
			Keywords: "job log terminal output panel 作业 日志 终端 面板",
			Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.KeyJ},
		})
		add(command.Item{
			ID:       "cmd:docs-drawer",
			Title:    "打开当前页上下文手册",
			Detail:   "快捷指令 · 在右侧抽屉打开与当前页面相关的官方章节",
			Keywords: "help manual drawer docs 帮助 手册 抽屉",
			Shortcut: command.Shortcut{Mods: 0, Key: ui.KeyF1},
		})
		add(command.Item{
			ID:       "cmd:shortcuts",
			Title:    "查看键盘快捷键一览",
			Detail:   "快捷指令 · 显示全应用快捷键速查表",
			Keywords: "shortcuts keys hotkeys keyboard 快捷键 键盘 帮助",
			Shortcut: command.Shortcut{Mods: ui.Ctrl, Key: ui.KeySlash},
		})

		// 4. 配置集合、软件、服务、字段、文件与离线手册
		for _, col := range s.src.Collections() {
			route := "/config/software"
			if col.Kind == "services" || col.Modify != nil {
				route = "/config/services"
			} else if col.Kind == "file-systems" {
				route = "/config/system"
			}
			add(command.Item{
				ID:       "nav:" + route + "#" + col.ID,
				Title:    col.Title,
				Detail:   locales.LayerName(col.Layer) + " · " + col.File,
				Keywords: col.Define + " " + col.Channel + " " + col.Category + " " + col.Doc,
			})
			for _, g := range col.Groups {
				for _, item := range g.Items {
					if col.Kind == "packages" {
						add(command.Item{
							ID:       "pkg:" + item.Text,
							Title:    item.Text,
							Detail:   "软件包 · " + col.Title,
							Keywords: item.Note + " " + col.Title,
						})
					} else if col.Kind == "services" {
						target := "/config/services"
						if p, _, ok := serviceDomainPage(item.Domain); ok {
							target = p
						}
						add(command.Item{
							ID:       "svc:" + target + "|" + col.ID + "#" + itoa(item.Index),
							Title:    item.Text,
							Detail:   "服务 · " + col.Title,
							Keywords: item.Note + " " + col.Title + " " + item.Domain,
						})
					}
				}
			}
		}
		for _, group := range []string{"system", "network", "desktop"} {
			for _, f := range s.src.Fields(group) {
				add(command.Item{
					ID:       "field:/config/" + group + "|" + f.ID,
					Title:    f.Title,
					Detail:   "配置字段 · " + domainLabel(group),
					Keywords: f.FieldName + " " + f.Doc + " " + f.Value,
				})
			}
		}
		filePaths := s.src.Files()
		if adv := s.adv(); adv != nil {
			if repoFiles := adv.RepoFiles(); len(repoFiles) > 0 {
				filePaths = repoFiles
			}
		}
		for _, path := range filePaths {
			add(command.Item{
				ID:       "file:" + path,
				Title:    path,
				Detail:   "仓库文件与脚本",
				Keywords: "file scm script rules 源码 脚本 文件 " + path,
			})
		}
		if s.docs.lib != nil && s.docs.lib.Available() {
			lang := s.preferredDocLang()
			guides, hits := s.paletteDocResults(lang, q)
			for _, g := range guides {
				add(command.Item{
					ID:       "doc:" + g.Manual + "|" + g.NodeName + "|",
					Title:    "手册 · " + g.Title,
					Detail:   g.Summary,
					Keywords: "guix docs guide 手册 新手 " + g.NodeName + " " + g.FallbackEn,
				})
			}
			for _, hit := range hits {
				add(command.Item{
					ID:       "doc:" + hit.Manual + "|" + hit.NodeName + "|" + hit.Anchor,
					Title:    orDefault(hit.Title, hit.NodeName),
					Detail:   manualDisplayName(hit.Manual) + " · " + matchKindLabel(hit.MatchKind) + " · " + hit.Snippet,
					Keywords: q + " " + hit.NodeName + " " + hit.Title,
				})
			}
		}
		return out
	}
	command.Palette(s.palette, items, func(id string) {
		s.executeCommand(id)
	})
}

// executeCommand 执行命令面板选中的条目（指令、导航、包、服务、字段、文件、文档）。
func (s *Shell) executeCommand(id string) {
	switch {
	case strings.HasPrefix(id, "cmd:"):
		switch strings.TrimPrefix(id, "cmd:") {
		case "undo":
			s.undoLast()
		case "apply":
			s.openApply(false)
		case "apply-home":
			s.openApply(true)
		case "commit":
			git := s.src.GitState()
			staged := gitEntriesOn(git.Entries, sideStaged)
			if len(staged) > 0 {
				s.openGitCommit(git.Root, staged)
			} else {
				s.navigateTo("/config/files")
			}
		case "lock-channels":
			s.lockChannels()
		case "service-wizard":
			s.openServiceWizard("file-map", "home")
		case "refresh":
			s.refreshWithFeedback()
		case "pull":
			s.pull()
		case "gc":
			s.gc()
		case "toggle-theme":
			s.toggleAppearance()
		case "toggle-job":
			s.toggleJobPanel()
		case "docs-drawer":
			s.toggleDocDrawer()
		case "shortcuts":
			s.shortcutsOpen.Set(true)
		}
	case strings.HasPrefix(id, "host:"):
		name := strings.TrimPrefix(id, "host:")
		if adv := s.adv(); adv != nil {
			if err := adv.SelectHost(name); err != nil {
				s.toastError("切换主机失败", err.Error())
			} else {
				s.toastInfo("已切换主机配置: "+name, "")
			}
		}
	case strings.HasPrefix(id, "nav:"):
		target := strings.TrimPrefix(id, "nav:")
		if idx := strings.IndexByte(target, '#'); idx > 0 {
			s.setHighlight("coll:" + target[idx+1:])
			target = target[:idx]
		} else {
			s.setHighlight("")
		}
		s.navigateTo(target)
	case strings.HasPrefix(id, "pkg:"):
		name := strings.TrimPrefix(id, "pkg:")
		s.navigateTo("/config/software")
		s.config.detailPackage = name
		s.config.detailOpen.Set(true)
	case strings.HasPrefix(id, "svc:"):
		rest := strings.TrimPrefix(id, "svc:")
		if target, rowKey, ok := strings.Cut(rest, "|"); ok {
			s.config.expandedService = rowKey
			s.setHighlight(rowKey)
			s.config.touch()
			s.navigateTo(target)
		}
	case strings.HasPrefix(id, "field:"):
		rest := strings.TrimPrefix(id, "field:")
		if target, fieldID, ok := strings.Cut(rest, "|"); ok {
			s.setHighlight("field:" + fieldID)
			s.navigateTo(target)
		}
	case strings.HasPrefix(id, "file:"):
		path := strings.TrimPrefix(id, "file:")
		s.openFileAtLine(path, 0)
	case strings.HasPrefix(id, "doc:"):
		rest := strings.TrimPrefix(id, "doc:")
		parts := strings.SplitN(rest, "|", 3)
		if len(parts) == 3 {
			s.openDocNode(parts[0], parts[1], parts[2], true)
		} else {
			s.openDocNode(guixdoc.ManualGuix, "Top", "", false)
		}
	}
}

// shortcutsDialog 展示全应用键盘快捷键速查表（Ctrl+/ 打开，Esc 关闭），
// 让所有键盘优先工作流可一眼发现。
func (s *Shell) shortcutsDialog() {
	type binding struct {
		keys  string
		label string
	}
	type group struct {
		title string
		items []binding
	}
	left := []group{
		{
			title: "全局与指令",
			items: []binding{
				{ui.ShortcutText(ui.Cmd, ui.KeyK), "打开全局命令与搜索面板"},
				{"/", "聚焦当前页悬浮搜索栏"},
				{ui.ShortcutText(ui.Cmd, ui.KeyZ), "撤销上次配置编辑"},
				{ui.ShortcutText(ui.Cmd, ui.KeyR) + " / F5", "刷新仓库与系统状态"},
				{ui.ShortcutText(ui.Cmd, ui.KeyJ), "展开 / 折叠作业日志面板"},
				{"F1", "打开当前页上下文手册抽屉"},
				{ui.ShortcutText(ui.Cmd, ui.KeySlash), "显示 / 隐藏本快捷键一览"},
			},
		},
		{
			title: "对话框与编辑",
			items: []binding{
				{"Enter", "提交单行输入 / 确认密码与落点"},
				{ui.ShortcutText(ui.Cmd, ui.KeyEnter), "提交多行代码 / 提交 Git 说明"},
				{ui.ShortcutText(ui.Cmd, ui.KeyS), "应用代码片段修改"},
				{ui.ShortcutText(ui.Cmd|ui.Shift, ui.KeyF), "格式化当前代码片段"},
				{"Esc", "放弃编辑 / 关闭弹窗与面板"},
			},
		},
	}
	right := []group{
		{
			title: "快速导航",
			items: []binding{
				{"Alt+← / Alt+→", "在访问历史中后退 / 前进"},
				{ui.ShortcutText(ui.Cmd, ui.Key1), "部署总览"},
				{ui.ShortcutText(ui.Cmd, ui.Key2), "软件包管理"},
				{ui.ShortcutText(ui.Cmd, ui.Key3), "服务管理"},
				{ui.ShortcutText(ui.Cmd, ui.Key4), "系统设置"},
				{ui.ShortcutText(ui.Cmd, ui.Key5), "网络配置"},
				{ui.ShortcutText(ui.Cmd, ui.Key6), "桌面配置"},
				{ui.ShortcutText(ui.Cmd, ui.Key7), "文件与差异"},
				{ui.ShortcutText(ui.Cmd, ui.KeyComma), "应用设置"},
			},
		},
	}
	renderGroup := func(g group) {
		ui.Column().Style(style.Width(style.Fill), style.Gap(gapHeading)).Children(func() {
			ui.Text(g.title).Style(textStyleCaptionStrong())
			ui.Column().Style(
				style.Width(style.Fill),
				style.Background(fillTint),
				style.Radius(wellRadius),
				style.Padding(padControlY, space0),
				style.Overflow(style.Clip),
			).Children(func() {
				for _, b := range g.items {
					ui.Row().Style(style.Width(style.Fill), style.Padding(padRowY, cardPadding), style.Align(style.Center), style.Justify(style.SpaceBetween), style.Gap(cardGap)).Children(func() {
						ui.Text(b.label).Style(textStyleLabel(), style.TextColor(textPrimary), style.Grow(1), style.MinWidth(0))
						kbdBadge(b.keys)
					})
				}
			})
		})
	}
	ui.DialogBase(s.shortcutsOpen, func(backdrop, panel ui.Element) {
		styleDialog(backdrop, panel, 680, style.Gap(cardPadding))
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Icon(iconKeyboard()).Style(iconSize(iconMD), style.TextColor(textAccent))
			ui.Text("键盘快捷键").Style(textStyleDialogTitle())
		})
		ui.Row().Style(style.Width(style.Fill), style.Gap(cardPadding), style.Align(style.Start)).Children(func() {
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(cardGap)).Children(func() {
				for _, g := range left {
					renderGroup(g)
				}
			})
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(cardGap)).Children(func() {
				for _, g := range right {
					renderGroup(g)
				}
			})
		})
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End)).Children(func() {
			textButton("关闭").OnClick(func() {
				s.shortcutsOpen.Set(false)
			})
		})
	})
}

// paletteDocResults returns cached guide and doc search hits off the UI thread
// when Shell.post is wired, keeping headless tests synchronous.
func (s *Shell) paletteDocResults(lang, q string) ([]guixdoc.QuickGuide, []guixdoc.SearchHit) {
	lib := s.docs.lib
	if lib == nil || !lib.Available() {
		return nil, nil
	}
	if s.post == nil {
		guides := lib.QuickGuides(lang)
		var hits []guixdoc.SearchHit
		if len([]rune(q)) >= 2 {
			hits = lib.Search(lang, q, 8)
		}
		return guides, hits
	}
	key := lang + "\x00" + q
	if s.docs.paletteKey == key {
		return s.docs.paletteGuides, s.docs.paletteHits
	}
	if s.docs.paletteReqKey != key {
		s.docs.paletteSeq++
		seq := s.docs.paletteSeq
		s.docs.paletteReqKey = key
		post := s.post
		go func() {
			guides := lib.QuickGuides(lang)
			var hits []guixdoc.SearchHit
			if len([]rune(q)) >= 2 {
				hits = lib.Search(lang, q, 8)
			}
			post(func() {
				if s.docs.paletteSeq != seq {
					return
				}
				s.docs.paletteKey = key
				s.docs.paletteGuides = guides
				s.docs.paletteHits = hits
				if s.docs.rev != nil {
					s.docs.rev.Update(func(n int) int { return n + 1 })
				}
			})
		}()
	}
	return s.docs.paletteGuides, s.docs.paletteHits
}

// routeBreadcrumb 返回当前路由的两段空间面包屑，用于在状态横条标明「我在哪」。
func routeBreadcrumb(path string) (section, leaf string) {
	switch {
	case path == "/deploy":
		return locales.NavDeploy(), locales.TabName("current")
	case path == "/deploy/history":
		return locales.NavDeploy(), locales.TabHistory()
	case path == "/deploy/channels":
		return locales.NavDeploy(), locales.TabChannels()
	case path == "/deploy/maintenance":
		return locales.NavDeploy(), locales.TabMaintenance()
	case path == "/config/software":
		return locales.NavConfig(), locales.NavSoftware()
	case path == "/config/services":
		return locales.NavConfig(), locales.NavServices()
	case path == "/config/system":
		return locales.NavConfig(), locales.NavSystem()
	case path == "/config/network":
		return locales.NavConfig(), locales.NavNetwork()
	case path == "/config/desktop":
		return locales.NavConfig(), locales.NavDesktop()
	case path == "/config/files":
		return locales.NavConfig(), locales.NavFiles()
	case strings.HasPrefix(path, "/section/"):
		return locales.NavConfig(), strings.TrimPrefix(path, "/section/")
	case strings.HasPrefix(path, "/plugin/"):
		return "插件", strings.TrimPrefix(path, "/plugin/")
	case path == "/docs":
		return "文档", "Guix 手册"
	case path == "/settings":
		return locales.NavSettings(), ""
	case path == "/debug":
		return "调试", ""
	default:
		return locales.AppName(), ""
	}
}
