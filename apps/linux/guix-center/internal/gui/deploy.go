// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"slices"
	"strings"
	"time"

	"github.com/egoist/mygo"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/catalog"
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

type deployState struct {
	channels        channelSearch
	tab             string // current, pending, history, channels, maintenance
	pendingLayer    int
	historyLayer    int // System (0) or Home (1)
	history         ui.ListState
	selected        []int // generation numbers in selection order
	comparison      *deploy.Comparison
	compareRevision uint64
	commitMsg       string
	splitPct        float32
	restoreOpen     bool
	restoreHash     string
	restoreErr      error
}

var deployTabs = []struct{ id, path string }{
	{"current", "/deploy"},
	{"pending", "/deploy/pending"},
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
func (s *Shell) pageDeploy(c *ui.Context, tab string) {
	s.deploy.tab = tab
	// 无仓库时部署页就是首启引导：创建新仓库或打开已有的。
	overview := s.src.Overview()
	if overview.RepoPath == "" {
		s.pageFirstRun(c)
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
	ui.Column(c).Fill().Padding(pagePadding, pagePadding, 0, pagePadding).Gap(cardGap).Children(func() {
		ui.Tabs(c, &chosen, labels...).OnChange(func() {
			s.router.Push(deployTabPath(deployTabs[chosen].id))
		})
		switch tab {
		case "pending":
			s.tabPending(c)
		case "history":
			s.tabHistory(c)
		case "channels":
			s.tabChannels(c)
		case "maintenance":
			s.tabMaintenance(c, overview)
		default:
			s.tabCurrent(c, overview)
		}
	})
}

// tabCurrent: the hero card, four stat tiles, recent jobs.
func (s *Shell) tabCurrent(c *ui.Context, ov Overview) {
	t := c.Theme()
	now := time.Now()
	ui.Scroll(c).Fill().Children(func() {
		ui.Column(c).FillWidth().Gap(cardGap).Children(func() {
			s.issuesCard(c)
			card(c, "", "", func() {
				ui.Row(c).FillWidth().AlignItems(ui.Center).Justify(ui.SpaceBetween).Gap(20).Children(func() {
					ui.Column(c).Gap(4).Children(func() {
						ui.Text(c, locales.SystemGeneration(ov.SystemNumber)).FontSize(26).Bold()
						ui.Text(c, ov.SystemTime.Format("2006-01-02 15:04")).FontSize(13).TextColor(t.TextMuted)
						if ov.SystemLabel != "" {
							ui.Text(c, ov.SystemLabel).FontSize(13).TextColor(t.TextMuted).SingleLine()
						}
						ui.Text(c, locales.HomeGeneration(ov.HomeNumber)).FontSize(13)
					})
					ui.Column(c).Gap(8).AlignItems(ui.End).Children(func() {
						if filledButton(c, locales.ActionApply()).FontSize(15).Padding(10, 22, 10, 22).Clicked() {
							s.apply()
						}
						ui.Text(c, locales.ApplyHint(ov.PendingCount)).FontSize(12).TextColor(t.TextMuted)
						if tonalButton(c, locales.ActionApplyHome()).Clicked() {
							s.applyHome()
						}
					})
				})
			})
			ui.Row(c).FillWidth().Gap(12).AlignItems(ui.Stretch).Children(func() {
				lockNote := ""
				if ov.ChannelLocked != "" {
					lockNote = locales.ChannelLockedIn(ov.ChannelLocked)
				}
				statTile(c, iconGit(c), locales.TileChannels(), orDefault(ov.ChannelCurrent, "…"), lockNote)
				statTile(c, iconDisk(c), locales.TileStore(), bytesString(ov.FreeBytes), locales.TileStoreNote())
				statTile(c, iconFiles(c), locales.TileRepo(), ov.RepoBranch, locales.RepoState(ov.Uncommitted))
				statTile(c, iconLock(c), locales.TileElevation(), locales.ElevationName(s.src.Settings().Elevation), locales.TileElevationNote())
			})
			sectionTitle(c, locales.SectionRecentJobs())
			if len(ov.Jobs) == 0 {
				card(c, "", "", func() { desc(c, locales.NoJobs()) })
			}
			for _, j := range ov.Jobs {
				card(c, j.Title, relativeTime(j.When, now), func() {
					ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
						switch j.State {
						case "done":
							chip(c, locales.JobDone(), "ok")
						case "failed":
							chip(c, locales.JobFailed(), "danger")
						case "running":
							chip(c, locales.JobRunning(), "accent")
						default:
							chip(c, locales.JobCancelled(), "")
						}
						ui.Text(c, j.Detail).FontSize(13).TextColor(t.TextMuted).SingleLine()
					})
				})
			}
			ui.Column(c).Height(20)
		})
	})
}

// issuesCard 列出模型加载时发现的问题（坏说明书、gitignore 建议等）。
// 没有问题时不渲染。
func (s *Shell) issuesCard(c *ui.Context) {
	issues := s.src.Issues()
	if len(issues) == 0 {
		return
	}
	t := c.Theme()
	card(c, locales.IssuesTitle(itoa(len(issues))), "", func() {
		for _, iss := range issues {
			ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(10).Padding(3, 0, 3, 0).Children(func() {
				ui.Icon(c, iconAlert(c)).FontSize(14).TextColor(t.Warning)
				ui.Column(c).Grow(1).Gap(1).Children(func() {
					ui.Text(c, iss.Message).FontSize(13).Wrap()
					loc := iss.File
					if iss.Line > 0 {
						loc = locales.IssueLocation(iss.File, itoa(iss.Line))
					}
					ui.Text(c, loc).FontSize(11).TextColor(t.TextMuted).SingleLine()
				})
			})
		}
	})
}

// tabPending: config diff on the left, Git on the right.
func (s *Shell) tabPending(c *ui.Context) {
	changes := s.src.Changes()
	pending := s.src.Pending()
	ui.Row(c).Fill().AlignItems(ui.Stretch).Gap(cardGap).Children(func() {
		ui.Column(c).Grow(3).FillHeight().Children(func() {
			cardFill(c, locales.SectionConfigDiff(), locales.ConfigDiffHint(), func() {
				pair := pending.System
				if pending.Home.New.Path != "" {
					ui.Tabs(c, &s.deploy.pendingLayer, locales.LayerName("system"), locales.LayerName("home"))
					if s.deploy.pendingLayer == 1 {
						pair = pending.Home
					}
				} else {
					s.deploy.pendingLayer = 0
				}
				s.diffView(c, pair)
			})
		})
		ui.Column(c).Grow(2).FillHeight().Gap(12).Children(func() {
			card(c, locales.SectionGit(), locales.GitHint(), func() {
				ui.Column(c).FillWidth().Gap(6).Children(func() {
					if len(changes) == 0 {
						desc(c, locales.GitClean())
					}
					for _, ch := range changes {
						ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
							if ch.Staged {
								chip(c, locales.GitStaged(), "ok")
							} else if ch.Unstaged {
								chip(c, locales.GitUnstaged(), "warn")
							} else {
								chip(c, locales.GitUntracked(), "")
							}
							ui.Text(c, ch.Path).Grow(1).SingleLine()
							ui.Text(c, ch.Summary).FontSize(12).TextColor(c.Theme().TextMuted)
						})
					}
					ui.Divider(c)
					ui.TextInput(c, &s.deploy.commitMsg).FillWidth()
					ui.Row(c).Gap(8).Children(func() {
						if filledButton(c, locales.ActionCommit()).Disabled(len(changes) == 0).Clicked() {
							s.commit()
						}
						if dangerTextButton(c, locales.ActionDiscard()).Disabled(len(changes) == 0).Clicked() {
							s.discard()
						}
					})
				})
			})
			card(c, "", "", func() {
				desc(c, locales.PendingExplain())
			})
		})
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
	win := mygo.FocusedWindow()
	if win == nil {
		return
	}
	from, to := s.deploy.selected[0], s.deploy.selected[1]
	revision := s.deploy.compareRevision
	go func() {
		pair, err := s.src.CompareGenerations(layer, from, to)
		win.Update(func() {
			if s.deploy.compareRevision != revision {
				return
			}
			if err != nil {
				s.eventErr = err
				return
			}
			s.deploy.comparison = &pair
		})
	}()
}

// tabHistory: two layers, a table, compare and roll back.
func (s *Shell) tabHistory(c *ui.Context) {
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
	ui.Scroll(c).Fill().Children(func() {
		ui.Column(c).Grow(1).FillWidth().Gap(12).Children(func() {
			s.editHistoryCard(c)
			ui.Row(c).AlignItems(ui.Center).Gap(12).Children(func() {
				ui.Tabs(c, &s.deploy.historyLayer, locales.LayerName("system"), locales.LayerName("home")).OnChange(func() { s.deploy.clearHistorySelection() })
				ui.Row(c).Grow(1)
				if tonalButton(c, locales.ActionCompare()).Disabled(len(s.deploy.selected) != 2).Clicked() {
					s.compare(layer)
				}
				canSwitch := len(s.deploy.selected) == 1 && slices.ContainsFunc(rows, func(row HistoryRow) bool { return row.Number == s.deploy.selected[0] && !row.Current })
				if tonalButton(c, locales.ActionRollback()).Disabled(!canSwitch).Clicked() {
					s.rollback(layer, s.deploy.selected[0])
				}
			})
			if len(rows) == 0 {
				emptyState(c, iconClock(c), locales.NoGenerations(), "")
				return
			}
			ui.Table(c, &s.deploy.history, cols, len(rows), func(row, col int) {
				r := rows[row]
				switch col {
				case 0:
					ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
						checked := slices.Contains(s.deploy.selected, r.Number)
						ui.Checkbox(c, &checked, itoa(r.Number)).Disabled(!checked && len(s.deploy.selected) >= 2).OnClick(func() {
							s.deploy.toggleGeneration(r.Number)
						})
						if r.Current {
							chip(c, locales.GenCurrent(), "accent")
						}
					})
				case 1:
					ui.Text(c, r.Time.Format("2006-01-02 15:04:05"))
				case 2:
					ui.Text(c, r.Label).SingleLine()
				case 3:
					ui.Text(c, r.Channels).FontSize(12).TextColor(c.Theme().TextMuted).SingleLine()
				}
			}).FillWidth().MinHeight(160)
			if pair := s.deploy.comparison; pair != nil {
				ui.Box(c).FillWidth().Height(360).Children(func() {
					s.diffView(c, *pair)
				})
			}
			desc(c, locales.HistoryHint())
		})
	})
}

// editHistoryCard 是编辑历史区：快照链逐条列出，每条可恢复。
// 恢复走确认框；恢复本身入链，误恢复可以再恢复回来。
func (s *Shell) editHistoryCard(c *ui.Context) {
	t := c.Theme()
	snaps, err := s.src.Snapshots()
	sectionTitle(c, locales.SectionEditHistory())
	desc(c, locales.EditHistoryHint())
	if err != nil {
		card(c, "", "", func() {
			ui.Text(c, locales.EditHistoryError()+": "+err.Error()).FontSize(13).TextColor(t.TextMuted)
		})
		return
	}
	if s.deploy.restoreErr != nil {
		card(c, "", "", func() {
			ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
				ui.Column(c).Grow(1).MinWidth(0).Children(func() {
					ui.Text(c, s.deploy.restoreErr.Error()).FontSize(13).TextColor(t.Danger).Wrap()
				})
				if textButton(c, "×").Clicked() {
					s.deploy.restoreErr = nil
				}
			})
		})
	}
	if len(snaps) == 0 {
		emptyState(c, iconClock(c), locales.NoEditHistory(), locales.NoEditHistoryHint())
		return
	}
	const shown = 50
	count := len(snaps)
	if count > shown {
		count = shown
	}
	card(c, "", "", func() {
		ui.Column(c).FillWidth().Children(func() {
			for i := 0; i < count; i++ {
				sn := snaps[i]
				hash := sn.Hash
				ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(12).Padding(6, 4, 6, 4).Children(func() {
					ui.Text(c, sn.When.Format("01-02 15:04")).FontSize(12).TextColor(t.TextMuted).Width(90)
					ui.Column(c).Grow(1).MinWidth(0).Children(func() {
						ui.Text(c, sn.Subject).FontSize(13).SingleLine()
					})
					if tonalButton(c, locales.ActionRestore()).Clicked() {
						s.deploy.restoreHash = hash
						s.deploy.restoreOpen = true
					}
				})
				if i < count-1 {
					ui.Divider(c)
				}
			}
		})
	})
	if len(snaps) > shown {
		desc(c, itoa(len(snaps)-shown)+" 条更早的记录未显示")
	}
}

// tabChannels: the channels table and the two actions.
func (s *Shell) channelDirectory(c *ui.Context) {
	state := &s.deploy.channels
	card(c, locales.DiscoverChannels(), "", func() {
		ui.Row(c).FillWidth().AlignItems(ui.Center).Gap(8).Children(func() {
			input := ui.TextInput(c, &state.query).Grow(1)
			query := strings.TrimSpace(state.query)
			disabled := state.busy || query == ""
			search := tonalButton(c, locales.ActionSearch()).Disabled(disabled)
			if state.busy {
				ui.Spinner(c)
			}
			if (input.Submitted() || search.Clicked()) && !disabled {
				win := mygo.FocusedWindow()
				if win != nil {
					state.submitted, state.busy, state.matches, state.err = query, true, nil, nil
					go func() {
						hits, err := s.src.FindChannels(query)
						win.Update(func() { state.matches, state.err, state.busy = hits, err, false })
					}()
				}
			}
		})
		if state.busy || state.submitted == "" || state.submitted != strings.TrimSpace(state.query) {
			return
		}
		if state.err != nil {
			desc(c, state.err.Error())
			return
		}
		if len(state.matches) == 0 {
			desc(c, locales.ChannelSearchEmpty())
			return
		}
		for _, hit := range state.matches {
			ui.Row(c).FillWidth().Gap(8).AlignItems(ui.Center).Children(func() {
				ui.Column(c).Grow(1).Children(func() {
					ui.Text(c, hit.Name).Bold()
					desc(c, hit.URL+"  "+hit.Branch)
					desc(c, locales.KindName("packages")+" "+fmtInt(hit.PackagesCount)+" · "+locales.KindName("services")+" "+fmtInt(hit.ServicesCount))
				})
				if s.src.HasChannel(hit.Name) {
					chip(c, locales.CatalogAdded(), "ok")
				} else if filledButton(c, locales.ActionAdd()).Disabled(hit.SubscriptionSnippet == "").Clicked() {
					if a := s.act(); a != nil {
						s.runOrReport(a.AddChannel(hit.SubscriptionSnippet))
					}
				}
			})
		}
	})
}

func (s *Shell) tabChannels(c *ui.Context) {
	rows := s.src.Channels()
	cols := []ui.TableColumn{{Title: locales.ColName(), Width: 140}, {Title: locales.ColUrl()}, {Title: locales.ColBranch(), Width: 110}, {Title: locales.ColCommit(), Width: 110}}
	ui.Scroll(c).Fill().Children(func() {
		ui.Column(c).FillWidth().Gap(cardGap).Children(func() {
			ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
				if filledButton(c, locales.ActionPull()).Clicked() {
					s.pull()
				}
				if tonalButton(c, locales.ActionLockChannels()).Clicked() {
					s.lockChannels()
				}
				ui.Row(c).Grow(1)
				desc(c, locales.ChannelsHint())
			})
			s.channelDirectory(c)
			if len(rows) == 0 {
				emptyState(c, iconRadio(c), locales.NoChannels(), locales.NoChannelsHint())
				return
			}
			card(c, "", "", func() {
				ui.Table(c, &ui.ListState{}, cols, len(rows), func(row, col int) {
					r := rows[row]
					switch col {
					case 0:
						ui.Text(c, r.Name).Bold()
					case 1:
						ui.Text(c, r.URL).FontSize(12).SingleLine()
					case 2:
						ui.Text(c, r.Branch)
					case 3:
						ui.Text(c, r.Commit).FontSize(12)
					}
				}).FillWidth().Height(float32(min(48+40*len(rows), 480)))
			})
		})
	})
}

// tabMaintenance: generations pruning and garbage collection.
func (s *Shell) tabMaintenance(c *ui.Context, ov Overview) {
	card(c, locales.SectionStore(), "", func() {
		ui.Row(c).FillWidth().AlignItems(ui.Center).Justify(ui.SpaceBetween).Children(func() {
			ui.Column(c).Gap(4).Children(func() {
				ui.Text(c, bytesString(ov.FreeBytes)).FontSize(24).Bold()
				desc(c, locales.StoreFree())
			})
			if filledButton(c, locales.ActionGC()).Clicked() {
				s.gc()
			}
		})
	})
	card(c, locales.SectionGenerations(), locales.PruneHint(), func() {
		ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
			if tonalButton(c, locales.ActionPrune()).Clicked() {
				s.prune()
			}
			if textButton(c, locales.ActionLocateUpdate()).Clicked() {
				s.locateUpdate()
			}
		})
	})
	card(c, locales.SectionFormat(), locales.FormatHint(), func() {
		ui.Row(c).AlignItems(ui.Center).Gap(8).Children(func() {
			if tonalButton(c, locales.ActionFormatAll()).Clicked() {
				s.formatAllOpen = true
			}
		})
	})
}

func itoa(n int) string {
	return fmtInt(n)
}
