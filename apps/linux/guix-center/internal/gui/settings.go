// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/guixdoc"
	"github.com/shinebreaker/guix-center/locales"
)

// settingsDebouncer coalesces rapid text edits into a single disk write while
// keeping headless unit tests (s.post == nil) strictly synchronous.
type settingsDebouncer struct {
	mu      sync.Mutex
	timers  map[string]*time.Timer
	pending map[string]func()
	post    func(func())
}

func newSettingsDebouncer(post func(func())) *settingsDebouncer {
	return &settingsDebouncer{
		timers:  map[string]*time.Timer{},
		pending: map[string]func(){},
		post:    post,
	}
}

func (d *settingsDebouncer) schedule(key string, fn func()) {
	if d.post == nil {
		fn()
		return
	}
	d.mu.Lock()
	if t, ok := d.timers[key]; ok {
		t.Stop()
	}
	d.pending[key] = fn
	post := d.post
	d.timers[key] = time.AfterFunc(250*time.Millisecond, func() {
		d.mu.Lock()
		work := d.pending[key]
		delete(d.pending, key)
		delete(d.timers, key)
		d.mu.Unlock()
		if work != nil {
			post(work)
		}
	})
	d.mu.Unlock()
}

func (d *settingsDebouncer) flush(key string) {
	d.mu.Lock()
	if t, ok := d.timers[key]; ok {
		t.Stop()
		delete(d.timers, key)
	}
	work := d.pending[key]
	delete(d.pending, key)
	d.mu.Unlock()
	if work != nil {
		work()
	}
}

func (d *settingsDebouncer) flushAll() {
	d.mu.Lock()
	works := make([]func(), 0, len(d.pending))
	for k, t := range d.timers {
		t.Stop()
		delete(d.timers, k)
	}
	for k, fn := range d.pending {
		works = append(works, fn)
		delete(d.pending, k)
	}
	d.mu.Unlock()
	for _, fn := range works {
		fn()
	}
}

// pageSettings: the repository path, elevation, landing, generations.
func (s *Shell) pageSettings() {
	st := s.src.Settings()
	repoPath := ui.NewSignal(st.RepoPath)
	systemFlags := ui.NewSignal(st.SystemFlags)
	buildFlags := ui.NewSignal(st.BuildFlags)
	homeFlags := ui.NewSignal(st.HomeFlags)
	keepGen := ui.NewSignal(float64(st.KeepGenerations))
	netRetry := ui.NewSignal(float64(st.NetworkRetries))
	proxy := ui.NewSignal(st.Proxy)
	elev := ui.NewSignal(locales.ElevationName(st.Elevation))
	lang := ui.NewSignal(languageName(st.Language))
	mode := ui.NewSignal(appearanceName(st.Appearance))
	noAsk := ui.NewSignal(st.LandingWithoutAsk)
	autoFmt := ui.NewSignal(st.AutoFormat)
	advOpen := ui.NewSignal(false)

	deb := newSettingsDebouncer(s.post)
	var repoEl, proxyEl, sysEl, buildEl, homeEl ui.Element

	ui.Watch(func() int { return s.settingsRev.Get() }, func(_, _ int) {
		cur := s.src.Settings()
		if !repoEl.Focused() {
			repoPath.Set(cur.RepoPath)
		}
		if !sysEl.Focused() {
			systemFlags.Set(cur.SystemFlags)
		}
		if !buildEl.Focused() {
			buildFlags.Set(cur.BuildFlags)
		}
		if !homeEl.Focused() {
			homeFlags.Set(cur.HomeFlags)
		}
		if !proxyEl.Focused() {
			proxy.Set(cur.Proxy)
		}
		keepGen.Set(float64(cur.KeepGenerations))
		netRetry.Set(float64(cur.NetworkRetries))
		elev.Set(locales.ElevationName(cur.Elevation))
		lang.Set(languageName(cur.Language))
		mode.Set(appearanceName(cur.Appearance))
		noAsk.Set(cur.LandingWithoutAsk)
		autoFmt.Set(cur.AutoFormat)
	})

	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(sectionGap)).Children(func() {
			pageHeader(locales.NavSettings(), "", func() {
				if s.src.Overview().RepoPath != "" {
					iconTextButton(iconFiles, "浏览仓库文件", func() { s.navigateTo("/config/files") })
				}
			})
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				if s.lastErr != nil {
					inlineBanner("danger", "设置或仓库操作失败", s.lastErr.Error(), "", nil, func() { s.setPageErr(nil) })
				}
			})
			prefGroup(locales.SectionRepo(), func() {
				prefRow(true, locales.FieldRepoPath(), "", func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						ti := valueInput(repoPath)
						ti.Placeholder("包含 config.scm 的配置目录路径…")
						repoEl = ti.Element
						persistRepo := func() {
							p := repoPath.Peek()
							s.updateSettingsAsync(func(cur app.Settings) app.Settings { cur.RepoPath = p; return cur })
						}
						onSubmitSafe(ti, func() {
							deb.flushAll()
							persistRepo()
							s.openRepo()
						})
						ti.OnFocusLeave(func() { deb.flush("repo") })
						ti.Style(style.Grow(1), style.MinWidth(0)).OnChange(func() {
							deb.schedule("repo", persistRepo)
						})
						tonalButton(locales.ActionBrowse()).OnClick(func() {
							s.browseDirectory(func(path string) {
								repoPath.Set(path)
								s.updateSettingsAsync(func(cur app.Settings) app.Settings { cur.RepoPath = path; return cur })
							})
						})
						filledButton(locales.ActionOpenRepo()).OnClick(func() {
							deb.flushAll()
							persistRepo()
							s.openRepo()
						})
					})
				})
			})
			prefGroup(locales.SectionElevation(), func() {
				elevOpts := []string{locales.ElevationName("auto"), locales.ElevationName("polkit"), locales.ElevationName("password")}
				prefRowCompact(false, locales.FieldElevation(), "", func() {
					segmentedSelect(elev, elevOpts, func(v string) {
						s.setElevation(v)
					})
				})
				prefRowCompact(true, locales.FieldLandingNoAsk(), locales.FieldLandingNoAskHint(), func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						ui.Text(func() string { return boolStatusText(noAsk.Get()) }).Style(textStyleLabelMuted())
						ui.Switch(noAsk, "").OnChange(func() {
							s.setLandingWithoutAsk(noAsk.Peek())
						})
					})
				})
			})
			// 高级部署选项默认折叠，避免设置页被长参数表单淹没。
			ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
				toggle := ui.ButtonBase().Label("高级部署选项").Style(
					style.Width(style.Fill),
					style.Padding(padRowY, cardPadding),
					style.Radius(cardRadius),
					style.Background(fillCard),
					style.Hover(style.Background(stateHover)),
					style.Pressed(style.Background(statePressed), style.Scale(0.99)),
					ui.Animate(trButton),
				).OnClick(func() {
					advOpen.Set(!advOpen.Peek())
				})
				toggle.Children(func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						ui.Text("高级部署选项").Style(textStyleCardTitleText(), style.Grow(1))
						ui.Icon(func() *ui.SVG {
							if advOpen.Get() {
								return iconChevron()
							}
							return iconChevronRight()
						}).Style(iconSize(iconSM), style.TextColor(textSecondary))
					})
				})
				ui.Show(advOpen.Get, func() {
					prefGroup(locales.SectionPipeline(), func() {
						prefRowCompact(false, locales.FieldKeepGenerations(), locales.FieldKeepGenerationsHint(), func() {
							numberStepper(keepGen, 0, 50, 1, func(v float64) {
								s.setKeepGenerations(int(v))
							})
						})
						prefRowCompact(false, locales.FieldNetworkRetries(), locales.FieldNetworkRetriesHint(), func() {
							numberStepper(netRetry, 0, 20, 1, func(v float64) {
								s.updateSettingsAsync(func(cur app.Settings) app.Settings { cur.NetworkRetries = int(v); return cur })
							})
						})
						prefRow(false, locales.FieldProxy(), locales.FieldProxyHint(), func() {
							ti := valueInput(proxy)
							ti.Placeholder("http://127.0.0.1:7890")
							proxyEl = ti.Element
							persist := func() {
								v := proxy.Peek()
								s.updateSettingsAsync(func(cur app.Settings) app.Settings { cur.Proxy = v; return cur })
							}
							onSubmitSafe(ti, func() { deb.flush("proxy"); persist() })
							ti.OnFocusLeave(func() { deb.flush("proxy") })
							ti.Style(style.Width(style.Fill)).OnChange(func() {
								deb.schedule("proxy", persist)
							})
						})
						prefRow(false, locales.FieldSystemFlags(), locales.FieldSystemFlagsHint(), func() {
							ti := valueInput(systemFlags)
							ti.Placeholder(app.DefaultSystemFlags)
							sysEl = ti.Element
							persist := func() { s.setSystemFlags(systemFlags.Peek()) }
							onSubmitSafe(ti, func() { deb.flush("sys"); persist() })
							ti.OnFocusLeave(func() { deb.flush("sys") })
							ti.Style(style.Width(style.Fill)).OnChange(func() {
								deb.schedule("sys", persist)
							})
						})
						prefRow(false, locales.FieldBuildFlags(), locales.FieldBuildFlagsHint(), func() {
							ti := valueInput(buildFlags)
							ti.Placeholder(app.DefaultBuildFlags)
							buildEl = ti.Element
							persist := func() { s.setBuildFlags(buildFlags.Peek()) }
							onSubmitSafe(ti, func() { deb.flush("build"); persist() })
							ti.OnFocusLeave(func() { deb.flush("build") })
							ti.Style(style.Width(style.Fill)).OnChange(func() {
								deb.schedule("build", persist)
							})
						})
						prefRow(false, locales.FieldHomeFlags(), locales.FieldHomeFlagsHint(), func() {
							ti := valueInput(homeFlags)
							ti.Placeholder(app.DefaultHomeFlags)
							homeEl = ti.Element
							persist := func() { s.setHomeFlags(homeFlags.Peek()) }
							onSubmitSafe(ti, func() { deb.flush("home"); persist() })
							ti.OnFocusLeave(func() { deb.flush("home") })
							ti.Style(style.Width(style.Fill)).OnChange(func() {
								deb.schedule("home", persist)
							})
						})
						prefRowCompact(true, locales.FieldAutoFormat(), locales.FieldAutoFormatHint(), func() {
							ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
								ui.Text(func() string { return boolStatusText(autoFmt.Get()) }).Style(textStyleLabelMuted())
								ui.Switch(autoFmt, "").OnChange(func() {
									s.updateSettingsAsync(func(cur app.Settings) app.Settings { cur.AutoFormat = autoFmt.Peek(); return cur })
								})
							})
						})
					})
				})
			})
			prefGroup(locales.SectionAppearance(), func() {
				modeOpts := []string{locales.AppearanceName("system"), locales.AppearanceName("light"), locales.AppearanceName("dark")}
				prefRowCompact(false, locales.FieldAppearance(), "", func() {
					segmentedSelect(mode, modeOpts, func(v string) {
						s.setAppearance(v)
					})
				})
				langOpts := []string{"跟随系统", "简体中文", "English"}
				prefRowCompact(true, locales.FieldLanguage(), "", func() {
					segmentedSelect(lang, langOpts, func(v string) {
						s.setLanguage(v)
					})
				})
			})
			prefGroup(locales.SectionAbout(), func() {
				version := mygo.App.Version()
				prefRowCompact(false, locales.ColName(), "", func() {
					ui.Text(locales.AppName()).Style(textStyleBodyMedium())
				})
				if version != "" {
					prefRowCompact(false, locales.ColVersion(), "", func() {
						ui.Text(version).Style(textStyleBody(), style.TextColor(textSecondary), tabularNums())
					})
				}
				prefRowCompact(true, locales.ColLicense(), "", func() {
					ui.Text("MITNC-1.0").Style(textStyleBody(), style.TextColor(textSecondary))
				})
			})
			ui.Column().Style(style.Height(pagePadding))
		})
	})
}

func inferSystemLanguage() string {
	for _, env := range []string{"LC_ALL", "LC_MESSAGES", "LANG"} {
		v := strings.ToLower(os.Getenv(env))
		if v == "" {
			continue
		}
		if strings.HasPrefix(v, "zh") {
			return "zh-CN"
		}
		if strings.HasPrefix(v, "en") {
			return "en"
		}
	}
	return "zh-CN"
}

// languageName is the display name of a stored language code.
func languageName(code string) string {
	switch code {
	case "", "system":
		return "跟随系统"
	case "zh-CN":
		return "简体中文"
	case "en":
		return "English"
	}
	return code
}

// appearanceName is the display name of a stored appearance key; empty
// means the system default.
func appearanceName(key string) string {
	if key == "" {
		key = "system"
	}
	return locales.AppearanceName(key)
}

// setPageErr records a page-level error and bumps the source revision, so
// the pages showing s.lastErr rebuild.
func (s *Shell) setPageErr(err error) {
	s.lastErr = err
	s.srcRev.Update(func(n int) int { return n + 1 })
}

// SettingsWriter 是数据源可选的接口：把设置写回应用。
type SettingsWriter interface {
	UpdateSettings(mutate func(st app.Settings) app.Settings) error
}

// SettingsAsyncWriter is implemented by AppSource for non-blocking persistence.
type SettingsAsyncWriter interface {
	UpdateSettingsAsync(mutate func(st app.Settings) app.Settings, onErr func(error))
}

func (s *Shell) updateSettings(mutate func(st app.Settings) app.Settings) bool {
	if w, ok := s.src.(SettingsWriter); ok {
		if err := w.UpdateSettings(mutate); err != nil {
			s.setPageErr(err)
			return false
		}
		return true
	}
	return false
}

func (s *Shell) updateSettingsAsync(mutate func(st app.Settings) app.Settings) {
	// Keep headless tests and test doubles overriding UpdateSettings synchronous.
	if s.post == nil {
		s.updateSettings(mutate)
		return
	}
	if aw, ok := s.src.(SettingsAsyncWriter); ok {
		post := s.post
		aw.UpdateSettingsAsync(mutate, func(err error) {
			if err != nil {
				post(func() { s.setPageErr(err) })
			}
		})
		return
	}
	s.runAsync(func() error {
		if w, ok := s.src.(SettingsWriter); ok {
			return w.UpdateSettings(mutate)
		}
		return nil
	}, func(err error) {
		if err != nil {
			s.setPageErr(err)
		}
	})
}

// browseDirectory publishes the dialog result on its originating window.
func (s *Shell) browseDirectory(selected func(string)) {
	win := s.win
	if win == nil {
		win = mygo.FocusedWindow()
	}
	if win == nil {
		return
	}
	opts := mygo.OpenDialogOptions{Parent: win, Title: locales.BrowseRepoTitle(), Directory: true}
	go func() {
		paths, err := mygo.Dialog.Open(opts)
		win.Update(func() {
			if err != nil {
				s.setPageErr(err)
				return
			}
			if len(paths) > 0 {
				selected(paths[0])
			}
		})
	}()
}

// openRepo opens the configured repository off the UI thread when post is wired
// and resets configState in place (preserving mounted dialog signal instances).
func (s *Shell) openRepo() {
	path := s.src.Settings().RepoPath
	if path == "" {
		return
	}
	a := s.act()
	if a == nil {
		return
	}
	old := s.src.Overview().RepoPath
	s.runAsync(func() error {
		return a.OpenRepo(path)
	}, func(err error) {
		if err != nil {
			s.setPageErr(err)
			return
		}
		s.setPageErr(nil)
		if old != s.src.Overview().RepoPath {
			s.config.reset()
		}
	})
}

func (s *Shell) setElevation(name string) {
	key := "auto"
	for _, k := range []string{"auto", "polkit", "password"} {
		if locales.ElevationName(k) == name {
			key = k
		}
	}
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.Elevation = key; return st })
}

func (s *Shell) setLandingWithoutAsk(b bool) {
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.LandingWithoutAsk = b; return st })
}

func (s *Shell) setKeepGenerations(n int) {
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.KeepGenerations = n; return st })
}

func (s *Shell) setSystemFlags(flags string) {
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.SystemFlags = flags; return st })
}

func (s *Shell) setBuildFlags(flags string) {
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.BuildFlags = flags; return st })
}

func (s *Shell) setHomeFlags(flags string) {
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.HomeFlags = flags; return st })
}

func (s *Shell) setAppearance(name string) {
	key := "system"
	for _, k := range []string{"system", "light", "dark"} {
		if locales.AppearanceName(k) == name {
			key = k
		}
	}
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.Appearance = key; return st })
	if s.themes != nil {
		s.themes.SetMode(key)
	}
}

func (s *Shell) setLanguage(name string) {
	lang := ""
	switch name {
	case "简体中文":
		lang = "zh-CN"
	case "English":
		lang = "en"
	default:
		lang = ""
		_ = inferSystemLanguage()
	}
	s.updateSettingsAsync(func(st app.Settings) app.Settings { st.Language = lang; return st })
	if s.post != nil {
		mygo.App.SetLocale(lang)
	}
	bumpSig(s.srcRev)
}

// pageFirstRun is the onboarding page shown while no repository is open:
// create one at the default or a chosen path, or open an existing one.
func (s *Shell) pageFirstRun() {
	repoPath := ui.NewSignal(s.src.Settings().RepoPath)
	target := ui.NewSignal(s.config.newRepoPath)
	ui.Watch(func() int { return s.settingsRev.Get() }, func(_, _ int) {
		repoPath.Set(s.src.Settings().RepoPath)
	})
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(sectionGap)).Children(func() {
			pageHeader(locales.FirstRunTitle(), locales.FirstRunHint(), func() {
				iconTextButton(iconBook, "浏览 Guix 手册", func() {
					s.router.Push("/docs")
				})
			})
			ui.Row().Style(style.Width(style.Fill), style.Gap(cardGap), style.Align(style.Stretch)).Children(func() {
				ui.Column().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
					card(locales.FirstRunOpen(), locales.FirstRunOpenHint(), func() {
						chip("推荐 · 已有配置", "accent")
						desc("推荐给已有 Guix System 的用户：先复制 /etc/config.scm 到个人目录，再打开该目录进行可视化管理。")
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(gapAtom, space0, space0, space0)).Children(func() {
							ui.Show(func() bool { return repoPath.Get() != "" }, func() {
								ui.Text(repoPath).Style(textStyleLabelMuted(), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
							}, func() {
								ui.Text("尚未选择目录").Style(textStyleLabelMuted(), style.Grow(1))
							})
							tonalButton(locales.ActionBrowse()).OnClick(func() {
								s.browseDirectory(func(path string) {
									repoPath.Set(path)
									s.updateSettingsAsync(func(st app.Settings) app.Settings { st.RepoPath = path; return st })
								})
							})
							filledButton(locales.ActionOpenThis()).Disabled(func() bool { return repoPath.Get() == "" }).OnClick(func() {
								s.openRepo()
							})
						})
					})
				})
				ui.Column().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
					card(locales.FirstRunCreate(), locales.FirstRunCreateHint(), func() {
						chip("快速体验 · 示例模板", "")
						desc("适合初次了解目录结构：生成示例 config.scm 与 apply.scm。示例仅作参考，请核对本机磁盘与引导后再部署。")
						ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(gapAtom, space0, space0, space0)).Children(func() {
							ui.Text(func() string {
								if chosen := target.Get(); chosen != "" {
									return chosen
								}
								return defaultNewRepoPath()
							}).Style(textStyleLabelMuted(), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
							tonalButton(locales.ActionBrowse()).OnClick(func() {
								s.browseDirectory(func(path string) {
									s.config.newRepoPath = path
									target.Set(path)
								})
							})
							tonalButton(locales.ActionCreateAndOpen()).OnClick(func() {
								s.createRepo()
							})
						})
					})
				})
			})
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				if s.lastErr != nil {
					inlineBanner("danger", "未能打开或创建仓库", s.lastErr.Error(), "", nil, func() { s.setPageErr(nil) })
				}
			})
			ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
				sectionTitle("3 分钟了解 Guix 核心概念")
				ui.Row().Style(style.Width(style.Fill), style.Gap(cardGap), style.Align(style.Stretch)).Children(func() {
					s.noviceConceptCard(iconFiles, "声明式配置", "系统与 Home 的软件、服务都写在 Scheme 文件里，在这里修改会精准写回源码。", "Using the Configuration System")
					s.noviceConceptCard(iconRadio, "频道与版本锁", "channels.scm 决定软件包来源，channel.lock 固定精确提交，保证每次构建可复现。", "Channels")
					s.noviceConceptCard(iconClock, "世代与安全回滚", "每次部署都会生成新世代，同时保留旧世代与本地编辑快照，出错随时回退。", "Invoking guix system")
				})
			})
			ui.Column().Style(style.Height(pagePadding))
		})
	})
}

// defaultNewRepoPath is where a new repository goes unless the user picks
// another directory: XDG data home, not the dotfiles tree.
func defaultNewRepoPath() string {
	base, err := os.UserHomeDir()
	if err != nil {
		return "~/.local/share/guix-center/configs"
	}
	return filepath.Join(base, ".local", "share", "guix-center", "configs")
}

// noviceConceptCard 是首启页的新手概念速览卡片，点击跳转手册对应章节。
func (s *Shell) noviceConceptCard(icon func() *ui.SVG, title, summary, docNode string) {
	btn := ui.ButtonBase().Style(
		style.Grow(1),
		style.MinWidth(0),
		style.Padding(cardPadding),
		style.Radius(cardRadius),
		style.Background(fillCard),
		style.Overflow(style.Clip),
		style.Hover(style.Background(stateHover), style.Shadow(shadowRaised), style.Translate(0, -1)),
		style.Pressed(style.Background(statePressed), style.Scale(0.985)),
		ui.Animate(trCard),
	).OnClick(func() {
		s.openDocNode(guixdoc.ManualGuix, docNode, "", false)
	})
	btn.Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				if icon != nil {
					ui.Icon(icon).Style(iconSize(iconMD), style.TextColor(textAccent))
				}
				ui.Text(title).Style(textStyleCardTitle())
			})
			ui.Text(summary).Style(textStyleLabelMuted(), style.Wrap(true))
		})
	})
}

// createRepo scaffolds the repository at the chosen path and opens it.
func (s *Shell) createRepo() {
	path := s.config.newRepoPath
	if path == "" {
		path = defaultNewRepoPath()
	}
	a := s.act()
	if a == nil {
		s.setPageErr(fmt.Errorf("数据源不支持创建仓库"))
		return
	}
	cr, ok := a.(interface{ CreateRepo(string) error })
	if !ok {
		s.setPageErr(fmt.Errorf("数据源不支持创建仓库"))
		return
	}
	s.runAsync(func() error {
		return cr.CreateRepo(path)
	}, func(err error) {
		if err != nil {
			s.setPageErr(err)
			return
		}
		s.updateSettingsAsync(func(cur app.Settings) app.Settings { cur.RepoPath = path; return cur })
		s.setPageErr(nil)
	})
}
