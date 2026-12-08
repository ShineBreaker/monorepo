// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

// Package gui draws the window of Guix Center with MyGo's native UI.
// Pages are thin: they read view models from a Source and call the
// window's actions; all work happens below internal/app. The layout
// follows Windows 11 settings: a sidebar of groups, a status bar, pages
// of cards, and a job strip at the bottom.
package gui

import (
	"os"
	"slices"
	"sort"
	"strings"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/command"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/guixdoc"
	"github.com/shinebreaker/guix-center/locales"
)

// Shell is the window's state: the router, the data source, the pages'
// own state and the job strip.
// Shell 的视图状态按 1.0 的响应式语义组织：绑定控件的草稿与开关是
// *ui.Signal，后台数据（src 的只读视图模型）变更经 srcRev 版本信号
// 发布，读取处先 rev.Get() 建立依赖再读普通值。信号写在事件回调、
// 处理器与 win.Update 里，绝不写在视图体或 binding 里。
type Shell struct {
	router           *ui.Router
	src              Source
	themes           *ThemeManager
	debug            Debug
	search           *ui.Signal[string]
	palette          *command.State     // 全局搜索与命令面板（Ctrl+K 与侧栏搜索入口共用）
	navPath          *ui.Signal[string] // 侧栏选中项，与 router 双向同步
	srcRev           *ui.Signal[int]    // 数据源内容的版本号：事件与异步落地时递增
	job              *ui.Signal[*JobLine]
	jobOpen          *ui.Signal[bool]
	logs             *logView // 作业面板的日志视图，见 textview.go
	deploy           deployState
	config           configState
	git              gitState
	docs             docsState
	semCache         semCache
	diff             *editor.DiffState
	diffOld, diffNew string
	lastErr          error
	eventErr         *ui.Signal[string] // app 事件流错误，全局横幅显示，× 关闭；空串即无
	repoPath         string
	gitInitDismissed *ui.Signal[bool] // 非 git 仓库的初始化提示，本会话不再问
	gitInitOpen      *ui.Signal[bool]
	passwordRequest  *app.PasswordRequest
	passwordOpen     *ui.Signal[bool]
	passwordText     *ui.Signal[string]
	passwordAnswered bool // 本次请求已回答：Escape 关闭不再重复取消
	landing          landingState
	rollbackOpen     *ui.Signal[bool]
	formatAllOpen    *ui.Signal[bool]
	rollbackTo       int
	rollbackJob      app.PreparedJob
}

// New makes the shell of a window over a source, showing the deploy page
// first. GUIX_CENTER_PAGE, when set, is the page shown first, for
// screenshots and tests.
// AttachThemes hands the theme manager to the shell so the settings page
// can switch the display mode live.
func (s *Shell) AttachThemes(m *ThemeManager) { s.themes = m }

// Navigate moves the router to path, for deep links and offscreen shots.
func (s *Shell) Navigate(path string) { s.router.Replace(path) }

// ExpandService pre-expands the service row key, for offscreen shots.
// A key ending in "#implicitfold" or "#domainfold" opens the fold of
// the same name instead: modify-services implicit enumeration and the
// domain residency fold share the one pre-seeding hook.
func (s *Shell) ExpandService(key string) {
	if strings.HasSuffix(key, "#implicitfold") || strings.HasSuffix(key, "#domainfold") {
		if s.config.domainFold == nil {
			s.config.domainFold = map[string]bool{}
		}
		s.config.domainFold[key] = true
		return
	}
	s.config.expandedService = key
}

// SelectRows checks service rows before the first frame, the same
// pre-seeding ExpandService does for expansion; OpenRegisterDialog opens
// the batch registration dialog over them. Both are debug and screenshot
// affordances (cmd/gcshot), not user interface.
func (s *Shell) SelectRows(keys ...string) {
	s.config.selected.Update(func(m map[string]bool) map[string]bool {
		next := make(map[string]bool, len(m)+len(keys))
		for k, v := range m {
			next[k] = v
		}
		for _, key := range keys {
			next[key] = true
		}
		return next
	})
}

func (s *Shell) OpenRegisterDialog() {
	s.openRegisterDialog()
}

// PickClassifyNewDomain is the gcshot hook pre-selecting the new-domain
// classification target so the define-name input shows in the bar.
func (s *Shell) PickClassifyNewDomain() {
	targets := s.classifyTargets()
	for _, t := range targets {
		if strings.HasSuffix(t, locales.BatchClassifyNew()) {
			s.config.classifyTarget.Set(t)
			return
		}
	}
}

func New(src Source) *Shell {
	if src == nil {
		src = fakeSource{}
	}
	page := os.Getenv("GUIX_CENTER_PAGE")
	if page == "" {
		page = "/deploy"
	}
	pal := command.NewState()
	pal.Label = "全局搜索"
	pal.Placeholder = "搜索页面、软件包、服务、配置项或 Guix 手册…"
	pal.EmptyText = "没有匹配的页面、配置项或文档"
	pal.Width = 600
	pal.Height = 360
	sh := &Shell{
		router:           ui.NewRouter(page),
		src:              src,
		config:           defaultConfigState(),
		deploy:           newDeployState(),
		git:              newGitState(),
		docs:             newDocsState(),
		debug:            debugOn(),
		search:           ui.NewSignal(""),
		palette:          pal,
		navPath:          ui.NewSignal(""),
		srcRev:           ui.NewSignal(0),
		job:              ui.NewSignal[*JobLine](nil),
		jobOpen:          ui.NewSignal(true),
		eventErr:         ui.NewSignal(""),
		gitInitDismissed: ui.NewSignal(false),
		gitInitOpen:      ui.NewSignal(false),
		passwordOpen:     ui.NewSignal(false),
		passwordText:     ui.NewSignal(""),
		rollbackOpen:     ui.NewSignal(false),
		formatAllOpen:    ui.NewSignal(false),
	}
	// 关闭页面间滑入/淡入动画：窗口内导航（侧栏、标签）是切换内容，不是导航栈加深，
	// 动画只带来无意义的翻页感。
	sh.router.Transition = ui.PageNone
	// GUIX_CENTER_EXPAND 预展开一个服务条目（值是 rowKey），只用于截图
	// 与测试，和 GUIX_CENTER_PAGE 同族。
	if expand := os.Getenv("GUIX_CENTER_EXPAND"); expand != "" {
		sh.config.expandedService = expand
	}
	// GUIX_CENTER_ERR 预置一条事件错误，只用于截图与测试横幅的呈现。
	if msg := os.Getenv("GUIX_CENTER_ERR"); msg != "" {
		sh.eventErr.Set(msg)
	}
	// GUIX_CENTER_JOB 预置一个页面动作作业（值是标题），面板出现并展开，
	// 行流是 guix 进度输出的典型形状（\r 覆写已由 exec 层整行），只用于
	// 截图与测试日志面板。
	if title := os.Getenv("GUIX_CENTER_JOB"); title != "" {
		sh.job.Set(&JobLine{Title: title, State: "running", Lines: []string{
			"Updating channel 'guix' from Git repository at 'https://git.guix.gnu.org/guix.git'...",
			"Updating channel 'bluebox' from Git repository at 'https://codeberg.org/lapislazuli/bluebox'...",
			"done",
		}})
		sh.jobOpen.Set(true)
	}
	// GUIX_CENTER_SNIPPET 预开代码片段对话框（值是集合 ID），与上面同族。
	if coll := os.Getenv("GUIX_CENTER_SNIPPET"); coll != "" {
		sh.openSnippet(coll, coll)
	}
	// GUIX_CENTER_CLASSIFY 预开批量登记对话框，与 OpenRegisterDialog 等价。
	if os.Getenv("GUIX_CENTER_CLASSIFY") != "" {
		sh.OpenRegisterDialog()
	}
	return sh
}

// SetSource swaps the data source (the app adapter once it is ready).
func (s *Shell) SetSource(src Source) { s.src = src }

// View builds the window for a frame.
func (s *Shell) View() {
	root := ui.Row().Style(style.Width(style.Fill), style.Height(style.Fill), style.Align(style.Stretch))
	root.OnShortcut(ui.Ctrl, ui.KeyK, func() {
		s.palette.Open.Set(!s.palette.Open.Peek())
	})
	root.OnShortcut(0, ui.KeyF1, func() {
		s.toggleDocDrawer()
	})
	root.Children(func() {
		s.sidebar()
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Height(style.Fill)).Children(func() {
			s.statusBar()
			s.eventErrBanner()
			s.actionErrBanner()
			ui.Row().Style(style.Grow(1), style.Width(style.Fill), style.Height(style.Fill), style.Align(style.Stretch)).Children(func() {
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Height(style.Fill), style.Align(style.Stretch)).Children(func() {
					s.router.View(func(r *ui.Route) {
						switch {
						case r.Match("/deploy"):
							r.Title(locales.NavDeploy())
							s.pageDeploy("current")
						case r.Match("/deploy/history"):
							r.Title(locales.TabHistory())
							s.pageDeploy("history")
						case r.Match("/deploy/channels"):
							r.Title(locales.TabChannels())
							s.pageDeploy("channels")
						case r.Match("/deploy/maintenance"):
							r.Title(locales.TabMaintenance())
							s.pageDeploy("maintenance")
						case r.Match("/config/software"):
							r.Title(locales.NavSoftware())
							s.pageSoftware()
						case r.Match("/config/services"):
							r.Title(locales.NavServices())
							s.pageServices()
						case r.Match("/config/system"):
							r.Title(locales.NavSystem())
							s.pageFields("system")
						case r.Match("/config/network"):
							r.Title(locales.NavNetwork())
							s.pageFields("network")
						case r.Match("/config/desktop"):
							r.Title(locales.NavDesktop())
							s.pageFields("desktop")
						case r.Match("/section/{id}"):
							r.Title("板块")
							s.pageSection(r.Param("id"))
						case r.Match("/plugin/{id}"):
							r.Title(s.pluginTitle(r.Param("id")))
							s.pagePlugin(r.Param("id"))
						case r.Match("/config/files"):
							r.Title(locales.NavFiles())
							s.pageFiles()
						case r.Match("/docs"):
							r.Title("Guix 手册")
							s.pageDocs()
						case r.Match("/debug"):
							r.Title("调试")
							s.pageDebug()
						case r.Match("/settings"):
							r.Title(locales.NavSettings())
							s.pageSettings()
						default:
							r.Title(locales.AppName())
							emptyState(iconAlert(), locales.PageNotFound(), "")
						}
					})
				})
				ui.Show(func() bool {
					return s.docs.drawerOpen.Get() && s.router.Path() != "/docs"
				}, func() {
					s.docDrawer()
				})
			})
			ui.Show(func() bool { return s.currentJob() != nil }, func() {
				s.jobPanel()
			})
			s.commandPalette()
			s.passwordDialog()
			s.landingDialog()
			s.rollbackDialog()
			s.formatAllDialog()
			s.removeItemDialog()
			s.subscribeDialog()
			s.restoreDialog()
			s.applyDialog()
			s.gitCommitDialog()
			s.packageDialog()
			s.snippetDialog()
			// 后画的弹窗盖住先画的。改名确认由片段对话框开出，必须
			// 跟在它后面，否则确认按钮被片段面板挡住。
			s.renameDialog()
			s.registerDialog()
			s.gitInitDialog()
			s.itemDocDialog()
		})
	})
}

func (s *Shell) sidebar() {
	ui.Watch(func() string { return s.router.Path() }, func(path, _ string) {
		if s.navPath.Peek() != path {
			s.navPath.Set(path)
		}
	})
	ui.Column().Style(
		style.Width(sidebarWidth),
		style.NoShrink(true),
		style.Height(style.Fill),
		style.Background(palSurfaceContainer),
		style.BorderWidth(0, 1, 0, 0),
		style.BorderColor(palOutlineVariant),
	).Children(func() {
		// 顶部搜索入口：点击或 Ctrl+K 打开全局命令面板。
		ui.Box().Style(style.Width(style.Fill), style.Padding(12, 12, 8, 12)).Children(func() {
			btn := ui.ButtonBase().Style(
				style.Width(style.Fill),
				style.Padding(7, 10),
				style.Radius(controlRadius),
				style.Background(palSurfaceContainerLowest),
				style.BorderWidth(1),
				style.BorderColor(palOutlineVariant),
				style.Hover(style.Background(style.Palette.SurfaceHover)),
			).OnClick(func() {
				s.palette.Open.Set(true)
			})
			btn.Children(func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
					ui.Icon(iconSearch()).Style(style.Width(14), style.Height(14), style.TextColor(palOnSurfaceVariant))
					ui.Text("搜索…").Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.Grow(1))
					ui.Text("Ctrl+K").Style(
						style.FontSize(11),
						style.TextColor(palOnSurfaceVariant),
						style.Padding(1, 5),
						style.Radius(4),
						style.Background(palSurfaceContainer),
					)
				})
			})
		})
		ui.ScrollView().Style(style.Width(style.Fill), style.Grow(1)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Padding(4, 10, 8, 10), style.Gap(2)).Children(func() {
				s.navItem("/deploy", iconDeploy, locales.NavDeploy(), func() (string, string) {
					_ = s.srcRev.Get()
					if n := s.src.Overview().PendingCount; n > 0 {
						return itoa(n), "warn"
					}
					return "", ""
				})
				s.navSectionHeader(locales.NavConfig())
				s.navItem("/config/software", iconBox, locales.NavSoftware(), nil)
				s.navItem("/config/services", iconServer, locales.NavServices(), nil)
				s.navItem("/config/system", iconCpu, locales.NavSystem(), nil)
				s.navItem("/config/network", iconRadio, locales.NavNetwork(), nil)
				s.navItem("/config/desktop", iconHome, locales.NavDesktop(), nil)
				// 板块与插件清单来自数据源：版本信号变了重新枚举，
				// 静态条目在 Dynamic 外不动。
				ui.Dynamic(func() {
					_ = s.srcRev.Get()
					if sec, ok := s.src.(Sectioned); ok {
						sections := sec.Sections()
						sort.Slice(sections, func(i, j int) bool { return sections[i].Order < sections[j].Order })
						for _, sect := range sections {
							switch sect.ID {
							case "software", "services", "system", "network", "desktop", "files":
								continue
							}
							id, title := sect.ID, sect.Title
							s.navItem("/section/"+id, iconBox, title, nil)
						}
					}
					if ps, ok := s.src.(Plugins); ok {
						plugins := ps.Plugins()
						sort.SliceStable(plugins, func(i, j int) bool {
							if plugins[i].Plugin.Order != plugins[j].Plugin.Order {
								return plugins[i].Plugin.Order < plugins[j].Plugin.Order
							}
							return plugins[i].Plugin.ID < plugins[j].Plugin.ID
						})
						for _, st := range plugins {
							p := st.Plugin
							if !p.Page {
								continue
							}
							id, iconName, title := p.ID, p.Icon, p.Title.Text(p.ID)
							s.navItem("/plugin/"+id, func() *ui.SVG { return pluginIcon(iconName) }, title, nil)
						}
					}
				})
				s.navItem("/config/files", iconFiles, locales.NavFiles(), func() (string, string) {
					_ = s.srcRev.Get()
					if n := s.src.Overview().Uncommitted; n > 0 {
						return itoa(n), "danger"
					}
					return "", ""
				})
				s.navSectionHeader("帮助与文档")
				s.navItem("/docs", iconBook, "Guix 手册", nil)
			})
		})
		ui.Box().Style(style.Width(style.Fill), style.Height(1), style.Background(palOutlineVariant))
		ui.Column().Style(style.Width(style.Fill), style.Padding(8, 10, 12, 10), style.Gap(2)).Children(func() {
			ui.Show(func() bool { return s.debug.Stats }, func() {
				s.navItem("/debug", iconTerminal, "调试", nil)
			})
			s.navItem("/settings", iconGear, locales.NavSettings(), nil)
		})
	})
}

func (s *Shell) navSectionHeader(title string) {
	ui.Text(title).Style(
		style.FontSize(11),
		style.FontWeight(style.Bold),
		style.TextColor(palOnSurfaceVariant),
		style.Padding(12, 12, 4, 12),
	)
}

func (s *Shell) navItemActive(path string) bool {
	cur := s.navPath.Get()
	if cur == path {
		return true
	}
	if path == "/deploy" && strings.HasPrefix(cur, "/deploy/") {
		return true
	}
	return false
}

// navItem 是 MD3 导航抽屉条目：未选中态图标取 OnSurfaceVariant，选中态恒为
// PrimaryContainer 胶囊与 OnPrimaryContainer 前景，解决系统 SidebarItem 把
// 图标色绑定在 Accent 导致浅色模式下几乎隐形的问题。
func (s *Shell) navItem(path string, icon func() *ui.SVG, label string, badge func() (string, string)) {
	active := func() bool { return s.navItemActive(path) }
	btn := ui.ButtonBase().Style(
		style.Width(style.Fill),
		style.Padding(8, 12),
		style.Radius(pillRadius),
		style.Background(func() style.Color {
			if active() {
				return palPrimaryContainer()
			}
			return style.Transparent
		}),
		style.Hover(style.Background(style.Palette.SurfaceHover)),
		style.Pressed(style.Background(style.Palette.SurfacePressed)),
	).OnClick(func() {
		target := s.sidebarTarget(path)
		if target != s.router.Path() {
			s.router.Push(target)
		}
	})
	btn.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(
					style.Width(17),
					style.Height(17),
					style.NoShrink(true),
					style.TextColor(func() style.Color {
						if active() {
							return palOnPrimaryContainer()
						}
						return palOnSurfaceVariant()
					}),
				)
			}
			ui.Text(label).Style(
				style.FontSize(13),
				style.Grow(1),
				style.MinWidth(0),
				style.SingleLine(true),
				style.FontWeight(func() style.Weight {
					if active() {
						return style.Semibold
					}
					return style.Regular
				}),
				style.TextColor(func() style.Color {
					if active() {
						return palOnPrimaryContainer()
					}
					return palOnSurface()
				}),
			)
			if badge != nil {
				ui.Dynamic(func() {
					text, tone := badge()
					if text == "" {
						return
					}
					ui.Text(text).Style(
						style.FontSize(11),
						style.FontWeight(style.Bold),
						style.NoWrap(true),
						style.Padding(1, 7),
						style.Radius(pillRadius),
						style.TextColor(func() style.Color { return chipPair(tone)().fg }),
						style.Background(func() style.Color { return chipPair(tone)().bg }),
					)
				})
			}
		})
	})
}

// commandPalette 挂载全局搜索命令面板（Ctrl+K 与侧栏搜索入口共享）。
func (s *Shell) commandPalette() {
	items := func() []command.Item {
		_ = s.srcRev.Get()
		q := strings.TrimSpace(s.palette.Query.Get())
		out := []command.Item{
			{ID: "nav:/deploy", Title: locales.NavDeploy(), Detail: "部署总览与最近作业", Keywords: "deploy overview apply rebuild 部署 当前 应用"},
			{ID: "nav:/deploy/history", Title: locales.TabHistory(), Detail: "编辑快照与系统/Home 世代对比回滚", Keywords: "history generation rollback snapshot 历史 世代 回滚"},
			{ID: "nav:/deploy/channels", Title: locales.TabChannels(), Detail: "查看、更新与锁定频道", Keywords: "channels pull lock 频道 锁"},
			{ID: "nav:/deploy/maintenance", Title: locales.TabMaintenance(), Detail: "清理存储、删除旧世代与代码格式化", Keywords: "gc prune format 维护 清理 格式化"},
			{ID: "nav:/config/software", Title: locales.NavSoftware(), Detail: "搜索并管理软件包集合", Keywords: "software packages apps 软件 软件包"},
			{ID: "nav:/config/services", Title: locales.NavServices(), Detail: "管理与配置系统及 Home 服务", Keywords: "services shepherd daemon 服务"},
			{ID: "nav:/config/system", Title: locales.NavSystem(), Detail: "主机名、时区、内核、引导与文件系统", Keywords: "system hostname timezone kernel bootloader 系统 主机名 时区"},
			{ID: "nav:/config/network", Title: locales.NavNetwork(), Detail: "网络配置与网络服务", Keywords: "network wifi ssh vpn firewall 网络"},
			{ID: "nav:/config/desktop", Title: locales.NavDesktop(), Detail: "桌面环境、显示与音频服务", Keywords: "desktop wayland xorg audio font 桌面"},
			{ID: "nav:/config/files", Title: locales.NavFiles(), Detail: "查看配置源码、Git 改动与待应用差异", Keywords: "files git diff source 文件 源码 差异"},
			{ID: "nav:/docs", Title: "Guix 手册", Detail: "离线阅读 GNU Guix 参考手册与 Cookbook", Keywords: "docs manual info help cookbook 手册 文档 帮助 新手"},
			{ID: "nav:/settings", Title: locales.NavSettings(), Detail: "仓库路径、提权方式、外观与语言", Keywords: "settings appearance theme language 设置 外观 主题 语言"},
		}
		seen := make(map[string]bool, len(out))
		for _, it := range out {
			seen[it.ID] = true
		}
		add := func(it command.Item) {
			if it.ID == "" || seen[it.ID] {
				return
			}
			seen[it.ID] = true
			out = append(out, it)
		}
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
		for _, path := range s.src.Files() {
			add(command.Item{
				ID:       "file:" + path,
				Title:    path,
				Detail:   "仓库源码文件",
				Keywords: "file scm 源码 " + path,
			})
		}
		if s.docs.lib != nil && s.docs.lib.Available() {
			lang := s.preferredDocLang()
			for _, g := range s.docs.lib.QuickGuides(lang) {
				add(command.Item{
					ID:       "doc:" + g.Manual + "|" + g.NodeName + "|",
					Title:    "手册 · " + g.Title,
					Detail:   g.Summary,
					Keywords: "guix docs guide 手册 新手 " + g.NodeName + " " + g.FallbackEn,
				})
			}
			if len([]rune(q)) >= 2 {
				for _, hit := range s.docs.lib.Search(lang, q, 8) {
					add(command.Item{
						ID:       "doc:" + hit.Manual + "|" + hit.NodeName + "|" + hit.Anchor,
						Title:    orDefault(hit.Title, hit.NodeName),
						Detail:   manualDisplayName(hit.Manual) + " · " + matchKindLabel(hit.MatchKind) + " · " + hit.Snippet,
						Keywords: q + " " + hit.NodeName + " " + hit.Title,
					})
				}
			}
		}
		return out
	}
	command.Palette(s.palette, items, func(id string) {
		switch {
		case strings.HasPrefix(id, "nav:"):
			target := strings.TrimPrefix(id, "nav:")
			if idx := strings.IndexByte(target, '#'); idx > 0 {
				target = target[:idx]
			}
			s.router.Push(target)
		case strings.HasPrefix(id, "pkg:"):
			name := strings.TrimPrefix(id, "pkg:")
			s.router.Push("/config/software")
			s.config.detailPackage = name
			s.config.detailOpen.Set(true)
		case strings.HasPrefix(id, "svc:"):
			rest := strings.TrimPrefix(id, "svc:")
			if target, rowKey, ok := strings.Cut(rest, "|"); ok {
				s.config.expandedService = rowKey
				s.config.touch()
				s.router.Push(target)
			}
		case strings.HasPrefix(id, "field:"):
			rest := strings.TrimPrefix(id, "field:")
			if target, _, ok := strings.Cut(rest, "|"); ok {
				s.router.Push(target)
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
	})
}

// sidebarTarget maps the deploy entry to the tab the page was last on.
func (s *Shell) sidebarTarget(page string) string {
	if page == "/deploy" {
		return deployTabPath(s.deploy.tab)
	}
	return page
}

// statusBar is the top strip: repository, branch, drift, docs, refresh.
// 概览全部来自数据源：包一层 Dynamic 随版本信号重建。栏内没有输入
// 控件，重建无损。左内边距与页面内容区对齐（pagePadding=24）。
func (s *Shell) statusBar() {
	ui.Dynamic(func() {
		_ = s.srcRev.Get()
		ov := s.src.Overview()
		ui.Row().Style(
			style.Width(style.Fill),
			style.Padding(8, pagePadding, 8, pagePadding),
			style.Align(style.Center),
			style.Gap(10),
			style.Background(palSurface),
			style.BorderColor(palOutlineVariant),
			style.BorderWidth(0, 0, 1, 0),
		).Children(func() {
			if ov.RepoPath == "" {
				chip(locales.StatusNoRepo(), "warn")
			} else {
				ui.Row().Style(style.Align(style.Center), style.Gap(6), style.MinWidth(0)).Children(func() {
					ui.Icon(iconFiles()).Style(style.Width(14), style.Height(14), style.NoShrink(true), style.TextColor(palOnSurfaceVariant))
					ui.Text(ov.RepoPath).Style(style.FontSize(12), style.TextColor(palOnSurface), style.SingleLine(true))
					if ov.RepoBranch != "" {
						ui.Icon(iconGit()).Style(style.Width(13), style.Height(13), style.NoShrink(true), style.TextColor(palOnSurfaceVariant))
						ui.Text(ov.RepoBranch).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.NoWrap(true))
					}
				})
			}
			ui.Row().Style(style.Grow(1))
			switch {
			case ov.PendingCount > 0:
				clickableChip(locales.PendingCount(ov.PendingCount), "warn", func() {
					s.router.Push("/config/files")
				})
			default:
				chip(locales.StatusUpToDate(), "ok")
			}
			if ov.Uncommitted > 0 {
				clickableChip(locales.UncommittedCount(ov.Uncommitted), "danger", func() {
					s.router.Push("/config/files")
				})
			}
			if ov.GuixRevisionDiffers {
				clickableChip(locales.GuixRevisionDiffers(), "warn", func() {
					s.router.Push("/deploy/channels")
				})
			}
			iconTextButton(iconBook, "手册", func() {
				s.toggleDocDrawer()
			})
			textButton(locales.ActionRefresh()).OnClick(func() {
				s.refresh()
			})
		})
	})
}

// currentJob is the job the strip shows: the source's newest job, else
// the fake one a page action started.
func (s *Shell) currentJob() *JobLine {
	_ = s.srcRev.Get()
	if jobs := s.src.Jobs(); len(jobs) > 0 {
		j := jobs[0]
		return &j
	}
	return s.job.Get()
}

// OnEvent is called on the main thread for every event of the app layer;
// the pages track srcRev, so most events only bump the version. Errors
// are kept for the status bar.
func (s *Shell) OnEvent(e app.Event) {
	// JobDone 的错误已呈现在作业面板，全局横幅不再重复。
	if e.Err != nil && e.Kind != app.JobDone {
		s.eventErr.Set(e.Err.Error())
	}
	if e.Kind == app.ModelLoaded {
		root := s.src.Overview().RepoPath
		if s.repoPath != "" && s.repoPath != root {
			// 原地重置：页面控件与对话框在挂载时捕获信号实例，整批替换
			// 会让它们永久失去绑定（点了没反应）。
			s.config.reset()
			s.landing = landingState{}
			s.git.reset()
			s.deploy.restoreOpen.Set(false)
			s.deploy.restoreHash = ""
			s.rollbackOpen.Set(false)
			s.formatAllOpen.Set(false)
			s.gitInitDismissed.Set(false)
		}
		s.repoPath = root
	}
	if e.Kind == app.FilesReady && s.config.codePath != "" && s.config.fileRepo == s.src.Overview().RepoPath {
		path := s.config.codePath
		if !slices.Contains(s.src.Files(), path) {
			path = ""
		}
		s.selectSourceFile(path)
	}
	// F2 裁决：任何写入后的重载都清空多选。多选键是位置索引，
	// 增删会让它漂移到别的条目，批量移除因此可能删错；匿名服务条目
	// 没有稳定身份可重映射，清空是唯一诚实的语义。批量移除与批量
	// 分类在动手前已收齐引用，循环内的清空不影响它们自身。
	if e.Kind == app.ModelLoaded && len(s.config.selected.Peek()) > 0 {
		s.config.selected.Set(map[string]bool{})
	}
	// 频道勾选以名字为键，只修剪不存在的：模型或快照变化后消失的
	// 频道不再更新得动，还留在勾选里会悄悄改变批量更新的语义。
	if (e.Kind == app.ModelLoaded || e.Kind == app.SnapshotReady) && len(s.deploy.chanSel) > 0 {
		rows := s.src.Channels()
		alive := make(map[string]bool, len(rows))
		for _, r := range rows {
			alive[r.Name] = true
		}
		if pruned := slices.DeleteFunc(slices.Clone(s.deploy.chanSel), func(name string) bool { return !alive[name] }); len(pruned) != len(s.deploy.chanSel) {
			s.deploy.chanSel = pruned
			s.deploy.syncChanChecks()
			s.deploy.touch()
		}
	}
	s.srcRev.Update(func(n int) int { return n + 1 })
}

// eventErrBanner 是 app 事件错误的全局呈现：快照失败、外部修改冲突
// 这类后台错误不属于任何页面，挂在这里比塞进某个页面诚实。
// 新错误替换旧错误；× 关闭，关闭后无新错误不再出现。
func (s *Shell) eventErrBanner() {
	ui.Show(func() bool { return s.eventErr.Get() != "" }, func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(8, 16, 8, 16), style.Background(palErrorContainer)).Children(func() {
			ui.Icon(iconAlert()).Style(style.FontSize(16), style.TextColor(palOnErrorContainer))
			ui.Text(func() string { return s.eventErr.Get() }).Style(style.FontSize(13), style.TextColor(palOnErrorContainer), style.Grow(1))
			textButton("×").OnClick(func() {
				s.eventErr.Set("")
			})
		})
	})
}

// updateAfter performs I/O outside the native frame and publishes on the window thread.
func updateAfter(load func() func()) {
	if win := mygo.FocusedWindow(); win != nil {
		go func() { win.Update(load()) }()
	} else {
		// Offscreen views have no native update loop.
		load()()
	}
}
