package gui

import (
	"testing"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/testrepo"
)

func TestClassifyTargetsRealRepo(t *testing.T) {
	copyRoot := testrepo.Copy(t)
	a := app.New()
	if err := a.Open(copyRoot); err != nil {
		t.Fatal(err)
	}
	a.WaitIdle()
	sh := New(NewAppSource(a))
	// 模拟选中系统层与 home 层各一项
	cols := sh.src.Collections()
	var sysKey, homeKey string
	for _, col := range cols {
		if col.Kind != "services" {
			continue
		}
		for _, g := range col.Groups {
			for _, it := range g.Items {
				key := col.ID + "#" + itoa(it.Index)
				if col.Layer == "system" && sysKey == "" {
					sysKey = key
				}
				if col.Layer == "home" && homeKey == "" {
					homeKey = key
				}
			}
		}
	}
	t.Logf("sys key=%s home key=%s", sysKey, homeKey)
	if sysKey == "" {
		t.Fatal("no system service to select")
	}
	sh.config.selected.Set(map[string]bool{sysKey: true})
	targets := sh.classifyTargets()
	t.Logf("system-only targets: %v", targets)
	if len(targets) < 2 {
		t.Fatalf("too few targets for system selection: %v", targets)
	}
	if homeKey != "" {
		now := sh.config.selected.Peek()
		now[homeKey] = true
		sh.config.selected.Set(now)
		targets2 := sh.classifyTargets()
		t.Logf("both-layer targets: %v", targets2)
	}
}
