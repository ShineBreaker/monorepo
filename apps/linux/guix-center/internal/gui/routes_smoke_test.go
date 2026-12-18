package gui

import (
	"testing"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/plugin"
)

// fullSource 在 fakeSource 之上补齐说明书板块与插件，让 /section/{id}
// 与 /plugin/{id} 两条路由有真实数据可投影。
type fullSource struct {
	fakeSource
}

func (f fullSource) Sections() []Section {
	return []Section{{ID: "machine", Title: "机器档案", Icon: "computer", Order: 10}}
}

func (f fullSource) SectionFields(id string) []Field {
	if id != "machine" {
		return nil
	}
	return []Field{
		{ID: "machine#0", Title: "主机名", Kind: "string", Value: "BrokenShine-Laptop"},
		{ID: "machine#1", Title: "eDP-1 缩放", Kind: "number", Value: "1.75"},
	}
}

func (f fullSource) SectionCollections(id string) []Collection { return nil }

func (f fullSource) Plugins() []PluginState {
	return []PluginState{{
		Plugin: plugin.Plugin{
			Declaration: plugin.Declaration{
				ID:    "waydroid",
				Title: plugin.Title{ZhCN: "Waydroid 容器", En: "Waydroid"},
				Page:  true,
			},
		},
		State: plugin.State{
			At: time.Now(),
			Report: plugin.Report{
				Sections: []plugin.Section{{
					ID: "main", Title: "容器", Kind: "rows",
					Rows: []plugin.Row{{ID: "r0", Title: "waydroid 会话", Status: "deployed"}},
				}},
			},
		},
	}}
}

// TestAllRoutesSmoke 走遍侧栏的每条路由，渲染一整帧并断言无 panic、
// 关键文本存在。fake 之外用 fullSource 覆盖 section/plugin 两条动态路由。
func TestAllRoutesSmoke(t *testing.T) {
	routes := []struct {
		path string
		want string
	}{
		{"/deploy", "GNU with Linux-Cachyos"},
		{"/deploy/history", ""},
		{"/deploy/channels", "nonguix"},
		{"/deploy/maintenance", ""},
		{"/config/software", "桌面应用"},
		{"/config/services", "openssh-service-type"},
		{"/config/system", "主机名"},
		{"/config/network", "电源键动作"},
		{"/config/desktop", "合盖动作"},
		{"/section/machine", "eDP-1 缩放"},
		{"/plugin/waydroid", "Waydroid"},
		{"/config/files", ""},
		{"/docs", "Guix 手册"},
		{"/debug", ""},
		{"/settings", ""},
		{"/no-such-route", ""}, // 未知路由：404 空态，不许 panic
	}
	for _, rt := range routes {
		t.Run(rt.path, func(t *testing.T) {
			sh := New(fullSource{})
			sh.Navigate(rt.path)
			tr := ui.NewTester(sh.View, 1208, 900)
			tr.Frame()
			if rt.want != "" && !tr.HasText(rt.want) {
				texts := tr.Texts()
				if len(texts) > 20 {
					texts = texts[:20]
				}
				t.Fatalf("route %s lacks %q; texts sample: %q", rt.path, rt.want, texts)
			}
		})
	}
}

// TestFirstFrameWithGitSignals 钉住生产首帧路径：View 里的提交对话框读
// s.git 的信号，New 必须建好它们，否则首帧渲染就是 nil 信号 panic。
func TestFirstFrameWithGitSignals(t *testing.T) {
	sh := New(fakeSource{})
	if sh.git.rev == nil || sh.git.commitOpen == nil || sh.git.commitMsg == nil {
		t.Fatal("New left the git signals unbuilt: the commit dialog panics on the first frame")
	}
	ui.NewTester(sh.View, 1208, 900)
}

// TestAllRoutesBare 首跑（无仓库）状态每条路由都不许 panic。
func TestAllRoutesBare(t *testing.T) {
	routes := []string{
		"/deploy", "/deploy/history", "/deploy/channels",
		"/deploy/maintenance", "/config/software", "/config/services",
		"/config/system", "/config/network", "/config/desktop",
		"/section/nothing", "/plugin/nothing", "/config/files",
		"/docs", "/debug", "/settings",
	}
	for _, path := range routes {
		t.Run(path, func(t *testing.T) {
			sh := New(NewBare())
			sh.Navigate(path)
			tr := ui.NewTester(sh.View, 1208, 900)
			tr.Frame()
		})
	}
}
