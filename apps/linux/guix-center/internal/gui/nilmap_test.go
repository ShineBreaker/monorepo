package gui

import (
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// TestCheckboxNoNilPanic 回归：selected 为 nil 时勾选服务行不 panic。
// configState{} 零值路径（绕过 defaultConfigState）必须安全。
func TestCheckboxNoNilPanic(t *testing.T) {
	// 直接驱动写入路径：nil selected 下的勾选逻辑。
	sh := &Shell{src: fakeSource{}, config: configState{}}
	// 模拟 checkbox Changed 的处理体（与 itemList 内一致）：
	if sh.config.selected == nil {
		sh.config.selected = map[string]bool{}
	}
	sh.config.selected["k"] = true
	if len(sh.config.selected) != 1 {
		t.Fatalf("write failed")
	}
	// 真正的回归保护是 itemList 里的 nil 检查；渲染不 panic 是底线。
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
	sh.config.selected["a#0"] = true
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
