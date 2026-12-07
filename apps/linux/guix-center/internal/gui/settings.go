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
	st := s.src.Settings()
	elev := locales.ElevationName(st.Elevation)
	lang := st.Language
	if lang == "zh-CN" {
		lang = "简体中文"
	} else if lang == "en" {
		lang = "English"
	}
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			card(locales.SectionRepo(), locales.SectionRepoHint(), func() {
				ui.Form(func() {
					ui.Field(locales.FieldRepoPath(), func() {
						// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep st.RepoPath in a *ui.Signal and pass it
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.TextInput(&st.RepoPath).Style(style.Width(style.Fill)).Changed() {
							s.updateSettings(func(cur app.Settings) app.Settings { cur.RepoPath = st.RepoPath; return cur })
						}
					})
					textButton(locales.ActionOpenRepo()).OnClick(func() {
						s.openRepo()
					})
				})
			})
			card(locales.SectionElevation(), locales.SectionElevationHint(), func() {
				ui.Form(func() {
					ui.Field(locales.FieldElevation(), func() {
						// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep elev in a *ui.Signal and pass it
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.Select(&elev, []string{locales.ElevationName("auto"), locales.ElevationName("polkit"), locales.ElevationName("password")}).Changed() {
							s.setElevation(elev)
						}
					})
					noAsk := st.LandingWithoutAsk
					ui.Field(locales.FieldLandingNoAsk(), func() {
						// TODO(mygo 1.0): ui.Switch takes a signal in 1.0, not a pointer: keep noAsk in a *ui.Signal and pass it
						// TODO(mygo 1.0): ui.Switch takes a label in 1.0, as Checkbox does: ui.Switch(on, "Label")
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.Switch(&noAsk).Changed() {
							s.setLandingWithoutAsk(noAsk)
						}
					}).Description(locales.FieldLandingNoAskHint())
				})
			})
			card(locales.SectionPipeline(), locales.SectionPipelineHint(), func() {
				ui.Form(func() {
					ui.Field(locales.FieldKeepGenerations(), func() {
						v := float64(st.KeepGenerations)
						// TODO(mygo 1.0): ui.NumberInput takes a signal in 1.0, not a pointer: keep v in a *ui.Signal and pass it
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.NumberInput(&v, 0, 50, 1).Changed() {
							s.setKeepGenerations(int(v))
						}
					}).Description(locales.FieldKeepGenerationsHint())
					ui.Field(locales.FieldSystemFlags(), func() {
						// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep st.SystemFlags in a *ui.Signal and pass it
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.TextInput(&st.SystemFlags).Style(style.Width(style.Fill)).Changed() {
							s.setSystemFlags(st.SystemFlags)
						}
					}).Description(locales.FieldSystemFlagsHint())
					autoFmt := st.AutoFormat
					ui.Field(locales.FieldAutoFormat(), func() {
						// TODO(mygo 1.0): ui.Switch takes a signal in 1.0, not a pointer: keep autoFmt in a *ui.Signal and pass it
						// TODO(mygo 1.0): ui.Switch takes a label in 1.0, as Checkbox does: ui.Switch(on, "Label")
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.Switch(&autoFmt).Changed() {
							s.updateSettings(func(cur app.Settings) app.Settings { cur.AutoFormat = autoFmt; return cur })
						}
					}).Description(locales.FieldAutoFormatHint())
				})
			})
			card(locales.SectionAppearance(), locales.SectionAppearanceHint(), func() {
				ui.Form(func() {
					mode := locales.AppearanceName(st.Appearance)
					if st.Appearance == "" {
						mode = locales.AppearanceName("system")
					}
					ui.Field(locales.FieldAppearance(), func() {
						// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep mode in a *ui.Signal and pass it
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.Select(&mode, []string{locales.AppearanceName("system"), locales.AppearanceName("light"), locales.AppearanceName("dark")}).Changed() {
							s.setAppearance(mode)
						}
					}).Description(locales.FieldAppearanceHint())
				})
			})
			card(locales.SectionLanguage(), "", func() {
				ui.Form(func() {
					ui.Field(locales.FieldLanguage(), func() {
						// TODO(mygo 1.0): ui.Select takes a signal in 1.0, not a pointer: keep lang in a *ui.Signal and pass it
						// TODO(mygo 1.0): Changed() is gone: .OnChange(fn) runs after the user changes the widget's value; ui.Watch or ui.Effect on its signal follow the app's writes too
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if ui.Select(&lang, []string{"简体中文", "English"}).Changed() {
							s.setLanguage(lang)
						}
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

// SettingsWriter 是数据源可选的接口：把设置写回应用。
type SettingsWriter interface {
	UpdateSettings(mutate func(st app.Settings) app.Settings) error
}

func (s *Shell) updateSettings(mutate func(st app.Settings) app.Settings) {
	if w, ok := s.src.(SettingsWriter); ok {
		if err := w.UpdateSettings(mutate); err != nil {
			s.lastErr = err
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
				s.lastErr = err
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
			s.lastErr = err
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
	p := paletteOf()
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Padding(pagePadding), style.Gap(cardGap)).Children(func() {
			card(locales.FirstRunTitle(), locales.FirstRunHint(), func() {
				st := s.src.Settings()
				ui.Column().Style(style.Gap(12)).Children(func() {
					// 打开已有仓库：路径用系统目录选择器挑，不手输。
					ui.Text(locales.FirstRunOpen()).Style(style.FontWeight(style.Bold))
					ui.Text(locales.FirstRunOpenHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
						if st.RepoPath != "" {
							ui.Text(st.RepoPath).Style(style.FontSize(12), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
						} else {
							ui.Row().Style(style.Grow(1))
						}
						tonalButton(locales.ActionBrowse()).OnClick(func() {
							s.browseDirectory(func(path string) {
								s.updateSettings(func(st app.Settings) app.Settings { st.RepoPath = path; return st })
							})
						})
						filledButton(locales.ActionOpenThis()).Disabled(st.RepoPath == "").OnClick(func() {
							s.openRepo()
						})
					})
					ui.Divider()
					// 创建新仓库：默认 ~/.local/share/guix-center/configs。
					ui.Text(locales.FirstRunCreate()).Style(style.FontWeight(style.Bold))
					ui.Text(locales.FirstRunCreateHint()).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						target := s.config.newRepoPath
						if target == "" {
							target = defaultNewRepoPath()
						}
						// TODO(mygo 1.0): .TextColor(p.OnSurfaceVariant) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.TextColor(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
						ui.Text(target).Style(style.FontSize(12), style.TextColor(p.OnSurfaceVariant), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
						tonalButton(locales.ActionBrowse()).OnClick(func() {
							s.browseDirectory(func(path string) { s.config.newRepoPath = path })
						})
						filledButton(locales.ActionCreateAndOpen()).OnClick(func() {
							s.createRepo()
						})
					})
					// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
					if s.lastErr != nil {
						ui.Text(s.lastErr.Error()).Style(style.FontSize(12), style.TextColor(style.Palette.Danger))
					}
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
				s.lastErr = err
				return
			}
			s.updateSettings(func(cur app.Settings) app.Settings { cur.RepoPath = path; return cur })
			s.lastErr = nil
			return
		}
	}
	s.lastErr = fmt.Errorf("数据源不支持创建仓库")
}
