// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"strings"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/locales"
)

// serviceConfigExtendedEditor renders all structured non-record service config
// kinds: pairs (with add/remove), strings & profile-packages (with add/remove),
// filemap (with linked script/plain-file edit), guix-extension, shepherd-timer,
// hosts, udev-rules, and special-file.
func (s *Shell) serviceConfigExtendedEditor(col Collection, it Item, cfg *ServiceConfig) {
	switch cfg.Kind {
	case "filemap":
		s.fileMapEditor(col, it, cfg)
	case "pairs":
		s.servicePairsEditor(col, it, cfg)
	case "strings", string(config.ServiceProfilePkgs):
		s.serviceStringsEditor(col, it, cfg)
	case string(config.ServiceGuixExt):
		s.serviceGuixExtEditor(col, it, cfg)
	case string(config.ServiceShepherdTimer):
		s.serviceShepherdTimerEditor(col, it, cfg)
	case string(config.ServiceHosts):
		s.serviceHostsEditor(col, it, cfg)
	case string(config.ServiceUdevRules):
		s.serviceUdevRulesEditor(col, it, cfg)
	case string(config.ServiceSpecialFile):
		s.serviceSpecialFileEditor(col, it, cfg)
	default:
		s.servicePairsEditor(col, it, cfg)
	}
}

// servicePairsEditor renders alist-shaped service configs (environment-variables,
// sysctl) with inline key/value edits plus add and per-row remove buttons.
func (s *Shell) servicePairsEditor(col Collection, it Item, cfg *ServiceConfig) {
	prefGroup("", func() {
		for ei, entry := range cfg.Entries {
			rowKey := col.ID + "#svc" + itoa(it.Index) + "#p" + itoa(entry.Index)
			keyDraft := s.config.draftValue(rowKey+"#k", entry.Key)
			valDraft := s.config.draftValue(rowKey+"#v", entry.Value)
			readonly := entry.Kind == "list" || entry.Kind == "quote" || entry.Kind == ""
			pairIdx := entry.Index
			origKey, origVal := entry.Key, entry.Value
			prefRow(ei == len(cfg.Entries)-1, itoa(ei+1), "", func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
					ki := ui.TextInput(keyDraft)
					ki.Placeholder("键名")
					ki.Style(style.Width(190), style.NoShrink(true))
					ki.OnSubmit(func() {
						if k := keyDraft.Peek(); k != origKey {
							if a := s.act(); a != nil {
								err := s.recordUndoable("修改键名 "+k, func() error {
									return a.SetServiceConfigPair(col.ID, it.Index, pairIdx, k, origVal)
								})
								if err != nil {
									s.config.serviceErr.Set(err.Error())
								} else {
									s.config.serviceErr.Set("")
								}
							}
						}
					})
					if readonly {
						ui.Text(oneLine(origVal)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
						textButton(locales.ActionEditSnippet()).OnClick(func() {
							s.openSvcValueSnippet(col.ID, it.Index, pairIdx, origKey, origVal)
						})
					} else {
						vi := ui.TextInput(valDraft)
						vi.Placeholder("值")
						vi.Style(style.Width(style.Fill), style.Grow(1), style.MinWidth(0))
						vi.OnSubmit(func() {
							if v := valDraft.Peek(); v != origVal {
								s.commitServiceConfig(col.ID, it.Index, "pairs", pairIdx, v)
							}
						})
					}
					dangerTextButton(locales.ActionRemove()).OnClick(func() {
						if a := s.act(); a != nil {
							s.runOrReport(s.recordUndoable("移除键值对 "+origKey, func() error {
								return a.RemoveServiceConfigPair(col.ID, it.Index, pairIdx)
							}))
						}
					})
				})
			})
		}
	})
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Padding(6, 16, 2, 16)).Children(func() {
		ui.Row().Style(style.Grow(1))
		tonalButton("新增键值对").OnClick(func() {
			if a := s.act(); a != nil {
				s.runOrReport(s.recordUndoable("新增键值对", func() error {
					return a.AddServiceConfigPair(col.ID, it.Index)
				}))
			}
		})
	})
}

// serviceStringsEditor renders ServiceStrings (kernel-module-loader) and
// ServiceProfilePkgs (profile-service-type, udev-service-type) with inline
// add input and per-row remove buttons.
func (s *Shell) serviceStringsEditor(col Collection, it Item, cfg *ServiceConfig) {
	isPkgs := cfg.Kind == string(config.ServiceProfilePkgs)
	prefGroup("", func() {
		for ei, entry := range cfg.Entries {
			itemIdx := entry.Index
			origVal := entry.Value
			rowKey := col.ID + "#svc" + itoa(it.Index) + "#s" + itoa(itemIdx)
			readonly := isPkgs || entry.Kind == "list" || entry.Kind == "quote" || entry.Kind == ""
			prefRow(ei == len(cfg.Entries)-1, itoa(ei+1), "", func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
					if readonly {
						ui.Text(oneLine(origVal)).Style(style.FontSize(13), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
						if isPkgs {
							chip("包扩展", "")
						}
					} else {
						draft := s.config.draftValue(rowKey, origVal)
						ti := ui.TextInput(draft)
						ti.Style(style.Width(style.Fill), style.Grow(1), style.MinWidth(0))
						ti.OnSubmit(func() {
							if v := draft.Peek(); v != origVal {
								s.commitServiceConfig(col.ID, it.Index, "strings", itemIdx, v)
							}
						})
					}
					if adv := s.adv(); adv != nil {
						dangerTextButton(locales.ActionRemove()).OnClick(func() {
							s.runOrReport(s.recordUndoable("移除项 "+origVal, func() error {
								return adv.RemoveServiceConfigString(col.ID, it.Index, itemIdx)
							}))
						})
					}
				})
			})
		}
	})
	if adv := s.adv(); adv != nil {
		addKey := col.ID + "#svc" + itoa(it.Index) + "#additem"
		addDraft := s.config.draftValue(addKey, "")
		placeholder := "输入要追加的字符串项，按 Enter 添加…"
		btnLabel := "新增项"
		if isPkgs {
			placeholder = "输入包变量名（如 brightnessctl）或包规格，按 Enter 添加…"
			btnLabel = "添加包"
		}
		submit := func() {
			v := strings.TrimSpace(addDraft.Peek())
			if v == "" {
				return
			}
			err := s.recordUndoable("添加 "+v, func() error {
				return adv.AddServiceConfigString(col.ID, it.Index, v)
			})
			if err != nil {
				s.config.serviceErr.Set(err.Error())
				return
			}
			s.config.serviceErr.Set("")
			addDraft.Set("")
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(6, 16, 2, 16)).Children(func() {
			ti := ui.TextInput(addDraft)
			ti.Placeholder(placeholder)
			ti.Style(style.Grow(1), style.MinWidth(0))
			ti.OnSubmit(submit)
			tonalButton(btnLabel).OnClick(submit)
		})
	}
}

// serviceGuixExtEditor renders (guix-extension …): editable substitute-urls list
// plus read-only authorized-keys summary.
func (s *Shell) serviceGuixExtEditor(col Collection, it Item, cfg *ServiceConfig) {
	ext := cfg.GuixExt
	if ext == nil {
		return
	}
	prefGroup("二进制镜像源（substitute-urls）", func() {
		for i, u := range ext.SubstituteURLs {
			idx, urlVal := i, u.Value
			prefRow(i == len(ext.SubstituteURLs)-1, itoa(i+1), "", func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
					ui.Text(urlVal).Style(style.FontSize(13), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
					if adv := s.adv(); adv != nil && ext.URLList != nil {
						dangerTextButton(locales.ActionRemove()).OnClick(func() {
							s.runOrReport(s.recordUndoable("移除镜像源 "+urlVal, func() error {
								return adv.RemoveGuixSubstituteURL(col.ID, it.Index, idx)
							}))
						})
					}
				})
			})
		}
	})
	if adv := s.adv(); adv != nil && ext.URLList != nil {
		addDraft := s.config.draftValue(col.ID+"#svc"+itoa(it.Index)+"#addurl", "")
		submit := func() {
			v := strings.TrimSpace(addDraft.Peek())
			if v == "" {
				return
			}
			err := s.recordUndoable("添加镜像源 "+v, func() error {
				return adv.AddGuixSubstituteURL(col.ID, it.Index, v)
			})
			if err != nil {
				s.config.serviceErr.Set(err.Error())
				return
			}
			s.config.serviceErr.Set("")
			addDraft.Set("")
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(6, 16, 2, 16)).Children(func() {
			ti := ui.TextInput(addDraft)
			ti.Placeholder("输入新的镜像源 URL（https://…）")
			ti.Style(style.Grow(1), style.MinWidth(0))
			ti.OnSubmit(submit)
			tonalButton("添加镜像源").OnClick(submit)
		})
	}
	if len(ext.AuthorizedKeys) > 0 {
		prefGroup("授信公钥（authorized-keys）", func() {
			for i, k := range ext.AuthorizedKeys {
				prefRow(i == len(ext.AuthorizedKeys)-1, itoa(i+1), "", func() {
					ui.Text(oneLine(k.Value)).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
				})
			}
		})
	}
}

// serviceShepherdTimerEditor renders (shepherd-timer …) entries cleanly.
func (s *Shell) serviceShepherdTimerEditor(col Collection, it Item, cfg *ServiceConfig) {
	prefGroup("Shepherd 定时任务", func() {
		for i, t := range cfg.Timers {
			timer := t
			prefRow(i == len(cfg.Timers)-1, timer.Name, timer.Doc, func() {
				ui.Column().Style(style.Width(style.Fill), style.Gap(4)).Children(func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
						chip("排期", "accent")
						ui.Text(oneLine(timer.Schedule)).Style(style.FontSize(12), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
					})
					ui.Row().Style(style.Align(style.Center), style.Gap(6)).Children(func() {
						chip("命令", "")
						ui.Text(oneLine(timer.Command)).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
					})
				})
			})
		}
	})
}

// serviceHostsEditor renders (host IP CANONICAL [ALIASES]) entries with add & remove.
func (s *Shell) serviceHostsEditor(col Collection, it Item, cfg *ServiceConfig) {
	prefGroup("Hosts 映射表", func() {
		for i, h := range cfg.Hosts {
			idx, host := i, h
			sub := ""
			if len(host.Aliases) > 0 {
				sub = "别名: " + strings.Join(host.Aliases, ", ")
			}
			prefRow(i == len(cfg.Hosts)-1, host.IP, sub, func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
					ui.Text(host.Canonical).Style(style.FontSize(13), style.FontWeight(style.Medium), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
					if adv := s.adv(); adv != nil {
						dangerTextButton(locales.ActionRemove()).OnClick(func() {
							s.runOrReport(s.recordUndoable("移除主机 "+host.Canonical, func() error {
								return adv.RemoveServiceHost(col.ID, it.Index, idx)
							}))
						})
					}
				})
			})
		}
	})
	if adv := s.adv(); adv != nil {
		baseKey := col.ID + "#svc" + itoa(it.Index)
		ipDraft := s.config.draftValue(baseKey+"#hostip", "")
		nameDraft := s.config.draftValue(baseKey+"#hostname", "")
		submit := func() {
			ip := strings.TrimSpace(ipDraft.Peek())
			canonical := strings.TrimSpace(nameDraft.Peek())
			if ip == "" || canonical == "" {
				return
			}
			err := s.recordUndoable("添加主机 "+canonical, func() error {
				return adv.AddServiceHost(col.ID, it.Index, ip, canonical, nil)
			})
			if err != nil {
				s.config.serviceErr.Set(err.Error())
				return
			}
			s.config.serviceErr.Set("")
			ipDraft.Set("")
			nameDraft.Set("")
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8), style.Padding(6, 16, 2, 16)).Children(func() {
			ipIn := ui.TextInput(ipDraft)
			ipIn.Placeholder("IP（如 127.0.0.1）")
			ipIn.Style(style.Width(160), style.NoShrink(true))
			nameIn := ui.TextInput(nameDraft)
			nameIn.Placeholder("域名（如 example.local）")
			nameIn.Style(style.Grow(1), style.MinWidth(0))
			nameIn.OnSubmit(submit)
			tonalButton("添加映射").OnClick(submit)
		})
	}
}

// serviceUdevRulesEditor renders (udev-rules-service NAME RULES [#:groups …]).
func (s *Shell) serviceUdevRulesEditor(col Collection, it Item, cfg *ServiceConfig) {
	rule := cfg.UdevRule
	if rule == nil {
		return
	}
	prefGroup("Udev 规则服务", func() {
		prefRow(false, "规则名", "", func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Text(rule.Name).Style(style.FontSize(13), style.FontWeight(style.Medium))
				for _, g := range rule.Groups {
					chip("组: "+g, "accent")
				}
			})
		})
		prefRow(true, "规则定义", "", func() {
			ui.Text(oneLine(rule.RuleExpr)).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
		})
	})
}

// serviceSpecialFileEditor renders (extra-special-file PATH TARGET) with inline path edit.
func (s *Shell) serviceSpecialFileEditor(col Collection, it Item, cfg *ServiceConfig) {
	sf := cfg.SpecialFile
	if sf == nil {
		return
	}
	pathDraft := s.config.draftValue(col.ID+"#svc"+itoa(it.Index)+"#sfpath", sf.Path)
	prefGroup("特殊文件路径映射", func() {
		prefRow(false, "目标路径", "按 Enter 写回路径", func() {
			ti := ui.TextInput(pathDraft)
			ti.Style(style.Width(style.Fill), style.Grow(1), style.MinWidth(0))
			ti.OnSubmit(func() {
				next := strings.TrimSpace(pathDraft.Peek())
				if next == "" || next == sf.Path {
					return
				}
				if adv := s.adv(); adv != nil {
					err := s.recordUndoable("修改特殊文件路径 "+next, func() error {
						return adv.SetSpecialFilePath(col.ID, it.Index, next)
					})
					if err != nil {
						s.config.serviceErr.Set(err.Error())
					} else {
						s.config.serviceErr.Set("")
					}
				}
			})
		})
		prefRow(true, "源目标", "", func() {
			ui.Text(oneLine(sf.Target)).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true), style.Grow(1), style.MinWidth(0))
		})
	})
}

// serviceContextStrip renders the unified M1+M2 footer strip inside every
// expanded service entry: linked scripts/files, referenced symbols (Define Peek),
// entry-level snippet edit, and optional "append shepherd-service record" action.
func (s *Shell) serviceContextStrip(col Collection, it Item, isShepherd bool) {
	adv := s.adv()
	if adv == nil {
		return
	}
	assets := adv.ServiceAssets(col.ID, it.Index)
	syms := adv.ServiceSymbols(col.ID, it.Index)
	ui.Column().Style(style.Width(style.Fill), style.Gap(6), style.Padding(4, 0, 0, 0)).Children(func() {
		if len(assets) > 0 {
			s.assetPillsRow(assets)
		}
		if len(syms) > 0 {
			s.symbolPillsRow(syms)
		}
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			if isShepherd {
				provDraft := s.config.draftValue(col.ID+"#svc"+itoa(it.Index)+"#addshep", "")
				pi := ui.TextInput(provDraft)
				pi.Placeholder("新 shepherd-service 名…")
				pi.Style(style.Width(180))
				addRec := func() {
					prov := strings.TrimSpace(provDraft.Peek())
					if prov == "" {
						return
					}
					err := s.recordUndoable("新增 shepherd-service "+prov, func() error {
						return adv.AddShepherdServiceRecord(col.ID, it.Index, prov)
					})
					if err != nil {
						s.config.serviceErr.Set(err.Error())
						return
					}
					s.config.serviceErr.Set("")
					provDraft.Set("")
				}
				pi.OnSubmit(addRec)
				tonalButton("追加 shepherd 记录").OnClick(addRec)
			}
			ui.Row().Style(style.Grow(1))
			iconTextButton(iconCode, "编辑条目片段", func() {
				s.openServiceEntrySnippet(col, it)
			})
		})
	})
}

// openServiceEntrySnippet opens the snippet dialog scoped to just one service
// entry's exact byte range instead of the entire collection define.
func (s *Shell) openServiceEntrySnippet(col Collection, it Item) {
	adv := s.adv()
	if adv == nil {
		s.openSnippet(col.ID, col.Title)
		return
	}
	src := adv.ServiceEntrySource(col.ID, it.Index)
	if src == "" {
		s.openSnippet(col.ID, col.Title)
		return
	}
	s.config.snippetColl = ""
	s.config.snippetField = ""
	s.config.snippetSvcColl = ""
	s.config.snippetEntryColl = col.ID
	s.config.snippetEntryIndex = it.Index
	s.config.snippetEntryFile = orText(it.OriginFile, col.File)
	s.config.snippetTitle = it.Text
	s.config.snippetText = src
	s.config.snippetMissingMods = nil
	s.config.snippetErr.Set("")
	s.config.snippetOpen.Set(true)
	s.config.touch()
}

// sectionAssetsPanel renders M4.4 descriptor scripts & secrets on pageSection(id).
func (s *Shell) sectionAssetsPanel(id string) {
	adv := s.adv()
	if adv == nil {
		return
	}
	scripts := adv.SectionScripts(id)
	secrets := adv.SectionSecrets(id)
	if len(scripts) > 0 {
		card("关联脚本（Tooling）", "本功能依赖的仓库脚本，点击即可在文件页打开编辑。", func() {
			prefGroup("", func() {
				for i, sc := range scripts {
					script := sc
					title := pickLangMap(script.Title, script.ID)
					sub := pickLangMap(script.Doc, script.Path)
					prefRow(i == len(scripts)-1, title, sub, func() {
						ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
							ui.Text(script.Path).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
							switch {
							case !script.Exists:
								clickableChip("缺失 · 创建", "warn", func() {
									s.createAndOpenRepoFile(script.Path, true)
								})
							case script.Executable:
								chip("+x", "ok")
								textButton("打开编辑").OnClick(func() {
									s.openRepoFileForEdit(script.Path, true)
								})
							default:
								textButton("打开编辑").OnClick(func() {
									s.openRepoFileForEdit(script.Path, true)
								})
							}
						})
					})
				}
			})
		})
	}
	if len(secrets) > 0 {
		card("密钥与密文材料（Material）", "仅探测文件在位状态，绝不读取私钥明文。", func() {
			prefGroup("", func() {
				for i, sec := range secrets {
					secret := sec
					title := pickLangMap(secret.Title, secret.ID)
					sub := pickLangMap(secret.Doc, secret.Path)
					prefRow(i == len(secrets)-1, title, sub, func() {
						ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
							if secret.Kind != "" {
								chip(secret.Kind, "")
							}
							ui.Text(secret.Path).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
							if secret.Present {
								chip("在位", "ok")
							} else {
								chip("缺失", "warn")
							}
						})
					})
				}
			})
		})
	}
}

func pickLangMap(m map[string]string, fallback string) string {
	for _, k := range []string{"zh-CN", "zh", "en", ""} {
		if v := m[k]; v != "" {
			return v
		}
	}
	return fallback
}
