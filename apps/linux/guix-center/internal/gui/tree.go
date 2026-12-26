// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"strings"
	"time"
	"unicode"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/buildtree"
)

// jobTreeView 是升级版图形化构建树：顶部以多色比例分布条、语义图例计数、
// 活动项筛选与耗时总览进展；下方用虚拟化列表渲染去终端化的包名/版本行、
// 动态状态图标、中文构建阶段译名与行内迷你进度条。
func (s *Shell) jobTreeView() {
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Gap(gapTight)).Children(func() {
		// 1. 顶部指标图例 + 「全部 / 仅看活动」筛选 + 用时
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(cardGap)).Children(func() {
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if job := s.currentJob(); job != nil && job.Tree != nil {
					return treeSummary(job.Tree)
				}
				return ""
			}).Style(textStyleLabelMuted(), tabularNums(), style.SingleLine(true))

			ui.Row().Style(style.Grow(1))

			// 筛选切换：大依赖树时一键聚焦正在构建/下载/失败的活动节点。
			ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom), style.NoShrink(true)).Children(func() {
				for _, opt := range []struct {
					label  string
					active bool
				}{{"全部", false}, {"仅看活动", true}} {
					label, active := opt.label, opt.active
					ui.Button(label).Style(
						style.Padding(padBadgeY, padBadgeX),
						style.Radius(pillRadius),
						style.BorderWidth(borderNone),
						style.BorderColor(style.Transparent),
						style.Hover(style.Background(stateHover)),
						style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
						textStyleCaptionStrong(),
						style.Dynamic(func() style.Attr {
							cur := s.treeActiveOnly != nil && s.treeActiveOnly.Get()
							if cur == active {
								return style.Of(
									style.Background(palSecondaryContainer),
									style.TextColor(palOnSecondaryContainer),
								)
							}
							return style.Of(
								style.Background(style.Transparent),
								style.TextColor(textSecondary),
							)
						}),
						ui.Animate(trButton),
					).OnClick(func() {
						if s.treeActiveOnly != nil {
							s.treeActiveOnly.Set(active)
						}
					})
				}
			})

			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if job := s.currentJob(); job != nil && job.Tree != nil {
					return treeElapsed(job.Tree.Elapsed)
				}
				return ""
			}).Style(textStyleCaption(), tabularNums(), style.NoWrap(true))
		})

		// 2. 多色占比进度条（绿=已完成，主色=构建/下载中，红=失败，底轨=等待）
		s.jobTreeDistributionBar()

		// 3. 空态或求值提示
		ui.Show(func() bool {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			_ = s.treeRev.Get()
			job := s.currentJob()
			return job == nil || job.Tree == nil || len(job.Tree.Nodes) == 0
		}, func() {
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				_ = s.treeRev.Get()
				job := s.currentJob()
				if job == nil || job.Tree == nil || len(job.Tree.Nodes) > 0 {
					return ""
				}
				if job.Tree.Done && job.Tree.Err != "" {
					return "未能获取构建依赖树"
				}
				if job.Tree.Done {
					return "所有依赖组件已就绪，无需额外构建"
				}
				return "正在计算待构建组件清单…"
			}).Style(textStyleLabelMuted(), style.Padding(padControlY, padBadgeX, space0, padBadgeX))
		})

		// 4. 依赖树虚拟化列表（落在 fillCard 洁净卡片面中，行身份稳定不抖动）
		ui.Box().Style(
			style.Width(style.Fill),
			style.Grow(1),
			style.MinHeight(0),
			style.Radius(tileRadius),
			style.Background(fillCard),
			style.Padding(gapAtom, gapTight),
		).Children(func() {
			ui.List(func() []treeListRow {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				_ = s.treeRev.Get()
				activeOnly := s.treeActiveOnly != nil && s.treeActiveOnly.Get()
				job := s.currentJob()
				if job == nil || job.Tree == nil {
					return nil
				}
				return treeListRowsFiltered(job.Tree, s.treeOverrides, activeOnly)
			}, func(r treeListRow) string { return r.ID }, func(r treeListRow, _ ui.ListRow) {
				s.treeRowContent(r)
			}).RowLabel(func(r treeListRow) string { return r.Name }).
				RowHeight(minHeightTreeRow).
				Style(style.Width(style.Fill), style.Height(style.Fill))
		})
	})
}

func (s *Shell) jobTreeDistributionBar() {
	ui.Show(func() bool {
		_ = s.srcRev.Get()
		_ = s.job.Get()
		j := s.currentJob()
		if j == nil || j.Tree == nil {
			return false
		}
		sm := j.Tree.Summary
		return sm.Pending+sm.Downloading+sm.Building+sm.Done+sm.Failed > 0
	}, func() {
		ui.Row().Style(
			style.Width(style.Fill),
			style.Height(jobBarHeight),
			style.Radius(pillRadius),
			style.Background(fillWell),
			style.Overflow(style.Clip),
			style.Gap(space0),
		).Children(func() {
			// 已完成段（绿）
			ui.Box().Style(
				style.Height(style.Fill),
				style.Background(textSuccess),
				style.Width(func() style.Length {
					return s.treeSegmentPercent(func(sm buildtree.Summary) int { return sm.Done })
				}),
				ui.Animate(trNav),
			)
			// 进行中段（构建+下载，主题强调色）
			ui.Box().Style(
				style.Height(style.Fill),
				style.Background(palPrimary),
				style.Width(func() style.Length {
					return s.treeSegmentPercent(func(sm buildtree.Summary) int { return sm.Building + sm.Downloading })
				}),
				ui.Animate(trNav),
			)
			// 失败段（警示红）
			ui.Box().Style(
				style.Height(style.Fill),
				style.Background(textDanger),
				style.Width(func() style.Length {
					return s.treeSegmentPercent(func(sm buildtree.Summary) int { return sm.Failed })
				}),
				ui.Animate(trNav),
			)
		})
	})
}

func (s *Shell) treeSegmentPercent(pick func(buildtree.Summary) int) style.Length {
	_ = s.srcRev.Get()
	_ = s.job.Get()
	j := s.currentJob()
	if j == nil || j.Tree == nil {
		return style.Percent(0)
	}
	sm := j.Tree.Summary
	total := sm.Pending + sm.Downloading + sm.Building + sm.Done + sm.Failed
	if total <= 0 {
		return style.Percent(0)
	}
	v := pick(sm)
	if v <= 0 {
		return style.Percent(0)
	}
	return style.Percent(float32(v) * 100 / float32(total))
}

// treeListRow 是树列表的稳定行身份：只有名称、层级与折叠结构参与
// item 比较，节点状态与进度不参与。进度刷新只走行内绑定，不触发
// ui.List 重建行，悬停动画与滚动位置因此不会在事件到来时重置。
type treeListRow struct {
	ID          string
	Name        string
	Depth       int
	HasChildren bool
	Expanded    bool
	ChildCount  int
}

func treeListRows(snap *buildtree.Snapshot, overrides map[string]bool) []treeListRow {
	return treeListRowsFiltered(snap, overrides, false)
}

func treeListRowsFiltered(snap *buildtree.Snapshot, overrides map[string]bool, activeOnly bool) []treeListRow {
	rows := buildtree.Rows(snap, overrides)
	if len(rows) == 0 {
		return nil
	}
	out := make([]treeListRow, 0, len(rows))
	for _, r := range rows {
		if activeOnly {
			st := r.Node.Status
			if st != buildtree.Building && st != buildtree.Downloading && st != buildtree.Failed {
				continue
			}
		}
		depth := r.Depth
		hasChildren := r.HasChildren
		if activeOnly {
			depth = 0
			hasChildren = false
		}
		out = append(out, treeListRow{
			ID:          r.Node.ID,
			Name:        r.Node.Name,
			Depth:       depth,
			HasChildren: hasChildren,
			Expanded:    r.Expanded,
			ChildCount:  r.ChildCount,
		})
	}
	return out
}

// treeNode 返回当前作业树里某节点的最新视图。行内文本、颜色、进度条
// 与状态图标通过它订阅快照信号，进度变化只改内容不重建行。
func (s *Shell) treeNode(id string) (buildtree.NodeView, bool) {
	_ = s.srcRev.Get()
	_ = s.job.Get()
	job := s.currentJob()
	if job == nil || job.Tree == nil {
		return buildtree.NodeView{}, false
	}
	n, ok := job.Tree.Nodes[id]
	return n, ok
}

// treeRowContent 画一行：折叠指示槽（14px）、动态状态图标（14px）、
// 无衬线包名与次级版本号、折叠子项数、行内迷你进度条以及中文阶段详情。
func (s *Shell) treeRowContent(r treeListRow) {
	selected := func() bool {
		_ = s.treeRev.Get()
		return s.treeSel == r.ID
	}
	pkgName, pkgVer := splitPkgNameVersion(r.Name)
	indent := float32(treeIndentBase + r.Depth*treeIndentStep)
	btn := ui.ButtonBase().Style(
		style.Width(style.Fill),
		style.MinHeight(minHeightTreeRow),
		style.Padding(padControlY, gapTight),
		style.PaddingLeft(indent),
		style.Radius(controlRadius),
		style.Pressed(style.Radius(pressRadius), style.Scale(0.98)),
		style.Dynamic(func() style.Attr {
			if selected() {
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
		s.treeSel = r.ID
		if r.HasChildren {
			if s.treeOverrides == nil {
				s.treeOverrides = map[string]bool{}
			}
			if cur, ok := s.treeOverrides[r.ID]; ok {
				s.treeOverrides[r.ID] = !cur
			} else {
				s.treeOverrides[r.ID] = !r.Expanded
			}
		}
		s.treeRev.Update(func(n int) int { return n + 1 })
	})
	btn.Tooltip(r.Name)
	btn.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			// 折叠指示槽固定宽度：没有子节点的行也留出同宽空位，状态图标严格对齐。
			ui.Box().Style(iconSize(iconSM)).Children(func() {
				if r.HasChildren {
					rotation := float32(0)
					if r.Expanded {
						rotation = 90
					}
					ui.Icon(iconChevronRight).Style(
						iconSize(iconXS),
						style.TextColor(textSecondary),
						style.Rotate(rotation),
						ui.Animate(trButton),
					)
				}
			})
			s.treeRowStatusIcon(r.ID)
			ui.Row().Style(style.Grow(1), style.MinWidth(0), style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
				ui.Text(pkgName).Style(
					textStyleLabelStrong(),
					style.SingleLine(true),
					style.Ellipsis("…"),
				)
				if pkgVer != "" {
					ui.Text(pkgVer).Style(
						textStyleCaption(),
						tabularNums(),
						style.SingleLine(true),
						style.NoWrap(true),
					)
				}
			})
			if r.HasChildren && !r.Expanded {
				ui.Text(fmt.Sprintf("%d 项", r.ChildCount)).Style(
					textStyleCaption(),
					tabularNums(),
					style.NoWrap(true),
					style.Padding(space0, padBadgeX),
					style.Radius(pillRadius),
					style.Background(fillTint),
				)
			}
			// 行内迷你图形进度条：构建或下载带确定进度时直观呈现。
			ui.Show(func() bool {
				n, ok := s.treeNode(r.ID)
				return ok && treeRowProgress(n) >= 0
			}, func() {
				ui.Box().Style(
					style.Width(jobMiniBarWidth),
					style.Height(jobBarHeight),
					style.NoShrink(true),
					style.Radius(pillRadius),
					style.Background(fillWell),
					style.Overflow(style.Clip),
				).Children(func() {
					ui.Box().Style(
						style.Height(style.Fill),
						style.Radius(pillRadius),
						style.Background(palPrimary),
						style.Width(func() style.Length {
							n, ok := s.treeNode(r.ID)
							if !ok {
								return style.Percent(0)
							}
							p := treeRowProgress(n)
							if p < 0 {
								return style.Percent(0)
							}
							return style.Percent(float32(p * 100))
						}),
					)
				})
			})
			ui.Show(func() bool {
				n, ok := s.treeNode(r.ID)
				return ok && treeRowDetail(n) != ""
			}, func() {
				ui.Row().Style(style.MinWidth(jobTreeDetailWidth), style.Justify(style.End), style.NoShrink(true)).Children(func() {
					ui.Text(func() string {
						n, ok := s.treeNode(r.ID)
						if !ok {
							return ""
						}
						return treeRowDetail(n)
					}).Style(
						textStyleCaption(),
						tabularNums(),
						style.TextColor(func() style.Color {
							n, ok := s.treeNode(r.ID)
							if !ok {
								return palOnSurfaceVariant()
							}
							return treeStatusPalette(n.Status)
						}),
						style.NoWrap(true),
					)
				})
			})
		})
	})
}

// treeRowStatusIcon 单独给状态图标子树按节点状态切换：构建中旋转
// 加载图标，下载中上下轻浮，其余状态静态。状态只在阶段边界变化，
// 进度事件不重建图标，循环动效不会每帧从头开始。
func (s *Shell) treeRowStatusIcon(id string) {
	ui.DynamicOn(func() buildtree.Status {
		n, _ := s.treeNode(id)
		return n.Status
	}, func(st buildtree.Status) {
		el := ui.Icon(treeStatusIcon(st)).Style(
			iconSize(iconSM),
			style.TextColor(treeStatusColor(st)),
		)
		switch st {
		case buildtree.Building:
			spin := ui.Keyframes([]ui.Keyframe{
				{At: 0, Value: 0},
				{At: 900 * time.Millisecond, Value: 360, Ease: ui.Linear},
			}, ui.KeyframeOptions{Repeat: ui.RepeatForever})
			el.Style(ui.LivePose(ui.AnimatedPose{Rotate: spin}))
		case buildtree.Downloading:
			bob := ui.Keyframes([]ui.Keyframe{
				{At: 0, Value: 0},
				{At: 450 * time.Millisecond, Value: 3, Ease: ui.EaseOut},
				{At: 900 * time.Millisecond, Value: 0, Ease: ui.EaseInOut},
			}, ui.KeyframeOptions{Repeat: ui.RepeatForever})
			el.Style(ui.LivePose(ui.AnimatedPose{Y: bob}))
		}
	})
}

func treeRowProgress(n buildtree.NodeView) float64 {
	switch n.Status {
	case buildtree.Building:
		if n.Percent >= 0 {
			p := float64(n.Percent) / 100.0
			if p > 1 {
				p = 1
			}
			return p
		}
	case buildtree.Downloading:
		if n.Size > 0 && n.Progress >= 0 {
			p := n.Progress
			if p > 1 {
				p = 1
			}
			return p
		}
	}
	return -1
}

// splitPkgNameVersion 将 "firefox-134.0" 拆成 ("firefox", "134.0")，
// 没有明确数字版本后缀（如 "system"、"guix-system"）时保持原名。
func splitPkgNameVersion(name string) (string, string) {
	idx := strings.LastIndexByte(name, '-')
	if idx <= 0 || idx >= len(name)-1 {
		return name, ""
	}
	tail := name[idx+1:]
	if len(tail) == 0 || !unicode.IsDigit(rune(tail[0])) {
		return name, ""
	}
	return name[:idx], tail
}

// localizeBuildPhase 把 Guix 构建器常见英文阶段名译成直观中文，未知阶段保留原名。
func localizeBuildPhase(phase string) string {
	switch phase {
	case "set-SOURCE-DATE-EPOCH", "set-paths":
		return "准备环境"
	case "install-locale":
		return "配置语言环境"
	case "unpack":
		return "解包源码"
	case "bootstrap":
		return "引导配置"
	case "patch-usr-bin-file", "patch-source-shebangs", "patch-generated-file-shebangs", "patch-shebangs":
		return "修补脚本路径"
	case "configure":
		return "配置编译"
	case "build":
		return "编译"
	case "check":
		return "运行测试"
	case "install":
		return "安装文件"
	case "strip":
		return "精简符号"
	case "validate-runpath", "validate-documentation-location":
		return "校验产物"
	case "compress-documentation":
		return "压缩文档"
	default:
		return phase
	}
}

func treeSummary(snap *buildtree.Snapshot) string {
	if snap == nil {
		return ""
	}
	sm := snap.Summary
	out := fmt.Sprintf("构建中 %d · 下载 %d · 完成 %d · 等待 %d", sm.Building, sm.Downloading, sm.Done, sm.Pending)
	if sm.Failed > 0 {
		out += fmt.Sprintf(" · 失败 %d", sm.Failed)
	}
	if snap.Done {
		if snap.Err != "" {
			out += " · 已失败"
		} else {
			out += " · 已完成"
		}
	}
	return out
}

func treeElapsed(d time.Duration) string {
	if d <= 0 {
		return ""
	}
	total := int(d.Seconds())
	if total < 60 {
		return fmt.Sprintf("用时 %ds", total)
	}
	return fmt.Sprintf("用时 %d:%02d", total/60, total%60)
}

func treeRowDetail(n buildtree.NodeView) string {
	switch n.Status {
	case buildtree.Building:
		out := "构建中"
		if n.Percent >= 0 {
			out += fmt.Sprintf(" %d%%", n.Percent)
		}
		if n.Phase != "" {
			out += " · " + localizeBuildPhase(n.Phase)
		}
		return out
	case buildtree.Downloading:
		if n.Size > 0 {
			return fmt.Sprintf("下载 %d%%", int(n.Progress*100+0.5))
		}
		return "下载中"
	case buildtree.Done:
		// 左侧已有清晰绿勾图标，右侧不重复刷满屏「完成」，把焦点留给进行中与失败项。
		return ""
	case buildtree.Failed:
		return "失败"
	default:
		return ""
	}
}

func treeStatusIcon(st buildtree.Status) func() *ui.SVG {
	switch st {
	case buildtree.Building:
		return iconLoader
	case buildtree.Downloading:
		return iconDownload
	case buildtree.Done:
		return iconCheck
	case buildtree.Failed:
		return iconAlert
	default:
		return iconClock
	}
}

func treeStatusPalette(st buildtree.Status) style.Color {
	switch st {
	case buildtree.Building, buildtree.Downloading:
		return palPrimary()
	case buildtree.Done:
		return textSuccess()
	case buildtree.Failed:
		return textDanger()
	default:
		return palOnSurfaceVariant()
	}
}

func treeStatusColor(st buildtree.Status) func() style.Color {
	return func() style.Color { return treeStatusPalette(st) }
}
