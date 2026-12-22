// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// MD3 Expressive 物理弹簧动效词表：区分 Effects 弹簧（临界阻尼 Bounce: 0，
// 配合 Oklab 混色，绝不过冲）与 Spatial 弹簧（轻度弹性，速度连续）。
var (
	motionFastEffects    = ui.Animation{Spring: ui.SpringOptions{Duration: 150 * time.Millisecond}, Oklab: true}
	motionDefaultEffects = ui.Animation{Spring: ui.SpringOptions{Duration: 220 * time.Millisecond}, Oklab: true}
	motionFastSpatial    = ui.Animation{Spring: ui.SpringOptions{Duration: 200 * time.Millisecond, Bounce: 0.10}, Oklab: true}
	motionDefaultSpatial = ui.Animation{Spring: ui.SpringOptions{Duration: 240 * time.Millisecond, Bounce: 0.10}, Oklab: true}
	motionPage           = ui.Animation{Spring: ui.SpringOptions{Duration: 200 * time.Millisecond, Bounce: 0.06}, Oklab: true}

	// trEffect 用于行悬停、输入框焦点与纯色/边框色切换（无过冲）。
	trEffect = &ui.Transition{Animation: motionFastEffects, Colors: true}

	// trButton 用于全站按钮的按压圆角形变、微缩与 Oklab 色阶切换。
	// 使用临界阻尼 180ms 弹簧兼顾颜色不过冲与按压形变。
	trButton = &ui.Transition{
		Animation: ui.Animation{Spring: ui.SpringOptions{Duration: 180 * time.Millisecond}, Oklab: true},
		Colors:    true,
		Radius:    true,
		Pose:      true,
	}

	// trNav 用于侧栏导航激活胶囊与图标/文字色切换。
	trNav = &ui.Transition{
		Animation: motionDefaultEffects,
		Colors:    true,
		Radius:    true,
		Pose:      true,
	}

	// trCard 用于软件包瓦片、指标卡与概念卡的悬停抬升与色阶切换。
	trCard = &ui.Transition{
		Animation: motionFastSpatial,
		Colors:    true,
		Shadow:    true,
		Pose:      true,
	}

	// trSegment 用于服务分段项展开/选中时的圆角形变与底色切换。
	trSegment = &ui.Transition{
		Animation: motionDefaultSpatial,
		Colors:    true,
		Radius:    true,
	}

	// trExpand 用于服务配置区、作业日志、折叠区与横幅的展开/收起。
	trExpand = &ui.Transition{
		Animation:    ui.Animation{Spring: ui.SpringOptions{Duration: 220 * time.Millisecond, Bounce: 0.06}},
		Opacity:      true,
		ExitDuration: 160 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// trDialog 用于模态对话框入场（弹簧缩放+上浮）与快退；遮罩由 MyGo 自动同步淡入淡出。
	trDialog = &ui.Transition{
		Animation:    motionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 150 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// trDrawer 用于右侧文档抽屉滑入与滑出。
	trDrawer = &ui.Transition{
		Animation:    motionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 180 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// trFade 用于信息横幅等不改变布局高度的柔和淡入。
	trFade = &ui.Transition{
		Animation: motionDefaultEffects,
		Opacity:   true,
	}

	// trSheet 用于底部浮动批量操作条上浮与收起。
	trSheet = &ui.Transition{
		Animation:    motionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 160 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// trMenu 用于下拉框、弹出菜单与冒泡层：空间弹簧入场，Flip 自动随朝向翻转入场位移。
	trMenu = &ui.Transition{
		Animation:    motionFastSpatial,
		Opacity:      true,
		Pose:         true,
		Flip:         true,
		ExitDuration: 120 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// trToast 用于底部浮动反馈条：柔和上浮入场与收起。
	trToast = &ui.Transition{
		Animation:    motionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 160 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// trSearchShell 驱动一体化悬浮搜索壳的底色抬升、圆角形变与阴影展开。
	trSearchShell = &ui.Transition{
		Animation: motionDefaultSpatial,
		Colors:    true,
		Radius:    true,
		Shadow:    true,
		Pose:      true,
	}

	// trSearchControl 驱动右侧键帽与清空/联网搜索按钮的按需进退场。
	trSearchControl = &ui.Transition{
		Animation:    motionFastSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 120 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// trSearchResults 驱动一体化结果区平滑折叠展开与收起。
	trSearchResults = &ui.Transition{
		Animation:    ui.Animation{Spring: ui.SpringOptions{Duration: 220 * time.Millisecond, Bounce: 0.06}, Oklab: true},
		Opacity:      true,
		Pose:         true,
		ExitDuration: 150 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}
)

func menuMotion() style.Attr {
	return style.Of(
		ui.Animate(trMenu),
		style.Enter(style.Opacity(0), style.Scale(0.95), style.Translate(0, -6)),
		style.Exit(style.Opacity(0), style.Scale(0.97), style.Translate(0, -4)),
	)
}

func toastMotion() style.Attr {
	return style.Of(
		ui.Animate(trToast),
		style.Enter(style.Opacity(0), style.Scale(0.95), style.Translate(0, 16)),
		style.Exit(style.Opacity(0), style.Scale(0.96), style.Translate(0, 10)),
	)
}

func dialogMotion() style.Attr {
	return style.Of(
		ui.Animate(trDialog),
		style.Enter(style.Opacity(0), style.Scale(0.95), style.Translate(0, 12)),
		style.Exit(style.Opacity(0), style.Scale(0.97), style.Translate(0, 6)),
	)
}

func drawerMotion() style.Attr {
	return style.Of(
		ui.Animate(trDrawer),
		style.Enter(style.Opacity(0), style.Translate(28, 0)),
		style.Exit(style.Opacity(0), style.Translate(24, 0)),
	)
}

func sheetMotion() style.Attr {
	return style.Of(
		ui.Animate(trSheet),
		style.Enter(style.Opacity(0), style.Translate(0, 24)),
		style.Exit(style.Opacity(0), style.Translate(0, 18)),
	)
}

func fadeMotion() style.Attr {
	return style.Of(
		ui.Animate(trFade),
		style.Enter(style.Opacity(0)),
	)
}

func expandMotion() style.Attr {
	return style.Of(
		ui.Animate(trExpand),
		style.Enter(style.Collapse(true), style.Opacity(0)),
		style.Exit(style.Collapse(true), style.Opacity(0)),
	)
}

func searchControlMotion() style.Attr {
	return style.Of(
		ui.Animate(trSearchControl),
		style.Enter(style.Opacity(0), style.Scale(0.92), style.Translate(6, 0)),
		style.Exit(style.Opacity(0), style.Scale(0.92), style.Translate(4, 0)),
	)
}

func searchResultsMotion() style.Attr {
	return style.Of(
		ui.Animate(trSearchResults),
		style.Enter(style.Collapse(true), style.Opacity(0), style.Translate(0, -4)),
		style.Exit(style.Collapse(true), style.Opacity(0), style.Translate(0, -4)),
	)
}
