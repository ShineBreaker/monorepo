package gui

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/locales"
)

func TestFirstCatalogAdditionCreatesOneUndoableEdit(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	root := t.TempDir()
	const original = "(use-modules (gnu))\n(operating-system (host-name \"host\"))\n"
	entry := filepath.Join(root, "config.scm")
	if err := os.WriteFile(entry, []byte(original), 0o600); err != nil {
		t.Fatal(err)
	}
	if out, err := exec.Command("git", "init", "-q", root).CombinedOutput(); err != nil {
		t.Fatalf("git init: %s %v", out, err)
	}
	core := app.New()
	defer core.WaitIdle()
	if err := core.Open(root); err != nil {
		t.Fatal(err)
	}
	sh := &Shell{src: NewAppSource(core), config: defaultConfigState()}
	sh.addFromCatalog("packages", CatalogResult{Name: "ripgrep", Module: "gnu packages rust-apps"})
	open, pick := sh.landingSignals()
	if !open.Get() || pick.Get() < 0 || sh.landing.options[pick.Get()].CollectionID != "" {
		t.Fatalf("first destination: %+v (%s)", sh.landing, sh.config.actionErr.Get())
	}
	if data, err := os.ReadFile(entry); err != nil || string(data) != original {
		t.Fatalf("changed before confirmation: %s, %v", data, err)
	}
	tt := ui.NewTester(sh.landingDialog, 720, 480)
	if err := tt.Click(locales.ActionAdd()); err != nil {
		t.Fatal(err)
	}
	if sh.config.actionErr.Get() != "" {
		t.Fatal(sh.config.actionErr.Get())
	}
	module := filepath.Join(root, "modules/packages/guix/rust-apps.scm")
	data, err := os.ReadFile(module)
	if err != nil || !strings.Contains(string(data), "(specifications->packages '(\"ripgrep\"))") {
		t.Fatalf("module: %s, %v", data, err)
	}
	snaps, err := core.Snapshots()
	if err != nil || len(snaps) != 2 {
		t.Fatalf("history: %v, %v", snaps, err)
	}
	if err := core.RestoreTo(snaps[1].Hash); err != nil {
		t.Fatal(err)
	}
	if data, err := os.ReadFile(entry); err != nil || string(data) != original {
		t.Fatalf("restored entry: %s, %v", data, err)
	}
	if _, err := os.Stat(module); !os.IsNotExist(err) {
		t.Fatalf("restored module: %v", err)
	}
}
