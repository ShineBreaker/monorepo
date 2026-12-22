// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/buildtree"
)

// jobTreeView 是作业面板里的构建树页：内陷面上方一行摘要，下方是
// 虚拟化列表。行点击选中并折叠/展开，活动路径默认展开；颜色全部来
// 自主题角色，无边框无分隔线，与 DESIGN.md 的形状与降噪纪律一致。
func (s *Shell) jobTreeView() {
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Gap(gapAtom)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight), style.Padding(space0, gapAtom)).Children(func() {
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if job := s.currentJob(); job != nil && job.Tree != nil {
					return treeSummary(job.Tree)
				}
				return ""
			}).Style(textStyleLabelMuted(), style.SingleLine(true))
			ui.Row().Style(style.Grow(1))
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if job := s.currentJob(); job != nil && job.Tree != nil {
					return treeElapsed(job.Tree.Elapsed)
				}
				return ""
			}).Style(textStyleCaption(), style.NoWrap(true))
		})
		ui.Text(func() string {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			_ = s.treeRev.Get()
			job := s.currentJob()
			if job == nil || job.Tree == nil || len(job.Tree.Nodes) > 0 {
				return ""
			}
			if job.Tree.Done && job.Tree.Err != "" {
				return "构建树不可用"
			}
			if job.Tree.Done {
				return "没有待构建的派生包"
			}
			return "正在求值派生…"
		}).Style(textStyleLabelMuted(), style.Padding(padControlY, padBadgeX, space0, padBadgeX))
		ui.List(func() []treeListRow {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			_ = s.treeRev.Get()
			job := s.currentJob()
			if job == nil || job.Tree == nil {
				return nil
			}
			return treeListRows(job.Tree, s.treeOverrides)
		}, func(r treeListRow) string { return r.ID }, func(r treeListRow, _ ui.ListRow) {
			s.treeRowContent(r)
		}).RowLabel(func(r treeListRow) string { return r.Name }).
			RowHeight(minHeightTreeRow).
			Style(style.Width(style.Fill), style.Grow(1))
	})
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
	rows := buildtree.Rows(snap, overrides)
	if len(rows) == 0 {
		return nil
	}
	out := make([]treeListRow, len(rows))
	for i, r := range rows {
		out[i] = treeListRow{
			ID:          r.Node.ID,
			Name:        r.Node.Name,
			Depth:       r.Depth,
			HasChildren: r.HasChildren,
			Expanded:    r.Expanded,
			ChildCount:  r.ChildCount,
		}
	}
	return out
}

// treeNode 返回当前作业树里某节点的最新视图。行内文本、颜色与状态
// 图标通过它订阅快照信号，进度变化只改内容不重建行。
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

// treeRowContent 画一行：折叠指示槽（14px）、状态图标（14px）、等
// 宽名称、折叠时的子项数以及右侧的阶段/百分比。整行是一个按钮，悬
// 停与选中的表面色只经主题角色。
func (s *Shell) treeRowContent(r treeListRow) {
	selected := func() bool {
		_ = s.treeRev.Get()
		return s.treeSel == r.ID
	}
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
			ui.Text(r.Name).Style(
				textStyleLabel(),
				style.Font("monospace"),
				style.Grow(1),
				style.MinWidth(0),
				style.SingleLine(true),
				style.Ellipsis("…"),
			)
			if r.HasChildren && !r.Expanded {
				ui.Text(fmt.Sprintf("%d 项", r.ChildCount)).Style(
					textStyleCaption(),
					style.NoWrap(true),
				)
			}
			ui.Show(func() bool {
				n, ok := s.treeNode(r.ID)
				return ok && treeRowDetail(n) != ""
			}, func() {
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
			out += " · " + n.Phase
		}
		return out
	case buildtree.Downloading:
		if n.Size > 0 {
			return fmt.Sprintf("下载 %d%%", int(n.Progress*100+0.5))
		}
		return "下载中"
	case buildtree.Done:
		return "完成"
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
		return palTertiary()
	case buildtree.Failed:
		return palError()
	default:
		return palOnSurfaceVariant()
	}
}

func treeStatusColor(st buildtree.Status) func() style.Color {
	return func() style.Color { return treeStatusPalette(st) }
}
