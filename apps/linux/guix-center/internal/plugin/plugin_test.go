// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package plugin

import (
	"bytes"
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// withUserLayer points XDG_DATA_HOME at the fixture's user layer.
func withUserLayer(t *testing.T) {
	t.Helper()
	t.Setenv("XDG_DATA_HOME", filepath.Join("testdata", "user"))
}

// byID indexes a discovery result.
func byID(plugins []Plugin) map[string]Plugin {
	out := make(map[string]Plugin, len(plugins))
	for _, p := range plugins {
		out[p.ID] = p
	}
	return out
}

// TestDiscoverLayers reads both levels: the repository shadows the user
// plugin of the same id, a user-only plugin is listed, a broken
// declaration is listed with its reason and a directory without plugin.scm
// is ignored.
func TestDiscoverLayers(t *testing.T) {
	withUserLayer(t)
	plugins := Discover(filepath.Join("testdata", "repo"))
	got := byID(plugins)

	if len(plugins) != 6 {
		t.Fatalf("plugins = %d (%v), want 6 (good, slow, badjson, missing, aktion, useronly)", len(plugins), ids(plugins))
	}
	good := got["good"]
	if good.Layer != "repo" || good.Title.ZhCN != "好插件" {
		t.Errorf("good = %+v, want the repository layer declaration", good)
	}
	if !good.Page || good.Order != 20 || len(good.Actions) != 2 {
		t.Errorf("good page = %v order = %d actions = %d", good.Page, good.Order, len(good.Actions))
	}
	if good.Scan != "scan" {
		t.Errorf("good.Scan = %q", good.Scan)
	}
	if got["useronly"].Layer != "user" || !got["useronly"].Page {
		t.Errorf("useronly = %+v", got["useronly"])
	}
	if got["missing"].Err == "" || !strings.Contains(got["missing"].Err, "scan") {
		t.Errorf("missing.Err = %q, want a scan complaint", got["missing"].Err)
	}
	// 页面插件按 order 排在前面，纯动作插件在后。
	if plugins[0].ID != "good" || plugins[len(plugins)-1].ID != "slow" {
		t.Errorf("order = %v, want good first and the page-less plugins last", ids(plugins))
	}
}

func ids(plugins []Plugin) []string {
	out := make([]string, len(plugins))
	for i, p := range plugins {
		out[i] = p.ID
	}
	return out
}

// TestParseDeclarationRejects covers the fail-closed cases: unknown
// version, missing id, missing scan, wrong top form.
func TestParseDeclarationRejects(t *testing.T) {
	tests := map[string]string{
		"not a plugin":    `(hello (id 'x) (version 1) (scan (exec "scan")))`,
		"unknown version": `(guix-center-plugin (id 'x) (version 9) (scan (exec "scan")))`,
		"missing id":      `(guix-center-plugin (version 1) (scan (exec "scan")))`,
		"missing scan":    `(guix-center-plugin (id 'x) (version 1))`,
		"action without id": `(guix-center-plugin (id 'x) (version 1) (scan (exec "scan"))
                              (actions (list (action (title (zh-CN "a")) (exec "a")))))`,
	}
	for name, src := range tests {
		t.Run(name, func(t *testing.T) {
			if _, err := ParseDeclaration([]byte(src)); err == nil {
				t.Errorf("ParseDeclaration(%s) = nil error, want failure", name)
			}
		})
	}
}

// TestScanGood decodes a report and defaults a missing status.
func TestScanGood(t *testing.T) {
	withUserLayer(t)
	p := byID(Discover(filepath.Join("testdata", "repo")))["good"]
	rep, err := Scan(p, "/repo/root")
	if err != nil {
		t.Fatal(err)
	}
	if len(rep.Sections) != 1 || len(rep.Sections[0].Rows) != 1 {
		t.Fatalf("report = %+v", rep)
	}
	row := rep.Sections[0].Rows[0]
	if row.Status != "deployed" || row.Subtitle != "/repo/root" {
		t.Errorf("row = %+v, want deployed with the repo env", row)
	}
}

// TestScanUserOnlyDefaultsUnknownStatus covers a row that declares no
// status: the interface needs one of the four known states.
func TestScanUserOnlyDefaultsUnknownStatus(t *testing.T) {
	withUserLayer(t)
	p := byID(Discover(filepath.Join("testdata", "repo")))["useronly"]
	rep, err := Scan(p, "/repo")
	if err != nil {
		t.Fatal(err)
	}
	if got := rep.Sections[0].Rows[0].Status; got != "unknown" {
		t.Errorf("status = %q, want unknown", got)
	}
}

// TestScanFailures covers timeout, bad JSON and a broken declaration.
func TestScanFailures(t *testing.T) {
	defer func(old time.Duration) { scanTimeout = old }(scanTimeout)
	scanTimeout = 200 * time.Millisecond
	withUserLayer(t)
	got := byID(Discover(filepath.Join("testdata", "repo")))
	tests := map[string]string{
		"slow":    "超时",
		"badjson": "JSON",
		"missing": "scan",
	}
	for id, want := range tests {
		t.Run(id, func(t *testing.T) {
			if _, err := Scan(got[id], "/repo"); err == nil || !strings.Contains(err.Error(), want) {
				t.Errorf("Scan = %v, want an error containing %q", err, want)
			}
		})
	}
}

// TestRunAction sends arguments as JSON on stdin and merges the output.
func TestRunAction(t *testing.T) {
	withUserLayer(t)
	p := byID(Discover(filepath.Join("testdata", "repo")))["good"]
	var out bytes.Buffer
	args := map[string]any{"package": "a"}
	if code, err := Run(context.Background(), p, "deploy", args, "/repo", &out); err != nil || code != 0 {
		t.Fatalf("Run = %d, %v, want 0 and no error", code, err)
	}
	var req struct {
		Action string         `json:"action"`
		Args   map[string]any `json:"args"`
		Repo   string         `json:"repo"`
	}
	if err := json.Unmarshal(out.Bytes(), &req); err != nil {
		t.Fatalf("动作没有回显 JSON: %v: %q", err, out.String())
	}
	if req.Action != "deploy" || req.Repo != "/repo" || req.Args["package"] != "a" {
		t.Errorf("request = %+v", req)
	}
}

// TestRunActionFailures covers a plugin action that exits non-zero, an
// undeclared action and a broken declaration.
func TestRunActionFailures(t *testing.T) {
	withUserLayer(t)
	got := byID(Discover(filepath.Join("testdata", "repo")))
	var out bytes.Buffer
	code, err := Run(context.Background(), got["aktion"], "explode", nil, "/repo", &out)
	if err == nil || !strings.Contains(err.Error(), "boom") {
		t.Errorf("Run = %v, want the stderr tail in the error", err)
	}
	if code != 3 {
		t.Errorf("exit code = %d, want the plugin's own 3", code)
	}
	if !strings.Contains(out.String(), "more detail") {
		t.Errorf("output = %q, want stdout and stderr merged", out.String())
	}
	if _, err := Run(context.Background(), got["good"], "nope", nil, "/repo", &out); err == nil {
		t.Error("undeclared action ran, want an error")
	}
	if _, err := Run(context.Background(), got["missing"], "deploy", nil, "/repo", &out); err == nil {
		t.Error("broken declaration ran, want an error")
	}
}

// TestScanOutputLimit fails a report over the cap instead of buffering it.
func TestScanOutputLimit(t *testing.T) {
	dir := t.TempDir()
	writePlugin(t, dir, "loud", `#!/bin/sh
i=0
while [ $i -lt 20000 ]; do
  printf 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'
  i=$((i+1))
done
`)
	p := byID(Discover(dir))["loud"]
	if _, err := Scan(p, "/repo"); err == nil {
		t.Error("Scan accepted an over-limit report, want a failure")
	}
}

// TestDiscoverIgnoresHalfWritten verifies a directory without plugin.scm is
// not an error: plugins may exist in a half-written state.
func TestDiscoverIgnoresHalfWritten(t *testing.T) {
	dir := t.TempDir()
	if err := os.MkdirAll(filepath.Join(dir, "guix-center", "plugins", "draft"), 0o755); err != nil {
		t.Fatal(err)
	}
	if got := Discover(dir); len(got) != 0 {
		t.Errorf("Discover = %v, want nothing for a directory without plugin.scm", ids(got))
	}
}

// writePlugin creates <dir>/guix-center/plugins/<id>/plugin.scm plus the
// scan executable.
func writePlugin(t *testing.T, dir, id, scan string) {
	t.Helper()
	pdir := filepath.Join(dir, "guix-center", "plugins", id)
	if err := os.MkdirAll(pdir, 0o755); err != nil {
		t.Fatal(err)
	}
	decl := "(guix-center-plugin (id '" + id + ") (version 1) (title (zh-CN \"" + id + "\")) (scan (exec \"scan\")))\n"
	if err := os.WriteFile(filepath.Join(pdir, "plugin.scm"), []byte(decl), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(pdir, "scan"), []byte(scan), 0o755); err != nil {
		t.Fatal(err)
	}
}
