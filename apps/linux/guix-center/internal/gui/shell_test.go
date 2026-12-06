// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
)

// TestNoRouterTransition 窗口内导航不带动画：侧栏与标签是切换内容，不是导航
// 栈加深，Router 默认的滑入/淡入只会带来翻页感。
func TestNoRouterTransition(t *testing.T) {
	if got := New(fakeSource{}).router.Transition; got != ui.TransitionNone {
		t.Fatalf("router.Transition = %v, want TransitionNone", got)
	}
}
