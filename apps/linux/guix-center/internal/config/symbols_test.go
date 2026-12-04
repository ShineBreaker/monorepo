// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"errors"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

const symbolRepo = "testdata/symbol-resolution"

// TestResolveAcrossFiles covers the lookup rules: a define in the
// referring file wins, otherwise the last define of the load order does,
// and a symbol no loaded file defines stays nil.
func TestResolveAcrossFiles(t *testing.T) {
	m := mustLoad(t, symbolRepo)
	tests := []struct {
		queryFile  string
		symbol     string
		defineFile string
		want       string
	}{
		{"config.scm", "%system-console-services", "modules/system/base-services.scm", "console-a-service-type"},
		{"config.scm", "%dup-services", "modules/system/dup-b.scm", "dup-b-service-type"},
		{"config.scm", "%pick-services", "config.scm", "pick-local-service-type"},
		{"modules/system/dup-a.scm", "%pick-services", "modules/system/dup-a.scm", "pick-module-service-type"},
		{"modules/system/dup-b.scm", "%system-base-daemons", "modules/system/base-services.scm", "daemon-b-service-type"},
	}
	for _, tc := range tests {
		node := m.Resolve(tc.queryFile, tc.symbol)
		if node == nil {
			t.Errorf("Resolve(%q, %q) = nil", tc.queryFile, tc.symbol)
			continue
		}
		data := m.Files[tc.defineFile].Data
		if node.Start < 0 || node.End > len(data) {
			t.Errorf("%s 的节点不在 %s 里: [%d,%d)", tc.symbol, tc.defineFile, node.Start, node.End)
			continue
		}
		if got := string(data[node.Start:node.End]); !strings.Contains(got, tc.want) {
			t.Errorf("Resolve(%q, %q) = %q, want %q", tc.queryFile, tc.symbol, got, tc.want)
		}
	}
	for _, symbol := range []string{"%base-services", "%base-file-systems", "%nowhere"} {
		if node := m.Resolve("config.scm", symbol); node != nil {
			t.Errorf("外部符号 %s 不该解析到 %v", symbol, node)
		}
	}
}

// TestSymbolReferenceCollections checks the environment-level entries
// that a symbol reference expands, and that the included defines are
// marked inline with the environment's layer.
func TestSymbolReferenceCollections(t *testing.T) {
	m := mustLoad(t, symbolRepo)
	services, err := m.Collection("config.scm#%system/services")
	if err != nil {
		t.Fatal(err)
	}
	// 2 个控制台服务 + 2 个守护进程 + 后定义的 1 个 + nginx + 直接写出的
	// simple-service；%base-services 在仓库外不计，map 块只读不计。
	if len(services.Services) != 7 {
		t.Fatalf("环境 services = %d, want 7: %v", len(services.Services), serviceTargets(services))
	}
	wantTargets := []string{
		"console-a-service-type", "console-b-service-type",
		"daemon-a-service-type", "daemon-b-service-type",
		"dup-b-service-type", "nginx-service-type", "extra",
	}
	if got := serviceTargets(services); !equalStrings(got, wantTargets) {
		t.Errorf("环境 services = %v, want %v", got, wantTargets)
	}
	if services.Inline {
		t.Error("环境级集合是入口，不该标 Inline")
	}

	packages, err := m.Collection("config.scm#%system/packages")
	if err != nil {
		t.Fatal(err)
	}
	if got := packageValues(packages); !equalStrings(got, []string{"a", "b", "c"}) {
		t.Errorf("环境 packages = %v, want [a b c]", got)
	}

	for id, layer := range map[string]Layer{
		"modules/system/base-services.scm#%system-console-services": System,
		"modules/system/base-services.scm#%system-base-daemons":     System,
		"modules/system/dup-b.scm#%dup-services":                    System,
		"modules/home/base-services.scm#%home-base-services":        Home,
		"modules/home/base-packages.scm#%home-base-packages":        Home,
	} {
		c, err := m.Collection(id)
		if err != nil {
			t.Errorf("Collection(%q): %v", id, err)
			continue
		}
		if !c.Inline || c.Layer != layer {
			t.Errorf("%s inline=%v layer=%s, want true %s", id, c.Inline, c.Layer, layer)
		}
	}
	// 先定义的 %dup-services 被后定义的覆盖，不在入口的展开里。
	if c, err := m.Collection("modules/system/dup-a.scm#%dup-services"); err != nil {
		t.Error(err)
	} else if c.Inline {
		t.Errorf("%s 不该标 Inline", c.ID)
	}
	// 自引用的集合识别为服务集合，条目为空，加载不报错。
	self, err := m.Collection("modules/system/more-services.scm#%self-services")
	if err != nil {
		t.Fatalf("%v: %+v", err, m.Issues)
	}
	if self.Kind != Services || len(self.Services) != 0 {
		t.Errorf("自引用集合 = %+v", self)
	}
	for _, issue := range m.Issues {
		t.Errorf("issue: %s: %s", issue.File, issue.Message)
	}
}

// TestSymbolReferenceRemoval removes the simple-service that an append
// takes as one argument: it is a service entry like (service …), not a
// part of a literal list.
func TestSymbolReferenceRemoval(t *testing.T) {
	const id = "config.scm#%system/services"
	m := mustLoad(t, symbolRepo)
	c, err := m.Collection(id)
	if err != nil {
		t.Fatal(err)
	}
	index := -1
	for i, service := range c.Services {
		if serviceTarget(service) == "extra" {
			index = i
		}
	}
	if index < 0 {
		t.Fatalf("没有识别出 simple-service: %v", serviceTargets(c))
	}
	changes, err := m.RemoveItem(id, index)
	if err != nil {
		t.Fatal(err)
	}
	if len(changes) != 1 {
		t.Fatalf("changes = %d", len(changes))
	}
	got := string(changes[0].New)
	if strings.Contains(got, "'extra") {
		t.Errorf("simple-service 没有移除:\n%s", got)
	}
	checkValidChange(t, changes[0])

	// 引用来的服务条目不在入口文件里，按索引移除要拒绝而不是写坏它。
	if _, err := m.RemoveItem(id, 0); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("移除外部服务 err = %v, want ErrUnsupportedShape", err)
	}
}

// TestSpecificationsInsideAppend descends into (specifications->packages
// '(…)) written directly as an append argument.
func TestSpecificationsInsideAppend(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "specs")
   (packages (append (specifications->packages '("a" "b"))
                     (list "c")))))
%system
`)
	m := mustLoad(t, dir)
	c, err := m.Collection("config.scm#%system/packages")
	if err != nil {
		t.Fatal(err)
	}
	if c.Kind != Packages {
		t.Fatalf("kind = %s, want packages", c.Kind)
	}
	if got := packageValues(c); !equalStrings(got, []string{"a", "b", "c"}) {
		t.Fatalf("items = %v, want [a b c]", got)
	}
	changes, err := m.AddPackage(c.ID, "d")
	if err != nil {
		t.Fatal(err)
	}
	if got := string(changes[0].New); !strings.Contains(got, `(list "c" "d")`) {
		t.Errorf("新包没有落进字面列表:\n%s", got)
	}
	checkValidChange(t, changes[0])
}

// TestFileSystemsNotPackages keeps a mount table out of the package
// collections: it is a read-only file-systems collection.
func TestFileSystemsNotPackages(t *testing.T) {
	m := mustLoad(t, symbolRepo)
	for _, id := range []string{
		"modules/system/file-systems.scm#%file-systems-config",
		"modules/system/file-systems.scm#%tmpfs",
	} {
		c, err := m.Collection(id)
		if err != nil {
			t.Errorf("Collection(%q): %v", id, err)
			continue
		}
		if c.Kind != FileSystems {
			t.Errorf("%s kind = %s, want file-systems", id, c.Kind)
		}
		if len(c.Items) != 0 {
			t.Errorf("%s 是只读集合，却带条目 %v", id, c.Items)
		}
		if c.Layer != System {
			t.Errorf("%s layer = %s, want system", id, c.Layer)
		}
	}
	for _, c := range m.Collections {
		if c.Kind != Packages {
			continue
		}
		for _, item := range c.Items {
			if item.Value == "tmpfs" || item.Value == "btrfs" {
				t.Errorf("%s 把挂载点当成包: %v", c.ID, item.Value)
			}
		}
	}
	const id = "modules/system/file-systems.scm#%file-systems-config"
	if _, err := m.AddPackage(id, "hello"); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("AddPackage err = %v, want ErrUnsupportedShape", err)
	}
	if _, err := m.RemoveItem(id, 0); !errors.Is(err, errs.ErrUnsupportedShape) {
		t.Errorf("RemoveItem err = %v, want ErrUnsupportedShape", err)
	}
}

// TestRealShapeServicesAppend counts the entries of a single-file
// configuration whose services (append …) mixes a map block, a let
// block, literal lists, a simple-service argument and an external
// %base-…-services symbol.
func TestRealShapeServicesAppend(t *testing.T) {
	m := mustLoad(t, "testdata/real-shape")
	tests := []struct {
		id   string
		want []string
	}{
		{"config.scm#%system/services", []string{"beesd-conf", "root-services"}},
		{"config.scm#%home/services", []string{"home-telemetry-service-type", "extend-fontconfig", "adhoc-services"}},
	}
	for _, tc := range tests {
		c, err := m.Collection(tc.id)
		if err != nil {
			t.Errorf("Collection(%q): %v", tc.id, err)
			continue
		}
		if got := serviceTargets(c); !equalStrings(got, tc.want) {
			t.Errorf("%s = %v, want %v", tc.id, got, tc.want)
		}
	}
	for _, issue := range m.Issues {
		t.Errorf("issue: %s: %s", issue.File, issue.Message)
	}
}

func serviceTargets(c *Collection) []string {
	targets := make([]string, 0, len(c.Services))
	for _, service := range c.Services {
		targets = append(targets, serviceTarget(service))
	}
	return targets
}

func packageValues(c *Collection) []string {
	values := make([]string, 0, len(c.Items))
	for _, item := range c.Items {
		values = append(values, item.Value)
	}
	return values
}

func equalStrings(got, want []string) bool {
	if len(got) != len(want) {
		return false
	}
	for i := range want {
		if got[i] != want[i] {
			return false
		}
	}
	return true
}
