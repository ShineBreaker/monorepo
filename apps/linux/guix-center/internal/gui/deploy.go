// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"slices"
	"strings"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/locales"
)

// deployState is what the deploy page keeps between frames.
type channelSearch struct {
	query     string
	submitted string
	busy      bool
	matches   []catalog.Channel
	err       error
}

// TODO(mygo 1.0): ui.ListState is gone: List takes items, a key and a row function; selection is a *ui.Signal[K] or a *ui.Set[K]
// deployState 的字段分两类，见 PLAN-migration.md P1：控件绑定的值
// 与对话框开关是 *ui.Signal；成簇的数据字段（comparison、applySem 等）
// 是普通字段，改动后必须 st.touch()，渲染处先 rev.Get() 建立依赖。
type deployState struct {
	rev             *ui.Signal[int]
	channels        channelSearch
	tab             string // current, history, channels, maintenance
	historyLayer    *ui.Signal[int] // System (0) or Home (1)
	selected        []int // generation numbers in selection order
	comparison      *deploy.Comparison
	compareRevision uint64
	splitPct        *ui.Signal[float64]
	restoreOpen     *ui.Signal[bool]
	restoreHash     string
	restoreErr      error
	applyOpen       *ui.Signal[bool]
	applyHome       bool              // 确认后仅应用 Home
	applySem        []config.SemEntry // 打开确认框时算好的语义摘要
}

func newDeployState() deployState {
	return deployState{
		tab:          "current",
		rev:          ui.NewSignal(0),
		historyLayer: ui.NewSignal(0),
		splitPct:     ui.NewSignal(0.5),
		restoreOpen:  ui.NewSignal(false),
		applyOpen:    ui.NewSignal(false),
	}
}

// touch 发布数据字段的变化：渲染侧 rev.Get() 的 Dynamic 与 binding 重跑。
func (st *deployState) touch() {
	if st.rev != nil {
		st.rev.Update(func(n int) int { return n + 1 })
	}
}

var deployTabs = []struct{ id, path string }{
	{"current", "/deploy"},
	{"history", "/deploy/history"},
	{"channels", "/deploy/channels"},
	{"maintenance", "/deploy/maintenance"},
}

func deployTabPath(tab string) string {
	for _, t := range deployTabs {
		if t.id == tab {
			return t.path
		}
	}
	return "/deploy"
}

// pageDeploy draws the tab bar and the chosen tab.
func (s *Shell) pageDeploy(tab string) {
	s.deploy.tab = tab
	// 无仓库时部署页就是首启引导：创建新仓库或打开已有的。
	overview := s.src.Overview()
	if overview.RepoPath == "" {
		s.pageFirstRun()
		return
	}
	chosen := 0
	labels := make([]string, len(deployTabs))
	for i, t := range deployTabs {
		labels[i] = locales.TabName(t.id)
		if t.id == tab {
			chosen = i
		}
	}
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(pagePadding, pagePadding, 0, pagePadding), style.Gap(cardGap)).Children(func() {
		// TODO(mygo 1.0): ui.Tabs takes a signal in 1.0, not a pointer: keep chosen in a *ui.Signal and pass it
		ui.Tabs(&chosen, labels...).OnChange(func() {
			s.router.Push(deployTabPath(deployTabs[chosen].id))
		})
		switch tab {
		case "history":
			s.tabHistory()
		case "channels":
			s.tabChannels()
		case "maintenance":
			s.tabMaintenance(overview)
		default:
			s.tabCurrent(overview)
		}
	})
}

// tabCurrent: the hero card, four stat tiles, recent jobs.
func (s *Shell) tabCurrent(ov Overview) {
	now := time.Now()
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			s.issuesCard()
			card("", "", func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween), style.Gap(20)).Children(func() {
					ui.Column().Style(style.Gap(4)).Children(func() {
						ui.Text(locales.SystemGeneration(ov.SystemNumber)).Style(style.FontSize(26), style.FontWeight(style.Bold))
						ui.Text(ov.SystemTime.Format("2006-01-02 15:04")).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
						if ov.SystemLabel != "" {
							ui.Text(ov.SystemLabel).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
						}
						ui.Text(locales.HomeGeneration(ov.HomeNumber)).Style(style.FontSize(13))
					})
					ui.Column().Style(style.Gap(8), style.Align(style.End)).Children(func() {
						filledButton(locales.ActionApply()).Style(style.FontSize(15), style.Padding(10, 22, 10, 22)).OnClick(func() {
							s.openApply(false)
						})
						ui.Text(locales.ApplyHint(ov.PendingCount)).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted))
						tonalButton(locales.ActionApplyHome()).OnClick(func() {
							s.openApply(true)
						})
					})
				})
			})
			ui.Row().Style(style.Width(style.Fill), style.Gap(12), style.Align(style.Stretch)).Children(func() {
				lockNote := ""
				if ov.ChannelLocked != "" {
					lockNote = locales.ChannelLockedIn(ov.ChannelLocked)
				}
				statTile(iconGit(), locales.TileChannels(), orDefault(ov.ChannelCurrent, "…"), lockNote)
				statTile(iconDisk(), locales.TileStore(), bytesString(ov.FreeBytes), locales.TileStoreNote())
				statTile(iconFiles(), locales.TileRepo(), ov.RepoBranch, locales.RepoState(ov.Uncommitted))
				statTile(iconLock(), locales.TileElevation(), locales.ElevationName(s.src.Settings().Elevation), locales.TileElevationNote())
			})
			sectionTitle(locales.SectionRecentJobs())
			if len(ov.Jobs) == 0 {
				card("", "", func() { desc(locales.NoJobs()) })
			}
			for _, j := range ov.Jobs {
				card(j.Title, relativeTime(j.When, now), func() {
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						switch j.State {
						case "done":
							chip(locales.JobDone(), "ok")
						case "failed":
							chip(locales.JobFailed(), "danger")
						case "running":
							chip(locales.JobRunning(), "accent")
						default:
							chip(locales.JobCancelled(), "")
						}
						ui.Text(j.Detail).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
					})
				})
			}
			ui.Column().Style(style.Height(20))
		})
	})
}

// issuesCard 列出模型加载时发现的问题（坏说明书、gitignore 建议等）。
// 没有问题时不渲染。
func (s *Shell) issuesCard() {
	issues := s.src.Issues()
	if len(issues) == 0 {
		return
	}

	card(locales.IssuesTitle(itoa(len(issues))), "", func() {
		// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		for _, iss := range issues {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(3, 0, 3, 0)).Children(func() {
				ui.Icon(iconAlert()).Style(style.FontSize(14), style.TextColor(style.Palette.Warning))
				ui.Column().Style(style.Grow(1), style.Gap(1)).Children(func() {
					ui.Text(iss.Message).Style(style.FontSize(13))
					loc := iss.File
					if iss.Line > 0 {
						loc = locales.IssueLocation(iss.File, itoa(iss.Line))
					}
					ui.Text(loc).Style(style.FontSize(11), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
				})
			})
		}
	})
}

func (d *deployState) clearHistorySelection() {
	d.selected = nil
	d.comparison = nil
	d.compareRevision++
}

func (d *deployState) toggleGeneration(n int) {
	if i := slices.Index(d.selected, n); i >= 0 {
		d.selected = slices.Delete(d.selected, i, i+1)
	} else if len(d.selected) < 2 {
		d.selected = append(d.selected, n)
	}
	d.comparison = nil
	d.compareRevision++
}

func (s *Shell) compare(layer guixstate.Layer) {
	from, to := s.deploy.selected[0], s.deploy.selected[1]
	revision := s.deploy.compareRevision
	src := s.src
	updateAfter(func() func() {
		pair, err := src.CompareGenerations(layer, from, to)
		return func() {
			if s.deploy.compareRevision != revision {
				return
			}
			if err != nil {
				s.eventErr = err
				return
			}
			s.deploy.comparison = &pair
		}
	})
}

// tabHistory: two layers, a table, compare and roll back.
func (s *Shell) tabHistory() {
	layer := guixstate.System
	if s.deploy.historyLayer == 1 {
		layer = guixstate.Home
	}
	rows := s.src.History(layer)
	cols := []ui.TableColumn{{Title: locales.ColNumber(), Width: 140}, {Title: locales.ColTime(), Width: 190}, {Title: locales.ColLabel(), Width: 260}, {Title: locales.ColChannels()}}
	for _, n := range s.deploy.selected {
		if !slices.ContainsFunc(rows, func(row HistoryRow) bool { return row.Number == n }) {
			s.deploy.clearHistorySelection()
			break
		}
	}
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Grow(1), style.Width(style.Fill), style.Gap(12)).Children(func() {
			s.editHistoryCard()
			ui.Row().Style(style.Align(style.Center), style.Gap(12)).Children(func() {
				// TODO(mygo 1.0): ui.Tabs takes a signal in 1.0, not a pointer: keep s.deploy.historyLayer in a *ui.Signal and pass it
				ui.Tabs(&s.deploy.historyLayer, locales.LayerName("system"), locales.LayerName("home")).OnChange(func() { s.deploy.clearHistorySelection() })
				ui.Row().Style(style.Grow(1))
				tonalButton(locales.ActionCompare()).Disabled(len(s.deploy.selected) != 2).OnClick(func() {
					s.compare(layer)
				})
				canSwitch := len(s.deploy.selected) == 1 && slices.ContainsFunc(rows, func(row HistoryRow) bool { return row.Number == s.deploy.selected[0] && !row.Current })
				tonalButton(locales.ActionRollback()).Disabled(!canSwitch).OnClick(func() {
					s.rollback(layer, s.deploy.selected[0])
				})
			})
			if len(rows) == 0 {
				emptyState(iconClock(), locales.NoGenerations(), "")
				return
			}
			// TODO(mygo 1.0): ui.Table takes the items and a key in 1.0, not a *ListState: ui.Table(items, key, columns, func(it T, col int) { … }); selection is .Select or .SelectMany
			ui.Table(&s.deploy.history, cols, len(rows), func(row, col int) {
				r := rows[row]
				switch col {
				case 0:
					ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
						checked := slices.Contains(s.deploy.selected, r.Number)
						// TODO(mygo 1.0): ui.Checkbox takes a signal in 1.0, not a pointer: keep checked in a *ui.Signal and pass it
						ui.Checkbox(&checked, itoa(r.Number)).Disabled(!checked && len(s.deploy.selected) >= 2).OnClick(func() {
							s.deploy.toggleGeneration(r.Number)
						})
						if r.Current {
							chip(locales.GenCurrent(), "accent")
						}
					})
				case 1:
					ui.Text(r.Time.Format("2006-01-02 15:04:05"))
				case 2:
					ui.Text(r.Label).Style(style.SingleLine(true))
				case 3:
					ui.Text(r.Channels).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.SingleLine(true))
				}
			}).Style(style.Width(style.Fill), style.MinHeight(160))
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if pair := s.deploy.comparison; pair != nil {
				ui.Box().Style(style.Width(style.Fill), style.Height(360)).Children(func() {
					s.diffView(*pair)
				})
			}
			desc(locales.HistoryHint())
		})
	})
}

// editHistoryCard 是编辑历史区：快照链逐条列出，每条可恢复。
// 恢复走确认框；恢复本身入链，误恢复可以再恢复回来。
func (s *Shell) editHistoryCard() {
	snaps, err := s.src.Snapshots()
	sectionTitle(locales.SectionEditHistory())
	desc(locales.EditHistoryHint())
	// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	if err != nil {
		card("", "", func() {
			ui.Text(locales.EditHistoryError()+": "+err.Error()).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
		})
		return
	}
	// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
	if s.deploy.restoreErr != nil {
		card("", "", func() {
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Column().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
					ui.Text(s.deploy.restoreErr.Error()).Style(style.FontSize(13), style.TextColor(style.Palette.Danger))
				})
				// TODO(mygo 1.0): this handler changes s.deploy.restoreErr, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
				textButton("×").OnClick(func() {
					s.deploy.restoreErr = nil
				})
			})
		})
	}
	if len(snaps) == 0 {
		emptyState(iconClock(), locales.NoEditHistory(), locales.NoEditHistoryHint())
		return
	}
	const shown = 50
	count := len(snaps)
	if count > shown {
		count = shown
	}
	card("", "", func() {
		ui.Column().Style(style.Width(style.Fill)).Children(func() {
			// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			for i := 0; i < count; i++ {
				sn := snaps[i]
				hash := sn.Hash
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(12), style.Padding(6, 4, 6, 4)).Children(func() {
					ui.Text(sn.When.Format("01-02 15:04")).Style(style.FontSize(12), style.TextColor(style.Palette.TextMuted), style.Width(90))
					ui.Column().Style(style.Grow(1), style.MinWidth(0)).Children(func() {
						ui.Text(sn.Subject).Style(style.FontSize(13), style.SingleLine(true))
					})
					// TODO(mygo 1.0): this handler changes s.deploy.restoreHash, s.deploy.restoreOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
					tonalButton(locales.ActionRestore()).OnClick(func() {
						s.deploy.restoreHash = hash
						s.deploy.restoreOpen = true
					})
				})
				if i < count-1 {
					ui.Divider()
				}
			}
		})
	})
	if len(snaps) > shown {
		desc(itoa(len(snaps)-shown) + " 条更早的记录未显示")
	}
}

// tabChannels: the channels table and the two actions.
func (s *Shell) channelDirectory() {
	state := &s.deploy.channels
	card(locales.DiscoverChannels(), "", func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			// TODO(mygo 1.0): ui.TextInput takes a signal in 1.0, not a pointer: keep state.query in a *ui.Signal and pass it
			input := ui.TextInput(&state.query).Style(style.Grow(1))
			query := strings.TrimSpace(state.query)
			disabled := state.busy || query == ""
			search := tonalButton(locales.ActionSearch()).Disabled(disabled)
			// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
			if state.busy {
				ui.Spinner()
			}
			// TODO(mygo 1.0): Submitted() is gone: run the code in .OnSubmit(func() { … })
			// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
			if (input.Submitted() || search.Clicked()) && !disabled {
				state.submitted, state.busy, state.matches, state.err = query, true, nil, nil
				src := s.src
				updateAfter(func() func() {
					hits, err := src.FindChannels(query)
					return func() { state.matches, state.err, state.busy = hits, err, false }
				})
			}
		})
		if state.busy || state.submitted == "" || state.submitted != strings.TrimSpace(state.query) {
			return
		}
		if state.err != nil {
			desc(state.err.Error())
			return
		}
		if len(state.matches) == 0 {
			desc(locales.ChannelSearchEmpty())
			return
		}
		// TODO(mygo 1.0): this loop runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
		for _, hit := range state.matches {
			ui.Row().Style(style.Width(style.Fill), style.Gap(8), style.Align(style.Center)).Children(func() {
				ui.Column().Style(style.Grow(1)).Children(func() {
					ui.Text(hit.Name).Style(style.FontWeight(style.Bold))
					desc(hit.URL + "  " + hit.Branch)
					desc(locales.KindName("packages") + " " + fmtInt(hit.PackagesCount) + " · " + locales.KindName("services") + " " + fmtInt(hit.ServicesCount))
				})
				// TODO(mygo 1.0): Clicked() is gone: run the code in .OnClick(func() { … })
				if s.src.HasChannel(hit.Name) {
					chip(locales.CatalogAdded(), "ok")
				} else if filledButton(locales.ActionAdd()).Disabled(hit.SubscriptionSnippet == "").Clicked() {
					if a := s.act(); a != nil {
						s.runOrReport(a.AddChannel(hit.SubscriptionSnippet))
					}
				}
			})
		}
	})
}

func (s *Shell) tabChannels() {
	rows := s.src.Channels()
	cols := []ui.TableColumn{{Title: locales.ColName(), Width: 140}, {Title: locales.ColUrl()}, {Title: locales.ColBranch(), Width: 110}, {Title: locales.ColCommit(), Width: 110}}
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
				filledButton(locales.ActionPull()).OnClick(func() {
					s.pull()
				})
				tonalButton(locales.ActionLockChannels()).OnClick(func() {
					s.lockChannels()
				})
				ui.Row().Style(style.Grow(1))
				desc(locales.ChannelsHint())
			})
			s.channelDirectory()
			if len(rows) == 0 {
				emptyState(iconRadio(), locales.NoChannels(), locales.NoChannelsHint())
				return
			}
			card("", "", func() {
				// TODO(mygo 1.0): .Height(float32(min(48+40*len(rows), 480))) became an attribute of a style made once, as the view runs once: if it changes, give the attribute a signal or a function reading signals, s.Height(func() … {…}), or the style s.Dynamic(func() s.Attr {…})
				// TODO(mygo 1.0): ui.ListState is gone: List takes items, a key and a row function; selection is a *ui.Signal[K] or a *ui.Set[K]
				ui.Table(&ui.ListState{}, cols, len(rows), func(row, col int) {
					r := rows[row]
					switch col {
					case 0:
						ui.Text(r.Name).Style(style.FontWeight(style.Bold))
					case 1:
						ui.Text(r.URL).Style(style.FontSize(12), style.SingleLine(true))
					case 2:
						ui.Text(r.Branch)
					case 3:
						ui.Text(r.Commit).Style(style.FontSize(12))
					}
				}).Style(style.Width(style.Fill), style.Height(float32(min(48+40*len(rows), 480))))
			})
		})
	})
}

// tabMaintenance: generations pruning and garbage collection.
func (s *Shell) tabMaintenance(ov Overview) {
	card(locales.SectionStore(), "", func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
			ui.Column().Style(style.Gap(4)).Children(func() {
				ui.Text(bytesString(ov.FreeBytes)).Style(style.FontSize(24), style.FontWeight(style.Bold))
				desc(locales.StoreFree())
			})
			filledButton(locales.ActionGC()).OnClick(func() {
				s.gc()
			})
		})
	})
	card(locales.SectionGenerations(), locales.PruneHint(), func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			tonalButton(locales.ActionPrune()).OnClick(func() {
				s.prune()
			})
			textButton(locales.ActionLocateUpdate()).OnClick(func() {
				s.locateUpdate()
			})
		})
	})
	card(locales.SectionFormat(), locales.FormatHint(), func() {
		ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
			// TODO(mygo 1.0): this handler changes s.formatAllOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			tonalButton(locales.ActionFormatAll()).OnClick(func() {
				s.formatAllOpen = true
			})
		})
	})
}

// openApply 打开应用确认框。语义摘要在打开时从 Pending 的双层文本算出：
// 结构化对比按名字匹配服务、软件包与配置字段，重排与格式化不算变化。
func (s *Shell) openApply(home bool) {
	pending := s.src.Pending()
	pair := pending.System
	if home {
		pair = pending.Home
	}
	var sems []config.SemEntry
	if pair.New.Text != "" {
		sems = config.SemDiff(pair.Old.Text, pair.New.Text)
	}
	s.deploy.applyOpen, s.deploy.applyHome, s.deploy.applySem = true, home, sems
}

// applyDialog 是「应用更改」的确认：结构化变更摘要与说明，确认才真正
// 执行管线。原始差异不放逐字 diff；结构与文本都看不出变化时明说这个事实。
func (s *Shell) applyDialog() {
	d := &s.deploy
	if !d.applyOpen {
		return
	}
	p := paletteOf()

	// TODO(mygo 1.0): ui.DialogBase takes a signal in 1.0, not a pointer: keep d.applyOpen in a *ui.Signal and pass it
	ui.DialogBase(&d.applyOpen, func(backdrop, panel ui.Element) {
		backdrop.Background(p.Scrim)
		panel.Width(520).MaxHeight(520).Padding(20).Radius(dialogRadius).Background(p.SurfaceContainerHigh).Border(1, p.OutlineVariant)
		title := locales.ActionApply()
		if d.applyHome {
			title = locales.ActionApplyHome()
		}
		ui.Text(title).Style(style.FontWeight(style.Bold), style.FontSize(15))
		desc(locales.ApplyConfirmMessage())
		ui.ScrollView().Style(style.Width(style.Fill), style.MaxHeight(300)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
				// TODO(mygo 1.0): this if runs once, as the view is made: if it depends on state, use ui.Show, ui.For or ui.Dynamic
				if len(d.applySem) == 0 {
					ui.Text(locales.SemNoChanges()).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
				} else {
					semSummaryLines(d.applySem, 12)
				}
			})
		})
		desc(locales.PendingExplain())
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Gap(8)).Children(func() {
			// TODO(mygo 1.0): this handler changes d.applyOpen, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			textButton(locales.ActionCancel()).OnClick(func() {
				d.applyOpen = false
			})
			filledButton(title).OnClick(func() {
				d.applyOpen = false
				if d.applyHome {
					s.applyHome()
				} else {
					s.apply()
				}
			})
		})
	})
}

func itoa(n int) string {
	return fmtInt(n)
}
