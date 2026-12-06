// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"
	"os"
	"path/filepath"

	"github.com/shinebreaker/guix-center/locales"
)

// pageSettings: the repository path, elevation, landing, generations.
func (s *Shell) pageSettings(c *ui.Context) {
	st := s.src.Settings()
	elev := locales.ElevationName(st.Elevation)
	lang := st.Language
	if lang == "zh-CN" {
		lang = "简体中文"
	} else if lang == "en" {
		lang = "English"
	}
	ui.Scroll(c).Fill().Children(func() {
		ui.Column(c).FillWidth().Padding(pagePadding).Gap(cardGap).Children(func() {
			card(c, locales.SectionRepo(), locales.SectionRepoHint(), func() {
				ui.Form(c, func() {
					ui.Field(c, locales.FieldRepoPath(), func() {
						if ui.TextInput(c, &st.RepoPath).FillWidth().Changed() {
							s.updateSettings(func(cur Settings) Settings { cur.RepoPath = st.RepoPath; return cur })
						}
					})
					if textButton(c, locales.ActionOpenRepo()).Clicked() {
						s.openRepo()
					}
				})
			})
			card(c, locales.SectionElevation(), locales.SectionElevationHint(), func() {
				ui.Form(c, func() {
					ui.Field(c, locales.FieldElevation(), func() {
						if ui.Select(c, &elev, []string{locales.ElevationName("auto"), locales.ElevationName("polkit"), locales.ElevationName("password")}).Changed() {
							s.setElevation(elev)
						}
					})
					noAsk := st.LandingNoAsk
					ui.Field(c, locales.FieldLandingNoAsk(), func() {
						if ui.Switch(c, &noAsk).Changed() {
							s.setLandingNoAsk(noAsk)
						}
					}).Description(locales.FieldLandingNoAskHint())
				})
			})
			card(c, locales.SectionPipeline(), locales.SectionPipelineHint(), func() {
				ui.Form(c, func() {
					ui.Field(c, locales.FieldKeepGenerations(), func() {
						v := float64(st.KeepGenerations)
						if ui.NumberInput(c, &v, 0, 50, 1).Changed() {
							s.setKeepGenerations(int(v))
						}
					}).Description(locales.FieldKeepGenerationsHint())
					ui.Field(c, locales.FieldSystemFlags(), func() {
						if ui.TextInput(c, &st.SystemFlags).FillWidth().Changed() {
							s.setSystemFlags(st.SystemFlags)
						}
					}).Description(locales.FieldSystemFlagsHint())
					autoFmt := st.AutoFormat
					ui.Field(c, locales.FieldAutoFormat(), func() {
						if ui.Switch(c, &autoFmt).Changed() {
							s.updateSettings(func(cur Settings) Settings { cur.AutoFormat = autoFmt; return cur })
						}
					}).Description(locales.FieldAutoFormatHint())
				})
			})
			card(c, locales.SectionAppearance(), locales.SectionAppearanceHint(), func() {
				ui.Form(c, func() {
					mode := locales.AppearanceName(st.Appearance)
					if st.Appearance == "" {
						mode = locales.AppearanceName("system")
					}
					ui.Field(c, locales.FieldAppearance(), func() {
						if ui.Select(c, &mode, []string{locales.AppearanceName("system"), locales.AppearanceName("light"), locales.AppearanceName("dark")}).Changed() {
							s.setAppearance(mode)
						}
					}).Description(locales.FieldAppearanceHint())
				})
			})
			card(c, locales.SectionLanguage(), "", func() {
				ui.Form(c, func() {
					ui.Field(c, locales.FieldLanguage(), func() {
						if ui.Select(c, &lang, []string{"简体中文", "English"}).Changed() {
							s.setLanguage(lang)
						}
					})
				})
			})
			card(c, locales.SectionAbout(), "", func() {
				kv(c, locales.ColName(), locales.AppName())
				kv(c, locales.ColVersion(), "0.1.0")
				kv(c, locales.ColLicense(), "MIT")
			})
			ui.Column(c).Height(20)
		})
	})
}

// SettingsWriter 是数据源可选的接口：把设置写回应用。
type SettingsWriter interface {
	UpdateSettings(mutate func(st Settings) Settings) error
}

func (s *Shell) updateSettings(mutate func(st Settings) Settings) {
	if w, ok := s.src.(SettingsWriter); ok {
		if err := w.UpdateSettings(mutate); err != nil {
			s.lastErr = err
		}
	}
}

// browseRepoPath opens the native directory picker and writes the choice
// into the settings; nothing opens until 打开 is clicked.
func (s *Shell) browseRepoPath() {
	go func() {
		paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
			Title:     locales.BrowseRepoTitle(),
			Directory: true,
		})
		if err != nil || len(paths) == 0 {
			return
		}
		path := paths[0]
		s.updateSettings(func(cur Settings) Settings { cur.RepoPath = path; return cur })
		if s.themes != nil {
			// 视图重绘由设置写回后的帧自然发生；无主题管理器也安全。
		}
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
		if err := a.OpenRepo(path); err != nil {
			s.lastErr = err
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
	s.updateSettings(func(st Settings) Settings { st.Elevation = key; return st })
}

func (s *Shell) setLandingNoAsk(b bool) {
	s.updateSettings(func(st Settings) Settings { st.LandingNoAsk = b; return st })
}

func (s *Shell) setKeepGenerations(n int) {
	s.updateSettings(func(st Settings) Settings { st.KeepGenerations = n; return st })
}

func (s *Shell) setSystemFlags(flags string) {
	s.updateSettings(func(st Settings) Settings { st.SystemFlags = flags; return st })
}

func (s *Shell) setAppearance(name string) {
	key := "system"
	for _, k := range []string{"system", "light", "dark"} {
		if locales.AppearanceName(k) == name {
			key = k
		}
	}
	s.updateSettings(func(st Settings) Settings { st.Appearance = key; return st })
	if s.themes != nil {
		s.themes.SetMode(key)
	}
}

func (s *Shell) setLanguage(name string) {
	lang := "zh-CN"
	if name == "English" {
		lang = "en"
	}
	s.updateSettings(func(st Settings) Settings { st.Language = lang; return st })
}

// pageFirstRun is the onboarding page shown while no repository is open:
// create one at the default or a chosen path, or open an existing one.
func (s *Shell) pageFirstRun(c *ui.Context) {
	t := c.Theme()
	p := paletteOf(c)
	ui.Scroll(c).Fill().Children(func() {
		ui.Column(c).FillWidth().Padding(pagePadding).Gap(cardGap).Children(func() {
			card(c, locales.FirstRunTitle(), locales.FirstRunHint(), func() {
				st := s.src.Settings()
				ui.Column(c).Gap(12).Children(func() {
					// 打开已有仓库：路径用系统目录选择器挑，不手输。
					ui.Text(c, locales.FirstRunOpen()).Bold()
					ui.Text(c, locales.FirstRunOpenHint()).FontSize(12).TextColor(t.TextMuted).Wrap()
					ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
						if st.RepoPath != "" {
							ui.Text(c, st.RepoPath).FontSize(12).Grow(1).MinWidth(0).SingleLine()
						} else {
							ui.Row(c).Grow(1)
						}
						if tonalButton(c, locales.ActionBrowse()).Clicked() {
							s.browseRepoPath()
						}
						if filledButton(c, locales.ActionOpenThis()).Disabled(st.RepoPath == "").Clicked() {
							s.openRepo()
						}
					})
					ui.Divider(c)
					// 创建新仓库：默认 ~/.local/share/guix-center/configs。
					ui.Text(c, locales.FirstRunCreate()).Bold()
					ui.Text(c, locales.FirstRunCreateHint()).FontSize(12).TextColor(t.TextMuted).Wrap()
					ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
						target := s.config.newRepoPath
						if target == "" {
							target = defaultNewRepoPath()
						}
						ui.Text(c, target).FontSize(12).TextColor(p.OnSurfaceVariant).Grow(1).MinWidth(0).SingleLine()
						if tonalButton(c, locales.ActionBrowse()).Clicked() {
							s.browseNewRepoPath()
						}
						if filledButton(c, locales.ActionCreateAndOpen()).Clicked() {
							s.createRepo()
						}
					})
					if s.lastErr != nil {
						ui.Text(c, s.lastErr.Error()).FontSize(12).TextColor(t.Danger).Wrap()
					}
				})
			})
			ui.Column(c).Height(20)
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

// browseNewRepoPath picks the directory the new repository is created in.
func (s *Shell) browseNewRepoPath() {
	go func() {
		paths, err := mygo.Dialog.Open(mygo.OpenDialogOptions{
			Title:     locales.BrowseRepoTitle(),
			Directory: true,
		})
		if err != nil || len(paths) == 0 {
			return
		}
		s.config.newRepoPath = paths[0]
	}()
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
			s.updateSettings(func(cur Settings) Settings { cur.RepoPath = path; return cur })
			s.lastErr = nil
			return
		}
	}
	s.lastErr = fmt.Errorf("数据源不支持创建仓库")
}
