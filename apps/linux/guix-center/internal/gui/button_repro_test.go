// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
)

// TestRowButtonsVisible reproduces the W36 regression: a ButtonBase-based
// tonal/text button in a row with a growing text column must keep its text
// box and stay clickable.
func TestRowButtonsVisible(t *testing.T) {
	clicked := ""
	tt := ui.NewTester(func(c *ui.Context) {
		ui.Row(c).FillWidth().Padding(10).Children(func() {
			ui.Column(c).Grow(1).Children(func() { ui.Text(c, "row title") })
			if tonalButton(c, "配置").Clicked() {
				clicked = "配置"
			}
			if dangerTextButton(c, "移除").Clicked() {
				clicked = "移除"
			}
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
	tt := ui.NewTester(func(c *ui.Context) {
		ui.Row(c).FillWidth().Padding(10).Children(func() {
			ui.Column(c).Grow(1).Children(func() { ui.Text(c, "row title") })
			ui.ButtonBase(c).Padding(6, 12).Radius(8).Background(ui.Hex("#DAE2FF")).Children(func() {
				ui.Text(c, "base action")
			})
		})
	}, 400, 120)
	r, ok := tt.Find("base action")
	if !ok || r.W <= 0 || r.H <= 0 {
		t.Fatalf("ButtonBase text not laid out: rect=%+v ok=%v texts=%v", r, ok, tt.Texts())
	}
}
