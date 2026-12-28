// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package mygokit

import (
	"time"

	"github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// MD3 Expressive 物理弹簧动效词表：区分 Effects 弹簧（临界阻尼 Bounce: 0，
// 配合 Oklab 混色，绝不过冲）与 Spatial 弹簧（轻度弹性，速度连续）。
var (
	MotionFastEffects    = ui.Animation{Spring: ui.SpringOptions{Duration: 150 * time.Millisecond}, Oklab: true}
	MotionDefaultEffects = ui.Animation{Spring: ui.SpringOptions{Duration: 220 * time.Millisecond}, Oklab: true}
	MotionFastSpatial    = ui.Animation{Spring: ui.SpringOptions{Duration: 200 * time.Millisecond, Bounce: 0.10}, Oklab: true}
	MotionDefaultSpatial = ui.Animation{Spring: ui.SpringOptions{Duration: 240 * time.Millisecond, Bounce: 0.10}, Oklab: true}
	MotionPage           = ui.Animation{Spring: ui.SpringOptions{Duration: 200 * time.Millisecond, Bounce: 0.06}, Oklab: true}

	// TrEffect 用于行悬停、输入框焦点与纯色/边框色切换（无过冲）。
	TrEffect = &ui.Transition{Animation: MotionFastEffects, Colors: true}

	// TrButton 用于全站按钮的按压圆角形变、微缩与 Oklab 色阶切换。
	// 使用临界阻尼 180ms 弹簧兼顾颜色不过冲与按压形变。
	TrButton = &ui.Transition{
		Animation: ui.Animation{Spring: ui.SpringOptions{Duration: 180 * time.Millisecond}, Oklab: true},
		Colors:    true,
		Radius:    true,
		Pose:      true,
	}

	// TrNav 用于侧栏导航激活胶囊与图标/文字色切换。
	TrNav = &ui.Transition{
		Animation: MotionDefaultEffects,
		Colors:    true,
		Radius:    true,
		Pose:      true,
	}

	// TrCard 用于软件包瓦片、指标卡与概念卡的悬停抬升与色阶切换。
	TrCard = &ui.Transition{
		Animation: MotionFastSpatial,
		Colors:    true,
		Shadow:    true,
		Pose:      true,
	}

	// TrSegment 用于服务分段项展开/选中时的圆角形变与底色切换。
	TrSegment = &ui.Transition{
		Animation: MotionDefaultSpatial,
		Colors:    true,
		Radius:    true,
	}

	// TrExpand 用于服务配置区、作业日志、折叠区与横幅的展开/收起。
	TrExpand = &ui.Transition{
		Animation:    ui.Animation{Spring: ui.SpringOptions{Duration: 220 * time.Millisecond, Bounce: 0.06}},
		Opacity:      true,
		ExitDuration: 160 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// TrDialog 用于模态对话框入场（弹簧缩放+上浮）与快退；遮罩由 MyGo 自动同步淡入淡出。
	TrDialog = &ui.Transition{
		Animation:    MotionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 150 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// TrDrawer 用于右侧文档抽屉滑入与滑出。
	TrDrawer = &ui.Transition{
		Animation:    MotionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 180 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// TrFade 用于信息横幅等不改变布局高度的柔和淡入。
	TrFade = &ui.Transition{
		Animation: MotionDefaultEffects,
		Opacity:   true,
	}

	// TrSheet 用于底部浮动批量操作条上浮与收起。
	TrSheet = &ui.Transition{
		Animation:    MotionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 160 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// TrMenu 用于下拉框、弹出菜单与冒泡层：空间弹簧入场，Flip 自动随朝向翻转入场位移。
	TrMenu = &ui.Transition{
		Animation:    MotionFastSpatial,
		Opacity:      true,
		Pose:         true,
		Flip:         true,
		ExitDuration: 120 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// TrToast 用于底部浮动反馈条：柔和上浮入场与收起。
	TrToast = &ui.Transition{
		Animation:    MotionDefaultSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 160 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// TrSearchShell 驱动一体化悬浮搜索壳的底色抬升、圆角形变与阴影展开。
	TrSearchShell = &ui.Transition{
		Animation: MotionDefaultSpatial,
		Colors:    true,
		Radius:    true,
		Shadow:    true,
		Pose:      true,
	}

	// TrSearchControl 驱动右侧键帽与清空/联网搜索按钮的按需进退场。
	TrSearchControl = &ui.Transition{
		Animation:    MotionFastSpatial,
		Opacity:      true,
		Pose:         true,
		ExitDuration: 120 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}

	// TrSearchResults 驱动一体化结果区平滑折叠展开与收起。
	TrSearchResults = &ui.Transition{
		Animation:    ui.Animation{Spring: ui.SpringOptions{Duration: 220 * time.Millisecond, Bounce: 0.06}, Oklab: true},
		Opacity:      true,
		Pose:         true,
		ExitDuration: 150 * time.Millisecond,
		ExitEase:     ui.EaseIn,
	}
)

func MenuMotion() style.Attr {
	return style.Of(
		ui.Animate(TrMenu),
		style.Enter(style.Opacity(0), style.Scale(0.95), style.Translate(0, -6)),
		style.Exit(style.Opacity(0), style.Scale(0.97), style.Translate(0, -4)),
	)
}

func ToastMotion() style.Attr {
	return style.Of(
		ui.Animate(TrToast),
		style.Enter(style.Opacity(0), style.Scale(0.95), style.Translate(0, 16)),
		style.Exit(style.Opacity(0), style.Scale(0.96), style.Translate(0, 10)),
	)
}

func DialogMotion() style.Attr {
	return style.Of(
		ui.Animate(TrDialog),
		style.Enter(style.Opacity(0), style.Scale(0.95), style.Translate(0, 12)),
		style.Exit(style.Opacity(0), style.Scale(0.97), style.Translate(0, 6)),
	)
}

func DrawerMotion() style.Attr {
	return style.Of(
		ui.Animate(TrDrawer),
		style.Enter(style.Opacity(0), style.Translate(28, 0)),
		style.Exit(style.Opacity(0), style.Translate(24, 0)),
	)
}

func SheetMotion() style.Attr {
	return style.Of(
		ui.Animate(TrSheet),
		style.Enter(style.Opacity(0), style.Translate(0, 24)),
		style.Exit(style.Opacity(0), style.Translate(0, 18)),
	)
}

func FadeMotion() style.Attr {
	return style.Of(
		ui.Animate(TrFade),
		style.Enter(style.Opacity(0)),
	)
}

func ExpandMotion() style.Attr {
	return style.Of(
		ui.Animate(TrExpand),
		style.Enter(style.Collapse(true), style.Opacity(0)),
		style.Exit(style.Collapse(true), style.Opacity(0)),
	)
}

func SearchControlMotion() style.Attr {
	return style.Of(
		ui.Animate(TrSearchControl),
		style.Enter(style.Opacity(0), style.Scale(0.92), style.Translate(6, 0)),
		style.Exit(style.Opacity(0), style.Scale(0.92), style.Translate(4, 0)),
	)
}

func SearchResultsMotion() style.Attr {
	return style.Of(
		ui.Animate(TrSearchResults),
		style.Enter(style.Collapse(true), style.Opacity(0), style.Translate(0, -4)),
		style.Exit(style.Collapse(true), style.Opacity(0), style.Translate(0, -4)),
	)
}
