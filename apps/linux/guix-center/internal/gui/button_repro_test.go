// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// TestRowButtonsVisible reproduces the W36 regression: a ButtonBase-based
// tonal/text button in a row with a growing text column must keep its text
// box and stay clickable.
func TestRowButtonsVisible(t *testing.T) {
	clicked := ""
	tt := ui.NewTester(func() {
		ui.Row().Style(s.Width(s.Fill), s.Padding(10)).Children(func() {
			ui.Column().Style(s.Grow(1)).Children(func() { ui.Text("row title") })
			// TODO(mygo 1.0): this handler changes clicked, which the view now reads once: keep it in a signal (ui.NewSignal) and give the elements showing it the signal or a function
			tonalButton("配置").OnClick(func() {
				clicked = "配置"
			})
			dangerTextButton("移除").OnClick(func() {
				clicked = "移除"
			})
		})
	}, 400, 120)
	for _, label := range []string{"配置", "移除"} {
		r, ok := tt.Find(label)
		if !ok || r.W <= 0 || r.H <= 0 {
			t.Fatalf("%s not visible: rect=%+v ok=%v texts=%v", label, r, ok, tt.Texts())
		}
		if err := tt.Click(label); err != nil {
			t.Fatalf("click %s: %v", label, err)
		}
	}
	if clicked == "" {
		t.Fatalf("no button reported a click; texts=%v", tt.Texts())
	}
}

// TestButtonBaseInRowLayout isolates mygo's ButtonBase itself: Padding,
// Background and a Text child inside a Row keep a non-zero box. The app
// helpers use Button/PrimaryButton for their intrinsic size and faces, but
// the base widget is not the cause of the missing row actions.
func TestButtonBaseInRowLayout(t *testing.T) {
	tt := ui.NewTester(func() {
		ui.Row().Style(s.Width(s.Fill), s.Padding(10)).Children(func() {
			ui.Column().Style(s.Grow(1)).Children(func() { ui.Text("row title") })
			ui.ButtonBase().Style(s.Padding(6, 12), s.Radius(8), s.Background(s.Hex("#DAE2FF"))).Children(func() {
				ui.Text("base action")
			})
		})
	}, 400, 120)
	r, ok := tt.Find("base action")
	if !ok || r.W <= 0 || r.H <= 0 {
		t.Fatalf("ButtonBase text not laid out: rect=%+v ok=%v texts=%v", r, ok, tt.Texts())
	}
}
