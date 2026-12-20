// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

//go:build integration

package bundle

import (
	"context"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestLoadAndBundleHaveSameDerivation(t *testing.T) {
	guix, err := exec.LookPath("guix")
	if err != nil {
		t.Skip("guix 不在 PATH")
	}
	entry, err := filepath.Abs(filepath.Join("testdata", "system", "config.scm"))
	if err != nil {
		t.Fatal(err)
	}
	expanded, err := Expand(Options{Entry: entry})
	if err != nil {
		t.Fatal(err)
	}
	bundlePath, err := Write(t.TempDir(), "config.scm", expanded.Bytes)
	if err != nil {
		t.Fatal(err)
	}
	loadDrv := derivationOf(t, guix, entry)
	bundleDrv := derivationOf(t, guix, bundlePath)
	if loadDrv != bundleDrv {
		t.Fatalf("derivation 不同\nload:   %s\nbundle: %s", loadDrv, bundleDrv)
	}
	t.Logf("load %s", loadDrv)
	t.Logf("bundle %s", bundleDrv)
}

func derivationOf(t *testing.T, guix, config string) string {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Minute)
	defer cancel()
	cmd := exec.CommandContext(ctx, guix, "system", "build", "-d", config)
	cmd.Env = append(cmd.Environ(), "LC_ALL=C")
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("guix system build -d %s: %v\n%s", config, err, out)
	}
	lines := strings.Split(strings.TrimSpace(string(out)), "\n")
	for i := len(lines) - 1; i >= 0; i-- {
		line := strings.TrimSpace(lines[i])
		if strings.HasPrefix(line, "/gnu/store/") && strings.HasSuffix(line, ".drv") {
			return line
		}
	}
	t.Fatalf("输出里没有 derivation: %s", out)
	return ""
}
