package gui

import (
	"errors"
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
)

// TestEventErrBanner 事件流错误必须上全局横幅；JobDone 错误不进横幅
// （已在作业面板）；关闭按钮清掉横幅。
func TestEventErrBanner(t *testing.T) {
	sh := New(fakeSource{})
	tr := ui.NewTester(sh.View, 1208, 900)

	// 初始无横幅。
	tr.Frame()
	if tr.HasText("外部修改冲突") {
		t.Fatal("banner visible before any event")
	}

	// 事件错误进横幅。
	sh.OnEvent(app.Event{Err: errors.New("外部修改冲突")})
	tr.Frame()
	if !tr.HasText("外部修改冲突") {
		t.Fatal("event error not shown in banner")
	}

	// JobDone 错误不覆盖横幅（作业面板是它的位置）。
	sh.OnEvent(app.Event{Kind: app.JobDone, Err: errors.New("build failed")})
	tr.Frame()
	if tr.HasText("build failed") {
		t.Error("job error leaked into banner")
	}
	if !tr.HasText("外部修改冲突") {
		t.Error("job error displaced the banner error")
	}

	// 关闭按钮清横幅。
	if err := tr.Click("×"); err != nil {
		t.Fatalf("click dismiss: %v", err)
	}
	tr.Frame()
	if tr.HasText("外部修改冲突") {
		t.Error("banner not dismissed")
	}
	if sh.eventErr.Get() != "" {
		t.Error("eventErr not cleared")
	}

	// 新错误再次出现。
	sh.OnEvent(app.Event{Err: errors.New("历史快照失败")})
	tr.Frame()
	if !tr.HasText("历史快照失败") {
		t.Error("new error not shown after dismiss")
	}
}
