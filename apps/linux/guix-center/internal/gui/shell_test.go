// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
)

// TestRouterUsesFadeTransition 窗口内导航采用 MD3E 轻量淡入（Fade Through），
// 既保证页签/侧栏切换的视觉衔接，又避免深浅栈左右滑入造成页面重叠。
func TestRouterUsesFadeTransition(t *testing.T) {
	sh := New(fakeSource{})
	if sh.router.Transition != ui.PageFade {
		t.Fatalf("router.Transition = %v, want PageFade", sh.router.Transition)
	}
	if sh.router.Animation == nil {
		t.Fatal("router.Animation = nil, want motionPage")
	}
}
