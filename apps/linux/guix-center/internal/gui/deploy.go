// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"slices"
	"strings"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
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
	seq       uint64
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
	// chanRemoveOpen/chanRemoveName 是频道移除确认框：无快照链可撤销时
	// 先确认再从 channels.scm 删除声明。
	chanRemoveOpen *ui.Signal[bool]
	chanRemoveName string
	pruneOpen      *ui.Signal[bool]
	applyOpen      *ui.Signal[bool]
	applyHome      bool              // 确认后仅应用 Home
	applyEmbedded  bool              // 仅应用 Home 而 Home 内嵌在系统配置里：没有单独的待应用摘要
	applySem       []config.SemEntry // 打开确认框时算好的语义摘要
	// editHistoryExpanded 控制编辑历史卡片是否展开全部快照：默认折叠只显示
	// 最近 5 条，让下方「已部署世代」首屏可见。
	editHistoryExpanded *ui.Signal[bool]
}

func newDeployState() deployState {
	return deployState{
		tab:            "current",
		channels:       channelSearch{query: ui.NewSignal(""), busy: ui.NewSignal(false)},
		rev:            ui.NewSignal(0),
		historyLayer:   ui.NewSignal(0),
		splitPct:       ui.NewSignal(0.5),
		restoreOpen:    ui.NewSignal(false),
		chanRemoveOpen: ui.NewSignal(false),
		pruneOpen:      ui.NewSignal(false),
		applyOpen:      ui.NewSignal(false),

		editHistoryExpanded: ui.NewSignal(false),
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

// pageDeploy draws the tab bar and the chosen tab (used directly in unit tests).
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

// pageDeployRoute 是带嵌套路由的部署页布局：页眉与胶囊标签栏常驻不重挂，
// 切换子标签时只有内层内容区淡入过渡，彻底消除整页闪烁。
func (s *Shell) pageDeployRoute(r *ui.Route) {
	ui.Show(func() bool {
		_ = s.srcRev.Get()
		return s.src.Overview().RepoPath == ""
	}, func() {
		s.pageFirstRun()
	}, func() {
		ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(pagePadding, pagePadding, space0, pagePadding), style.Gap(cardGap)).Children(func() {
			pageHeader(locales.NavDeploy(), "", nil)
			s.deployTabBar(nil)
			r.View(func(sub *ui.Route) {
				switch {
				case sub.Match("/history"):
					sub.Title(locales.TabHistory())
					s.deploy.tab = "history"
					s.tabHistory()
				case sub.Match("/channels"):
					sub.Title(locales.TabChannels())
					s.deploy.tab = "channels"
					s.tabChannels()
				case sub.Match("/maintenance"):
					sub.Title(locales.TabMaintenance())
					s.deploy.tab = "maintenance"
					s.tabMaintenance()
				default:
					sub.Title(locales.NavDeploy())
					s.deploy.tab = "current"
					s.tabCurrent()
				}
			})
		})
	})
}

// deployTabBar 渲染 MD3E 分段胶囊标签栏；activeTab 为 nil 时直接跟随 router.Path()。
func (s *Shell) deployTabBar(activeTab *ui.Signal[string]) {
	ui.Row().Role(ui.RoleTabList).Style(
		style.Align(style.Center),
		style.AlignSelf(style.Start),
		style.Gap(gapAtom),
		style.Padding(padControlY),
		style.Radius(buttonPillRadius),
		style.Background(fillWell),
	).Children(func() {
		for _, item := range deployTabs {
			t := item
			label := locales.TabName(t.id)
			isActive := func() bool {
				if activeTab != nil {
					return activeTab.Get() == t.id
				}
				p := s.router.Path()
				if t.id == "current" {
					return p == "/deploy" || p == "/"
				}
				return p == t.path
			}
			btn := ui.ButtonBase().Role(ui.RoleTab).Label(label).AccessSelected(isActive).Style(
				style.Padding(padControlY, padPrimaryX),
				style.MinHeight(minHeightControl),
				style.Radius(buttonPillRadius),
				style.BorderWidth(borderNone),
				style.BorderColor(style.Transparent),
				style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
				style.Dynamic(func() style.Attr {
					if isActive() {
						return style.Of(
							style.Background(palSecondaryContainer),
							style.Hover(style.Background(stateSelected)),
						)
					}
					return style.Of(
						style.Background(style.Transparent),
						style.Hover(style.Background(stateHover)),
					)
				}),
				ui.Animate(trNav),
			).OnClick(func() {
				if activeTab != nil {
					activeTab.Set(t.id)
				}
				if s.router.Path() != t.path {
					s.router.Push(t.path)
				}
			})
			btn.Children(func() {
				ui.Text(label).Style(
					textStyleBodyMedium(),
					style.NoWrap(true),
					style.TextColor(func() style.Color {
						if isActive() {
							return palOnSecondaryContainer()
						}
						return textSecondary()
					}),
				)
			})
		}
	})
}

// pageDeployTabs 是有仓库时的部署页（供非路由测试直接挂载）。
func (s *Shell) pageDeployTabs(tab string) {
	activeTab := ui.NewSignal(tab)
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Padding(pagePadding, pagePadding, space0, pagePadding), style.Gap(cardGap)).Children(func() {
		pageHeader(locales.NavDeploy(), "", nil)
		s.deployTabBar(activeTab)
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
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Dynamic(func() {
			_ = s.srcRev.Get()
			ov := s.src.Overview()
			now := time.Now()
			ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
				s.issuesCard()
				s.deployIntentBanner(ov)
				card("", "", func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween), style.Gap(sectionGap)).Children(func() {
						ui.Column().Style(style.Gap(gapAtom)).Children(func() {
							// 没读到世代时标题与时间都说清状态，不让用户看到「第 0 代」与 0001 年。
							title := locales.SystemGeneration(ov.SystemNumber)
							if ov.SystemNumber == 0 {
								title = "尚未部署系统世代"
							}
							ui.Text(title).Style(textStyleDisplay())
							timeText := ov.SystemTime.Format("2006-01-02 15:04")
							if ov.SystemTime.IsZero() {
								timeText = "尚未检测到已部署世代时间"
							}
							ui.Text(timeText).Style(textStyleBody(), style.TextColor(textSecondary))
							if ov.SystemLabel != "" {
								ui.Text(ov.SystemLabel).Style(textStyleBody(), style.TextColor(textSecondary), style.SingleLine(true))
							}
							ui.Text(locales.HomeGeneration(ov.HomeNumber)).Style(textStyleBody())
						})
						ui.Column().Style(style.Gap(gapTight), style.Align(style.End)).Children(func() {
							filledButton(locales.ActionApply()).Style(style.Padding(padInset, pagePadding)).OnClick(func() {
								s.openApply(false)
							})
							ui.Text(locales.ApplyHint(ov.PendingCount)).Style(textStyleLabelMuted())
							tonalButton(locales.ActionApplyHome()).OnClick(func() {
								s.openApply(true)
							})
						})
					})
					if ov.PendingCount > 0 {
						s.pendingPreview()
					}
				})
				// 轻量 3 项摘要条：降权为紧凑单行横向信息条，绝不与上方 Hero 抢视觉权重。
				ui.Row().Style(style.Width(style.Fill), style.Wrap(true), style.Gap(gapTight), style.Align(style.Stretch)).Children(func() {
					lockNote := ""
					if ov.ChannelLocked != "" {
						lockNote = locales.ChannelLockedIn(ov.ChannelLocked)
					}
					compactSummaryTile(iconGit(), locales.TileChannels(), orDefault(ov.ChannelCurrent, "…"), lockNote, func() {
						s.navigateTo("/deploy/channels")
					})
					compactSummaryTile(iconDisk(), locales.TileStore(), bytesString(ov.FreeBytes), locales.TileStoreNote(), func() {
						s.navigateTo("/deploy/maintenance")
					})
					compactSummaryTile(iconFiles(), locales.TileRepo(), orDefault(ov.RepoBranch, "—"), locales.RepoState(ov.Uncommitted), func() {
						s.navigateTo("/config/files")
					})
				})
				if len(ov.Jobs) == 0 {
					card(locales.SectionRecentJobs(), "", func() { desc(locales.NoJobs()) })
				} else {
					listCard(locales.SectionRecentJobs(), "", func() {
						for i, j := range ov.Jobs {
							listRow(i == len(ov.Jobs)-1, func() {
								// 例外专属徽标：常态「完成」仅轻勾图标，仅「失败/运行中」挂语义胶囊。
								switch j.State {
								case "done":
									ui.Icon(iconCheck()).Style(iconSize(iconSM), style.TextColor(textSuccess))
								case "failed":
									chip(locales.JobFailed(), "danger")
								case "running":
									chip(locales.JobRunning(), "accent")
								default:
									ui.Icon(iconClock()).Style(iconSize(iconSM), style.TextColor(textSecondary))
								}
								ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(space0)).Children(func() {
									ui.Text(j.Title).Style(textStyleBodyMedium(), style.SingleLine(true))
									if j.Detail != "" {
										ui.Text(j.Detail).Style(textStyleCaption(), style.SingleLine(true))
									}
								})
								ts := ui.Text(relativeTime(j.When, now)).Style(textStyleCaption(), tabularNums(), style.NoWrap(true))
								if !j.When.IsZero() {
									ts.Tooltip(j.When.Format("2006-01-02 15:04:05"))
								}
							})
						}
					})
				}
				ui.Column().Style(style.Height(pagePadding))
			})
		})
	})
}

// deployIntentBanner 按仓库健康度挑出最重要的一条下一步引导，放在 Hero 卡
// 上方：频道锁漂移最急，其次是已生效但未提交的改动；一切就绪时只给一行
// 克制的快捷意图（添加软件、管理服务、检查频道）。
func (s *Shell) deployIntentBanner(ov Overview) {
	switch {
	case ov.GuixRevisionDiffers:
		inlineBanner("warn", "频道锁与运行世代不一致", "当前运行世代与 channel.lock 提交不一致，搜索目录以锁定版本为准。", "前往频道页", func() {
			s.navigateTo("/deploy/channels")
		}, nil)
	case ov.Uncommitted > 0 && ov.PendingCount == 0:
		inlineBanner("accent", "有未提交的配置改动", "配置已生效到系统，但有 "+itoa(ov.Uncommitted)+" 个文件尚未保存到 Git 历史。", "去暂存并提交", func() {
			s.navigateTo("/config/files")
		}, nil)
	case ov.PendingCount == 0 && ov.Uncommitted == 0:
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(segGap), style.Padding(space0, gapAtom)).Children(func() {
			ui.Text("配置已全部应用并保存").Style(textStyleLabelMuted(), style.Padding(space0, gapTight, space0, gapAtom))
			iconTextButton(iconBox, "添加软件", func() { s.navigateTo("/config/software") })
			iconTextButton(iconServer, "管理服务", func() { s.navigateTo("/config/services") })
			iconTextButton(iconRadio, "检查频道", func() { s.navigateTo("/deploy/channels") })
		})
	}
}

// pendingPreview 在 Hero 卡内嵌入本次应用的语义变更摘要：System 与 Home
// 两层的条目合并后最多 4 条，经 semCache 只在文本变化时重算；用户不跳转
// 就能判断这次部署改了什么，完整差异在文件页。
func (s *Shell) pendingPreview() {
	pending := s.src.Pending()
	var entries []config.SemEntry
	seen := map[string]bool{}
	for _, layer := range []struct {
		scope string
		pair  deploy.Comparison
	}{{"system", pending.System}, {"home", pending.Home}} {
		if layer.pair.New.Text != "" {
			for _, e := range semCacheOf(&s.semCache, layer.scope, layer.pair.Old.Text, layer.pair.New.Text) {
				// 系统配置内嵌 Home 时同一项 Home 变更会同时出现在两层
				// 的语义摘要里；预览按语义身份去重，不把一项算成两项。
				key := string(e.Kind) + "\x00" + e.Key + "\x00" + fmtInt(int(e.Change))
				if seen[key] {
					continue
				}
				seen[key] = true
				entries = append(entries, e)
			}
		}
	}
	if len(entries) == 0 {
		return
	}
	ui.Column().Style(style.Width(style.Fill), style.Padding(padInset, cardPadding), style.Radius(wellRadius), style.Background(fillWell), style.Gap(gapTight)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
			ui.Text("本次应用将更改").Style(textStyleBodyMedium(), style.FontWeight(style.Semibold))
			textButton("查看完整差异").OnClick(func() { s.navigateTo("/config/files") })
		})
		s.semSummaryLines(entries, 4, nil)
	})
}

// compactSummaryTile 是部署总览页的轻量辅助摘要条项：紧凑单行、次级字重，
// 提供快速跳转与关键数值，但不以 20px Bold 大白卡与主 Hero 世代争抢第一眼焦点。
func compactSummaryTile(icon *ui.SVG, label, value, note string, onClick func()) {
	btn := ui.ButtonBase().Label(label).Style(
		style.Grow(1),
		style.MinWidth(200),
		style.Padding(padInset, padRowX),
		style.Radius(tileRadius),
		style.Background(fillCard),
		style.Overflow(style.Clip),
		style.Hover(style.Background(stateHover)),
		style.Pressed(style.Background(statePressed), style.Scale(0.99)),
		ui.Animate(trButton),
	).OnClick(onClick)
	btn.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(cardGap)).Children(func() {
			if icon != nil {
				ui.Icon(icon).Style(iconSize(iconSM), style.TextColor(textSecondary))
			}
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(space0)).Children(func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					ui.Text(label).Style(textStyleCaption(), style.NoWrap(true))
					ui.Text(value).Style(textStyleBodyMedium(), tabularNums(), style.SingleLine(true))
				})
				if note != "" {
					ui.Text(note).Style(textStyleCaption(), style.SingleLine(true), style.Ellipsis("…"))
				}
			})
			ui.Icon(iconChevronRight()).Style(iconSize(iconSM), style.TextColor(textDisabled))
		})
	})
}

// compactChannelURL 剥离 https:// 与 .git 后缀，让来源列退为简洁易扫的次级信息。
func compactChannelURL(raw string) string {
	s := strings.TrimPrefix(strings.TrimPrefix(raw, "https://"), "http://")
	return strings.TrimSuffix(s, ".git")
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
			ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(padControlY, space0)).Children(func() {
				ui.Icon(iconAlert()).Style(iconSize(iconSM), style.TextColor(textWarn))
				ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(space0)).Children(func() {
					ui.Text(issue.Message).Style(textStyleBody())
					loc := issue.File
					if issue.Line > 0 {
						loc = locales.IssueLocation(issue.File, itoa(issue.Line))
					}
					ui.Text(loc).Style(textStyleCaption(), style.SingleLine(true))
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
			card("已部署世代", "", func() {
				ui.Column().Style(style.Width(style.Fill), style.Gap(gapHeading)).Children(func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(cardGap)).Children(func() {
						ui.Row().Role(ui.RoleTabList).Style(
							style.Align(style.Center),
							style.Gap(gapAtom),
							style.Padding(padControlY),
							style.Radius(pillRadius),
							style.Background(fillWell),
						).Children(func() {
							for idx, lbl := range []string{locales.LayerName("system"), locales.LayerName("home")} {
								i, label := idx, lbl
								active := func() bool { return s.deploy.historyLayer.Get() == i }
								btn := ui.ButtonBase().Role(ui.RoleTab).Label(label).AccessSelected(active).Style(
									style.MinHeight(minHeightControl),
									style.Padding(padControlY, padPrimaryX),
									style.Radius(pillRadius),
									style.Background(func() style.Color {
										if active() {
											return palSecondaryContainer()
										}
										return style.Transparent
									}),
									style.Hover(style.Background(stateHover)),
									style.Pressed(style.Radius(pressRadius), style.Scale(0.97)),
									ui.Animate(trButton),
								).OnClick(func() {
									if s.deploy.historyLayer.Peek() == i {
										return
									}
									s.deploy.historyLayer.Set(i)
									s.deploy.clearHistorySelection()
								})
								btn.Children(func() {
									ui.Text(label).Style(
										textStyleLabel(),
										style.NoWrap(true),
										style.FontWeight(style.Medium),
										style.TextColor(func() style.Color {
											if active() {
												return palOnSecondaryContainer()
											}
											return textSecondary()
										}),
									)
								})
							}
						})
						ui.Row().Style(style.Grow(1))
						// 两个按钮的可用性只看选中项与当前层：随 rev 与 srcRev 重建；
						// 禁用时 Tooltip 说明激活条件。
						ui.Dynamic(func() {
							_ = s.deploy.rev.Get()
							_ = s.srcRev.Get()
							layer := s.historyLayer()
							rows := s.src.History(layer)
							tonalButton(locales.ActionCompare()).Tooltip("勾选 2 个世代后可对比配置与频道差异").Disabled(len(s.deploy.selected) != 2).OnClick(func() {
								s.compare(layer)
							})
							canSwitch := len(s.deploy.selected) == 1 && slices.ContainsFunc(rows, func(row HistoryRow) bool { return row.Number == s.deploy.selected[0] && !row.Current })
							tonalButton(locales.ActionRollback()).Tooltip("勾选 1 个非当前运行的世代后可回滚").Disabled(!canSwitch).OnClick(func() {
								s.rollback(layer, s.deploy.selected[0])
							})
						})
					})
					// 勾选提示随选中项重建，说明此刻能做什么。
					ui.Dynamic(func() {
						_ = s.deploy.rev.Get()
						_ = s.srcRev.Get()
						ui.Text(generationSelectionHint(s.deploy.selected, s.src.History(s.historyLayer()))).Style(textStyleLabelMuted(), style.SingleLine(true))
					})
				})
				// 表格与对比区随数据源、选中项与层重建；行里的勾选框绑的是
				// deployState 里的持久信号，重建不丢勾选。
				ui.Dynamic(func() {
					_ = s.srcRev.Get()
					_ = s.deploy.rev.Get()
					rows := s.src.History(s.historyLayer())
					if len(rows) == 0 {
						emptyStateAction(iconClock(), locales.NoGenerations(), "部署后这里会列出每个世代，可回滚或对比。", "前往应用部署", func() { s.navigateTo("/deploy") }, "", nil)
						return
					}
					cols := []ui.TableColumn{{Title: locales.ColNumber(), Width: 140}, {Title: locales.ColTime(), Width: 190}, {Title: locales.ColLabel(), Width: 260}, {Title: locales.ColChannels()}}
					ui.Table(rows, func(r HistoryRow) int { return r.Number }, cols, func(r HistoryRow, col int) {
						switch col {
						case 0:
							ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
								checked := slices.Contains(s.deploy.selected, r.Number)
								ui.Checkbox(s.deploy.checkSignal(r.Number), itoa(r.Number)).
									Disabled(!checked && len(s.deploy.selected) >= 2).
									OnChange(func() { s.deploy.toggleGeneration(r.Number) })
								if r.Current {
									chip(locales.GenCurrent(), "accent")
								}
							})
						case 1:
							ui.Text(r.Time.Format("2006-01-02 15:04")).Tooltip(r.Time.Format("2006-01-02 15:04:05")).Style(tabularNums())
						case 2:
							ui.Text(r.Label).Style(style.SingleLine(true))
						case 3:
							ui.Text(r.Channels).Style(textStyleLabelMuted(), style.SingleLine(true))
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

// generationSelectionHint 按当前勾选的世代说明此刻能做什么：回滚要恰好
// 一个非当前代，对比要两个；当前运行代不可回滚。
func generationSelectionHint(selected []int, rows []HistoryRow) string {
	switch len(selected) {
	case 0:
		return "勾选 1 个历史世代可回滚，勾选 2 个世代可对比配置差异"
	case 1:
		if slices.ContainsFunc(rows, func(r HistoryRow) bool { return r.Number == selected[0] && r.Current }) {
			return "当前运行世代不可回滚，再勾选 1 个世代即可对比"
		}
		return "已选世代 #" + itoa(selected[0]) + "：可点击回滚，或再勾选 1 个世代对比"
	default:
		return "已选世代 #" + itoa(selected[0]) + " 与 #" + itoa(selected[1]) + "：点击「对比」查看配置与频道差异"
	}
}

// editHistoryCollapsed 是编辑历史卡片默认展开的快照条数：再多就把
// 下方的「已部署世代」挤出首屏，其余收进「展开全部」。
const editHistoryCollapsed = 5

// editHistoryCard 是编辑历史区：快照链逐条列出，默认只显示最近几条，
// 卡片底部可展开全部。恢复走 restoreDirectOrConfirm：有快照链时直接
// 恢复并给撤销 Toast（恢复自身入链，误恢复可再恢复），否则确认框。
func (s *Shell) editHistoryCard() {
	ui.Dynamic(func() {
		_ = s.historyRev.Get()
		_ = s.deploy.rev.Get()
		expanded := s.deploy.editHistoryExpanded.Get()
		snaps, err := s.src.Snapshots()
		if err != nil {
			card(locales.SectionEditHistory(), locales.EditHistoryHint(), func() {
				ui.Text(locales.EditHistoryError()+": "+err.Error()).Style(textStyleBody(), style.TextColor(textSecondary))
			})
			return
		}
		if s.deploy.restoreErr != nil {
			ui.Row().Style(style.Width(style.Fill), style.Padding(padRowY, padRowX), style.Radius(cardRadius), style.Background(palErrorContainer), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
				ui.Text(s.deploy.restoreErr.Error()).Style(textStyleBody(), style.TextColor(palOnErrorContainer), style.Grow(1))
				textButton("×").OnClick(func() {
					s.deploy.restoreErr = nil
					s.deploy.touch()
				})
			})
		}
		if len(snaps) == 0 {
			card(locales.SectionEditHistory(), locales.EditHistoryHint(), func() {
				emptyStateAction(iconUndo(), locales.NoEditHistoryHint(), "每次在界面上的可视化编辑都会自动记录一条可回溯快照，可随时恢复到任意一版。", "", nil, "", nil)
			})
			return
		}
		foldable := len(snaps) > editHistoryCollapsed
		count := len(snaps)
		if !expanded {
			count = min(count, editHistoryCollapsed)
		}
		listCard(locales.SectionEditHistory(), locales.EditHistoryHint(), func() {
			for i := 0; i < count; i++ {
				sn := snaps[i]
				// 有折叠按钮时每行都画分隔线，按钮自成一行。
				listRow(i == count-1 && !foldable, func() {
					ui.Text(sn.When.Format("01-02 15:04")).Tooltip(sn.When.Format("2006-01-02 15:04:05")).Style(textStyleLabelMuted(), style.Width(92), style.NoShrink(true), tabularNums())
					ui.Text(sn.Subject).Style(textStyleBody(), style.Grow(1), style.MinWidth(0), style.SingleLine(true))
					tonalButton(locales.ActionRestore()).OnClick(func() {
						s.restoreDirectOrConfirm(sn.Hash, sn.Subject)
					})
				})
			}
			if foldable {
				listRow(true, func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center)).Children(func() {
						if expanded {
							textButton("收起快照").OnClick(func() { s.deploy.editHistoryExpanded.Set(false) })
						} else {
							textButton("展开全部 " + itoa(len(snaps)) + " 条快照").OnClick(func() { s.deploy.editHistoryExpanded.Set(true) })
						}
					})
				})
			}
		})
	})
}

// channelDirectory 是无外层卡片的社区频道胶囊搜索栏：静息态与软件/服务页搜索
// 视觉同源，有检索结果时才在下方平滑展开结果列表，把主视觉留给「已配置的频道」。
func (s *Shell) channelDirectory() {
	state := &s.deploy.channels
	ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
		ui.Row().Style(
			style.Width(style.Fill),
			style.Align(style.Center),
			style.Gap(gapTight),
			style.Padding(padControlY, padRowX),
			style.Radius(pillRadius),
			style.Background(fillSearchRest),
			style.Hover(style.Background(stateHover)),
			ui.Animate(trEffect),
		).Children(func() {
			ui.Icon(iconSearch()).Style(iconSize(iconSM), style.TextColor(textSecondary))
			input := ui.TextInput(state.query)
			input.Style(
				style.Grow(1),
				style.MinWidth(0),
				style.MinHeight(minHeightControl),
				style.Background(style.Transparent),
				style.BorderWidth(borderNone),
				style.BorderColor(style.Transparent),
				textStyleBody(),
			)
			input.Placeholder("搜索并添加社区频道，例如 nonguix、rosenthal…")
			onSubmitSafe(input, func() { s.searchChannels() })
			ui.Show(func() bool { return state.busy.Get() }, func() {
				ui.Spinner()
			})
			search := tonalButton(locales.ActionSearch()).Disabled(func() bool {
				return state.busy.Get() || strings.TrimSpace(state.query.Get()) == ""
			})
			search.OnClick(func() { s.searchChannels() })
		})
		// 命中列表仅在搜索或有结果时按需呈现，常态零占位。
		ui.Dynamic(func() {
			_ = s.deploy.rev.Get()
			_ = s.srcRev.Get()
			if state.busy.Get() {
				desc("正在检索在线频道「" + state.submitted + "」…")
				return
			}
			if state.submitted == "" || state.submitted != strings.TrimSpace(state.query.Get()) {
				return
			}
			if state.err != nil {
				inlineBanner("danger", "在线频道检索失败", state.err.Error(), "重试", func() { s.searchChannels() }, nil)
				return
			}
			if len(state.matches) == 0 {
				emptyStateAction(iconRadio(), "未找到匹配的社区频道", "尝试更短的关键词，或清空搜索重新输入。", "清空搜索", func() {
					state.query.Set("")
					state.submitted = ""
					s.deploy.touch()
				}, "", nil)
				return
			}
			listCard("", "", func() {
				for i, hit := range state.matches {
					h := hit
					listRow(i == len(state.matches)-1, func() {
						ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(space0)).Children(func() {
							ui.Text(h.Name).Style(textStyleBodyMedium())
							ui.Text(compactChannelURL(h.URL)+" · "+h.Branch).Tooltip(h.URL).Style(textStyleCaption(), style.SingleLine(true))
							ui.Text(locales.KindName("packages")+" "+fmtInt(h.PackagesCount)+" · "+locales.KindName("services")+" "+fmtInt(h.ServicesCount)).Style(textStyleCaption(), tabularNums())
						})
						if s.src.HasChannel(h.Name) {
							ui.Icon(iconCheck()).Tooltip(locales.CatalogAdded()).Style(iconSize(iconSM), style.TextColor(textSuccess))
						} else {
							tonalButton(locales.ActionAdd()).Disabled(h.SubscriptionSnippet == "").OnClick(func() {
								if a := s.act(); a != nil {
									s.runAsync(func() error { return a.AddChannel(h.SubscriptionSnippet) }, func(err error) {
										if err != nil {
											s.runOrReport(err)
											return
										}
										s.toastInfo("已添加频道 "+h.Name, "")
									})
								}
							})
						}
					})
				}
			})
		})
	})
}

// searchChannels 跑输入框里的查询：busy 驱动旋转图标与按钮的禁用态，
// 命中的落地先改普通字段再 touch。
func (s *Shell) searchChannels() {
	state := &s.deploy.channels
	query := strings.TrimSpace(state.query.Peek())
	if query == "" {
		return
	}
	state.seq++
	seq := state.seq
	state.submitted, state.matches, state.err = query, nil, nil
	state.busy.Set(true)
	s.deploy.touch()
	src := s.src
	updateAfter(func() func() {
		hits, err := src.FindChannels(query)
		return func() {
			if state.seq != seq {
				return
			}
			state.matches, state.err = hits, err
			state.busy.Set(false)
			s.deploy.touch()
		}
	})
}

func (s *Shell) tabChannels() {
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Column().Style(style.Width(style.Fill), style.Gap(cardGap)).Children(func() {
			// 锁定提交与已部署提交脱节的频道让目录搜索与部署看到不同版本：
			// 横条随数据源版本重建，只在此刻给出现成的「锁定」动作。
			ui.Dynamic(func() {
				_ = s.srcRev.Get()
				for _, r := range s.src.Channels() {
					if r.Commit != "" && r.Locked != "" && r.Locked != r.Commit {
						inlineBanner("warn", "频道锁与当前部署不一致", "部分频道锁定提交与当前部署不一致，目录搜索以锁定版本为准。", "锁定当前频道", func() { s.lockChannels() }, nil)
						return
					}
				}
			})
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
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
				}).Tooltip(func() string {
					_ = s.srcRev.Get()
					if s.src.IndexesBuilding() {
						return locales.RefreshCacheBuildingHint()
					}
					return ""
				}).OnClick(func() {
					s.refreshIndexCache()
				})
				ui.Row().Style(style.Grow(1))
				// 仅在勾选频道后按需披露已选数量（渐进披露）。
				ui.Show(func() bool {
					_ = s.deploy.rev.Get()
					return len(s.deploy.chanSel) > 0
				}, func() {
					ui.Text(func() string {
						_ = s.deploy.rev.Get()
						return locales.BatchSelectedHint(itoa(len(s.deploy.chanSel)))
					}).Style(textStyleLabelMuted(), style.SingleLine(true))
				})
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
				cols := []ui.TableColumn{{Title: locales.ColName(), Width: 150}, {Title: locales.ColUrl()}, {Title: locales.ColBranch(), Width: 90}, {Title: locales.ColCommit(), Width: 90}, {Title: locales.ColLocked(), Width: 90}, {Title: locales.ColActions(), Width: 140}}
				card("已配置的频道", "", func() {
					ui.Table(rows, func(r ChannelRow) string { return r.Name }, cols, func(r ChannelRow, col int) {
						// 行首多选框与行内更新决定批量或单个更新的范围；已用 commit
						// 锁死或没有声明的频道浮动更新动不了，控件禁用并用提示说明。
						updatable := r.Declared && !r.Pinned
						switch col {
						case 0:
							ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
								cb := ui.Checkbox(s.deploy.chanCheck(r.Name), r.Name).
									Disabled(!updatable).
									OnChange(func() { s.deploy.toggleChannel(r.Name) })
								if !updatable {
									cb.Tooltip(channelRowLockHint(r))
								}
								if r.Pinned {
									ui.Icon(iconLock()).Tooltip(channelRowLockHint(r)).Style(iconSize(iconXS), style.TextColor(textDisabled))
								}
							})
						case 1:
							ui.Text(compactChannelURL(r.URL)).Tooltip(r.URL).Style(textStyleCaption(), style.SingleLine(true))
						case 2:
							ui.Text(r.Branch).Style(textStyleCaption(), style.SingleLine(true))
						case 3:
							if r.Commit == "" {
								ui.Text("—").Style(textStyleCaption())
							} else {
								ui.Text(r.Commit).Style(textStyleCaption(), tabularNums())
							}
						case 4:
							// 锁定列是索引与部署对齐的版本；与已部署不一致时
							// 标出来——搜索能看到的包以锁定为准，提示用户脱节。
							if r.Locked == "" {
								ui.Text("—").Style(textStyleCaption())
							} else if r.Commit != "" && r.Locked != r.Commit {
								ui.Text(r.Locked).Style(textStyleLabel(), tabularNums(), style.TextColor(textWarn))
							} else {
								ui.Text(r.Locked).Style(textStyleCaption(), tabularNums())
							}
						case 5:
							// 行内动作常态静默灰，悬停点亮主色/警示红，消除满屏红蓝噪音。
							ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
								btn := cardMutedButton(locales.ActionRefresh(), nil, textAccent).Disabled(!updatable).OnClick(func() {
									s.refreshChannel(r.Name)
								})
								if !updatable {
									btn.Tooltip(channelRowLockHint(r))
								}
								remove := cardMutedButton(locales.ActionRemove(), nil, textDanger).Disabled(!r.Declared).OnClick(func() {
									s.removeChannel(r.Name)
								})
								if !r.Declared {
									remove.Tooltip(locales.ChannelUndeclaredRemoveHint())
								}
							})
						}
					}).Style(style.Width(style.Fill), style.Height(float32(min(40+36*len(rows), 420))))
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
				card(locales.SectionStore(), "", func() {
					ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Justify(style.SpaceBetween)).Children(func() {
						ui.Column().Style(style.Gap(gapAtom)).Children(func() {
							ui.Text(bytesString(ov.FreeBytes)).Style(textStyleMetric())
							desc(locales.StoreFree())
						})
						filledButton(locales.ActionGC()).OnClick(func() {
							s.gc()
						})
					})
					desc("回收不再被任何世代引用的构建产物（需要管理员认证）。")
				})
			})
			card(locales.SectionGenerations(), "", func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					tonalButton(locales.ActionPrune()).OnClick(func() {
						s.deploy.pruneOpen.Set(true)
					})
					textButton(locales.ActionLocateUpdate()).OnClick(func() {
						s.locateUpdate()
					})
				})
				desc("删除早于 30 天的旧世代（不可回滚，需要管理员认证）。")
			})
			card(locales.SectionFormat(), "", func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(gapTight)).Children(func() {
					tonalButton(locales.ActionFormatAll()).OnClick(func() {
						if s.canSnapshotUndo() {
							s.formatAll()
							return
						}
						s.formatAllOpen.Set(true)
					})
				})
				desc("按规范格式化全部受管配置并自动留存快照，可随时恢复。")
			})
			ui.Column().Style(style.Height(pagePadding))
		})
	})
}

// openApply 打开应用确认框。语义摘要在打开时从 Pending 的双层文本算出：
// 结构化对比按名字匹配服务、软件包与配置字段，重排与格式化不算变化。
func (s *Shell) openApply(home bool) {
	type pendingSemProvider interface {
		PendingSem() app.PendingSem
	}
	var sems []config.SemEntry
	if sp, ok := s.src.(pendingSemProvider); ok {
		ps := sp.PendingSem()
		if home {
			sems = ps.Home
		} else {
			sems = ps.System
		}
	}
	if len(sems) == 0 {
		pending := s.src.Pending()
		pair := pending.System
		if home {
			pair = pending.Home
		}
		if pair.New.Text != "" {
			sems = config.SemDiff(pair.Old.Text, pair.New.Text)
		}
	}
	// 内嵌的 Home 没有单独的待应用对比，确认框说明这一点而不冒充「没有变化」。
	embedded := false
	if adv := s.adv(); home && adv != nil {
		embedded = adv.EmbeddedHome()
	}
	s.deploy.applyHome, s.deploy.applySem, s.deploy.applyEmbedded = home, sems, embedded
	s.deploy.applyOpen.Set(true)
}

// applyDialog 是「应用更改」的确认：结构化变更摘要与说明，确认才真正
// 执行管线。原始差异不放逐字 diff；结构与文本都看不出变化时明说这个事实。
func (s *Shell) applyDialog() {
	d := &s.deploy
	// 面板内容在每次打开时重建：applyHome 与 applySem 在 openApply 里定稿，
	// 打开期间不变，正文按普通 if 读字段即可。
	ui.DialogBase(d.applyOpen, func(backdrop, panel ui.Element) {
		styleDialog(backdrop, panel, 520, style.MaxHeight(520))
		title := locales.ActionApply()
		if d.applyHome {
			title = locales.ActionApplyHome()
		}
		ui.Text(title).Style(textStyleDialogTitle())
		desc(locales.ApplyConfirmMessage())
		switch {
		case d.applyEmbedded:
			desc(locales.ApplyHomeEmbedded())
		case len(d.applySem) == 0:
			ui.Text(locales.SemNoChanges()).Style(textStyleBody(), style.TextColor(textSecondary))
		default:
			s.semSummaryLines(d.applySem, 12, nil)
		}
		desc(locales.PendingExplain())
		ui.Row().Style(style.Width(style.Fill), style.Justify(style.End), style.Gap(gapTight)).Children(func() {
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
