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
	"errors"
	"os"
	"slices"
	"sort"
	"strings"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"
	"github.com/egoist/mygo/ui/editor"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/locales"
)

// Shell is the window's state: the router, the data source, the pages'
// own state and the job strip.
type Shell struct {
	router           *ui.Router
	src              Source
	themes           *ThemeManager
	debug            Debug
	search           string
	job              *JobLine
	jobOpen          bool
	logs             *logView // 作业面板的日志视图，见 textview.go
	deploy           deployState
	config           configState
	diff             *editor.DiffState
	diffOld, diffNew string
	lastErr          error
	eventErr         error // app 事件流错误，全局横幅显示，× 关闭
	repoPath         string
	gitInitDismissed bool // 非 git 仓库的初始化提示，本会话不再问
	passwordRequest  *app.PasswordRequest
	passwordOpen     bool
	passwordText     string
	landing          landingState
	rollbackOpen     bool
	formatAllOpen    bool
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
	if s.config.selected == nil {
		s.config.selected = map[string]bool{}
	}
	s.config.expandedService = key
}

// SelectRows checks service rows before the first frame, the same
// pre-seeding ExpandService does for expansion; OpenRegisterDialog opens
// the batch registration dialog over them. Both are debug and screenshot
// affordances (cmd/gcshot), not user interface.
func (s *Shell) SelectRows(keys ...string) {
	if s.config.selected == nil {
		s.config.selected = map[string]bool{}
	}
	for _, key := range keys {
		s.config.selected[key] = true
	}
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
			s.config.classifyTarget = t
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
	sh := &Shell{router: ui.NewRouter(page), src: src, config: defaultConfigState(), deploy: deployState{tab: "current"}, debug: debugOn()}
	// 关闭页面间滑入/淡入动画：窗口内导航（侧栏、标签）是切换内容，不是导航栈加深，
	// 动画只带来无意义的翻页感。
	sh.router.Transition = ui.TransitionNone
	// GUIX_CENTER_EXPAND 预展开一个服务条目（值是 rowKey），只用于截图
	// 与测试，和 GUIX_CENTER_PAGE 同族。
	if expand := os.Getenv("GUIX_CENTER_EXPAND"); expand != "" {
		sh.config.expandedService = expand
	}
	// GUIX_CENTER_ERR 预置一条事件错误，只用于截图与测试横幅的呈现。
	if msg := os.Getenv("GUIX_CENTER_ERR"); msg != "" {
		sh.eventErr = errors.New(msg)
	}
	// GUIX_CENTER_JOB 预置一个页面动作作业（值是标题），面板出现并展开，
	// 行流是 guix 进度输出的典型形状（\r 覆写已由 exec 层整行），只用于
	// 截图与测试日志面板。
	if title := os.Getenv("GUIX_CENTER_JOB"); title != "" {
		sh.job = &JobLine{Title: title, State: "running", Lines: []string{
			"Updating channel 'guix' from Git repository at 'https://git.guix.gnu.org/guix.git'...",
			"Updating channel 'bluebox' from Git repository at 'https://codeberg.org/lapislazuli/bluebox'...",
			"done",
		}}
		sh.jobOpen = true
	}
	return sh
}

// SetSource swaps the data source (the app adapter once it is ready).
func (s *Shell) SetSource(src Source) { s.src = src }

// View builds the window for a frame.
func (s *Shell) View(c *ui.Context) {
	ui.Row(c).Fill().AlignItems(ui.Stretch).Children(func() {
		s.sidebar(c)
		ui.Column(c).Fill().Children(func() {
			s.statusBar(c)
			s.eventErrBanner(c)
			s.actionErrBanner(c)
			ui.Column(c).Grow(1).FillHeight().AlignItems(ui.Stretch).Children(func() {
				s.router.View(c, func(r *ui.Route) {
					switch {
					case r.Match("/deploy"):
						r.Title(locales.NavDeploy())
						s.pageDeploy(c, "current")
					case r.Match("/deploy/pending"):
						r.Title(locales.TabPending())
						s.pageDeploy(c, "pending")
					case r.Match("/deploy/history"):
						r.Title(locales.TabHistory())
						s.pageDeploy(c, "history")
					case r.Match("/deploy/channels"):
						r.Title(locales.TabChannels())
						s.pageDeploy(c, "channels")
					case r.Match("/deploy/maintenance"):
						r.Title(locales.TabMaintenance())
						s.pageDeploy(c, "maintenance")
					case r.Match("/config/software"):
						r.Title(locales.NavSoftware())
						s.pageSoftware(c)
					case r.Match("/config/services"):
						r.Title(locales.NavServices())
						s.pageServices(c)
					case r.Match("/config/system"):
						r.Title(locales.NavSystem())
						s.pageFields(c, "system")
					case r.Match("/config/network"):
						r.Title(locales.NavNetwork())
						s.pageFields(c, "network")
					case r.Match("/config/desktop"):
						r.Title(locales.NavDesktop())
						s.pageFields(c, "desktop")
					case r.Match("/section/{id}"):
						r.Title("板块")
						s.pageSection(c, r.Param("id"))
					case r.Match("/plugin/{id}"):
						r.Title(s.pluginTitle(r.Param("id")))
						s.pagePlugin(c, r.Param("id"))
					case r.Match("/config/files"):
						r.Title(locales.NavFiles())
						s.pageFiles(c)
					case r.Match("/debug"):
						r.Title("调试")
						s.pageDebug(c)
					case r.Match("/settings"):
						r.Title(locales.NavSettings())
						s.pageSettings(c)
					default:
						r.Title(locales.AppName())
						emptyState(c, iconAlert(c), locales.PageNotFound(), "")
					}
				})
			})
			if job := s.currentJob(); job != nil {
				s.jobPanel(c, job)
			}
			s.passwordDialog(c)
			s.landingDialog(c)
			s.rollbackDialog(c)
			s.formatAllDialog(c)
			s.restoreDialog(c)
			s.gitFileDialog(c)
			s.packageDialog(c)
			s.snippetDialog(c)
			// 后画的弹窗盖住先画的。改名确认由片段对话框开出，必须
			// 跟在它后面，否则确认按钮被片段面板挡住。
			s.renameDialog(c)
			s.registerDialog(c)
			s.gitInitDialog(c)
			s.itemDocDialog(c)
		})
	})
}

func (s *Shell) sidebar(c *ui.Context) {
	page := s.router.Path()
	// The sidebar's selected row is the MD3 navigation-drawer pill: give
	// this subtree a copy of the theme with the full radius, leaving
	// buttons and inputs elsewhere at radius-sm.
	base := c.Theme()
	p := paletteOf(c)
	side := *base
	side.Radius = pillRadius
	side.Background = base.Surface
	// mygo paints a chosen sidebar row with Accent only while the sidebar
	// has the focus; the unfocused row uses SurfacePressed. In this drawer
	// both are the primary_container pill DESIGN.md asks for.
	side.Accent = p.PrimaryContainer
	side.AccentHover = p.PrimaryContainer
	side.AccentPressed = p.PrimaryContainer
	side.AccentText = p.OnPrimaryContainer
	side.SurfacePressed = p.PrimaryContainer
	ui.Themed(c, &side).FillHeight().Width(240).Children(func() {
		ui.Column(c).FillHeight().Children(func() {
			ui.Row(c).Padding(12, 12, 8, 12).Children(func() {
				// Search is an input, not a navigation pill: keep radius-sm.
				ui.Themed(c, base).FillWidth().Children(func() {
					ui.SearchField(c, &s.search).FillWidth()
				})
			})
			ui.Scroll(c).Grow(1).Children(func() {
				if ui.Sidebar(c, &page, func() {
					ui.SidebarItem(c, "/deploy", iconDeploy(c), locales.NavDeploy())
					ui.SidebarSection(c, locales.NavConfig(), nil, func() {
						ui.SidebarItem(c, "/config/software", iconBox(c), locales.NavSoftware())
						ui.SidebarItem(c, "/config/services", iconServer(c), locales.NavServices())
						ui.SidebarItem(c, "/config/system", iconCpu(c), locales.NavSystem())
						ui.SidebarItem(c, "/config/network", iconRadio(c), locales.NavNetwork())
						ui.SidebarItem(c, "/config/desktop", iconHome(c), locales.NavDesktop())
						if sec, ok := s.src.(Sectioned); ok {
							sections := sec.Sections()
							sort.Slice(sections, func(i, j int) bool { return sections[i].Order < sections[j].Order })
							for _, sect := range sections {
								// 内置板块同名的说明书只补充注解不重复出现：
								// 它们的集合在内置页已有各自的展示位。
								switch sect.ID {
								case "software", "services", "system", "network", "desktop", "files":
									continue
								}
								ui.SidebarItem(c, "/section/"+sect.ID, iconBox(c), sect.Title)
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
								ui.SidebarItem(c, "/plugin/"+p.ID, pluginIcon(c, p.Icon), p.Title.Text(p.ID))
							}
						}
						ui.SidebarItem(c, "/config/files", iconFiles(c), locales.NavFiles())
					})
				}).FillWidth().Changed() {
					s.router.Push(s.sidebarTarget(page))
				}
			})
			ui.Column(c).Padding(8, 12, 12, 12).Children(func() {
				page := s.router.Path()
				if ui.Sidebar(c, &page, func() {
					if s.debug.Stats {
						ui.SidebarItem(c, "/debug", iconTerminal(c), "调试")
					}
					ui.SidebarItem(c, "/settings", iconGear(c), locales.NavSettings())
				}).FillWidth().Changed() {
					s.router.Push(page)
				}
			})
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

// statusBar is the top strip: repository, branch, drift, refresh.
func (s *Shell) statusBar(c *ui.Context) {
	t := c.Theme()
	ov := s.src.Overview()
	ui.Row(c).FillWidth().Padding(8, pagePadding, 8, 12).AlignItems(ui.Center).Gap(10).BorderWidth(0, 0, 1, 0).BorderColor(t.Border).Children(func() {
		if ov.RepoPath == "" {
			chip(c, locales.StatusNoRepo(), "warn")
		} else {
			ui.Row(c).AlignItems(ui.Center).Gap(6).Children(func() {
				ui.Icon(c, iconFiles(c)).FontSize(13).TextColor(t.TextMuted)
				ui.Text(c, ov.RepoPath).FontSize(12).SingleLine()
				if ov.RepoBranch != "" {
					ui.Icon(c, iconGit(c)).FontSize(13).TextColor(t.TextMuted)
					ui.Text(c, ov.RepoBranch).FontSize(12).TextColor(t.TextMuted)
				}
			})
		}
		ui.Row(c).Grow(1)
		switch {
		case ov.PendingCount > 0:
			chip(c, locales.PendingCount(ov.PendingCount), "ok")
		default:
			chip(c, locales.StatusUpToDate(), "ok")
		}
		if ov.Uncommitted > 0 {
			chip(c, locales.UncommittedCount(ov.Uncommitted), "danger")
		}
		if ov.GuixRevisionDiffers {
			chip(c, locales.GuixRevisionDiffers(), "ok")
		}
		if textButton(c, locales.ActionRefresh()).Clicked() {
			s.refresh()
		}
	})
}

// currentJob is the job the strip shows: the source's newest job, else
// the fake one a page action started.
func (s *Shell) currentJob() *JobLine {
	if jobs := s.src.Jobs(); len(jobs) > 0 {
		j := jobs[0]
		return &j
	}
	return s.job
}

// OnEvent is called on the main thread for every event of the app layer;
// the pages read the source again on their next frame, so most events
// need nothing here. Errors are kept for the status bar.
func (s *Shell) OnEvent(e app.Event) {
	// JobDone 的错误已呈现在作业面板，全局横幅不再重复。
	if e.Err != nil && e.Kind != app.JobDone {
		s.eventErr = e.Err
	}
	if e.Kind == app.ModelLoaded {
		root := s.src.Overview().RepoPath
		if s.repoPath != "" && s.repoPath != root {
			nextRevision := s.config.fileRevision + 1
			s.config = defaultConfigState()
			s.config.fileRevision = nextRevision
			s.landing = landingState{}
			s.deploy.gitFile = nil
			s.deploy.restoreOpen = false
			s.deploy.restoreHash, s.deploy.commitMsg = "", ""
			s.rollbackOpen, s.formatAllOpen = false, false
			s.gitInitDismissed = false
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
	if e.Kind == app.ModelLoaded && len(s.config.selected) > 0 {
		s.config.selected = map[string]bool{}
	}
}

// eventErrBanner 是 app 事件错误的全局呈现：快照失败、外部修改冲突
// 这类后台错误不属于任何页面，挂在这里比塞进某个页面诚实。
// 新错误替换旧错误；× 关闭，关闭后无新错误不再出现。
func (s *Shell) eventErrBanner(c *ui.Context) {
	if s.eventErr == nil {
		return
	}
	p := paletteOf(c)
	ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Padding(8, 16, 8, 16).
		Background(p.ErrorContainer).Children(func() {
		ui.Icon(c, iconAlert(c)).FontSize(16).TextColor(p.OnErrorContainer)
		ui.Text(c, s.eventErr.Error()).FontSize(13).TextColor(p.OnErrorContainer).Wrap().Grow(1)
		if textButton(c, "×").Clicked() {
			s.eventErr = nil
		}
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
