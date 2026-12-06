package gui

import (
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/deploy"
	"github.com/shinebreaker/guix-center/locales"
)

func TestFileBrowserOpensSelectedFileWithPendingChanges(t *testing.T) {
	root := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	for path, data := range map[string]string{"config.scm": "(define-public %demo-packages (list a b))\n", "unloaded.lock": "unmanaged\n", ".hidden/n.scm": "hidden"} {
		full := filepath.Join(root, path)
		if err := os.MkdirAll(filepath.Dir(full), 0700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(full, []byte(data), 0600); err != nil {
			t.Fatal(err)
		}
	}
	core := app.New()
	defer core.WaitIdle()
	if err := core.Open(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	src := NewAppSource(core)
	if paths := src.Files(); !slices.Contains(paths, "unloaded.lock") || slices.Contains(paths, ".hidden/n.scm") {
		t.Fatalf("files %v", paths)
	}
	sh := &Shell{src: pendingFiles{AppSource: src}, config: defaultConfigState()}
	tt := ui.NewTester(sh.pageFiles, 1000, 600)
	if sh.config.code != nil {
		t.Fatal("expected initial comparison")
	}
	if err := tt.Click("unloaded.lock"); err != nil {
		t.Fatal(err)
	}
	if sh.config.code == nil || sh.config.code.Buffer.String() != "unmanaged\n" || !sh.config.code.ReadOnly {
		t.Fatalf("selected %q", sh.config.codePath)
	}
	if err := tt.Click("config.scm"); err != nil {
		t.Fatal(err)
	}
	if err := tt.Click(locales.ActionEditSnippet()); err != nil {
		t.Fatal(err)
	}
	if !sh.config.snippetOpen || !strings.Contains(sh.config.snippetText, "define-public %demo-packages") {
		t.Fatalf("snippet %q", sh.config.snippetText)
	}
	sh.snippetEditor().Buffer.Set("(define-public %demo-packages (list a c))")
	sh.applySnippet()
	data, err := os.ReadFile(filepath.Join(root, "config.scm"))
	if err != nil || string(data) != "(define-public %demo-packages (list a c))\n" {
		t.Fatalf("saved %q %v (%s)", data, err, sh.config.snippetErr)
	}
}

type pendingFiles struct{ *AppSource }

func (s pendingFiles) Pending() deploy.Pending { return fakeSource{}.Pending() }
