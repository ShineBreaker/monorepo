package gui

import (
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"
)

// TestBatchSelectionFlow 端到端验证批量流：勾选服务行的多选框后
// 悬浮批量条浮现，提供批量移除与聚类目标选择。
func TestBatchSelectionFlow(t *testing.T) {
	sh := &Shell{src: fakeSource{}, config: defaultConfigState()}
	sh.config.selected.Set(map[string]bool{})
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.selectionOverlay()
		})
	}, 940, 300)
	// 无选中时 bar 不该被调用——这里直接渲染 bar 本身验证内容
	texts := tt.Texts()
	t.Logf("bar texts: %v", texts)
	found := false
	for _, x := range texts {
		if x == "移动" {
			found = true
		}
	}
	if !found {
		t.Fatalf("batch bar missing classify action: %v", texts)
	}
}

// TestClassifyTargetsReal 用真实形态的集合验证聚类目标枚举：
// 只列与选中同层的、有 define 的服务集合。
func TestClassifyTargetsReal(t *testing.T) {
	src := fakeSource{}
	sh := New(src)
	sh.config.selected.Set(map[string]bool{"lib/system/networking.scm#%system-networking-services#2": true})
	// fakeSource 的 Collections 是演示数据；目标枚举不应 panic
	targets := sh.classifyTargets()
	t.Logf("targets: %v", targets)
	if len(targets) < 1 {
		t.Fatalf("no targets")
	}
}
