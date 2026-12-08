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

func TestFileBrowserBrowsesAndEdits(t *testing.T) {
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
	sh := New(pendingFiles{AppSource: src})
	tt := ui.NewTester(sh.pageFiles, 1000, 600)
	if sh.config.code != nil {
		t.Fatal("default view should not open a file")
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
	if !sh.config.snippetOpen.Get() || !strings.Contains(sh.config.snippetText, "define-public %demo-packages") {
		t.Fatalf("snippet %q", sh.config.snippetText)
	}
	sh.snippetEditor().Buffer.Set("(define-public %demo-packages (list a c))")
	sh.applySnippet()
	data, err := os.ReadFile(filepath.Join(root, "config.scm"))
	if err != nil || string(data) != "(define-public %demo-packages (list a c))\n" {
		t.Fatalf("saved %q %v (%s)", data, err, sh.config.snippetErr)
	}
}

// TestFileCodeBlockPositioning 验证文件页切换 define 与 openFileAtLine 均精准
// 滚动到目标行号，且非集合顶层 define 也能完整打开片段编辑器。
func TestFileCodeBlockPositioning(t *testing.T) {
	root := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	srcText := strings.Join([]string{
		";;; 模块头",
		"(define %first-val",
		"  \"alpha\")",
		"",
		";; 自定义包",
		"(define my-custom-pkg",
		"  (list \"a\" \"b\"))",
		"",
		"(define %system",
		"  (operating-system",
		"    (host-name \"demo\")))",
		"",
	}, "\n")
	if err := os.WriteFile(filepath.Join(root, "config.scm"), []byte(srcText), 0600); err != nil {
		t.Fatal(err)
	}
	core := app.New()
	defer core.WaitIdle()
	if err := core.Open(root); err != nil {
		t.Fatal(err)
	}
	core.WaitIdle()
	src := NewAppSource(core)
	sh := New(pendingFiles{AppSource: src})

	// 1. 通过 openFileAtLine 跳转到第 6 行（my-custom-pkg）
	sh.openFileAtLine("config.scm", 6)
	if sh.config.code == nil {
		t.Fatal("openFileAtLine did not load file viewer")
	}
	if got := sh.config.code.CursorPos().Line; got != 5 {
		t.Fatalf("cursor line = %d, want 5 (1-based line 6)", got)
	}
	if got := sh.config.fileDefine.Peek(); got != "my-custom-pkg" {
		t.Fatalf("synced define = %q, want my-custom-pkg", got)
	}

	// 2. 切换 define 下拉框到 %system（第 9 行），编辑器光标立即定位到第 9 行
	sh.scrollToSelectedDefine("%system")
	if got := sh.config.code.CursorPos().Line; got != 8 {
		t.Fatalf("scrollToSelectedDefine cursor line = %d, want 8 (1-based line 9)", got)
	}

	// 3. 非集合顶层 define（%system）也能通过 openSnippet 打开完整片段源码
	sh.openSnippet("config.scm#%system", "%system")
	if !strings.Contains(sh.config.snippetText, "(operating-system") {
		t.Fatalf("non-collection define snippet empty or wrong: %q", sh.config.snippetText)
	}
}

type pendingFiles struct{ *AppSource }

func (s pendingFiles) Pending() deploy.Pending { return fakeSource{}.Pending() }
