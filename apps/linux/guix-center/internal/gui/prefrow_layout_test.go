package gui

import (
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// TestControlShrinkAtRealWidth 在真机级别的窄宽度（500）下测压缩：
// 控件列 = 500-240-12-32 = 216。Autocomplete 是 provision 的真实控件类型。
func TestControlShrinkAtRealWidth(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	f := Field{ID: "x#0", Title: "provision", Kind: "symbol-list", Value: "user-processes\nnftables", IsSet: true}
	commitCount := 0
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(500)).Children(func() {
			prefRow(true, "provision", "", func() {
				sh.stringListEditor(f, func(string) { commitCount++ })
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
	// 行宽 500，行左右各 padding 16：内容盒右缘 484，控件列右对齐到
	// 这里才是正常布局，超出内容盒才是溢出。
	if r.X+r.W > 484 {
		t.Fatalf("overflows at narrow width: right=%.1f limit=484", r.X+r.W)
	}
}

// TestMultilineValueFillsControlColumn 复现多行值框缩在右缘的问题：控件
// 列是 End 对齐的列，多行值的包装列不占满时宽度由那一行提示字决定，
// 输入框只剩一小块，与同行的单行输入框左缘对不上。
func TestMultilineValueFillsControlColumn(t *testing.T) {
	sh := &Shell{config: defaultConfigState()}
	multiline := "(local-file\n  \"../../files/rules/nftables.conf\")"
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(700)).Children(func() {
			prefRow(false, "ruleset", "", func() {
				sh.schemeValueEditor("ruleset", multiline, true, func(string) {})
			})
			prefRow(true, "debug-levels", "", func() {
				sh.schemeValueEditor("debug-levels", "user-processes", true, func(string) {})
			})
		})
	}, 720, 300)
	var area, input ui.AccessInfo
	for _, info := range tt.AccessAll() {
		if info.Role != ui.RoleTextField {
			continue
		}
		switch {
		case info.Multiline:
			area = info
		case info.Value == "user-processes":
			input = info
		}
	}
	if area.Bounds.W <= 0 || input.Bounds.W <= 0 {
		t.Fatalf("no text boxes: multiline=%+v single=%+v", area.Bounds, input.Bounds)
	}
	// 控件列左缘 = 行 padding 16 + 固定标签列 260 + 间距 12 = 288，右缘 684，列宽 396。
	if area.Bounds.X < 287 || area.Bounds.X > 289 {
		t.Errorf("multiline left edge %.1f, want the control column at 288", area.Bounds.X)
	}
	if area.Bounds.X != input.Bounds.X {
		t.Errorf("multiline starts at %.1f, the single-line value at %.1f", area.Bounds.X, input.Bounds.X)
	}
	if area.Bounds.W < 390 || area.Bounds.W != input.Bounds.W {
		t.Errorf("multiline box %.1f wide, the single-line value %.1f, the column 396", area.Bounds.W, input.Bounds.W)
	}
}

func TestPrefRowCompactGivesSubtitleWideRoom(t *testing.T) {
	sub := "默认 · Whether to start the shell when the graphical session target is up."
	on := ui.NewSignal(true)
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(860)).Children(func() {
			prefRowCompact(true, "auto-start?", sub, func() {
				ui.Row().Style(s.Align(s.Center), s.Gap(gapTight)).Children(func() {
					ui.Text("已开启").Style(textStyleLabelMuted())
					ui.Switch(on, "")
				})
			})
		})
	}, 900, 200)
	tt.Frame()
	r, ok := tt.Find(sub)
	if !ok {
		t.Fatalf("subtitle missing: %v", tt.Texts())
	}
	if r.W <= 450 || r.H >= 30 {
		t.Fatalf("compact prefRow subtitle cramped: rect=%+v (want W>450, H<30)", r)
	}
}

func TestPrefRowSubtitleWithWideInputAlignsLeftEdge(t *testing.T) {
	sub := "来自机器档案 redmibook-laptop。"
	d1 := ui.NewSignal("BrokenShine-Laptop")
	d2 := ui.NewSignal("Asia/Shanghai")
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(860)).Children(func() {
			prefRow(false, "主机名", sub, func() {
				valueInput(d1).Style(s.Width(s.Fill))
			})
			prefRow(true, "时区", "", func() {
				valueInput(d2).Style(s.Width(s.Fill))
			})
		})
	}, 900, 260)
	tt.Frame()
	if !tt.HasText(sub) {
		t.Fatalf("subtitle missing: %v", tt.Texts())
	}
	var fields []ui.AccessInfo
	for _, info := range tt.AccessAll() {
		if info.Role == ui.RoleTextField {
			fields = append(fields, info)
		}
	}
	if len(fields) != 2 {
		t.Fatalf("expected 2 text fields, got %d", len(fields))
	}
	if fields[0].Bounds.X != fields[1].Bounds.X {
		t.Fatalf("input left edges misaligned: subtitled=%.1f plain=%.1f", fields[0].Bounds.X, fields[1].Bounds.X)
	}
	if fields[0].Bounds.W != fields[1].Bounds.W {
		t.Fatalf("input widths differ: subtitled=%.1f plain=%.1f", fields[0].Bounds.W, fields[1].Bounds.W)
	}
}
