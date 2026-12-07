package gui

import (
	"testing"

	s "github.com/egoist/mygo/style"
	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/internal/app"
)

// TestFirstRunRenders 首启引导页渲染出创建与打开两条路径。
func TestFirstRunRenders(t *testing.T) {
	sh := &Shell{src: firstRunFake{}, config: defaultConfigState()}
	tt := ui.NewTester(func() {
		ui.Column().Style(s.Width(900)).Children(func() {
			sh.pageDeploy("current")
		})
	}, 940, 500)
	texts := tt.Texts()
	t.Logf("texts: %v", texts)
	var create, open bool
	for _, x := range texts {
		if x == "创建并打开" {
			create = true
		}
		if x == "打开" {
			open = true
		}
	}
	if !create || !open {
		t.Fatalf("first run incomplete: create=%v open=%v", create, open)
	}
}

type firstRunFake struct{ fakeSource }

func (firstRunFake) Overview() Overview     { return Overview{} }
func (firstRunFake) Settings() app.Settings { return app.Settings{RepoPath: "/saved/but/missing"} }
