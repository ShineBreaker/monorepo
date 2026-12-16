// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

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
	ui.Column().Style(style.Width(style.Fill), style.Height(style.Fill), style.Gap(4)).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(10), style.Padding(0, 4, 0, 4)).Children(func() {
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if job := s.currentJob(); job != nil && job.Tree != nil {
					return treeSummary(job.Tree)
				}
				return ""
			}).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.SingleLine(true))
			ui.Row().Style(style.Grow(1))
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if job := s.currentJob(); job != nil && job.Tree != nil {
					return treeElapsed(job.Tree.Elapsed)
				}
				return ""
			}).Style(style.FontSize(11), style.TextColor(palOnSurfaceVariant), style.NoWrap(true))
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
		}).Style(style.FontSize(12), style.TextColor(palOnSurfaceVariant), style.Padding(4, 8, 0, 8))
		ui.List(func() []buildtree.Row {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			_ = s.treeRev.Get()
			job := s.currentJob()
			if job == nil || job.Tree == nil {
				return nil
			}
			return buildtree.Rows(job.Tree, s.treeOverrides)
		}, func(r buildtree.Row) string { return r.Node.ID }, func(r buildtree.Row, _ ui.ListRow) {
			s.treeRowContent(r)
		}).RowLabel(func(r buildtree.Row) string { return r.Node.Name }).
			RowHeight(30).
			Style(style.Width(style.Fill), style.Grow(1))
	})
}

// treeRowContent 画一行：折叠指示槽（14px）、状态图标（14px）、等
// 宽名称、折叠时的子项数以及右侧的阶段/百分比。整行是一个按钮，悬
// 停与选中的表面色只经主题角色。
func (s *Shell) treeRowContent(r buildtree.Row) {
	selected := func() bool {
		_ = s.treeRev.Get()
		return s.treeSel == r.Node.ID
	}
	indent := float32(6 + r.Depth*16)
	btn := ui.ButtonBase().Style(
		style.Width(style.Fill),
		style.MinHeight(30),
		style.Padding(4, 8),
		style.PaddingLeft(indent),
		style.Radius(controlRadius),
		style.Pressed(style.Radius(pressRadius), style.Scale(0.98)),
		style.Dynamic(func() style.Attr {
			if selected() {
				return style.Of(
					style.Background(palSecondaryContainer),
					style.Hover(style.Background(style.Palette.Selection)),
				)
			}
			return style.Of(
				style.Background(style.Transparent),
				style.Hover(style.Background(style.Palette.SurfaceHover)),
			)
		}),
		ui.Animate(trNav),
	).OnClick(func() {
		s.treeSel = r.Node.ID
		if r.HasChildren {
			if s.treeOverrides == nil {
				s.treeOverrides = map[string]bool{}
			}
			if cur, ok := s.treeOverrides[r.Node.ID]; ok {
				s.treeOverrides[r.Node.ID] = !cur
			} else {
				s.treeOverrides[r.Node.ID] = !r.Expanded
			}
		}
		s.treeRev.Update(func(n int) int { return n + 1 })
	})
	btn.Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(6)).Children(func() {
			// 折叠指示槽固定宽度：没有子节点的行也留出同宽空位，状态图标严格对齐。
			ui.Box().Style(style.Width(14), style.Height(14), style.NoShrink(true)).Children(func() {
				if r.HasChildren {
					rotation := float32(0)
					if r.Expanded {
						rotation = 90
					}
					ui.Icon(iconChevronRight).Style(
						style.Width(13),
						style.Height(13),
						style.NoShrink(true),
						style.TextColor(palOnSurfaceVariant),
						style.Rotate(rotation),
						ui.Animate(trButton),
					)
				}
			})
			ui.Icon(treeStatusIcon(r.Node.Status)).Style(
				style.Width(14),
				style.Height(14),
				style.NoShrink(true),
				style.TextColor(treeStatusColor(r.Node.Status)),
			)
			ui.Text(r.Node.Name).Style(
				style.FontSize(12),
				style.Font("monospace"),
				style.Grow(1),
				style.MinWidth(0),
				style.SingleLine(true),
				style.Ellipsis("…"),
			)
			if r.HasChildren && !r.Expanded {
				ui.Text(fmt.Sprintf("%d 项", r.ChildCount)).Style(
					style.FontSize(11),
					style.TextColor(palOnSurfaceVariant),
					style.NoWrap(true),
				)
			}
			if detail := treeRowDetail(r.Node); detail != "" {
				ui.Text(detail).Style(
					style.FontSize(11),
					style.TextColor(treeStatusColor(r.Node.Status)),
					style.NoWrap(true),
				)
			}
		})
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

func treeStatusColor(st buildtree.Status) func() style.Color {
	return func() style.Color {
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
}
