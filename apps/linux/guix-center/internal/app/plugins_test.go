// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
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

func writeFile(t *testing.T, path, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
}
