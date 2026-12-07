package gui

import (
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// TestCheckboxNoNilPanic 回归：选中集为空时勾选服务行不 panic，写入经
// selected 信号按值替换，行镜像信号跟得上；渲染也不 panic。
func TestCheckboxNoNilPanic(t *testing.T) {
	// defaultConfigState 建的空选中集是唯一合法初值：信号的构造归它管，
	// 零值 configState 没有可用的信号。
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	// 行勾选框的处理体（与 itemList 内一致）：
	sh.setRowSelected("k", true)
	if len(sh.config.selected.Peek()) != 1 {
		t.Fatalf("write failed")
	}
	sh.setRowSelected("k", false)
	if len(sh.config.selected.Peek()) != 0 {
		t.Fatalf("unwrite failed")
	}
	col := Collection{ID: "c#%x", Kind: "services", Define: "%x",
		Groups: []ItemGroup{{Items: []Item{{Text: "x-service", Index: 0}}}}}
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(800)).Children(func() {
			sh.itemList(col, "services")
		})
	}, 840, 300)
	if len(tt.Texts()) == 0 {
		t.Fatalf("nothing rendered")
	}
}

// TestBatchBarOnSelection 勾选状态非空时批量条渲染。
func TestBatchBarOnSelection(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh.setRowSelected("a#0", true)
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.selectionOverlay()
		})
	}, 940, 300)
	found := false
	for _, x := range tt.Texts() {
		if len(x) >= 3 && len(x) >= 6 && x[:6] == "已选" {
			found = true
		}
	}
	if !found {
		t.Fatalf("batch bar missing: %v", tt.Texts())
	}
}
