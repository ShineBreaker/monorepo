// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"os"
	"path/filepath"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/guixdoc"
	"github.com/shinebreaker/guix-center/locales"
)

// pageSettings: the repository path, elevation, landing, generations.
func (s *Shell) pageSettings() {
	// 控件值走信号：挂载时取数据源的当前设置，用户编辑经 OnChange 写回，
	// 数据源于别处被改写时经 srcRev 版本信号同步回来。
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
	ui.Watch(func() int { return s.srcRev.Get() }, func(_, _ int) {
		cur := s.src.Settings()
		repoPath.Set(cur.RepoPath)
		systemFlags.Set(cur.SystemFlags)
		buildFlags.Set(cur.BuildFlags)
		homeFlags.Set(cur.HomeFlags)
		keepGen.Set(float64(cur.KeepGenerations))
		netRetry.Set(float64(cur.NetworkRetries))
		proxy.Set(cur.Proxy)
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
						ti.OnSubmit(func() { s.openRepo() })
						ti.Style(style.Grow(1), style.MinWidth(0)).OnChange(func() {
							s.updateSettings(func(cur app.Settings) app.Settings { cur.RepoPath = repoPath.Peek(); return cur })
						})
						tonalButton(locales.ActionBrowse()).OnClick(func() {
							s.browseDirectory(func(path string) {
								repoPath.Set(path)
								s.updateSettings(func(cur app.Settings) app.Settings { cur.RepoPath = path; return cur })
							})
						})
						filledButton(locales.ActionOpenRepo()).OnClick(func() {
							s.openRepo()
						})
					})
				})
			})
			prefGroup(locales.SectionElevation(), func() {
				prefRow(false, locales.FieldElevation(), "", func() {
					valueSelect(elev, []string{locales.ElevationName("auto"), locales.ElevationName("polkit"), locales.ElevationName("password")}).OnChange(func() {
						s.setElevation(elev.Peek())
					})
				})
				prefRow(true, locales.FieldLandingNoAsk(), locales.FieldLandingNoAskHint(), func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						ui.Text(func() string { return boolStatusText(noAsk.Get()) }).Style(textStyleLabelMuted())
						ui.Switch(noAsk, "").OnChange(func() {
							s.setLandingWithoutAsk(noAsk.Peek())
						})
					})
				})
			})
			prefGroup(locales.SectionPipeline(), func() {
				prefRow(false, locales.FieldKeepGenerations(), locales.FieldKeepGenerationsHint(), func() {
					numberStepper(keepGen, 0, 50, 1, func(v float64) {
						s.setKeepGenerations(int(v))
					})
				})
				prefRow(false, locales.FieldNetworkRetries(), locales.FieldNetworkRetriesHint(), func() {
					numberStepper(netRetry, 0, 20, 1, func(v float64) {
						s.updateSettings(func(cur app.Settings) app.Settings { cur.NetworkRetries = int(v); return cur })
					})
				})
				prefRow(false, locales.FieldProxy(), locales.FieldProxyHint(), func() {
					ti := valueInput(proxy)
					ti.Placeholder("http://127.0.0.1:7890")
					ti.Style(style.Width(style.Fill)).OnChange(func() {
						s.updateSettings(func(cur app.Settings) app.Settings { cur.Proxy = proxy.Peek(); return cur })
					})
				})
				prefRow(false, locales.FieldSystemFlags(), locales.FieldSystemFlagsHint(), func() {
					ti := valueInput(systemFlags)
					ti.Placeholder(app.DefaultSystemFlags)
					ti.Style(style.Width(style.Fill)).OnChange(func() {
						s.setSystemFlags(systemFlags.Peek())
					})
				})
				prefRow(false, locales.FieldBuildFlags(), locales.FieldBuildFlagsHint(), func() {
					ti := valueInput(buildFlags)
					ti.Placeholder(app.DefaultBuildFlags)
					ti.Style(style.Width(style.Fill)).OnChange(func() {
						s.setBuildFlags(buildFlags.Peek())
					})
				})
				prefRow(false, locales.FieldHomeFlags(), locales.FieldHomeFlagsHint(), func() {
					ti := valueInput(homeFlags)
					ti.Placeholder(app.DefaultHomeFlags)
					ti.Style(style.Width(style.Fill)).OnChange(func() {
						s.setHomeFlags(homeFlags.Peek())
					})
				})
				prefRow(true, locales.FieldAutoFormat(), locales.FieldAutoFormatHint(), func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
						ui.Text(func() string { return boolStatusText(autoFmt.Get()) }).Style(textStyleLabelMuted())
						ui.Switch(autoFmt, "").OnChange(func() {
							s.updateSettings(func(cur app.Settings) app.Settings { cur.AutoFormat = autoFmt.Peek(); return cur })
						})
					})
				})
			})
			prefGroup(locales.SectionAppearance(), func() {
				prefRow(false, locales.FieldAppearance(), "", func() {
					valueSelect(mode, []string{locales.AppearanceName("system"), locales.AppearanceName("light"), locales.AppearanceName("dark")}).OnChange(func() {
						s.setAppearance(mode.Peek())
					})
				})
				prefRow(true, locales.FieldLanguage(), "", func() {
					valueSelect(lang, []string{"简体中文", "English"}).OnChange(func() {
						s.setLanguage(lang.Peek())
					})
				})
			})
			prefGroup(locales.SectionAbout(), func() {
				version := mygo.App.Version()
				prefRow(false, locales.ColName(), "", func() {
					ui.Text(locales.AppName()).Style(textStyleBodyMedium())
				})
				if version != "" {
					prefRow(false, locales.ColVersion(), "", func() {
						ui.Text(version).Style(textStyleBody(), style.TextColor(textSecondary))
					})
				}
				prefRow(true, locales.ColLicense(), "", func() {
					ui.Text("MITNC-1.0").Style(textStyleBody(), style.TextColor(textSecondary))
				})
			})
			ui.Column().Style(style.Height(pagePadding))
		})
	})
}

// languageName is the display name of a stored language code.
func languageName(code string) string {
	switch code {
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
// the pages showing s.lastErr rebuild: lastErr 是普通字段，版本信号是它
// 唯一的通知通道。
func (s *Shell) setPageErr(err error) {
	s.lastErr = err
	s.srcRev.Update(func(n int) int { return n + 1 })
}

// SettingsWriter 是数据源可选的接口：把设置写回应用。
type SettingsWriter interface {
	UpdateSettings(mutate func(st app.Settings) app.Settings) error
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

// browseDirectory publishes the dialog result on its originating window.
func (s *Shell) browseDirectory(selected func(string)) {
	win := mygo.FocusedWindow()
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

// openRepo 把设置页的路径写回设置并重新打开仓库；界面状态经
// 数据源的事件流刷新。
func (s *Shell) openRepo() {
	path := s.src.Settings().RepoPath
	if path == "" {
		return
	}
	if a := s.act(); a != nil {
		old := s.src.Overview().RepoPath
		if err := a.OpenRepo(path); err != nil {
			s.setPageErr(err)
		} else if old != s.src.Overview().RepoPath {
			s.config = defaultConfigState()
		}
	}
}

func (s *Shell) setElevation(name string) {
	key := "auto"
	for _, k := range []string{"auto", "polkit", "password"} {
		if locales.ElevationName(k) == name {
			key = k
		}
	}
	s.updateSettings(func(st app.Settings) app.Settings { st.Elevation = key; return st })
}

func (s *Shell) setLandingWithoutAsk(b bool) {
	s.updateSettings(func(st app.Settings) app.Settings { st.LandingWithoutAsk = b; return st })
}

func (s *Shell) setKeepGenerations(n int) {
	s.updateSettings(func(st app.Settings) app.Settings { st.KeepGenerations = n; return st })
}

func (s *Shell) setSystemFlags(flags string) {
	s.updateSettings(func(st app.Settings) app.Settings { st.SystemFlags = flags; return st })
}

func (s *Shell) setBuildFlags(flags string) {
	s.updateSettings(func(st app.Settings) app.Settings { st.BuildFlags = flags; return st })
}

func (s *Shell) setHomeFlags(flags string) {
	s.updateSettings(func(st app.Settings) app.Settings { st.HomeFlags = flags; return st })
}

func (s *Shell) setAppearance(name string) {
	key := "system"
	for _, k := range []string{"system", "light", "dark"} {
		if locales.AppearanceName(k) == name {
			key = k
		}
	}
	s.updateSettings(func(st app.Settings) app.Settings { st.Appearance = key; return st })
	if s.themes != nil {
		s.themes.SetMode(key)
	}
}

func (s *Shell) setLanguage(name string) {
	lang := "zh-CN"
	if name == "English" {
		lang = "en"
	}
	s.updateSettings(func(st app.Settings) app.Settings { st.Language = lang; return st })
}

// pageFirstRun is the onboarding page shown while no repository is open:
// create one at the default or a chosen path, or open an existing one.
func (s *Shell) pageFirstRun() {
	// 已有仓库的路径来自设置；数据源写入后经 srcRev 同步显示。
	repoPath := ui.NewSignal(s.src.Settings().RepoPath)
	// 新仓库目录是页面草稿：选目录后立刻显示，createRepo 仍从 config 读。
	target := ui.NewSignal(s.config.newRepoPath)
	ui.Watch(func() int { return s.srcRev.Get() }, func(_, _ int) {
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
									s.updateSettings(func(st app.Settings) app.Settings { st.RepoPath = path; return st })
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
							filledButton(locales.ActionCreateAndOpen()).OnClick(func() {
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
	if a := s.act(); a != nil {
		if cr, ok := a.(interface{ CreateRepo(string) error }); ok {
			if err := cr.CreateRepo(path); err != nil {
				s.setPageErr(err)
				return
			}
			s.updateSettings(func(cur app.Settings) app.Settings { cur.RepoPath = path; return cur })
			s.setPageErr(nil)
			return
		}
	}
	s.setPageErr(fmt.Errorf("数据源不支持创建仓库"))
}
