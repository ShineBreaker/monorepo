// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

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
	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/locales"
)

// Shell is the window's state: the router, the data source, the pages'
// own state and the job strip.
// Shell 的视图状态按 1.0 的响应式语义组织：绑定控件的草稿与开关是
// *ui.Signal，后台数据（src 的只读视图模型）变更经 srcRev 版本信号
// 发布，读取处先 rev.Get() 建立依赖再读普通值。信号写在事件回调、
// 处理器与 win.Update 里，绝不写在视图体或 binding 里。
type Shell struct {
	ctx              *ui.Context // 窗口挂载时捕获，用于 Toast 与无阻塞反馈
	win              *mygo.Window
	post             func(func())
	edits            *editDispatcher
	router           *ui.Router
	src              Source
	themes           *ThemeManager
	debug            Debug
	search           *ui.Signal[string]
	palette          *command.State     // 全局搜索与命令面板（Cmd/Ctrl+K 与侧栏搜索入口共用）
	navPath          *ui.Signal[string] // 侧栏选中项，与 router 双向同步
	srcRev           *ui.Signal[int]    // 概览/通用数据版本号
	modelRev         *ui.Signal[int]    // 配置模型版本号
	pendingRev       *ui.Signal[int]    // 待应用差异版本号
	gitRev           *ui.Signal[int]    // Git 状态版本号
	filesRev         *ui.Signal[int]    // 文件列表版本号
	snapshotRev      *ui.Signal[int]    // 实时世代快照版本号
	pluginsRev       *ui.Signal[int]    // 插件版本号
	settingsRev      *ui.Signal[int]    // 设置版本号
	historyRev       *ui.Signal[int]    // 编辑历史快照版本号
	jobsRev          *ui.Signal[int]    // 作业输出与构建树版本号：不触发业务页面重建
	undoRev          *ui.Signal[int]    // 最近可撤销记录的版本号
	lastUndo         undoEntry
	optimistic       optimisticState
	shortcutsOpen    *ui.Signal[bool]   // 快捷键速查表弹窗开关（Ctrl+/）
	highlightKey     *ui.Signal[string] // 跨页跳转后的目标行高亮锚点
	job              *ui.Signal[*JobLine]
	jobOpen          *ui.Signal[bool]
	jobDismissedID   *ui.Signal[string] // 用户手动隐藏的已完成作业 ID
	jobTab           *ui.Signal[string] // 作业面板标签：tree（构建树）或 log（日志）
	treeRev          *ui.Signal[int]    // 构建树折叠/选中状态的版本号
	treeOverrides    map[string]bool    // 构建树节点的显式展开/折叠覆盖
	treeSel          string             // 构建树选中的节点
	treeJobID        string             // 构建树快照属于哪个作业
	logs             *logView           // 作业面板的日志视图，见 textview.go
	config           configState
	peek             peekState
	wizard           wizardState
	inherit          inheritState
	deploy           deployState
	git              gitState
	docs             docsState
	semCache         semCache
	semDetailStates  map[string]*editor.State    // 语义摘要查看器状态按文本缓存
	semExpanded      map[string]*ui.Signal[bool] // 语义摘要的展开信号按文本缓存
	semExpandAll     bool                        // 测试钩子：摘要默认展开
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

// PreExpandSem 是测试与截图的钩子：之后创建的摘要展开信号默认展开。
func (s *Shell) PreExpandSem() { s.semExpandAll = true }

// SelectGitChange pre-selects the git change of path before the first
// frame, for offscreen shots of the diff pane.
func (s *Shell) SelectGitChange(path string) {
	git := s.src.GitState()
	for _, e := range git.Entries {
		if e.Path != path {
			continue
		}
		// 脱屏没有事件回路，两侧文本同步读好，不等后台加载。
		pair, err := s.src.GitChangeTexts(git.Root, e, false)
		g := &s.git
		g.root = git.Root
		g.entriesSig = entriesFingerprint(git.Root, git.Entries)
		g.selectedPath, g.selectedStage = e.Path, false
		g.texts, g.textsErr = pair, err
		g.loading = false
		g.syncDiff()
		return
	}
}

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

// SetCatalogQuery is the gcshot hook pre-filling the floating search capsule.
func (s *Shell) SetCatalogQuery(kind, q string) {
	if kind == "services" {
		s.config.serviceQuery.Set(q)
	} else {
		s.config.softwareQuery.Set(q)
	}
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
	pal.Label = "命令与全局搜索"
	pal.Placeholder = "输入指令（如 应用 / 撤销 / 深色）或搜索页面、软件、服务、手册…"
	pal.EmptyText = "没有匹配的指令、页面、配置项或文档"
	pal.Width = 640
	pal.Height = 380
	sh := &Shell{
		router:           ui.NewRouter(page),
		src:              src,
		config:           defaultConfigState(),
		peek:             defaultPeekState(),
		wizard:           defaultWizardState(),
		inherit:          defaultInheritState(),
		deploy:           newDeployState(),
		git:              newGitState(),
		docs:             newDocsState(),
		debug:            debugOn(),
		search:           ui.NewSignal(""),
		palette:          pal,
		navPath:          ui.NewSignal(""),
		srcRev:           ui.NewSignal(0),
		modelRev:         ui.NewSignal(0),
		pendingRev:       ui.NewSignal(0),
		gitRev:           ui.NewSignal(0),
		filesRev:         ui.NewSignal(0),
		snapshotRev:      ui.NewSignal(0),
		pluginsRev:       ui.NewSignal(0),
		settingsRev:      ui.NewSignal(0),
		historyRev:       ui.NewSignal(0),
		jobsRev:          ui.NewSignal(0),
		undoRev:          ui.NewSignal(0),
		optimistic:       newOptimisticState(),
		shortcutsOpen:    ui.NewSignal(false),
		highlightKey:     ui.NewSignal(""),
		job:              ui.NewSignal[*JobLine](nil),
		jobOpen:          ui.NewSignal(true),
		jobDismissedID:   ui.NewSignal(""),
		jobTab:           ui.NewSignal(""),
		treeRev:          ui.NewSignal(0),
		eventErr:         ui.NewSignal(""),
		gitInitDismissed: ui.NewSignal(false),
		gitInitOpen:      ui.NewSignal(false),
		passwordOpen:     ui.NewSignal(false),
		passwordText:     ui.NewSignal(""),
		rollbackOpen:     ui.NewSignal(false),
		formatAllOpen:    ui.NewSignal(false),
	}
	// 路由切换使用 MD3E 轻量淡入过渡（Fade Through），兼顾同级视图切换不互相遮挡与平滑衔接。
	sh.router.Transition = ui.PageFade
	sh.router.Animation = &motionPage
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
	// 截图与测试日志面板。GUIX_CENTER_JOB_LOG 让它以构建失败收场：值是
	// 失败派生物的 Guix 构建日志，面板顶部的失败横幅点名这一者。
	if title := os.Getenv("GUIX_CENTER_JOB"); title != "" {
		job := &JobLine{Title: title, State: "running", Lines: []string{
			"Updating channel 'guix' from Git repository at 'https://git.guix.gnu.org/guix.git'...",
			"Updating channel 'bluebox' from Git repository at 'https://codeberg.org/lapislazuli/bluebox'...",
			"done",
		}}
		if buildLog := os.Getenv("GUIX_CENTER_JOB_LOG"); buildLog != "" {
			const name = "example-package-1.0"
			job.State, job.Detail = "failed", "! 构建失败: 构建退出码 1"
			job.LogPath = "/home/user/.cache/guix-center/jobs/20261219-175017.612-5555fbfa.log"
			job.Tree = &buildtree.Snapshot{
				Roots: []string{"/gnu/store/" + name + ".drv"},
				Nodes: map[string]buildtree.NodeView{
					"/gnu/store/" + name + ".drv": {Name: name, Status: buildtree.Failed, LogFile: buildLog},
				},
			}
			job.Lines = []string{
				"构建 " + name + "…",
				"✗ 失败 " + name,
				"  构建日志：" + buildLog,
				"  │ In ice-9/boot-9.scm:1685:16: In procedure raise-exception:",
				"  │ In procedure canonicalize-path: No such file or directory",
				"! 构建失败: 构建退出码 1",
			}
			sh.jobTab.Set("log")
		}
		sh.job.Set(job)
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
func (s *Shell) SetSource(src Source) {
	s.src = src
	if as, ok := src.(*AppSource); ok && as != nil && s.post != nil {
		as.setPost(s.post)
	}
}

// SetWindow attaches the host window so dialogs and async callbacks never rely
// on mygo.FocusedWindow() (which is nil while unfocused).
func (s *Shell) SetWindow(win *mygo.Window) { s.win = win }

// SetPost installs the UI-thread dispatcher and enables the serialized
// off-thread edit queue for responsive, non-blocking mutations.
func (s *Shell) SetPost(fn func(func())) {
	s.post = fn
	if as, ok := s.src.(*AppSource); ok && as != nil {
		as.setPost(fn)
	} else if as, ok := s.src.(AppSource); ok {
		as.setPost(fn)
	}
}

func bumpSig(sig *ui.Signal[int]) {
	if sig != nil {
		sig.Update(func(n int) int { return n + 1 })
	}
}

// View builds the window for a frame.
func (s *Shell) View() {
	s.ctx = ui.Current()
	s.setupToastViewport()
	s.ctx.SetTooltipStyle(style.Of(
		style.Padding(padBadgeY, padBadgeX),
		style.Radius(controlRadius),
		style.Background(colorOverlayBg),
		style.TextColor(colorOverlayText),
		style.BorderWidth(borderThin),
		style.BorderColor(borderHover),
		style.Shadow(shadowTooltip),
		style.ZIndex(zLayerTooltip),
		textStyleLabel(),
		fadeMotion(),
		style.Exit(style.Opacity(0)),
	))
	root := ui.Row().Style(style.Width(style.Fill), style.Height(style.Fill), style.Align(style.Stretch), style.Background(fillRail))
	root.Children(func() {
		s.bindGlobalShortcuts()
		s.sidebar()
		ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Height(style.Fill), style.Background(fillRail)).Children(func() {
			s.statusBar()
			ui.Column().Style(style.Dynamic(func() style.Attr {
				bl := float32(radiusNone)
				if s.visibleJob() != nil {
					bl = cardRadius
				}
				return style.Of(
					style.Grow(1),
					style.Width(style.Fill),
					style.MinWidth(0),
					style.Background(fillCanvas),
					style.Radius(cardRadius, radiusNone, radiusNone, bl),
					style.Overflow(style.Clip),
				)
			})).Children(func() {
				s.topErrBanner()
				ui.Row().Style(style.Grow(1), style.Width(style.Fill), style.Height(style.Fill), style.Align(style.Stretch)).Children(func() {
					ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Height(style.Fill), style.Align(style.Stretch)).Children(func() {
						s.router.View(func(r *ui.Route) {
							switch {
							case r.Match("/deploy/{tab...}"):
								r.Title(locales.NavDeploy())
								s.pageDeployRoute(r)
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
			})
			ui.Show(func() bool { return s.visibleJob() != nil }, func() {
				s.jobPanel()
			})
			s.commandPalette()
			s.shortcutsDialog()
			s.passwordDialog()
			s.landingDialog()
			s.rollbackDialog()
			s.formatAllDialog()
			s.removeItemDialog()
			s.removeChannelDialog()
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
			s.pruneDialog()
			s.itemDocDialog()
			s.definePeekDialog()
			s.plainFileDialog()
			s.serviceWizardDialog()
			s.inheritDecisionDialog()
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
		style.Background(fillRail),
	).Children(func() {
		// 品牌标识（点击回到部署总览）
		ui.Box().Style(style.Width(style.Fill), style.Padding(padInset, padInset, gapAtom, padInset)).Children(func() {
			brand := ui.ButtonBase().Label("Guix Center").Style(
				style.Width(style.Fill),
				style.MinHeight(minHeightControl),
				style.Padding(gapAtom, padControlX),
				style.Radius(buttonPillRadius),
				style.Background(style.Transparent),
				style.Hover(style.Background(stateHover)),
				ui.Animate(trButton),
			).OnClick(func() {
				s.navigateTo("/deploy")
			})
			brand.Children(func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					ui.Icon(iconDeploy()).Style(iconSize(iconMD), style.TextColor(textAccent))
					ui.Text("Guix Center").Style(textStyleCardTitleText())
				})
			})
		})
		// 顶部搜索入口：点击或 Cmd/Ctrl+K 打开全局命令面板。
		ui.Box().Style(style.Width(style.Fill), style.Padding(gapAtom, padInset, gapTight, padInset)).Children(func() {
			btn := ui.ButtonBase().Label("搜索命令与页面").Style(
				style.Width(style.Fill),
				style.MinHeight(minHeightControl),
				style.Padding(padControlY, padControlX),
				style.Radius(buttonPillRadius),
				style.Background(fillWell),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.98)),
				ui.Animate(trButton),
			).OnClick(func() {
				s.palette.Open.Set(true)
			})
			btn.Children(func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					ui.Icon(iconSearch()).Style(iconSize(iconSM), style.TextColor(textSecondary))
					ui.Text("搜索…").Style(textStyleLabelMuted(), style.Grow(1))
					kbdBadge(ui.ShortcutText(ui.Cmd, ui.KeyK))
				})
			})
		})
		s.hostSwitcherBar()
		ui.ScrollView().Style(style.Width(style.Fill), style.Grow(1)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Padding(gapAtom, padInset, gapTight, padInset), style.Gap(segGap)).Children(func() {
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
					_ = s.pluginsRev.Get()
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
		ui.Column().Style(style.Width(style.Fill), style.Padding(padInset), style.Gap(segGap)).Children(func() {
			ui.Show(func() bool { return s.debug.Stats }, func() {
				s.navItem("/debug", iconTerminal, "调试", nil)
			})
			s.navItem("/settings", iconGear, locales.NavSettings(), nil)
			btn := ui.ButtonBase().Style(
				style.Width(style.Fill),
				style.MinHeight(minHeightControl),
				style.Padding(padControlY, padControlX),
				style.Radius(buttonPillRadius),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.98)),
				ui.Animate(trButton),
			).OnClick(func() {
				s.shortcutsOpen.Set(true)
			})
			btn.Children(func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					ui.Icon(iconKeyboard()).Style(iconSize(iconMD), style.TextColor(textSecondary))
					ui.Text("快捷键").Style(textStyleLabelMuted(), style.Grow(1), style.SingleLine(true))
					kbdBadge(ui.ShortcutText(ui.Cmd, ui.KeySlash))
				})
			})
		})
	})
}

func (s *Shell) navSectionHeader(title string) {
	ui.Text(title).Style(
		textStyleCaptionStrong(),
		style.Padding(padInset, padControlX, gapAtom, padControlX),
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
		style.Padding(padRowY, padControlX),
		style.Radius(buttonPillRadius),
		style.Background(func() style.Color {
			if active() {
				return palPrimaryContainer()
			}
			return style.Transparent
		}),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.98)),
		ui.Animate(trNav),
	).OnClick(func() {
		target := s.sidebarTarget(path)
		if target != s.router.Path() {
			s.router.Push(target)
		}
	})
	btn.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(
					iconSize(iconMD),
					style.TextColor(func() style.Color {
						if active() {
							return palOnPrimaryContainer()
						}
						return textSecondary()
					}),
				)
			}
			ui.Text(label).Style(
				textStyleBody(),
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
					return textPrimary()
				}),
			)
			if badge != nil {
				ui.Dynamic(func() {
					text, tone := badge()
					if text == "" {
						return
					}
					ui.Text(text).Style(
						textStyleCaptionStrong(),
						tabularNums(),
						style.NoWrap(true),
						style.Padding(space0, padBadgeX),
						style.Radius(pillRadius),
						style.TextColor(func() style.Color { return chipPair(tone)().fg }),
						style.Background(func() style.Color { return chipPair(tone)().bg }),
					)
				})
			}
		})
	})
}

// sidebarTarget maps the deploy entry to the tab the page was last on.
func (s *Shell) sidebarTarget(page string) string {
	if page == "/deploy" {
		return deployTabPath(s.deploy.tab)
	}
	return page
}

// statusBar 是顶部空间连续性与健康度横条：后退/前进、路由面包屑、中间省略的仓库路径、
// 带自解释提示的状态胶囊、上下文撤销、手册抽屉与刷新按钮。
func (s *Shell) statusBar() {
	ui.Dynamic(func() {
		_ = s.srcRev.Get()
		if s.undoRev != nil {
			_ = s.undoRev.Get()
		}
		ov := s.src.Overview()
		path := s.router.Path()
		canBack := s.router.CanGoBack()
		canFwd := s.router.CanGoForward()
		secName, leafName := routeBreadcrumb(path)
		ui.Row().Style(
			style.Width(style.Fill),
			style.Padding(padRowY, pagePadding),
			style.Align(style.Center),
			style.Gap(gapTight),
			style.Background(fillRail),
		).Children(func() {
			// 1. 空间连续性：后退 / 前进与当前页面面包屑
			backBtn := ui.ButtonBase().Label("返回上一页").Style(
				style.MinWidth(minHeightControl),
				style.MinHeight(minHeightControl),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Padding(padControlY),
				style.Radius(buttonPillRadius),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.95)),
				ui.Animate(trButton),
			).Disabled(!canBack).OnClick(func() {
				s.router.Back()
			})
			backBtn.Tooltip("返回上一页 (Alt+←)")
			backBtn.Children(func() {
				ui.Icon(iconBack()).Style(iconSize(iconSM), style.TextColor(func() style.Color {
					if !canBack {
						return textDisabled()
					}
					return textSecondary()
				}))
			})
			fwdBtn := ui.ButtonBase().Label("前进到下一页").Style(
				style.MinWidth(minHeightControl),
				style.MinHeight(minHeightControl),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Padding(padControlY),
				style.Radius(buttonPillRadius),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.95)),
				ui.Animate(trButton),
			).Disabled(!canFwd).OnClick(func() {
				s.router.Forward()
			})
			fwdBtn.Tooltip("前进到下一页 (Alt+→)")
			fwdBtn.Children(func() {
				ui.Icon(iconForward()).Style(iconSize(iconSM), style.TextColor(func() style.Color {
					if !canFwd {
						return textDisabled()
					}
					return textSecondary()
				}))
			})
			ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom), style.NoShrink(true)).Children(func() {
				ui.Text(secName).Style(textStyleLabelMuted(), style.FontWeight(style.Medium), style.NoWrap(true))
				if leafName != "" {
					ui.Text("›").Style(textStyleLabel(), style.TextColor(textDisabled), style.NoWrap(true))
					ui.Text(leafName).Style(textStyleLabelStrong(), style.NoWrap(true))
				}
			})

			// 2. 仓库健康度位置：长路径按 DESIGN.md 优先中间省略并保留完整路径 Tooltip
			if ov.RepoPath == "" {
				clickableChipTip(locales.StatusNoRepo(), "warn", "点击前往设置打开或创建配置仓库", func() {
					s.navigateTo("/settings")
				})
			} else {
				repoRow := ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom), style.MinWidth(0)).Children(func() {
					ui.Icon(iconFiles()).Style(iconSize(iconSM), style.TextColor(textSecondary))
					ui.Text(middleEllipsis(ov.RepoPath, 34)).Style(textStyleLabelMuted(), style.SingleLine(true))
					if ov.RepoBranch != "" {
						ui.Icon(iconGit()).Style(iconSize(iconXS), style.TextColor(textSecondary))
						ui.Text(ov.RepoBranch).Style(textStyleLabelMuted(), style.NoWrap(true))
					}
				})
				repoRow.Tooltip(ov.RepoPath)
			}

			ui.Row().Style(style.Grow(1))

			// 3. 带自解释提示的仓库健康度胶囊
			switch {
			case ov.PendingCount > 0:
				clickableChipTip(locales.PendingCount(ov.PendingCount), "warn", "配置已修改但尚未部署到系统，点击查看待应用差异", func() {
					s.router.Push("/config/files")
				})
			default:
				okChip := ui.Box().Children(func() { chip(locales.StatusUpToDate(), "ok") })
				okChip.Tooltip("当前配置文件与已部署世代一致")
			}
			if ov.Uncommitted > 0 {
				clickableChipTip(locales.UncommittedCount(ov.Uncommitted), "danger", "仓库有未提交到 Git 的文件改动，点击前往暂存并提交", func() {
					s.router.Push("/config/files")
				})
			}
			if ov.GuixRevisionDiffers {
				clickableChipTip(locales.GuixRevisionDiffers(), "warn", "当前运行世代的 Guix 提交与 channel.lock 不同，点击前往频道页同步", func() {
					s.router.Push("/deploy/channels")
				})
			}

			// 4. 快捷操作：上下文撤销、手册抽屉、刷新
			if s.canUndo() {
				uBtn := iconTextButton(iconUndo, "撤销", func() {
					s.undoLast()
				})
				uBtn.Tooltip("撤销上次更改：" + s.undoSummary() + " (" + ui.ShortcutText(ui.Cmd, ui.KeyZ) + ")")
			}
			docBtn := iconTextButton(iconBook, "手册", func() {
				s.toggleDocDrawer()
			})
			docBtn.Tooltip("打开当前页相关的 Guix 官方手册 (F1)")
			refBtn := textButton(locales.ActionRefresh()).OnClick(func() {
				s.refreshWithFeedback()
			})
			refBtn.Tooltip("重新扫描仓库与系统世代状态 (" + ui.ShortcutText(ui.Cmd, ui.KeyR) + ")")
		})
	})
}

// currentJob is the job the strip shows: the source's newest job, else
// the fake one a page action started.
func (s *Shell) currentJob() *JobLine {
	// srcRev covers a job starting, ending and publishing its tree, which
	// arrive as other events; jobsRev its output, which does not.
	_ = s.srcRev.Get()
	_ = s.jobsRev.Get()
	if jobs := s.src.Jobs(); len(jobs) > 0 {
		j := jobs[0]
		return &j
	}
	return s.job.Get()
}

// visibleJob 返回当前应当显示的底部作业条：运行中的作业永远可见，
// 已结束且被用户手动关闭的同 ID 作业保持隐藏直到新作业启动或按 Ctrl+J 重新打开。
func (s *Shell) visibleJob() *JobLine {
	job := s.currentJob()
	if job == nil {
		return nil
	}
	dismissed := s.jobDismissedID.Get()
	if job.State != "running" && dismissed != "" && job.ID == dismissed {
		return nil
	}
	return job
}

// OnEvent is called on the main thread for every event of the app layer;
// the pages track srcRev, so most events only bump the version. JobLines,
// a job's output, bumps jobsRev alone: the job strip reads it, and the
// pages, each a Dynamic subtree made anew, do not. Errors are kept for
// the status bar.
func (s *Shell) OnEvent(e app.Event) {
	// 最新的作业失败了：面板拉回来，输出收起过也展开，页签切到日志，
	// 报错与构建日志的路径就在那里。
	if e.Kind == app.JobDone && e.ID != "" {
		if jobs := s.src.Jobs(); len(jobs) > 0 && jobs[0].ID == e.ID && jobs[0].State == "failed" {
			s.jobDismissedID.Set("")
			s.jobOpen.Set(true)
			s.jobTab.Set("log")
		}
	}
	// JobDone 的错误已呈现在作业面板，全局横幅不再重复。
	if e.Err != nil && e.Kind != app.JobDone {
		s.eventErr.Set(e.Err.Error())
	}
	switch e.Kind {
	case app.JobLines:
		if s.jobDismissedID.Peek() != "" {
			s.jobDismissedID.Set("")
		}
		bumpSig(s.jobsRev)
		return
	case app.JobTree:
		if e.ID != "" && e.ID != s.treeJobID {
			s.treeJobID = e.ID
			s.treeOverrides = map[string]bool{}
			s.treeSel = ""
			s.jobTab.Set("tree")
		}
		bumpSig(s.treeRev)
		bumpSig(s.jobsRev)
		return
	case app.SettingsUpdated:
		bumpSig(s.settingsRev)
		return
	case app.FilesReady:
		if s.config.codePath != "" && s.config.fileRepo == s.src.Overview().RepoPath {
			p := s.config.codePath
			if !slices.Contains(s.src.Files(), p) {
				p = ""
			}
			s.selectSourceFile(p)
		}
		bumpSig(s.filesRev)
		return
	case app.PluginsReady:
		bumpSig(s.pluginsRev)
		return
	}
	if e.Kind == app.ModelLoaded {
		if s.edits != nil && s.edits.hasInFlight() {
			s.optimistic.clearSettled(s.edits.settledID())
		} else {
			s.optimistic.clear()
		}
		root := s.src.Overview().RepoPath
		if s.repoPath != "" && s.repoPath != root {
			s.config.reset()
			s.peek.reset()
			s.wizard.reset()
			s.inherit.reset()
			s.landing = landingState{}
			s.git.reset()
			s.setLastUndo(undoEntry{})
			s.highlightKey.Set("")
			s.deploy.restoreOpen.Set(false)
			s.deploy.restoreHash = ""
			s.rollbackOpen.Set(false)
			s.formatAllOpen.Set(false)
			s.gitInitDismissed.Set(false)
		}
		s.repoPath = root
		if len(s.config.selected.Peek()) > 0 {
			s.config.selected.Set(map[string]bool{})
		}
		s.config.dropSyncedDrafts()
		bumpSig(s.modelRev)
		bumpSig(s.historyRev)
	}
	if (e.Kind == app.ModelLoaded || e.Kind == app.SnapshotReady) && len(s.deploy.chanSel) > 0 {
		rows := s.src.Channels()
		alive := make(map[string]bool, len(rows))
		for _, r := range rows {
			alive[r.Name] = r.Declared && !r.Pinned
		}
		if pruned := slices.DeleteFunc(slices.Clone(s.deploy.chanSel), func(name string) bool { return !alive[name] }); len(pruned) != len(s.deploy.chanSel) {
			s.deploy.chanSel = pruned
			s.deploy.syncChanChecks()
			s.deploy.touch()
		}
	}
	switch e.Kind {
	case app.SnapshotReady:
		bumpSig(s.snapshotRev)
	case app.PendingReady:
		bumpSig(s.pendingRev)
	case app.GitStatusEvent:
		bumpSig(s.gitRev)
	case app.JobDone:
		bumpSig(s.jobsRev)
	}
	bumpSig(s.srcRev)
}

// topErrBanner enforces docs/DESIGN.md §2: at most one global banner at the top
// of the workspace, prioritizing config action errors or background event errors
// with structured What + Why + Next Step guidance.
func (s *Shell) topErrBanner() {
	needGitInit := func() bool {
		if s.gitInitDismissed.Get() {
			return false
		}
		_ = s.srcRev.Get()
		_ = s.modelRev.Get()
		if s.src.Overview().RepoPath == "" {
			return false
		}
		gb, ok := s.src.(GitBacked)
		return ok && !gb.RepoIsGit()
	}
	ui.Show(func() bool {
		return s.eventErr.Get() != "" || s.config.actionErr.Get() != "" || needGitInit()
	}, func() {
		ui.Dynamic(func() {
			evMsg := s.eventErr.Get()
			actMsg := s.config.actionErr.Get()
			var raw, fallbackTitle string
			var dismiss func()
			if actMsg != "" {
				raw, fallbackTitle = actMsg, "操作未能完成"
				dismiss = func() { s.config.actionErr.Set("") }
			} else if evMsg != "" {
				raw, fallbackTitle = evMsg, "后台事件异常"
				dismiss = func() { s.eventErr.Set("") }
			} else if needGitInit() {
				ui.Box().Style(style.Width(style.Fill), style.Padding(gapTight, pagePadding, space0, pagePadding)).Children(func() {
					inlineBanner("info", "当前目录尚未启用 Git", "启用 Git 后可自动保留编辑快照、查看差异并支持一键撤销。", "初始化 Git 仓库", func() {
						a := s.act()
						if a == nil {
							return
						}
						s.runAsync(func() error {
							return a.InitGit()
						}, func(err error) {
							if err != nil {
								s.eventErr.Set("初始化 Git 失败：" + err.Error())
								return
							}
							s.gitInitDismissed.Set(true)
							s.toastInfo("已初始化 Git 仓库", "")
						})
					}, func() {
						s.gitInitDismissed.Set(true)
					})
				})
				return
			} else {
				return
			}
			title, body, actionLabel, onAction := s.formatErrBanner(fallbackTitle, raw, dismiss)
			ui.Box().Style(style.Width(style.Fill), style.Padding(gapTight, pagePadding, space0, pagePadding)).Children(func() {
				inlineBanner("danger", title, body, actionLabel, onAction, dismiss)
			})
		})
	})
}

func (s *Shell) eventErrBanner() { s.topErrBanner() }

// updateAfter performs I/O outside the native frame and publishes on the window thread.
func (s *Shell) updateAfter(load func() func()) {
	if s.post != nil {
		post := s.post
		go func() { post(load()) }()
		return
	}
	updateAfter(load)
}

func updateAfter(load func() func()) {
	if win := mygo.FocusedWindow(); win != nil {
		go func() { win.Update(load()) }()
	} else {
		// Offscreen views have no native update loop.
		load()()
	}
}
