package config

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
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

// quasiFileMapRepo builds a repository whose special-files entry is written
// in the quasiquote style Guix uses for local files: a quoted pair whose
func quasiFileMapRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(define-module (config))
(use-modules (gnu))
(load "modules/services.scm")
(operating-system)
`)
	writeTestFile(t, filepath.Join(dir, "modules/services.scm"), `(define-module (services))
(use-modules (gnu))
(define %specials
  (list (simple-service 'system-special-files special-files-service-type
                        (list `+"`"+`("udisks2/mount_options.conf"
                                ,(local-file "udisks2.conf"))
                              `+"`"+`("50-synaptics.conf"
                                ,(plain-file "50-synaptics.conf" "Option"))))))
`)
	return dir
}

// TestFileMapScanQuasiquoted pins the quasiquote shape: the pair key is the
// path string, the pair value is the expression behind the comma, and the
// fragment stays a file map instead of degrading to a string list.
func TestFileMapScanQuasiquoted(t *testing.T) {
	m := mustLoad(t, quasiFileMapRepo(t))
	c, err := m.Collection("modules/services.scm#%specials")
	if err != nil {
		t.Fatal(err)
	}
	cfg := c.ServiceConfig(0)
	if cfg == nil || cfg.Kind != ServiceFileMap {
		t.Fatalf("quasiquote 文件映射 = %+v, want filemap", cfg)
	}
	if len(cfg.Pairs) != 2 || len(cfg.Elems) != 2 || len(cfg.Fragments) != 1 {
		t.Fatalf("pairs=%d elems=%d fragments=%d", len(cfg.Pairs), len(cfg.Elems), len(cfg.Fragments))
	}
	want := []struct{ key, value string }{
		{"udisks2/mount_options.conf", `(local-file "udisks2.conf")`},
		{"50-synaptics.conf", `(plain-file "50-synaptics.conf" "Option")`},
	}
	for i, w := range want {
		p := cfg.Pairs[i]
		if p.Key.Value != w.key {
			t.Errorf("pair %d key = %q, want %q", i, p.Key.Value, w.key)
		}
		if p.Value.Value != w.value {
			t.Errorf("pair %d value = %q, want %q（展示去掉逗号）", i, p.Value.Value, w.value)
		}
		if p.Value.Node.Kind != sexp.List {
			t.Errorf("pair %d value kind = %v, want list（节点指向逗号后的表达式）", i, p.Value.Node.Kind)
		}
	}
}

// TestFileMapQuasiquoteAddEditRemove walks the whole byte path on the
// quasiquote style: a new entry is a quasiquoted skeleton, its target edits
// in place, and removal drops only that entry.
func TestFileMapQuasiquoteAddEditRemove(t *testing.T) {
	const collID = "modules/services.scm#%specials"
	dir := quasiFileMapRepo(t)
	m := mustLoad(t, dir)

	changes, err := m.AddServiceConfigPair(collID, 0)
	if err != nil {
		t.Fatalf("add: %v", err)
	}
	if got := string(changes[0].New); !strings.Contains(got, "`(\"\" ,\"\")") {
		t.Errorf("骨架没有沿用准引用风格:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}

	m = mustLoad(t, dir)
	cfg := filemapColl(t, m).ServiceConfig(0)
	if cfg == nil || len(cfg.Pairs) != 3 {
		t.Fatalf("回读 pairs = %+v", cfg)
	}
	if cfg.Pairs[2].Key.Value != "" {
		t.Errorf("新项键 = %q, want 空", cfg.Pairs[2].Key.Value)
	}

	changes, err = m.ReplaceServiceConfigPairValue(collID, 0, 2, `(local-file "extra.conf")`)
	if err != nil {
		t.Fatalf("replace value: %v", err)
	}
	if got := string(changes[0].New); !strings.Contains(got, "`(\"\" ,(local-file \"extra.conf\"))") {
		t.Errorf("逗号或反引号被破坏:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}

	m = mustLoad(t, dir)
	cfg = filemapColl(t, m).ServiceConfig(0)
	changes, err = m.SetServiceConfigPair(collID, 0, 2, "extra.conf", cfg.Pairs[2].Value.Value)
	if err != nil {
		t.Fatalf("set key: %v", err)
	}
	if got := string(changes[0].New); !strings.Contains(got, "`(\"extra.conf\" ,(local-file \"extra.conf\"))") {
		t.Errorf("键没有写回:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}

	m = mustLoad(t, dir)
	cfg = filemapColl(t, m).ServiceConfig(0)
	if cfg == nil || len(cfg.Pairs) != 3 || cfg.Pairs[2].Key.Value != "extra.conf" {
		t.Fatalf("回读键 = %+v", cfg)
	}
	changes, err = m.RemoveServiceConfigPair(collID, 0, 2)
	if err != nil {
		t.Fatalf("remove: %v", err)
	}
	if got := string(changes[0].New); strings.Contains(got, "extra.conf") {
		t.Errorf("移除后仍有残留:\n%s", got)
	}
	if err := Write(m.Repo, changes, expectedHashes(m)); err != nil {
		t.Fatal(err)
	}
	m = mustLoad(t, dir)
	if cfg := filemapColl(t, m).ServiceConfig(0); cfg == nil || len(cfg.Pairs) != 2 {
		t.Errorf("回读 pairs after remove = %+v", cfg)
	}
}
