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
	query     *ui.Signal[string]
	submitted string
	busy      *ui.Signal[bool]
	matches   []catalog.Channel
	err       error
}

// deployState 的字段分两类，见 PLAN-migration.md P1：控件绑定的值
// 与对话框开关是 *ui.Signal；成簇的数据字段（comparison、applySem 等）
// 是普通字段，改动后必须 st.touch()，渲染处先 rev.Get() 建立依赖。
type deployState struct {
	rev             *ui.Signal[int]
	channels        channelSearch
	tab             string                   // current, history, channels, maintenance
	historyLayer    *ui.Signal[int]          // System (0) or Home (1)
	selected        []int                    // generation numbers in selection order
	checks          map[int]*ui.Signal[bool] // 每代的勾选信号，与 selected 同步
	chanSel         []string                 // 频道勾选，按勾选顺序
	chanChecks      map[string]*ui.Signal[bool]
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
		channels:     channelSearch{query: ui.NewSignal(""), busy: ui.NewSignal(false)},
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

// checkSignal 是某一代的勾选信号：勾选框绑信号，靠它跨表格重建存活。
// selected 仍然是唯一真相，syncChecks 从这里写信号。
func (d *deployState) checkSignal(n int) *ui.Signal[bool] {
	if d.checks == nil {
		d.checks = make(map[int]*ui.Signal[bool])
	}
	if sig, ok := d.checks[n]; ok {
		return sig
	}
	sig := ui.NewSignal(slices.Contains(d.selected, n))
	d.checks[n] = sig
	return sig
}

// syncChecks 让勾选框信号跟上 selected。
func (d *deployState) syncChecks() {
	for n, sig := range d.checks {
		if want := slices.Contains(d.selected, n); sig.Peek() != want {
			sig.Set(want)
		}
	}
}

// chanCheck 是某个频道的勾选信号：勾选框绑信号，靠它跨表格重建存活。
// chanSel 仍然是唯一真相，syncChanChecks 从这里写信号。
func (d *deployState) chanCheck(name string) *ui.Signal[bool] {
	if d.chanChecks == nil {
		d.chanChecks = make(map[string]*ui.Signal[bool])
	}
	if sig, ok := d.chanChecks[name]; ok {
		return sig
	}
	sig := ui.NewSignal(slices.Contains(d.chanSel, name))
	d.chanChecks[name] = sig
	return sig
}

// syncChanChecks 让勾选框信号跟上 chanSel。
func (d *deployState) syncChanChecks() {
	for name, sig := range d.chanChecks {
		if want := slices.Contains(d.chanSel, name); sig.Peek() != want {
			sig.Set(want)
		}
	}
}

// toggleChannel 翻转一个频道的勾选：勾选框已把信号翻到新值，这里同步真相。
func (d *deployState) toggleChannel(name string) {
	if i := slices.Index(d.chanSel, name); i >= 0 {
		d.chanSel = slices.Delete(d.chanSel, i, i+1)
	} else {
		d.chanSel = append(d.chanSel, name)
	}
	d.syncChanChecks()
	d.touch()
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

// historyLayer is the layer the history tab shows.
func (s *Shell) historyLayer() guixstate.Layer {
	if s.deploy.historyLayer.Get() == 1 {
		return guixstate.Home
	}
	return guixstate.System
}

// pageDeploy draws the tab bar and the chosen tab.
func (s *Shell) pageDeploy(tab string) {
	s.deploy.tab = tab
	// 无仓库时部署页就是首启引导：创建新仓库或打开已有的。
	// 仓库加载是异步的，分支必须随数据版本重算，不能挂载一次定终身。
	ui.Show(func() bool {
		_ = s.srcRev.Get()
		return s.src.Overview().RepoPath == ""
	}, func() {
		s.pageFirstRun()
	}, func() {
		s.pageDeployTabs(tab)
	})
}

// pageDeployTabs 是有仓库时的部署页：标签栏加当前 tab 的内容。
func (s *Shell) pageDeployTabs(tab string) {
	chosen := 0
	labels := make([]string, len(deployTabs))
	for i, t := range deployTabs {
		labels[i] = locales.TabName(t.id)
		if t.id == tab {
			chosen = i
		}
	}
	// 标签栏绑信号：点击记进信号，导航交给 router。本页按路由重挂，
	// 信号初值就是路由给的标签。
	tabIndex := ui.NewSignal(chosen)
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(pagePadding, pagePadding, 0, pagePadding), style.Gap(cardGap)).Children(func() {
		pageHeader(locales.NavDeploy(), "查看系统与 Home 世代状态、应用更改、管理频道与历史回滚。", func() {
			iconTextButton(iconBook, "部署手册", func() {
				s.openDocForCurrentRoute(true)
			})
		})
		ui.Tabs(tabIndex, labels...).OnChange(func() {
			s.router.Push(deployTabPath(deployTabs[tabIndex.Peek()].id))
		})
		// tab 是路由参数，路由变化整页重挂，普通 switch 足够。
		switch tab {
		case "history":
			s.tabHistory()
		case "channels":
			s.tabChannels()
		case "maintenance":
			s.tabMaintenance()
		default:
			s.tabCurrent()
		}
	})
}

// tabCurrent: the hero card, four stat tiles, recent jobs.
func (s *Shell) tabCurrent() {
	// 概览、作业与环境设置都来自数据源：整页随 srcRev 重建。页内只有
	// 按钮与文字，重建无损，因此正文里的普通 if/for 是重建语义。
	ui.Dynamic(func() {
		_ = s.srcRev.Get()
		ov := s.src.Overview()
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
				ui.Row().Style(style.Width(style.Fill), style.Gap(cardGap), style.Align(style.Stretch)).Children(func() {
					lockNote := ""
					if ov.ChannelLocked != "" {
						lockNote = locales.ChannelLockedIn(ov.ChannelLocked)
					}
					statTile(iconGit(), locales.TileChannels(), orDefault(ov.ChannelCurrent, "…"), lockNote)
					statTile(iconDisk(), locales.TileStore(), bytesString(ov.FreeBytes), locales.TileStoreNote())
					statTile(iconFiles(), locales.TileRepo(), orDefault(ov.RepoBranch, "—"), locales.RepoState(ov.Uncommitted))
					statTile(iconLock(), locales.TileElevation(), locales.ElevationName(s.src.Settings().Elevation), "polkit 优先，失败时密码框")
				})
				if len(ov.Jobs) == 0 {
					card(locales.SectionRecentJobs(), "", func() { desc(locales.NoJobs()) })
				} else {
					listCard(locales.SectionRecentJobs(), "", func() {
						for i, j := range ov.Jobs {
							listRow(i == len(ov.Jobs)-1, func() {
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
								ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(2)).Children(func() {
									ui.Text(j.Title).Style(style.FontSize(13), style.FontWeight(style.Medium), style.SingleLine(true))
									if j.Detail != "" {
										ui.Text(j.Detail).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
									}
								})
								ui.Text(relativeTime(j.When, now)).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.NoWrap(true))
							})
						}
					})
				}
				ui.Column().Style(style.Height(pagePadding))
			})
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
		for _, iss := range issues {
			issue := iss
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(3, 0, 3, 0)).Children(func() {
				ui.Icon(iconAlert()).Style(style.FontSize(14), style.TextColor(style.Palette.Warning))
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(1)).Children(func() {
					ui.Text(issue.Message).Style(style.FontSize(13))
					loc := issue.File
					if issue.Line > 0 {
						loc = locales.IssueLocation(issue.File, itoa(issue.Line))
					}
					ui.Text(loc).Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
				})
				if issue.File != "" {
					iconTextButton(iconCode, "定位源码", func() {
						s.openFileAtLine(issue.File, issue.Line)
					})
				}
			})
		}
	})
}

func (d *deployState) clearHistorySelection() {
	d.selected = nil
	d.comparison = nil
	d.compareRevision++
	d.syncChecks()
	d.touch()
}

func (d *deployState) toggleGeneration(n int) {
	if i := slices.Index(d.selected, n); i >= 0 {
		d.selected = slices.Delete(d.selected, i, i+1)
	} else if len(d.selected) < 2 {
		d.selected = append(d.selected, n)
	}
	d.comparison = nil
	d.compareRevision++
	d.syncChecks()
	d.touch()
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
				s.eventErr.Set(err.Error())
				return
			}
			s.deploy.comparison = &pair
			s.deploy.touch()
		}
	})
}

// tabHistory: two layers, a table, compare and roll back.
func (s *Shell) tabHistory() {
	// 旧代被 prune 后 selection 会留着不存在的代：数据源或层变化时由
	// Watch 清空，清理写在 apply 里，视图体不写状态。
	ui.Watch(func() bool {
		_ = s.srcRev.Get()
		rows := s.src.History(s.historyLayer())
		for _, n := range s.deploy.selected {
			if !slices.ContainsFunc(rows, func(row HistoryRow) bool { return row.Number == n }) {
				return true
			}
		}
		return false
	}, func(stale, _ bool) {
		if stale {
			s.deploy.clearHistorySelection()
		}
	})
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Grow(1), style.Width(style.Fill), style.Gap(sectionGap)).Children(func() {
			s.editHistoryCard()
			card("已部署世代", locales.HistoryHint(), func() {
				ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(12)).Children(func() {
					ui.Tabs(s.deploy.historyLayer, locales.LayerName("system"), locales.LayerName("home")).OnChange(func() {
						s.deploy.clearHistorySelection()
					})
					ui.Row().Style(style.Grow(1))
					// 两个按钮的可用性只看选中项与当前层：随 rev 与 srcRev 重建。
					ui.Dynamic(func() {
						_ = s.deploy.rev.Get()
						_ = s.srcRev.Get()
						layer := s.historyLayer()
						rows := s.src.History(layer)
						tonalButton(locales.ActionCompare()).Disabled(len(s.deploy.selected) != 2).OnClick(func() {
							s.compare(layer)
						})
						canSwitch := len(s.deploy.selected) == 1 && slices.ContainsFunc(rows, func(row HistoryRow) bool { return row.Number == s.deploy.selected[0] && !row.Current })
						tonalButton(locales.ActionRollback()).Disabled(!canSwitch).OnClick(func() {
							s.rollback(layer, s.deploy.selected[0])
						})
					})
				})
				// 表格与对比区随数据源、选中项与层重建；行里的勾选框绑的是
				// deployState 里的持久信号，重建不丢勾选。
				ui.Dynamic(func() {
					_ = s.srcRev.Get()
					_ = s.deploy.rev.Get()
					rows := s.src.History(s.historyLayer())
					if len(rows) == 0 {
						emptyState(iconClock(), locales.NoGenerations(), "")
						return
					}
					cols := []ui.TableColumn{{Title: locales.ColNumber(), Width: 140}, {Title: locales.ColTime(), Width: 190}, {Title: locales.ColLabel(), Width: 260}, {Title: locales.ColChannels()}}
					ui.Table(rows, func(r HistoryRow) int { return r.Number }, cols, func(r HistoryRow, col int) {
						switch col {
						case 0:
							ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
								checked := slices.Contains(s.deploy.selected, r.Number)
								ui.Checkbox(s.deploy.checkSignal(r.Number), itoa(r.Number)).
									Disabled(!checked && len(s.deploy.selected) >= 2).
									OnChange(func() { s.deploy.toggleGeneration(r.Number) })
								if r.Current {
									chip(locales.GenCurrent(), "accent")
								}
							})
						case 1:
							ui.Text(r.Time.Format("2006-01-02 15:04:05"))
						case 2:
							ui.Text(r.Label).Style(style.SingleLine(true))
						case 3:
							ui.Text(r.Channels).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
						}
					}).Style(style.Width(style.Fill), style.Height(float32(min(44+36*len(rows), 420))))
					if pair := s.deploy.comparison; pair != nil {
						ui.Box().Style(style.Width(style.Fill), style.Height(360)).Children(func() {
							s.diffView(*pair)
						})
					}
				})
			})
			ui.Column().Style(style.Height(pagePadding))
		})
	})
}

// editHistoryCard 是编辑历史区：快照链逐条列出，每条可恢复。
// 恢复走确认框；恢复本身入链，误恢复可以再恢复回来。
func (s *Shell) editHistoryCard() {
	ui.Dynamic(func() {
		_ = s.srcRev.Get()
		_ = s.deploy.rev.Get()
		snaps, err := s.src.Snapshots()
		if err != nil {
			card(locales.SectionEditHistory(), locales.EditHistoryHint(), func() {
				ui.Text(locales.EditHistoryError()+": "+err.Error()).Style(style.FontSize(13), style.TextColor(palOnSurfaceVariant))
			})
			return
		}
		if s.deploy.restoreErr != nil {
			ui.Row().Style(style.Width(style.Fill), style.Padding(10, 14), style.Radius(cardRadius), style.Background(palErrorContainer), style.Align(style.Center), style.Gap(8)).Children(func() {
				ui.Text(s.deploy.restoreErr.Error()).Style(style.FontSize(13), style.TextColor(palOnErrorContainer), style.Grow(1))
				textButton("×").OnClick(func() {
					s.deploy.restoreErr = nil
					s.deploy.touch()
				})
			})
		}
		if len(snaps) == 0 {
			card(locales.SectionEditHistory(), locales.EditHistoryHint(), func() {
				desc(locales.NoEditHistoryHint())
			})
			return
		}
		const shown = 50
		count := min(len(snaps), shown)
		listCard(locales.SectionEditHistory(), locales.EditHistoryHint(), func() {
			for i := 0; i < count; i++ {
				sn := snaps[i]
				hash := sn.Hash
				listRow(i == count-1, func() {
					ui.Text(sn.When.Format("01-02 15:04")).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.Width(90), style.NoShrink(true))
					ui.Text(sn.Subject).Style(style.FontSize(13), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
					tonalButton(locales.ActionRestore()).OnClick(func() {
						s.deploy.restoreHash = hash
						s.deploy.restoreOpen.Set(true)
					})
				})
			}
		})
		if len(snaps) > shown {
			desc(itoa(len(snaps)-shown) + " 条更早的记录未显示")
		}
	})
}

// tabChannels: the channels table and the two actions.
func (s *Shell) channelDirectory() {
	state := &s.deploy.channels
	card(locales.DiscoverChannels(), "在线检索社区 Guix 频道，一键写入 channels.scm。", func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(8)).Children(func() {
			input := ui.TextInput(state.query)
			input.Placeholder("输入频道名或关键词，例如 nonguix、rosenthal…")
			input.OnSubmit(func() { s.searchChannels() })
			input.Style(style.Grow(1))
			search := tonalButton(locales.ActionSearch()).Disabled(func() bool {
				return state.busy.Get() || strings.TrimSpace(state.query.Get()) == ""
			})
			search.OnClick(func() { s.searchChannels() })
			ui.Show(func() bool { return state.busy.Get() }, func() {
				ui.Spinner()
			})
		})
		// 命中列表随 rev（搜索落地）与 srcRev（频道装配）重建；查询框在上面，
		// 不参与重建，输入不丢。
		ui.Dynamic(func() {
			_ = s.deploy.rev.Get()
			_ = s.srcRev.Get()
			if state.busy.Get() || state.submitted == "" || state.submitted != strings.TrimSpace(state.query.Get()) {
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
			for _, hit := range state.matches {
				ui.Row().Style(style.Width(style.Fill), style.Gap(8), style.Align(style.Center)).Children(func() {
					ui.Column().Style(style.Grow(1)).Children(func() {
						ui.Text(hit.Name).Style(style.FontWeight(style.Bold))
						desc(hit.URL + "  " + hit.Branch)
						desc(locales.KindName("packages") + " " + fmtInt(hit.PackagesCount) + " · " + locales.KindName("services") + " " + fmtInt(hit.ServicesCount))
					})
					if s.src.HasChannel(hit.Name) {
						chip(locales.CatalogAdded(), "ok")
					} else {
						filledButton(locales.ActionAdd()).Disabled(hit.SubscriptionSnippet == "").OnClick(func() {
							if a := s.act(); a != nil {
								s.runOrReport(a.AddChannel(hit.SubscriptionSnippet))
							}
						})
					}
				})
			}
		})
	})
}

// searchChannels 跑输入框里的查询：busy 驱动旋转图标与按钮的禁用态，
// 命中的落地先改普通字段再 touch。
func (s *Shell) searchChannels() {
	state := &s.deploy.channels
	query := strings.TrimSpace(state.query.Peek())
	if query == "" || state.busy.Peek() {
		return
	}
	state.submitted, state.matches, state.err = query, nil, nil
	state.busy.Set(true)
	s.deploy.touch()
	src := s.src
	updateAfter(func() func() {
		hits, err := src.FindChannels(query)
		return func() {
			state.matches, state.err = hits, err
			state.busy.Set(false)
			s.deploy.touch()
		}
	})
}

func (s *Shell) tabChannels() {
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			ui.Row().Style(style.Align(style.Center), style.Gap(8)).Children(func() {
				filledButton(locales.ActionPull()).OnClick(func() {
					s.pull()
				})
				tonalButton(locales.ActionLockChannels()).OnClick(func() {
					s.lockChannels()
				})
				// 刷新缓存重建本地频道索引：拉频道后会自动触发，这里是手动入口。
				tonalButton(locales.ActionRefreshCache()).Disabled(func() bool {
					_ = s.srcRev.Get()
					return s.src.IndexesBuilding()
				}).OnClick(func() {
					s.refreshIndexCache()
				})
				ui.Row().Style(style.Grow(1))
				// 勾选的频道决定「更新频道」的范围；没有勾选就是全量。
				ui.Text(func() string {
					_ = s.deploy.rev.Get()
					if n := len(s.deploy.chanSel); n > 0 {
						return locales.BatchSelectedHint(itoa(n))
					}
					return locales.ChannelsHint()
				}).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
			})
			s.channelDirectory()
			// 频道表随数据源版本重建；行高按行数算，重建时就地重算。
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				rows := s.src.Channels()
				if len(rows) == 0 {
					emptyState(iconRadio(), locales.NoChannels(), locales.NoChannelsHint())
					return
				}
				cols := []ui.TableColumn{{Title: locales.ColName(), Width: 150}, {Title: locales.ColUrl()}, {Title: locales.ColBranch(), Width: 90}, {Title: locales.ColCommit(), Width: 90}, {Title: locales.ColLocked(), Width: 90}, {Title: locales.ColActions(), Width: 80}}
				card("已配置的频道", "", func() {
					ui.Table(rows, func(r ChannelRow) string { return r.Name }, cols, func(r ChannelRow, col int) {
						// 行首多选框与行内更新决定批量或单个更新的范围；已用 commit
						// 锁死或没有声明的频道浮动更新动不了，控件禁用并用提示说明。
						updatable := r.Declared && !r.Pinned
						switch col {
						case 0:
							cb := ui.Checkbox(s.deploy.chanCheck(r.Name), r.Name).
								Disabled(!updatable).
								OnChange(func() { s.deploy.toggleChannel(r.Name) })
							if !updatable {
								cb.Tooltip(channelRowLockHint(r))
							}
						case 1:
							ui.Text(r.URL).Style(style.FontSize(12), style.SingleLine(true))
						case 2:
							ui.Text(r.Branch)
						case 3:
							ui.Text(r.Commit).Style(style.FontSize(12))
						case 4:
							// 锁定列是索引与部署对齐的版本；与已部署不一致时
							// 标出来——搜索能看到的包以锁定为准，提示用户脱节。
							if r.Locked == "" {
								ui.Text("—").Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant))
							} else if r.Locked != r.Commit {
								ui.Text(r.Locked).Style(style.FontSize(12), style.TextColor(style.Palette.Warning))
							} else {
								ui.Text(r.Locked).Style(style.FontSize(12))
							}
						case 5:
							btn := textButton(locales.ActionRefresh()).Disabled(!updatable).OnClick(func() {
								s.refreshChannel(r.Name)
							})
							if !updatable {
								btn.Tooltip(channelRowLockHint(r))
							}
						}
					}).Style(style.Width(style.Fill), style.Height(float32(min(40+34*len(rows), 420))))
				})
			})
			ui.Column().Style(style.Height(pagePadding))
		})
	})
}

// tabMaintenance: generations pruning and garbage collection.
func (s *Shell) tabMaintenance() {
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			// 存储剩余空间来自数据源，随 srcRev 重建。
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				ov := s.src.Overview()
				card(locales.SectionStore(), "回收 /gnu/store 中不再被任何世代引用的构建产物。", func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
						ui.Column().Style(style.Gap(2)).Children(func() {
							ui.Text(bytesString(ov.FreeBytes)).Style(style.FontSize(22), style.FontWeight(style.Bold))
							desc(locales.StoreFree())
						})
						filledButton(locales.ActionGC()).OnClick(func() {
							s.gc()
						})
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
					tonalButton(locales.ActionFormatAll()).OnClick(func() {
						s.formatAllOpen.Set(true)
					})
				})
			})
			ui.Column().Style(style.Height(pagePadding))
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
	s.deploy.applyHome, s.deploy.applySem = home, sems
	s.deploy.applyOpen.Set(true)
}

// applyDialog 是「应用更改」的确认：结构化变更摘要与说明，确认才真正
// 执行管线。原始差异不放逐字 diff；结构与文本都看不出变化时明说这个事实。
func (s *Shell) applyDialog() {
	d := &s.deploy
	// 面板内容在每次打开时重建：applyHome 与 applySem 在 openApply 里定稿，
	// 打开期间不变，正文按普通 if 读字段即可。
	ui.DialogBase(d.applyOpen, func(backdrop, panel ui.Element) {
		backdrop.Style(style.Background(palScrim))
		panel.Style(style.Width(520), style.MaxHeight(520), style.Padding(pagePadding), style.Gap(cardGap), style.Radius(dialogRadius), style.Background(palSurfaceContainerHigh), style.BorderWidth(1), style.BorderColor(palOutlineVariant))
		title := locales.ActionApply()
		if d.applyHome {
			title = locales.ActionApplyHome()
		}
		ui.Text(title).Style(style.FontWeight(style.Bold), style.FontSize(16))
		desc(locales.ApplyConfirmMessage())
		ui.ScrollView().Style(style.Width(style.Fill), style.MaxHeight(300)).Children(func() {
			ui.Column().Style(style.Width(style.Fill), style.Gap(6)).Children(func() {
				if len(d.applySem) == 0 {
					ui.Text(locales.SemNoChanges()).Style(style.FontSize(13), style.TextColor(style.Palette.TextMuted))
				} else {
					semSummaryLines(d.applySem, 12)
				}
			})
		})
		desc(locales.PendingExplain())
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Gap(8)).Children(func() {
			textButton(locales.ActionCancel()).OnClick(func() {
				d.applyOpen.Set(false)
			})
			filledButton(title).OnClick(func() {
				d.applyOpen.Set(false)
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

// channelRowLockHint 解释一个频道为什么不能单独更新。
func channelRowLockHint(r ChannelRow) string {
	if r.Pinned {
		return locales.ChannelLockedIn(r.Commit)
	}
	return locales.ChannelUndeclaredHint()
}
