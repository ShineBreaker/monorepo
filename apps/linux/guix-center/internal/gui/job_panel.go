// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/buildtree"
	"github.com/shinebreaker/guix-center/locales"
)

// JobLine is a job as the panel shows it; it mirrors app.Job and carries
// both the structured graphical progress snapshot and the raw line stream
// (hidden until the user explicitly opens "详细").
type JobLine struct {
	ID       string
	Title    string
	State    string
	Detail   string
	Lines    []string
	LinesSeq uint64
	Tree     *buildtree.Snapshot // 构建作业的树快照，nil 为普通作业
	Progress *app.JobProgress    // 结构化图形进度快照
	LogPath  string
}

// jobFailureView 是失败作业横幅的内容。title 为空即没有横幅：没有失败
// 的作业。clipboard 是「复制日志路径」放进剪贴板的文本，空则不出该按钮。
type jobFailureView struct {
	title, body, clipboard string
}

// jobFailure 算出失败作业横幅的内容。构建失败的树点名失败的派生物与
// 它们的 Guix 构建日志，剪贴板收的是那些路径；其余作业使用结构化人话
// 错误摘要，剪贴板收作业完整日志的路径。
func jobFailure(j *JobLine) jobFailureView {
	title := ""
	if j.Progress != nil && j.Progress.ErrorMsg != "" {
		title = j.Progress.ErrorMsg
	} else {
		title = strings.TrimPrefix(strings.TrimSpace(j.Detail), "! ")
	}
	if title == "" {
		title = locales.JobFailed()
	}
	v := jobFailureView{title: title}
	var buildLogs []string
	if failed := failedBuilds(j.Tree); len(failed) > 0 {
		v.title = locales.JobBuildFailed()
		for _, n := range failed {
			pkg, ver := splitPkgNameVersion(n.Name)
			display := pkg
			if ver != "" {
				display += " " + ver
			}
			v.body += display + "\n"
			if n.LogFile == "" {
				v.body += locales.JobBuildLogMissing() + "\n"
				continue
			}
			v.body += locales.JobBuildLogAt(n.LogFile) + "\n"
			buildLogs = append(buildLogs, n.LogFile)
		}
	}
	if j.LogPath != "" {
		v.body += locales.JobFullLogAt(j.LogPath) + "\n"
	}
	switch {
	case len(buildLogs) > 0:
		v.clipboard = strings.Join(buildLogs, "\n")
	case j.LogPath != "":
		v.clipboard = j.LogPath
	}
	v.body = strings.TrimSuffix(v.body, "\n")
	return v
}

// failedBuilds 是构建树里失败的派生物，按名字排序：map 的迭代顺序不稳
// 定，横幅的内容不能随帧抖动。
func failedBuilds(tree *buildtree.Snapshot) []buildtree.NodeView {
	if tree == nil {
		return nil
	}
	var out []buildtree.NodeView
	for _, n := range tree.Nodes {
		if n.Status == buildtree.Failed {
			out = append(out, n)
		}
	}
	slices.SortFunc(out, func(a, b buildtree.NodeView) int { return strings.Compare(a.Name, b.Name) })
	return out
}

// humanJobDetail 为顶部状态条与部署页「近期作业」提供纯人话摘要：优先使用
// 结构化进度摘要，绝不把 raw stderr（如 "! Updating channel ..." 或退出码行）
// 直接暴露在常规界面上。
func humanJobDetail(p *app.JobProgress, lines []string, state string) string {
	if p != nil && strings.TrimSpace(p.Summary) != "" {
		return p.Summary
	}
	for i := len(lines) - 1; i >= 0; i-- {
		s := strings.TrimSpace(lines[i])
		if s == "" || looksLikeRawTerminal(s) {
			continue
		}
		return s
	}
	switch state {
	case "done":
		return locales.JobDone()
	case "failed":
		return locales.JobFailed()
	case "cancelled":
		return locales.JobCancelled()
	default:
		return locales.JobPreparing()
	}
}

// looksLikeRawTerminal 判定一行文本是否属于原始终端输出、stderr 前缀或
// 命令行噪声，常规图形化视图过滤掉这类文本，仅留给「详细」日志查看。
func looksLikeRawTerminal(s string) bool {
	if strings.HasPrefix(s, "! ") || strings.HasPrefix(s, "── ") || strings.HasPrefix(s, "—— ") {
		return true
	}
	if strings.HasPrefix(s, "✓ ") || strings.HasPrefix(s, "✗ ") || strings.HasPrefix(s, "  │") {
		return true
	}
	low := strings.ToLower(s)
	for _, marker := range []string{
		"updating channel '",
		"authenticating channel '",
		"building /gnu/store/",
		"substituting /gnu/store/",
		"downloading from http",
		"deleting '/gnu/store/",
		"from git repository at '",
		"退出码 ",
		"/gnu/store/",
	} {
		if strings.Contains(low, marker) {
			return true
		}
	}
	return false
}

// effectiveJobProgress 返回作业用于图形化演示的进度模型：若 app 层已提供
// JobProgress 直接复用；否则（如假源或轻量测试作业）根据 JobLine 合成一份
// 干净的图形化进度，保证所有场景都不退化为裸终端框。
func effectiveJobProgress(j *JobLine) *app.JobProgress {
	if j == nil {
		return nil
	}
	if j.Progress != nil {
		return j.Progress
	}
	summary := strings.TrimSpace(j.Detail)
	if summary == "" || looksLikeRawTerminal(summary) {
		summary = humanJobDetail(nil, j.Lines, j.State)
	}
	st := app.StageRunning
	pct := -1.0
	switch j.State {
	case "done":
		st = app.StageDone
		pct = 1.0
	case "failed", "cancelled":
		st = app.StageFailed
	}
	if j.Tree != nil {
		sm := j.Tree.Summary
		total := sm.Pending + sm.Downloading + sm.Building + sm.Done + sm.Failed
		if total > 0 {
			pct = float64(sm.Done) / float64(total)
		}
	}
	return &app.JobProgress{
		Kind:    inferJobKind(j.Title),
		Summary: summary,
		Percent: pct,
		Stages: []app.JobStage{
			{ID: "run", Label: j.Title, Status: st, Progress: pct},
		},
	}
}

func inferJobKind(title string) string {
	switch {
	case strings.Contains(title, "频道"):
		return "channels"
	case strings.Contains(title, "系统") || strings.Contains(title, "Home") || strings.Contains(title, "构建") || strings.Contains(title, "检查"):
		return "deploy"
	case strings.Contains(title, "回收") || strings.Contains(title, "GC"):
		return "gc"
	case strings.Contains(title, "回滚"):
		return "rollback"
	case strings.Contains(title, "修剪"):
		return "prune"
	case strings.Contains(title, "索引"):
		return "index"
	case strings.Contains(title, "locate") || strings.Contains(title, "检索"):
		return "locate"
	case strings.Contains(title, "提交"):
		return "git"
	case strings.Contains(title, "服务"):
		return "service"
	case strings.Contains(title, "插件"):
		return "plugin"
	default:
		return "generic"
	}
}

// jobHeaderSummary 返回作业面板顶栏的简短人话摘要，绝不暴露终端原文。
func jobHeaderSummary(j *JobLine) string {
	if j == nil {
		return ""
	}
	if j.Progress != nil && strings.TrimSpace(j.Progress.Summary) != "" {
		return j.Progress.Summary
	}
	if d := strings.TrimSpace(j.Detail); d != "" && !looksLikeRawTerminal(d) {
		return d
	}
	if j.Tree != nil {
		return treeCompactHeadline(j.Tree)
	}
	return humanJobDetail(nil, j.Lines, j.State)
}

func treeCompactHeadline(snap *buildtree.Snapshot) string {
	if snap == nil {
		return ""
	}
	sm := snap.Summary
	total := sm.Pending + sm.Downloading + sm.Building + sm.Done + sm.Failed
	if total == 0 {
		if snap.Done {
			return "无需构建新组件"
		}
		return "正在求值构建计划…"
	}
	switch {
	case snap.Done && snap.Err != "":
		return fmt.Sprintf("构建遇到错误（%d 项失败）", max(sm.Failed, 1))
	case snap.Done:
		return fmt.Sprintf("已完成全部 %d 个组件", total)
	case sm.Building > 0 && sm.Downloading > 0:
		return fmt.Sprintf("构建 %d 项 · 下载 %d 项（已完成 %d/%d）", sm.Building, sm.Downloading, sm.Done, total)
	case sm.Building > 0:
		return fmt.Sprintf("正在构建 %d 项（已完成 %d/%d）", sm.Building, sm.Done, total)
	case sm.Downloading > 0:
		return fmt.Sprintf("正在下载 %d 项（已完成 %d/%d）", sm.Downloading, sm.Done, total)
	default:
		return fmt.Sprintf("共 %d 项待处理", total)
	}
}

// jobPanel 是底部图形化任务进度面板：默认展示直观的步骤流、总体进度条、
// 频道同步卡片、升级版构建树或任务状态卡，非必要绝不暴露终端字样；
// 原始日志默认隐藏，仅在用户主动点击「详细」按钮时按需展开。
func (s *Shell) jobPanel() {
	cancel, canCancel := s.src.(interface{ Cancel(id string) })
	ui.Column().Style(style.Width(style.Fill), style.Background(fillRail)).Children(func() {
		// 1. 顶部主控条：状态图标 + 任务名 + 人话摘要 + 进度百分比 + 「详细」/「取消/关闭」/「收起」
		ui.Row().Style(style.Width(style.Fill), style.Padding(padRowY, pagePadding), style.Align(style.Center), style.Gap(cardGap)).Children(func() {
			s.jobHeaderStatusBadge()
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if j := s.currentJob(); j != nil {
					return j.Title
				}
				return ""
			}).Style(textStyleCardTitle(), style.NoWrap(true))

			ui.Show(func() bool {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				return j != nil && jobHeaderSummary(j) != ""
			}, func() {
				ui.Text(func() string {
					_ = s.srcRev.Get()
					_ = s.job.Get()
					if j := s.currentJob(); j != nil {
						return jobHeaderSummary(j)
					}
					return ""
				}).Style(textStyleLabelMuted(), style.SingleLine(true), style.Ellipsis("…"), style.MinWidth(0))
			})

			ui.Show(func() bool {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				return s.jobHeaderPercentText() != ""
			}, func() {
				ui.Text(func() string {
					_ = s.srcRev.Get()
					_ = s.job.Get()
					return s.jobHeaderPercentText()
				}).Style(
					textStyleCaptionStrong(),
					tabularNums(),
					style.NoWrap(true),
					style.Padding(padBadgeY, padBadgeX),
					style.Radius(pillRadius),
					style.Background(fillCard),
					style.TextColor(textSecondary),
				)
			})

			ui.Row().Style(style.Grow(1))

			// 「详细」按需日志开关：常态轻按钮，开启详细日志时呈 secondary_container 胶囊选中态。
			detailBtn := ui.ButtonBase().Label(locales.JobDetails()).Style(
				style.MinHeight(minHeightControl),
				style.Padding(padControlY, padControlX),
				style.Radius(buttonPillRadius),
				style.BorderWidth(borderNone),
				style.BorderColor(style.Transparent),
				style.Pressed(style.Radius(pressRadius), style.Scale(0.96)),
				style.Dynamic(func() style.Attr {
					if s.jobTab.Get() == "log" {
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
				ui.Animate(trButton),
			).OnClick(func() {
				if s.jobTab.Peek() == "log" {
					s.jobTab.Set("")
				} else {
					s.jobTab.Set("log")
					s.jobOpen.Set(true)
				}
			})
			detailBtn.Tooltip("按需查看完整命令行执行日志")
			detailBtn.Children(func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
					ui.Icon(iconFileText()).Style(iconSize(iconSM), style.TextColor(func() style.Color {
						if s.jobTab.Get() == "log" {
							return palOnSecondaryContainer()
						}
						return textAccent()
					}))
					ui.Text(func() string {
						if s.jobTab.Get() == "log" {
							return locales.JobHideDetails()
						}
						return locales.JobDetails()
					}).Style(textStyleLabel(), style.NoWrap(true), style.TextColor(func() style.Color {
						if s.jobTab.Get() == "log" {
							return palOnSecondaryContainer()
						}
						return textAccent()
					}))
				})
			})

			ui.DynamicOn(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				switch {
				case j == nil:
					return ""
				case j.State == "running" && canCancel:
					return "cancel"
				case j.State != "running":
					return "close"
				}
				return ""
			}, func(action string) {
				switch action {
				case "cancel":
					textButton(locales.ActionCancel()).OnClick(func() {
						if j := s.currentJob(); j != nil {
							cancel.Cancel(j.ID)
						}
					})
				case "close":
					btn := textButton("关闭").OnClick(func() {
						j := s.currentJob()
						if j == nil {
							return
						}
						if j.ID != "" {
							s.jobDismissedID.Set(j.ID)
						} else {
							s.job.Set(nil)
						}
					})
					btn.Tooltip("隐藏已结束的作业面板（Ctrl+J 可重新打开）")
				}
			})

			collapseBtn := ui.ButtonBase().Label("展开或收起任务面板").Style(
				style.MinHeight(minHeightControl),
				style.Padding(padControlY, padControlX),
				style.Radius(buttonPillRadius),
				style.Background(style.Transparent),
				style.Hover(style.Background(stateHover)),
				style.Pressed(style.Background(statePressed), style.Radius(pressRadius), style.Scale(0.96)),
				ui.Animate(trButton),
			).OnClick(func() {
				s.jobOpen.Set(!s.jobOpen.Peek())
			})
			collapseBtn.Children(func() {
				ui.Row().Style(style.Align(style.Center), style.Gap(gapAtom)).Children(func() {
					ui.Text(func() string {
						if s.jobOpen.Get() {
							return locales.JobHide()
						}
						return locales.JobShow()
					}).Style(textStyleLabelAccent(), style.NoWrap(true))
					ui.Icon(iconChevron()).Style(
						iconSize(iconSM),
						style.TextColor(textAccent),
						style.Rotate(func() float32 {
							if s.jobOpen.Get() {
								return 0
							}
							return 180
						}),
						ui.Animate(trButton),
					)
				})
			})
		})

		// 2. 常驻极细线性进度条（即使面板收起，用户仍能直观感知整体进展）
		s.jobLinearProgressBar()

		// 3. 失败三要素引导横幅：点名失败对象 + 简明说明 + 「查看详细」与「复制日志路径」
		ui.DynamicOn(func() jobFailureView {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			j := s.currentJob()
			if j == nil || j.State != "failed" {
				return jobFailureView{}
			}
			return jobFailure(j)
		}, func(v jobFailureView) {
			if v.title == "" {
				return
			}
			var acts []bannerAction
			acts = append(acts, bannerAction{
				label: locales.JobViewDetails(),
				onClick: func() {
					s.jobTab.Set("log")
					s.jobOpen.Set(true)
				},
			})
			if v.clipboard != "" {
				acts = append(acts, bannerAction{
					label: locales.JobCopyLog(),
					onClick: func() {
						if err := copyText(v.clipboard); err != nil {
							s.toastError(locales.JobCopyFailed(), err.Error())
							return
						}
						s.toastInfo(locales.JobLogCopied(), "")
					},
				})
			}
			ui.Box().Style(style.Width(style.Fill), style.Padding(gapTight, pagePadding, space0, pagePadding)).Children(func() {
				inlineBannerActions("danger", v.title, v.body, acts, nil)
			})
		})

		// 4. 可展开主舞台：默认纯图形化过程演示；仅当用户点「详细」切到 "log" 时显示日志。
		ui.Show(func() bool { return s.jobOpen.Get() }, func() {
			ui.Box().Style(
				style.Width(style.Fill),
				style.NoShrink(true),
				style.Padding(gapTight, pagePadding, padInset, pagePadding),
				expandMotion(),
				style.Dynamic(func() style.Attr {
					_ = s.srcRev.Get()
					_ = s.job.Get()
					if s.jobTab.Get() == "log" {
						return style.Height(jobPanelLogHeight)
					}
					if j := s.currentJob(); j != nil {
						if j.Tree != nil {
							return style.Height(jobPanelTreeHeight)
						}
						if p := effectiveJobProgress(j); p != nil && len(p.Items) > 2 {
							return style.Height(jobPanelVisualHeight)
						}
					}
					return style.Height(jobPanelCompactHeight)
				}),
			).Children(func() {
				ui.DynamicOn(func() string {
					if s.jobTab.Get() == "log" {
						return "log"
					}
					return "visual"
				}, func(mode string) {
					if mode == "log" {
						s.jobLogDetailPanel()
						return
					}
					s.jobVisualPanel()
				})
			})
		})
	})
}

func (s *Shell) jobHeaderStatusBadge() {
	ui.DynamicOn(func() string {
		_ = s.srcRev.Get()
		_ = s.job.Get()
		if j := s.currentJob(); j != nil {
			return j.State
		}
		return ""
	}, func(state string) {
		switch state {
		case "running":
			spin := ui.Keyframes([]ui.Keyframe{
				{At: 0, Value: 0},
				{At: 900 * time.Millisecond, Value: 360, Ease: ui.Linear},
			}, ui.KeyframeOptions{Repeat: ui.RepeatForever})
			ui.Box().Style(
				style.Width(jobStageCircleSize),
				style.Height(jobStageCircleSize),
				style.NoShrink(true),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Radius(pillRadius),
				style.Background(palPrimaryContainer),
			).Children(func() {
				ui.Icon(iconLoader()).Style(
					iconSize(iconSM),
					style.TextColor(palOnPrimaryContainer),
					ui.LivePose(ui.AnimatedPose{Rotate: spin}),
				)
			})
		case "done":
			ui.Box().Style(
				style.Width(jobStageCircleSize),
				style.Height(jobStageCircleSize),
				style.NoShrink(true),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Radius(pillRadius),
				style.Background(palSuccessContainer),
			).Children(func() {
				ui.Icon(iconCheck()).Style(iconSize(iconSM), style.TextColor(palOnSuccessContainer))
			})
		case "failed":
			ui.Box().Style(
				style.Width(jobStageCircleSize),
				style.Height(jobStageCircleSize),
				style.NoShrink(true),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Radius(pillRadius),
				style.Background(palErrorContainer),
			).Children(func() {
				ui.Icon(iconAlert()).Style(iconSize(iconSM), style.TextColor(palOnErrorContainer))
			})
		default:
			ui.Box().Style(
				style.Width(jobStageCircleSize),
				style.Height(jobStageCircleSize),
				style.NoShrink(true),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Radius(pillRadius),
				style.Background(fillWell),
			).Children(func() {
				ui.Icon(iconClock()).Style(iconSize(iconSM), style.TextColor(textSecondary))
			})
		}
	})
}

func (s *Shell) jobHeaderPercentText() string {
	j := s.currentJob()
	if j == nil {
		return ""
	}
	p := effectiveJobProgress(j)
	if p == nil {
		return ""
	}
	if p.Percent >= 0 {
		pct := int(p.Percent*100 + 0.5)
		if pct > 100 {
			pct = 100
		}
		return fmt.Sprintf("%d%%", pct)
	}
	if p.Metric != "" {
		return p.Metric
	}
	return ""
}

// jobLinearProgressBar 画面板顶部的 4px 线性总体进度条：确定进度平滑过渡，
// 不确定运行态使用轻盈的往复滑块动画，无廉价闪烁。
func (s *Shell) jobLinearProgressBar() {
	ui.Box().Style(style.Width(style.Fill), style.Padding(space0, pagePadding, space0, pagePadding)).Children(func() {
		ui.Box().Style(
			style.Width(style.Fill),
			style.Height(jobProgressHeight),
			style.Radius(pillRadius),
			style.Background(fillWell),
			style.Overflow(style.Clip),
		).Children(func() {
			ui.DynamicOn(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				if j == nil {
					return "none"
				}
				p := effectiveJobProgress(j)
				if j.State == "running" && (p == nil || p.Percent < 0) {
					return "indeterminate"
				}
				return "determinate"
			}, func(mode string) {
				if mode == "none" {
					return
				}
				if mode == "indeterminate" {
					slide := ui.Keyframes([]ui.Keyframe{
						{At: 0, Value: -120},
						{At: 1400 * time.Millisecond, Value: 960, Ease: ui.EaseInOut},
					}, ui.KeyframeOptions{Repeat: ui.RepeatForever})
					ui.Box().Style(
						style.Width(style.Percent(28)),
						style.Height(style.Fill),
						style.Radius(pillRadius),
						style.Background(palPrimary),
						ui.LivePose(ui.AnimatedPose{X: slide}),
					)
					return
				}
				ui.Box().Style(
					style.Height(style.Fill),
					style.Radius(pillRadius),
					style.Width(func() style.Length {
						_ = s.srcRev.Get()
						_ = s.job.Get()
						j := s.currentJob()
						if j == nil {
							return style.Percent(0)
						}
						if j.State == "done" {
							return style.Percent(100)
						}
						p := effectiveJobProgress(j)
						if p == nil || p.Percent < 0 {
							return style.Percent(0)
						}
						return style.Percent(float32(p.Percent * 100))
					}),
					style.Background(func() style.Color {
						_ = s.srcRev.Get()
						_ = s.job.Get()
						if j := s.currentJob(); j != nil {
							switch j.State {
							case "done":
								return textSuccess()
							case "failed":
								return textDanger()
							case "cancelled":
								return textSecondary()
							}
						}
						return palPrimary()
					}),
					ui.Animate(trNav),
				)
			})
		})
	})
}

// jobVisualPanel 是图形化过程演示主视图：顶部水平多步骤流 + 下方场景自适应舞台
// （升级版构建树 / 并行子项卡片网格 / 单步任务英雄状态卡）。
func (s *Shell) jobVisualPanel() {
	ui.Column().Style(
		style.Width(style.Fill),
		style.Height(style.Fill),
		style.Radius(cardRadius),
		style.Background(fillCanvas),
		style.Padding(padInset, cardPadding),
		style.Gap(cardGap),
	).Children(func() {
		// 1. 多步骤水平进度流（2 步及以上显示）
		ui.Dynamic(func() {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			j := s.currentJob()
			p := effectiveJobProgress(j)
			if p == nil || len(p.Stages) < 2 {
				return
			}
			s.jobStageStepper(p.Stages)
		})

		// 2. 主舞台：构建树 / 并行子项卡片 / 单步状态卡
		ui.Box().Style(style.Width(style.Fill), style.Grow(1), style.MinHeight(0)).Children(func() {
			ui.DynamicOn(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				if j == nil {
					return "empty"
				}
				if j.Tree != nil {
					return "tree"
				}
				p := effectiveJobProgress(j)
				if p != nil && len(p.Items) > 0 {
					return "items"
				}
				return "hero"
			}, func(stage string) {
				switch stage {
				case "tree":
					s.jobTreeView()
				case "items":
					s.jobItemsGrid()
				case "hero":
					s.jobHeroStatusCard()
				}
			})
		})
	})
}

// jobStageStepper 渲染美观的水平步骤流：圆形状态徽标 + 步骤名 + 耗时/计数 + 状态连接线。
func (s *Shell) jobStageStepper(stages []app.JobStage) {
	ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
		for i, st := range stages {
			idx := i + 1
			ui.Row().Style(style.Align(style.Center), style.Gap(gapTight), style.NoShrink(true)).Children(func() {
				stageCircle(idx, st.Status)
				ui.Column().Style(style.Gap(space0)).Children(func() {
					ui.Text(st.Label).Style(
						textStyleLabelStrong(),
						style.NoWrap(true),
						style.TextColor(stageLabelColor(st.Status)),
					)
					if st.Detail != "" {
						ui.Text(st.Detail).Style(textStyleCaption(), tabularNums(), style.NoWrap(true))
					} else if st.Status == app.StageRunning {
						ui.Text("进行中").Style(textStyleCaption(), style.TextColor(textAccent), style.NoWrap(true))
					}
				})
			})
			if i < len(stages)-1 {
				doneLine := st.Status == app.StageDone || st.Status == app.StageSkipped
				ui.Box().Style(
					style.Grow(1),
					style.MinWidth(cardGap),
					style.Height(jobStageLineHeight),
					style.Radius(pillRadius),
					style.Background(func() style.Color {
						if doneLine {
							return textSuccess()
						}
						return palOutlineVariant()
					}),
				)
			}
		}
	})
}

func stageCircle(num int, st app.StageStatus) {
	bg := fillWell
	fg := textSecondary
	switch st {
	case app.StageDone:
		bg, fg = palSuccessContainer, palOnSuccessContainer
	case app.StageRunning:
		bg, fg = palPrimaryContainer, palOnPrimaryContainer
	case app.StageFailed:
		bg, fg = palErrorContainer, palOnErrorContainer
	}
	ui.Box().Style(
		style.Width(jobStageCircleSize),
		style.Height(jobStageCircleSize),
		style.NoShrink(true),
		style.Align(style.Center),
		style.Justify(style.Center),
		style.Radius(pillRadius),
		style.Background(bg),
	).Children(func() {
		switch st {
		case app.StageDone:
			ui.Icon(iconCheck()).Style(iconSize(iconXS), style.TextColor(fg))
		case app.StageRunning:
			spin := ui.Keyframes([]ui.Keyframe{
				{At: 0, Value: 0},
				{At: 900 * time.Millisecond, Value: 360, Ease: ui.Linear},
			}, ui.KeyframeOptions{Repeat: ui.RepeatForever})
			ui.Icon(iconLoader()).Style(iconSize(iconXS), style.TextColor(fg), ui.LivePose(ui.AnimatedPose{Rotate: spin}))
		case app.StageFailed:
			ui.Icon(iconAlert()).Style(iconSize(iconXS), style.TextColor(fg))
		default:
			ui.Text(fmtInt(num)).Style(textStyleCaptionStrong(), tabularNums(), style.TextColor(fg))
		}
	})
}

func stageLabelColor(st app.StageStatus) func() style.Color {
	switch st {
	case app.StageRunning:
		return textAccent
	case app.StageFailed:
		return textDanger
	case app.StageDone:
		return textSecondary
	default:
		return textDisabled
	}
}

// jobItemsGrid 渲染并行/多实体子项的卡片网格（如更新频道时的 4 个频道同步卡、
// time-machine 拉取频道卡、以及普通下载/构建项卡片）。
func (s *Shell) jobItemsGrid() {
	ui.ScrollView().Style(style.Width(style.Fill), style.Height(style.Fill)).Children(func() {
		ui.Dynamic(func() {
			_ = s.srcRev.Get()
			_ = s.job.Get()
			j := s.currentJob()
			p := effectiveJobProgress(j)
			if p == nil || len(p.Items) == 0 {
				return
			}
			cols := 2
			if len(p.Items) == 1 {
				cols = 1
			}
			ui.Column().Style(style.Width(style.Fill), style.Gap(gapTight)).Children(func() {
				for i := 0; i < len(p.Items); i += cols {
					ui.Row().Style(style.Width(style.Fill), style.Gap(gapTight), style.Align(style.Stretch)).Children(func() {
						for c := 0; c < cols; c++ {
							if i+c < len(p.Items) {
								jobItemCard(p.Items[i+c])
							} else {
								ui.Box().Style(style.Grow(1), style.MinWidth(0))
							}
						}
					})
				}
			})
		})
	})
}

func jobItemCard(it app.JobItem) {
	iconFn := iconRadio
	switch it.Kind {
	case "channel":
		iconFn = iconGit
	case "download":
		iconFn = iconDownload
	case "package":
		iconFn = iconBox
	case "generation":
		iconFn = iconClock
	}
	iconBg := fillTint
	iconFg := textSecondary
	switch it.Status {
	case app.StageDone:
		iconBg, iconFg = palSuccessContainer, palOnSuccessContainer
	case app.StageRunning:
		iconBg, iconFg = palPrimaryContainer, palOnPrimaryContainer
	case app.StageFailed:
		iconBg, iconFg = palErrorContainer, palOnErrorContainer
	}

	ui.Column().Style(
		style.Grow(1),
		style.MinWidth(0),
		style.Padding(padRowY, padInset),
		style.Radius(tileRadius),
		style.Background(fillCard),
		style.Gap(gapAtom),
	).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Box().Style(
				style.Width(jobItemIconBoxSize),
				style.Height(jobItemIconBoxSize),
				style.NoShrink(true),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Radius(controlRadius),
				style.Background(iconBg),
			).Children(func() {
				switch it.Status {
				case app.StageDone:
					ui.Icon(iconCheck()).Style(iconSize(iconSM), style.TextColor(iconFg))
				case app.StageFailed:
					ui.Icon(iconAlert()).Style(iconSize(iconSM), style.TextColor(iconFg))
				case app.StageRunning:
					if it.Kind == "download" {
						bob := ui.Keyframes([]ui.Keyframe{
							{At: 0, Value: 0},
							{At: 450 * time.Millisecond, Value: 2, Ease: ui.EaseOut},
							{At: 900 * time.Millisecond, Value: 0, Ease: ui.EaseInOut},
						}, ui.KeyframeOptions{Repeat: ui.RepeatForever})
						ui.Icon(iconFn()).Style(iconSize(iconSM), style.TextColor(iconFg), ui.LivePose(ui.AnimatedPose{Y: bob}))
					} else {
						spin := ui.Keyframes([]ui.Keyframe{
							{At: 0, Value: 0},
							{At: 900 * time.Millisecond, Value: 360, Ease: ui.Linear},
						}, ui.KeyframeOptions{Repeat: ui.RepeatForever})
						ui.Icon(iconLoader()).Style(iconSize(iconSM), style.TextColor(iconFg), ui.LivePose(ui.AnimatedPose{Rotate: spin}))
					}
				default:
					ui.Icon(iconFn()).Style(iconSize(iconSM), style.TextColor(iconFg))
				}
			})
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(space0)).Children(func() {
				ui.Text(it.Label).Style(textStyleBodySemibold(), style.SingleLine(true), style.Ellipsis("…"))
				detail := it.Detail
				if detail == "" {
					switch it.Status {
					case app.StageDone:
						detail = "已完成"
					case app.StageFailed:
						detail = "失败"
					case app.StageRunning:
						detail = "处理中…"
					default:
						detail = "等待中"
					}
				}
				detailColor := textSecondary
				if it.Status == app.StageFailed {
					detailColor = textDanger
				} else if it.Status == app.StageRunning {
					detailColor = textAccent
				}
				ui.Text(detail).Style(textStyleCaption(), style.TextColor(detailColor), style.SingleLine(true), style.Ellipsis("…"))
			})
			if it.Meta != "" {
				ui.Text(it.Meta).Style(
					textStyleCaption(),
					tabularNums(),
					style.NoWrap(true),
					style.Padding(space0, padBadgeX),
					style.Radius(pillRadius),
					style.Background(fillTint),
					style.TextColor(textSecondary),
				)
			}
		})
		if it.Status == app.StageRunning && it.Progress >= 0 {
			ui.Box().Style(
				style.Width(style.Fill),
				style.Height(jobProgressHeight),
				style.Radius(pillRadius),
				style.Background(fillWell),
				style.Overflow(style.Clip),
			).Children(func() {
				ui.Box().Style(
					style.Width(style.Percent(float32(it.Progress*100))),
					style.Height(style.Fill),
					style.Radius(pillRadius),
					style.Background(palPrimary),
				)
			})
		}
	})
}

// jobHeroStatusCard 用于单步维护与过渡阶段（GC、回滚、修剪、检查、索引重建、
// 插件动作等），用柔和图标卡片与大号关键指标直观展示过程，告别黑框文字流。
func (s *Shell) jobHeroStatusCard() {
	ui.Dynamic(func() {
		_ = s.srcRev.Get()
		_ = s.job.Get()
		j := s.currentJob()
		p := effectiveJobProgress(j)
		if j == nil || p == nil {
			return
		}
		ic := jobKindIcon(p.Kind)
		bg := palPrimaryContainer
		fg := palOnPrimaryContainer
		switch j.State {
		case "done":
			bg, fg = palSuccessContainer, palOnSuccessContainer
		case "failed":
			bg, fg = palErrorContainer, palOnErrorContainer
		case "cancelled":
			bg, fg = fillWell, textSecondary
		}
		activeTitle := j.Title
		for _, st := range p.Stages {
			if st.Status == app.StageRunning || st.Status == app.StageFailed {
				activeTitle = st.Label
				break
			}
		}
		if j.State == "done" {
			activeTitle = j.Title + "已完成"
		}

		ui.Row().Style(
			style.Width(style.Fill),
			style.Height(style.Fill),
			style.Align(style.Center),
			style.Padding(cardPadding),
			style.Radius(tileRadius),
			style.Background(fillCard),
			style.Gap(cardPadding),
		).Children(func() {
			ui.Box().Style(
				style.Width(jobStatusHeroIconSize),
				style.Height(jobStatusHeroIconSize),
				style.NoShrink(true),
				style.Align(style.Center),
				style.Justify(style.Center),
				style.Radius(tileRadius),
				style.Background(bg),
			).Children(func() {
				switch j.State {
				case "done":
					ui.Icon(iconCheck()).Style(iconSize(iconMD), style.TextColor(fg))
				case "failed":
					ui.Icon(iconAlert()).Style(iconSize(iconMD), style.TextColor(fg))
				default:
					ui.Icon(ic()).Style(iconSize(iconMD), style.TextColor(fg))
				}
			})
			ui.Column().Style(style.Grow(1), style.MinWidth(0), style.Gap(gapAtom)).Children(func() {
				ui.Text(activeTitle).Style(textStyleCardTitle(), style.SingleLine(true), style.Ellipsis("…"))
				ui.Text(jobHeaderSummary(j)).Style(textStyleBody(), style.TextColor(textSecondary), style.Wrap(true))
			})
			if p.Metric != "" {
				ui.Column().Style(style.Align(style.End), style.NoShrink(true), style.Gap(space0)).Children(func() {
					ui.Text(p.Metric).Style(textStyleMetric(), style.TextColor(func() style.Color {
						if j.State == "done" {
							return textSuccess()
						}
						return textPrimary()
					}), style.NoWrap(true))
					if j.State == "running" {
						ui.Text("实时进度").Style(textStyleCaption(), style.NoWrap(true))
					}
				})
			}
		})
	})
}

func jobKindIcon(kind string) func() *ui.SVG {
	switch kind {
	case "channels":
		return iconRadio
	case "deploy":
		return iconDeploy
	case "gc":
		return iconDisk
	case "rollback", "prune":
		return iconClock
	case "index", "locate":
		return iconSearch
	case "git":
		return iconGit
	case "service":
		return iconServer
	case "plugin":
		return iconZap
	default:
		return iconDeploy
	}
}

// jobLogDetailPanel 是用户主动点击「详细」后才出现的只读日志区：顶部给路径
// 复制与一键返回图形视图，下方复用 textview.go 统一的 newLogView()。
func (s *Shell) jobLogDetailPanel() {
	ui.Column().Style(
		style.Width(style.Fill),
		style.Height(style.Fill),
		style.Radius(wellRadius),
		style.Background(fillWell),
		style.Padding(padRowY, padInset),
		style.Gap(gapAtom),
	).Children(func() {
		ui.Row().Style(style.Width(style.Fill), style.Align(style.Center), style.Gap(gapTight)).Children(func() {
			ui.Icon(iconTerminal()).Style(iconSize(iconXS), style.TextColor(textSecondary))
			ui.Text("详细执行日志").Style(textStyleCaptionStrong(), style.NoWrap(true))
			ui.Text(func() string {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				if j := s.currentJob(); j != nil && j.LogPath != "" {
					return middleEllipsis(j.LogPath, 56)
				}
				return ""
			}).Style(textStyleCaption(), style.SingleLine(true), style.MinWidth(0))
			ui.Row().Style(style.Grow(1))
			ui.Show(func() bool {
				_ = s.srcRev.Get()
				_ = s.job.Get()
				j := s.currentJob()
				return j != nil && j.LogPath != ""
			}, func() {
				textButton(locales.JobCopyLog()).OnClick(func() {
					if j := s.currentJob(); j != nil && j.LogPath != "" {
						if err := copyText(j.LogPath); err != nil {
							s.toastError(locales.JobCopyFailed(), err.Error())
							return
						}
						s.toastInfo(locales.JobLogCopied(), "")
					}
				})
			})
			textButton("返回图形视图").OnClick(func() {
				s.jobTab.Set("")
			})
		})
		ui.Box().Style(style.Width(style.Fill), style.Grow(1), style.MinHeight(0)).Children(func() {
			s.viewLog()
		})
	})
}

// seedPreviewJob 为 GUIX_CENTER_JOB 截图与演示提供多种真实形态的示例作业。
func seedPreviewJob(title, kind, buildLog string) *JobLine {
	if buildLog != "" {
		kind = "failed"
	}
	switch kind {
	case "channels":
		return &JobLine{
			ID:    "preview-channels",
			Title: title,
			State: "running",
			Lines: []string{
				"✓ bluebox → 49b4aab5",
				"✓ rosenthal → 0c7b110f",
				"✓ jeans → 872a5ca3",
				"! Updating channel 'guix' from Git repository at 'https://git.guix.gnu.org/guix.git'...",
			},
			Progress: &app.JobProgress{
				Kind:    "channels",
				Summary: "正在并行同步 4 个频道（已完成 3/4）…",
				Percent: 0.45,
				Metric:  "3 / 4 个频道",
				Stages: []app.JobStage{
					{ID: "resolve", Label: "同步频道源码", Status: app.StageRunning, Detail: "3/4", Progress: 0.75},
					{ID: "pull-build", Label: "构建频道环境", Status: app.StagePending, Progress: -1},
					{ID: "lock", Label: "锁定频道版本", Status: app.StagePending, Progress: -1},
					{ID: "index", Label: "刷新本地索引", Status: app.StagePending, Progress: -1},
				},
				Items: []app.JobItem{
					{ID: "ch:bluebox", Kind: "channel", Label: "bluebox", Meta: "49b4aab5", Status: app.StageDone, Detail: "已同步 · 2s", Progress: 1},
					{ID: "ch:rosenthal", Kind: "channel", Label: "rosenthal", Meta: "0c7b110f", Status: app.StageDone, Detail: "已同步 · 3s", Progress: 1},
					{ID: "ch:jeans", Kind: "channel", Label: "jeans", Meta: "872a5ca3", Status: app.StageDone, Detail: "已同步 · 2s", Progress: 1},
					{ID: "ch:guix", Kind: "channel", Label: "guix", Meta: "git.guix.gnu.org", Status: app.StageRunning, Detail: "拉取最新提交", Progress: -1},
				},
			},
		}
	case "tree":
		root := "/gnu/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-guix-system.drv"
		a := "/gnu/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-firefox-134.0.drv"
		b := "/gnu/store/cccccccccccccccccccccccccccccccc-linux-libre-6.12.4.drv"
		c := "/gnu/store/dddddddddddddddddddddddddddddddd-mesa-24.3.1.drv"
		d := "/gnu/store/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee-ripgrep-14.1.1.drv"
		ffOut := "/gnu/store/11111111111111111111111111111111-firefox-134.0"
		plan := &buildtree.Plan{
			Roots: []string{root},
			Nodes: map[string]*buildtree.Node{
				root: {ID: root, Name: "guix-system", Inputs: []string{a, b, c, d}},
				a:    {ID: a, Name: "firefox-134.0", Outputs: []string{ffOut}},
				b:    {ID: b, Name: "linux-libre-6.12.4"},
				c:    {ID: c, Name: "mesa-24.3.1"},
				d:    {ID: d, Name: "ripgrep-14.1.1"},
			},
			Items: map[string]string{ffOut: a},
		}
		tr := buildtree.NewTracker(plan)
		tr.Apply(buildtree.Event{Event: "build-started", DRV: b})
		tr.Apply(buildtree.Event{Event: "state", Builds: []buildtree.StateBuild{{DRV: b, Phase: "build", Percent: 64}}})
		tr.Apply(buildtree.Event{Event: "download-started", Item: ffOut, Size: 1000})
		tr.Apply(buildtree.Event{Event: "state", Downloads: []buildtree.StateDownload{{Item: ffOut, Size: 1000, Transferred: 720}}})
		tr.Apply(buildtree.Event{Event: "build-started", DRV: d})
		tr.Apply(buildtree.Event{Event: "build-succeeded", DRV: d})
		tr.Apply(buildtree.Event{Event: "build-started", DRV: c})
		tr.Apply(buildtree.Event{Event: "build-succeeded", DRV: c})
		snap := tr.Snapshot()
		return &JobLine{
			ID:    "preview-tree",
			Title: title,
			State: "running",
			Tree:  snap,
			Lines: []string{"building linux-libre-6.12.4...", "downloading firefox-134.0..."},
			Progress: &app.JobProgress{
				Kind:    "deploy",
				Summary: "正在构建 1 项、下载 1 项（已完成 2/5）",
				Percent: 0.62,
				Metric:  "已完成 2 / 5",
				Stages: []app.JobStage{
					{ID: "auth", Label: "验证权限", Status: app.StageDone, Detail: "已通过", Progress: 1},
					{ID: "check", Label: "检查配置", Status: app.StageDone, Detail: "<1s", Progress: 1},
					{ID: "build", Label: "预构建", Status: app.StageRunning, Detail: "2/5", Progress: 0.67},
					{ID: "system", Label: "激活系统", Status: app.StagePending, Progress: -1},
				},
			},
		}
	case "gc":
		return &JobLine{
			ID:    "preview-gc",
			Title: title,
			State: "done",
			Lines: []string{"finding garbage collector roots...", "deleting garbage...", "1.8 GiB freed"},
			Progress: &app.JobProgress{
				Kind:    "gc",
				Summary: "垃圾回收完成，已释放 1.8 GiB 存储空间",
				Percent: 1.0,
				Metric:  "已释放 1.8 GiB",
				Stages: []app.JobStage{
					{ID: "auth", Label: "验证权限", Status: app.StageDone, Detail: "已通过", Progress: 1},
					{ID: "scan", Label: "扫描活动引用", Status: app.StageDone, Detail: "2s", Progress: 1},
					{ID: "sweep", Label: "清理过期产物", Status: app.StageDone, Detail: "14s", Progress: 1},
				},
			},
		}
	case "failed":
		const name = "example-package-1.0"
		if buildLog == "" {
			buildLog = "/var/log/guix/drvs/example-package-1.0.drv.gz"
		}
		const drvID = "/gnu/store/" + name + ".drv"
		return &JobLine{
			ID:      "preview-failed",
			Title:   title,
			State:   "failed",
			Detail:  "构建失败: 构建退出码 1",
			LogPath: "/home/user/.cache/guix-center/jobs/20261226-133000.log",
			Tree: &buildtree.Snapshot{
				Roots: []string{drvID},
				Nodes: map[string]buildtree.NodeView{
					drvID: {ID: drvID, Name: name, Status: buildtree.Failed, LogFile: buildLog},
				},
				Summary: buildtree.Summary{Failed: 1},
				Done:    true,
				Err:     "构建退出码 1",
			},
			Lines: []string{
				"构建 " + name + "…",
				"✗ 失败 " + name,
				"  构建日志：" + buildLog,
				"  │ In ice-9/boot-9.scm:1685:16: In procedure raise-exception:",
				"  │ In procedure canonicalize-path: No such file or directory",
				"! 构建失败: 构建退出码 1",
			},
			Progress: &app.JobProgress{
				Kind:     "deploy",
				Summary:  "构建遇到错误（1 项失败）",
				Percent:  0.65,
				ErrorMsg: "构建失败：example-package 1.0 编译未通过",
				Stages: []app.JobStage{
					{ID: "auth", Label: "验证权限", Status: app.StageDone, Detail: "已通过", Progress: 1},
					{ID: "check", Label: "检查配置", Status: app.StageDone, Detail: "<1s", Progress: 1},
					{ID: "build", Label: "预构建", Status: app.StageFailed, Detail: "失败", Progress: 0.5},
					{ID: "system", Label: "激活系统", Status: app.StagePending, Progress: -1},
				},
			},
		}
	default:
		return &JobLine{
			ID:    "preview-deploy",
			Title: title,
			State: "running",
			Lines: []string{
				"── check 结束 (退出码 0, 0 秒)",
				"! Updating channel 'guix' from Git repository at 'https://git.guix.gnu.org/guix.git'...",
			},
			Progress: &app.JobProgress{
				Kind:    "deploy",
				Summary: "正在同步频道 guix…",
				Percent: 0.35,
				Stages: []app.JobStage{
					{ID: "auth", Label: "验证权限", Status: app.StageDone, Detail: "已通过", Progress: 1},
					{ID: "check", Label: "检查配置", Status: app.StageDone, Detail: "<1s", Progress: 1},
					{ID: "build", Label: "预构建", Status: app.StageRunning, Detail: "同步频道", Progress: -1},
					{ID: "system", Label: "激活系统", Status: app.StagePending, Progress: -1},
				},
				Items: []app.JobItem{
					{ID: "ch:guix", Kind: "channel", Label: "guix", Meta: "git.guix.gnu.org", Status: app.StageRunning, Detail: "拉取最新提交", Progress: -1},
				},
			},
		}
	}
}
