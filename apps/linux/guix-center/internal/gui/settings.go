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
	ui.Scroll(c).Fill().Children(func() {
		ui.Column(c).FillWidth().Padding(pagePadding).Gap(14).Children(func() {
			card(c, locales.SectionRepo(), locales.SectionRepoHint(), func() {
				ui.Form(c, func() {
					ui.Field(c, locales.FieldRepoPath(), func() {
						ui.TextInput(c, &st.RepoPath).FillWidth()
					})
					if ui.Button(c, locales.ActionOpenRepo()).Clicked() {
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

func (s *Shell) openRepo()                   {}
func (s *Shell) setElevation(name string)    {}
func (s *Shell) setLandingNoAsk(b bool)      {}
func (s *Shell) setKeepGenerations(n int)    {}
func (s *Shell) setSystemFlags(flags string) {}
func (s *Shell) setLanguage(name string)     {}
