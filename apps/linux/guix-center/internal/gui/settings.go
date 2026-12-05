// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"github.com/egoist/mygo/ui"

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
						ui.TextInput(c, &st.RepoPath).FillWidth()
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

func (s *Shell) openRepo() {}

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
