// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"sync"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
)

// testWindow 是脱屏测试的窗口。生产里应用的通知经 win.Update 回到窗口线程，
// mygo 的信号只在窗口线程写；测试没有那条线程，后台 goroutine 直接调 OnEvent
// 会与测试线程的渲染抢同一个信号（-race 下可见）。这里把通知排进队列，测试
// 线程在每帧之前排空，写信号的只有测试线程。
type testWindow struct {
	*ui.Tester
	shell *Shell
	mu    sync.Mutex
	queue []app.Event
	// observe 看到应用发来的每个事件，跑在发事件的后台 goroutine 上：
	// 只能做通道之类的并发安全动作，不写界面状态。
	observe func(app.Event)
}

// newTestWindow 建窗口并把应用的通知接到队列上。
func newTestWindow(core *app.App, s *Shell, view func()) *testWindow {
	w := &testWindow{shell: s}
	core.Notify = w.post
	w.Tester = ui.NewTester(view, 1100, 700)
	return w
}

// post 收下后台 goroutine 的通知：排进队列，同时让 observe 看见。
func (w *testWindow) post(e app.Event) {
	w.mu.Lock()
	w.queue = append(w.queue, e)
	w.mu.Unlock()
	if w.observe != nil {
		w.observe(e)
	}
}

// drain 在测试线程上把排队的事件落到外壳。落地时可能再产生事件，所以循环到空。
func (w *testWindow) drain() {
	for {
		w.mu.Lock()
		batch := w.queue
		w.queue = nil
		w.mu.Unlock()
		if len(batch) == 0 {
			return
		}
		for _, e := range batch {
			w.shell.OnEvent(e)
		}
	}
}

func (w *testWindow) Frame() {
	w.drain()
	w.Tester.Frame()
}

func (w *testWindow) Click(label string) error {
	w.drain()
	return w.Tester.Click(label)
}

func (w *testWindow) ClickAt(p ui.Point) {
	w.drain()
	w.Tester.ClickAt(p)
}

func (w *testWindow) Key(mods ui.Modifiers, key ui.Key) {
	w.drain()
	w.Tester.Key(mods, key)
}

func (w *testWindow) Type(s string) {
	w.drain()
	w.Tester.Type(s)
}
