package config

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// filemapRepo builds a repository whose services collection carries one
// special-files entry: a constructor-shaped file map.
func filemapRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(define-module (config))
(use-modules (gnu))
(load "modules/services.scm")
(operating-system)
`)
	writeTestFile(t, filepath.Join(dir, "modules/services.scm"), `(define-module (services))
(use-modules (gnu) (gnu packages base))
(define %specials
  (list (simple-service 'system-special-files special-files-service-type
                        (list (list "/usr/bin/env"
                                    (file-append coreutils "/bin/env"))
                              (list "/usr/bin/zsh" (file-append zsh "/bin/zsh"))))))
`)
	return dir
}

func filemapColl(t *testing.T, m *Model) *Collection {
	t.Helper()
	c, err := m.Collection("modules/services.scm#%specials")
	if err != nil {
		t.Fatalf("collection: %v", err)
	}
	return c
}

func TestFileMapScan(t *testing.T) {
	dir := filemapRepo(t)
	m := mustLoad(t, dir)
	c := filemapColl(t, m)
	if len(c.Services) != 1 {
		t.Fatalf("services = %d", len(c.Services))
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil {
		t.Fatal("config not scanned")
	}
	if cfg.Kind != ServiceFileMap {
		t.Fatalf("kind = %q, want filemap", cfg.Kind)
	}
	if len(cfg.Pairs) != 2 {
		t.Fatalf("pairs = %d", len(cfg.Pairs))
	}
	if cfg.Pairs[0].Key.Value != "/usr/bin/env" {
		t.Errorf("key0 = %q", cfg.Pairs[0].Key.Value)
	}
	if !strings.Contains(cfg.Pairs[0].Value.Value, "file-append") {
		t.Errorf("value0 raw = %q", cfg.Pairs[0].Value.Value)
	}
	if len(cfg.Fragments) != 1 || len(cfg.Elems) != 2 {
		t.Errorf("fragments=%d elems=%d", len(cfg.Fragments), len(cfg.Elems))
	}
	// file-append 结构化
	base, subs, ok := fileAppendParts(cfg.Pairs[0].Value.Node)
	if !ok || base != "coreutils" || len(subs) != 1 || subs[0] != "/bin/env" {
		t.Errorf("fileAppendParts = %q %v %v", base, subs, ok)
	}
}

func TestFileMapScanLiteralQuoted(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(define-module (config))
(use-modules (gnu))
(load "modules/services.scm")
(operating-system)
`)
	writeTestFile(t, filepath.Join(dir, "modules/services.scm"), `(define-module (services))
(use-modules (gnu))
(define %specials
  (list (simple-service 'x special-files-service-type
                        '(("/a" (file-append coreutils "/bin/a"))))))
`)
	m := mustLoad(t, dir)
	c, err := m.Collection("modules/services.scm#%specials")
	if err != nil {
		t.Fatal(err)
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil || cfg.Kind != ServiceFileMap {
		t.Fatalf("literal quoted filemap not scanned: %+v", cfg)
	}
	if cfg.Pairs[0].Key.Value != "/a" {
		t.Errorf("key = %q", cfg.Pairs[0].Key.Value)
	}
}

func TestFileMapKeyEdit(t *testing.T) {
	dir := filemapRepo(t)
	m := mustLoad(t, dir)
	changes, err := m.SetServiceConfigPair("modules/services.scm#%specials", 0, 0, "/usr/bin/env2", cfg_value(t, m))
	if err != nil {
		t.Fatalf("SetServiceConfigPair: %v", err)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	data, _ := os.ReadFile(filepath.Join(dir, "modules/services.scm"))
	if !strings.Contains(string(data), `"/usr/bin/env2"`) {
		t.Error("key not written")
	}
	if !strings.Contains(string(data), `(file-append coreutils "/bin/env")`) {
		t.Error("value clobbered")
	}
}

// cfg_value returns the raw source value of pair 0, the value a GUI passes
// back unchanged when it edits only the key.
func cfg_value(t *testing.T, m *Model) string {
	t.Helper()
	c := filemapColl(t, m)
	cfg := c.ServiceConfig(0)
	if cfg == nil || len(cfg.Pairs) == 0 {
		t.Fatal("no cfg")
	}
	return cfg.Pairs[0].Value.Value
}

func TestFileMapAddRemove(t *testing.T) {
	dir := filemapRepo(t)
	m := mustLoad(t, dir)
	collID := "modules/services.scm#%specials"

	changes, err := m.AddServiceConfigPair(collID, 0)
	if err != nil {
		t.Fatalf("add: %v", err)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	data, _ := os.ReadFile(filepath.Join(dir, "modules/services.scm"))
	if !strings.Contains(string(data), `(list "" "")`) {
		t.Errorf("skeleton missing:\n%s", data)
	}
	m = mustLoad(t, dir)
	c := filemapColl(t, m)
	cfg := c.ServiceConfig(0)
	if cfg == nil || len(cfg.Pairs) != 3 {
		t.Fatalf("round-trip pairs = %v", cfg)
	}

	changes, err = m.RemoveServiceConfigPair(collID, 0, 2)
	if err != nil {
		t.Fatalf("remove: %v", err)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	data, _ = os.ReadFile(filepath.Join(dir, "modules/services.scm"))
	if strings.Contains(string(data), `(list "" "")`) {
		t.Error("skeleton still present")
	}
	if !strings.Contains(string(data), `/usr/bin/zsh`) {
		t.Error("neighbor clobbered")
	}
	m = mustLoad(t, dir)
	c = filemapColl(t, m)
	if cfg := c.ServiceConfig(0); cfg == nil || len(cfg.Pairs) != 2 {
		t.Errorf("round-trip after remove: %+v", cfg)
	}
}

func TestFileMapValueSnippet(t *testing.T) {
	dir := filemapRepo(t)
	m := mustLoad(t, dir)
	collID := "modules/services.scm#%specials"
	// file-append 目标整体替换
	changes, err := m.ReplaceServiceConfigPairValue(collID, 0, 0, `(file-append bash "/bin/bash")`)
	if err != nil {
		t.Fatalf("replace: %v", err)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	data, _ := os.ReadFile(filepath.Join(dir, "modules/services.scm"))
	if !strings.Contains(string(data), `(file-append bash "/bin/bash")`) {
		t.Error("value not replaced")
	}
	if !strings.Contains(string(data), `"/usr/bin/env"`) {
		t.Error("key clobbered")
	}
	// 多 form 拒绝
	m = mustLoad(t, dir)
	if _, err := m.ReplaceServiceConfigPairValue(collID, 0, 0, `(file-append a "1") (file-append b "2")`); !errors.Is(err, errs.ErrValidation) {
		t.Errorf("multi-form err = %v", err)
	}
}
