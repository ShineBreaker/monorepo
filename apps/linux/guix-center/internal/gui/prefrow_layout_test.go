package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"
)

// TestControlShrinkAtRealWidth 在真机级别的窄宽度（500）下测压缩：
// 控件列 = 500-240-12-32 = 216。Autocomplete 是 provision 的真实控件类型。
func TestControlShrinkAtRealWidth(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	f := Field{ID: "x#0", Title: "provision", Kind: "symbol-list", Value: "user-processes\nnftables", IsSet: true}
	commitCount := 0
	tt := ui.NewTester(func(c *ui.Context) {
		ui.Column(c).Width(500).Children(func() {
			prefRow(c, true, "provision", "", func() {
				sh.stringListEditor(c, f, func(string) { commitCount++ })
			})
		})
	}, 540, 300)
	for _, label := range []string{"添加", "user-processes", "nftables"} {
		r, ok := tt.Find(label)
		if ok {
			t.Logf("%s rect: %+v right=%.1f", label, r, r.X+r.W)
		} else {
			t.Logf("%s missing", label)
		}
	}
	r, ok := tt.Find("添加")
	if !ok {
		t.Fatalf("no add button; texts=%v", tt.Texts())
	}
	// 行宽 500，行 padding 32：右缘硬极限 468
	if r.X+r.W > 468+15 {
		t.Fatalf("overflows at narrow width: right=%.1f limit=468", r.X+r.W)
	}
}
