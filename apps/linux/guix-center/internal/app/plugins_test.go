// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/shinebreaker/guix-center/internal/config"
)

// TestPluginsDiscoverScanAndRun drives the app integration: Open discovers
// the repository plugin, the scan snapshot arrives, and an action runs as a
// job with its stdin request intact.
func TestPluginsDiscoverScanAndRun(t *testing.T) {
	dir := t.TempDir()
	writeFile(t, filepath.Join(dir, "config.scm"), "(use-modules (gnu))\n(operating-system (host-name \"fixture\"))\n")
	pluginDir := filepath.Join(dir, "guix-center", "plugins", "hello")
	writeFile(t, filepath.Join(pluginDir, "plugin.scm"), `(guix-center-plugin
 (id 'hello)
 (version 1)
 (title (zh-CN "你好"))
 (page (order 5))
 (scan (exec "scan"))
 (actions (list (action (id 'deploy) (title (zh-CN "部署")) (exec "deploy")))))`)
	writeFile(t, filepath.Join(pluginDir, "scan"), shellHeader(t)+`printf '%s\n' '{"sections":[{"id":"rows","title":"Rows","kind":"rows","rows":[{"id":"a","title":"A","status":"deployed"}]}]}'
`)
	writeFile(t, filepath.Join(pluginDir, "deploy"), shellHeader(t)+`cat > "$GUI_CENTER_REPO/action.json"
`)
	for _, name := range []string{"scan", "deploy"} {
		if err := os.Chmod(filepath.Join(pluginDir, name), 0o755); err != nil {
			t.Fatal(err)
		}
	}

	a := New()
	events := make(chan Event, 64)
	a.Notify = func(e Event) { events <- e }
	if err := a.Open(dir); err != nil {
		t.Fatal(err)
	}
	deadline := time.After(5 * time.Second)
	for {
		select {
		case <-events:
			plugins := a.Plugins()
			if len(plugins) == 1 && !plugins[0].State.At.IsZero() {
				if plugins[0].Plugin.ID != "hello" || plugins[0].State.Err != "" {
					t.Fatalf("plugin = %+v", plugins[0])
				}
				goto scanned
			}
		case <-deadline:
			t.Fatal("plugin scan did not finish")
		}
	}

scanned:
	if err := a.RunPluginAction("hello", "deploy", map[string]any{"package": "a"}); err != nil {
		t.Fatal(err)
	}
	deadline = time.After(5 * time.Second)
	for {
		select {
		case e := <-events:
			if e.Kind != JobDone {
				continue
			}
			if e.Err != nil {
				t.Fatalf("plugin action failed: %v", e.Err)
			}
			data, err := os.ReadFile(filepath.Join(dir, "action.json"))
			if err != nil {
				t.Fatal(err)
			}
			if !strings.Contains(string(data), `"package":"a"`) {
				t.Fatalf("action stdin = %s", data)
			}
			a.WaitIdle()
			return
		case <-deadline:
			t.Fatal("plugin action did not finish")
		}
	}
}

// Two repositories may declare different plugins with the same id.
func TestSupersededPluginScan(t *testing.T) {
	t.Setenv("XDG_DATA_HOME", t.TempDir())
	roots := []string{t.TempDir(), t.TempDir()}
	for _, root := range roots {
		dir := filepath.Join(root, "guix-center", "plugins", "example")
		writeFile(t, filepath.Join(dir, "plugin.scm"), "(guix-center-plugin (id 'example) (version 1) (scan (exec \"scan\")))")
		path := filepath.Join(dir, "scan")
		writeFile(t, path, shellHeader(t)+"echo '{\"sections\":[{\"id\":\""+filepath.Base(root)+"\",\"kind\":\"rows\"}]}'\n")
		if err := os.Chmod(path, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	a := New()
	a.repo = &config.Repo{Root: roots[0]}
	discovered, release := make(chan struct{}), make(chan struct{})
	var first atomic.Bool
	a.Notify = func(e Event) {
		if e.Kind == PluginsReady && first.CompareAndSwap(false, true) {
			close(discovered)
			<-release
		}
	}
	returned := make(chan struct{})
	go func() { a.RefreshPlugins(); close(returned) }()
	<-discovered
	a.mu.Lock()
	a.repo = &config.Repo{Root: roots[1]}
	a.mu.Unlock()
	a.RefreshPlugins()
	a.WaitIdle()
	close(release)
	<-returned
	a.WaitIdle()
	got := a.Plugins()
	if len(got) != 1 || len(got[0].State.Report.Sections) != 1 || got[0].State.Report.Sections[0].ID != filepath.Base(roots[1]) {
		t.Fatalf("stale plugin scan: %+v", got)
	}
}

func writeFile(t *testing.T, path, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}
