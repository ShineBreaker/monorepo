// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package plugin

import (
	"bytes"
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestScanAndRunApplyExtraEnv(t *testing.T) {
	t.Setenv("http_proxy", "http://old:1")
	dir := t.TempDir()
	write := func(name, body string) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), []byte(body), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	write("scan", `#!/bin/sh
printf '{"sections":[{"id":"s","title":"t","rows":[{"id":"r","title":"%s","subtitle":"%s"}]}]}' "$http_proxy" "$GUI_CENTER_REPO"
`)
	write("act", `#!/bin/sh
printf '%s' "$http_proxy"
cat >/dev/null
`)
	p := Plugin{
		Dir: dir,
		Declaration: Declaration{
			ID: "env", Version: 1, Scan: "scan",
			Actions: []Action{{ID: "show", Exec: "act"}},
		},
	}
	rep, err := Scan(p, "/repo/root", "http_proxy=http://127.0.0.1:7890", "GUI_CENTER_REPO=hijack")
	if err != nil {
		t.Fatal(err)
	}
	row := rep.Sections[0].Rows[0]
	if row.Title != "http://127.0.0.1:7890" {
		t.Errorf("scan http_proxy = %q, want the extra env override", row.Title)
	}
	if row.Subtitle != "/repo/root" {
		t.Errorf("scan GUI_CENTER_REPO = %q, want /repo/root", row.Subtitle)
	}
	var out bytes.Buffer
	code, err := Run(context.Background(), p, "show", nil, "/repo/root", &out, "http_proxy=http://127.0.0.1:7890")
	if err != nil || code != 0 {
		t.Fatalf("Run = %d, %v", code, err)
	}
	if got := strings.TrimSpace(out.String()); got != "http://127.0.0.1:7890" {
		t.Errorf("action http_proxy = %q, want the extra env override", got)
	}
}
