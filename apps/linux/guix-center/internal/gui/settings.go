// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"os"
	"path/filepath"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/locales"
)

// pageSettings: the repository path, elevation, landing, generations.
func (s *Shell) pageSettings() {
	// 控件值走信号：挂载时取数据源的当前设置，用户编辑经 OnChange 写回，
	// 数据源于别处被改写时经 srcRev 版本信号同步回来。
	st := s.src.Settings()
	repoPath := ui.NewSignal(st.RepoPath)
	systemFlags := ui.NewSignal(st.SystemFlags)
	keepGen := ui.NewSignal(float64(st.KeepGenerations))
	elev := ui.NewSignal(locales.ElevationName(st.Elevation))
	lang := ui.NewSignal(languageName(st.Language))
	mode := ui.NewSignal(appearanceName(st.Appearance))
	noAsk := ui.NewSignal(st.LandingWithoutAsk)
	autoFmt := ui.NewSignal(st.AutoFormat)
	ui.Watch(func() int { return s.srcRev.Get() }, func(_, _ int) {
		cur := s.src.Settings()
		repoPath.Set(cur.RepoPath)
		systemFlags.Set(cur.SystemFlags)
		keepGen.Set(float64(cur.KeepGenerations))
		elev.Set(locales.ElevationName(cur.Elevation))
		lang.Set(languageName(cur.Language))
		mode.Set(appearanceName(cur.Appearance))
		noAsk.Set(cur.LandingWithoutAsk)
		autoFmt.Set(cur.AutoFormat)
	})
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			card(locales.SectionRepo(), locales.SectionRepoHint(), func() {
				ui.Form(func() {
					ui.Field(locales.FieldRepoPath(), func() {
						ui.TextInput(repoPath).Style(style.Width(style.Fill)).OnChange(func() {
							s.updateSettings(func(cur app.Settings) app.Settings { cur.RepoPath = repoPath.Peek(); return cur })
						})
					})
					textButton(locales.ActionOpenRepo()).OnClick(func() {
						s.openRepo()
					})
				})
			})
			card(locales.SectionElevation(), locales.SectionElevationHint(), func() {
				ui.Form(func() {
					ui.Field(locales.FieldElevation(), func() {
						ui.Select(elev, []string{locales.ElevationName("auto"), locales.ElevationName("polkit"), locales.ElevationName("password")}).OnChange(func() {
							s.setElevation(elev.Peek())
						})
					})
					ui.Field(locales.FieldLandingNoAsk(), func() {
						ui.Switch(noAsk, "").OnChange(func() {
							s.setLandingWithoutAsk(noAsk.Peek())
						})
					}).Description(locales.FieldLandingNoAskHint())
				})
			})
			card(locales.SectionPipeline(), locales.SectionPipelineHint(), func() {
				ui.Form(func() {
					ui.Field(locales.FieldKeepGenerations(), func() {
						ui.NumberInput(keepGen, 0, 50, 1).OnChange(func() {
							s.setKeepGenerations(int(keepGen.Peek()))
						})
					}).Description(locales.FieldKeepGenerationsHint())
					ui.Field(locales.FieldSystemFlags(), func() {
						ui.TextInput(systemFlags).Style(style.Width(style.Fill)).OnChange(func() {
							s.setSystemFlags(systemFlags.Peek())
						})
					}).Description(locales.FieldSystemFlagsHint())
					ui.Field(locales.FieldAutoFormat(), func() {
						ui.Switch(autoFmt, "").OnChange(func() {
							s.updateSettings(func(cur app.Settings) app.Settings { cur.AutoFormat = autoFmt.Peek(); return cur })
						})
					}).Description(locales.FieldAutoFormatHint())
				})
			})
			card(locales.SectionAppearance(), locales.SectionAppearanceHint(), func() {
				ui.Form(func() {
					ui.Field(locales.FieldAppearance(), func() {
						ui.Select(mode, []string{locales.AppearanceName("system"), locales.AppearanceName("light"), locales.AppearanceName("dark")}).OnChange(func() {
							s.setAppearance(mode.Peek())
						})
					}).Description(locales.FieldAppearanceHint())
				})
			})
			card(locales.SectionLanguage(), "", func() {
				ui.Form(func() {
					ui.Field(locales.FieldLanguage(), func() {
						ui.Select(lang, []string{"简体中文", "English"}).OnChange(func() {
							s.setLanguage(lang.Peek())
						})
					})
				})
			})
			card(locales.SectionAbout(), "", func() {
				kv(locales.ColName(), locales.AppName())
				if version := mygo.App.Version(); version != "" {
					kv(locales.ColVersion(), version)
				}
				kv(locales.ColLicense(), "MIT")
			})
			ui.Column().Style(style.Height(20))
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

func (s *Shell) updateSettings(mutate func(st app.Settings) app.Settings) {
	if w, ok := s.src.(SettingsWriter); ok {
		if err := w.UpdateSettings(mutate); err != nil {
			s.setPageErr(err)
		}
	}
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
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			card(locales.FirstRunTitle(), locales.FirstRunHint(), func() {
				ui.Column().Style(style.Gap(12)).Children(func() {
					// 打开已有仓库：路径用系统目录选择器挑，不手输。
					ui.Text(locales.FirstRunOpen()).Style(style.FontWeight(style.Bold))
					ui.Text(locales.FirstRunOpenHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Show(func() bool { return repoPath.Get() != "" }, func() {
							ui.Text(repoPath).Style(style.FontSize(12), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
						}, func() {
							ui.Row().Style(style.Grow(1))
						})
						tonalButton(locales.ActionBrowse()).OnClick(func() {
							s.browseDirectory(func(path string) {
								// 先改显示再落盘：写入失败时 setPageErr 的版本信号把路径拽回数据源的值。
								repoPath.Set(path)
								s.updateSettings(func(st app.Settings) app.Settings { st.RepoPath = path; return st })
							})
						})
						filledButton(locales.ActionOpenThis()).Disabled(func() bool { return repoPath.Get() == "" }).OnClick(func() {
							s.openRepo()
						})
					})
					ui.Divider()
					// 创建新仓库：默认 ~/.local/share/guix-center/configs。
					ui.Text(locales.FirstRunCreate()).Style(style.FontWeight(style.Bold))
					ui.Text(locales.FirstRunCreateHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						ui.Text(func() string {
							if chosen := target.Get(); chosen != "" {
								return chosen
							}
							return defaultNewRepoPath()
						}).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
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
					ui.Dynamic(func() {
						_ = s.srcRev.Get()
						if s.lastErr != nil {
							ui.Text(s.lastErr.Error()).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
						}
					})
				})
			})
			ui.Column().Style(style.Height(20))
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
