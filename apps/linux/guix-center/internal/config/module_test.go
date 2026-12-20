// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// writeModuleTree lays out one fixture file per map entry under dir.
func writeModuleTree(t *testing.T, dir string, files map[string]string) {
	t.Helper()
	for rel, content := range files {
		writeTestFile(t, filepath.Join(dir, filepath.FromSlash(rel)), content)
	}
}

// fileTexts reads the current bytes of every change file after applying
// them, keyed by repo-relative path.
func applyModuleChanges(t *testing.T, dir string, changes []Change) map[string]string {
	t.Helper()
	out := make(map[string]string)
	for _, change := range changes {
		writeTestFile(t, filepath.Join(dir, filepath.FromSlash(change.File)), string(change.New))
	}
	for _, change := range changes {
		data, err := os.ReadFile(filepath.Join(dir, filepath.FromSlash(change.File)))
		if err != nil {
			t.Fatal(err)
		}
		out[change.File] = string(data)
	}
	return out
}

// TestModuleDiscovery covers a daviwil/dotfiles-style repository: the entry
// imports modules by name, the files live at their module path under the
// repository root, and Guix's own modules never produce issues.
func TestModuleDiscovery(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(use-modules (gnu)
             (gnu services)
             (my utils))
(define my-os
  (operating-system
    (services exp-one)))
`,
		"my/utils.scm": `(define-module (my utils)
  #:use-module (gnu services)
  #:export (exp-one))

(define exp-one 'one)
`,
	})
	m := mustLoad(t, dir)
	if m.Files["my/utils.scm"] == nil {
		t.Fatalf("my/utils.scm 未按模块名发现加载, LoadOrder = %v", m.LoadOrder)
	}
	if m.LoadOrder[0] != "config.scm" {
		t.Errorf("LoadOrder[0] = %q, want config.scm 保持入口在前", m.LoadOrder[0])
	}
	if len(m.DetectedLoadPaths) != 1 || m.DetectedLoadPaths[0] != "." {
		t.Errorf("DetectedLoadPaths = %v, want [\".\"]", m.DetectedLoadPaths)
	}
	for _, issue := range m.Issues {
		if strings.Contains(issue.Message, "gnu") || issue.File == "config.scm" {
			t.Errorf("外部模块不应产生 issue: %+v", issue)
		}
	}
	site, ok := m.resolveSite("config.scm", "exp-one")
	if !ok || site.file != "my/utils.scm" {
		t.Errorf("exp-one 应解析到 my/utils.scm, got %+v ok=%v", site, ok)
	}
}

// TestModuleDiscoveryUnderModulesDir resolves modules below the
// conventional modules directory when the root does not provide them.
func TestModuleDiscoveryUnderModulesDir(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": "(use-modules (helpers net))\n",
		"modules/helpers/net.scm": `(define-module (helpers net)
  #:export (net-services))

(define net-services 'net)
`,
	})
	m := mustLoad(t, dir)
	if m.Files["modules/helpers/net.scm"] == nil {
		t.Fatalf("modules/helpers/net.scm 未加载, LoadOrder = %v", m.LoadOrder)
	}
	if len(m.DetectedLoadPaths) != 1 || m.DetectedLoadPaths[0] != "modules" {
		t.Errorf("DetectedLoadPaths = %v, want [\"modules\"]", m.DetectedLoadPaths)
	}
}

// TestModuleDeclaredLoadPaths switches the search roots to the declared
// load paths: the default roots are no longer consulted.
func TestModuleDeclaredLoadPaths(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm":              "(use-modules (mine one))\n",
		"dotfiles/mine/one.scm":   "(define-module (mine one))\n",
		"modules/mine/shadow.scm": "(define-module (mine shadow))\n",
	})
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	repo.LoadPaths = []string{"dotfiles"}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	if m.Files["dotfiles/mine/one.scm"] == nil {
		t.Errorf("dotfiles/mine/one.scm 应加载, LoadOrder = %v", m.LoadOrder)
	}
	if len(m.DetectedLoadPaths) != 1 || m.DetectedLoadPaths[0] != "dotfiles" {
		t.Errorf("DetectedLoadPaths = %v, want [\"dotfiles\"]", m.DetectedLoadPaths)
	}
}

// TestModuleFirstRootWins loads the same module name from the first
// search root that provides it and records each root once.
func TestModuleFirstRootWins(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm":           "(use-modules (dup mod) (only mod))\n",
		"dup/mod.scm":          "(define-module (dup mod))\n",
		"modules/dup/mod.scm":  "(define-module (dup mod))\n",
		"modules/only/mod.scm": "(define-module (only mod))\n",
	})
	m := mustLoad(t, dir)
	if m.Files["dup/mod.scm"] == nil {
		t.Errorf("根下的 dup/mod.scm 应先命中, LoadOrder = %v", m.LoadOrder)
	}
	if m.Files["modules/dup/mod.scm"] != nil {
		t.Errorf("modules/dup/mod.scm 不应加载, 首个命中根优先")
	}
	if m.Files["modules/only/mod.scm"] == nil {
		t.Errorf("modules/only/mod.scm 应加载, LoadOrder = %v", m.LoadOrder)
	}
	if len(m.DetectedLoadPaths) != 2 || m.DetectedLoadPaths[0] != "." || m.DetectedLoadPaths[1] != "modules" {
		t.Errorf("DetectedLoadPaths = %v, want [\".\" \"modules\"] 按首次命中去重", m.DetectedLoadPaths)
	}
}

// TestModuleNameRejectsTraversal does not load a module whose name has
// segments that could escape the repository, even when a file exists at
// the mapped path.
func TestModuleNameRejectsTraversal(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm":     "(use-modules (.. secret) (. hidden))\n",
		".. /secret.scm": "",
	})
	// Remove the bogus helper file; instead plant a real escape target.
	writeTestFile(t, filepath.Join(dir, "x.scm"), "")
	m := mustLoad(t, dir)
	if len(m.Files) != 1 {
		t.Errorf("非法模块名不得加载任何文件, Files = %v", keysOfFiles(m))
	}
	if len(m.Issues) != 0 {
		t.Errorf("非法模块名静默跳过, 不产生 issue: %+v", m.Issues)
	}
}

func keysOfFiles(m *Model) []string {
	var out []string
	for rel := range m.Files {
		out = append(out, rel)
	}
	return out
}

// TestModuleUseModuleAndAutoload discovers modules through the
// #:use-module and #:autoload clauses of a define-module form.
func TestModuleUseModuleAndAutoload(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": "(use-modules (host core))\n(host-services)\n",
		"host/core.scm": `(define-module (host core)
  #:use-module ((host parts) #:select (part-one))
  #:autoload (host lazy) (lazy-one)
  #:export (host-services))

(define host-services (list part-one lazy-one))
`,
		"host/parts.scm": `(define-module (host parts)
  #:export (part-one))

(define part-one 'one)
`,
		"host/lazy.scm": `(define-module (host lazy)
  #:export (lazy-one))

(define lazy-one 'lazy)
`,
	})
	m := mustLoad(t, dir)
	for _, rel := range []string{"host/core.scm", "host/parts.scm", "host/lazy.scm"} {
		if m.Files[rel] == nil {
			t.Errorf("%s 应加载, LoadOrder = %v", rel, m.LoadOrder)
		}
	}
	site, ok := m.resolveSite("host/core.scm", "part-one")
	if !ok || site.file != "host/parts.scm" {
		t.Errorf("part-one 应经 #:select 解析到 host/parts.scm, got %+v ok=%v", site, ok)
	}
	if _, ok := m.resolveSite("host/core.scm", "lazy-one"); !ok {
		t.Errorf("lazy-one 应经 #:autoload 解析")
	}
}

// TestModuleUseServiceModulesFamily resolves the use-service-modules
// shorthand against the local search roots too.
func TestModuleUseServiceModulesFamily(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm":                        "(use-service-modules networking)\n",
		"gnu/services/networking.scm":       "(define-module (gnu services networking) #:export (dhcpcd-service-type))\n(define dhcpcd-service-type 'type)\n",
		"modules/gnu/services/shepherd.scm": "(define-module (gnu services shepherd))\n",
	})
	m := mustLoad(t, dir)
	if m.Files["gnu/services/networking.scm"] == nil {
		t.Errorf("本地 gnu/services/networking.scm 应遮蔽 Guix 同名模块, LoadOrder = %v", m.LoadOrder)
	}
	if m.Files["modules/gnu/services/shepherd.scm"] != nil {
		t.Errorf("未引用的模块不应加载")
	}
}

// TestModuleCycleTerminates imports two modules into each other; the
// walk must terminate with both files loaded.
func TestModuleCycleTerminates(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": "(use-modules (cyc a))\n",
		"cyc/a.scm":  "(define-module (cyc a)\n  #:use-module (cyc b)\n  #:export (a-val))\n(define a-val 'a)\n",
		"cyc/b.scm":  "(define-module (cyc b)\n  #:use-module (cyc a)\n  #:export (b-val))\n(define b-val 'b)\n",
	})
	m := mustLoad(t, dir)
	if m.Files["cyc/a.scm"] == nil || m.Files["cyc/b.scm"] == nil {
		t.Fatalf("环中两个模块都应加载, LoadOrder = %v", m.LoadOrder)
	}
	if len(m.LoadOrder) != 3 {
		t.Errorf("LoadOrder = %v, 环不应造成重复加载", m.LoadOrder)
	}
}

// moduleVisibilityFixture is one repo shared by the visibility matrix:
// utils.scm exports exp-one through #:export, defines pub-one with
// define-public, and keeps priv-one private; other.scm exports exp-two.
func moduleVisibilityFixture() map[string]string {
	return map[string]string{
		"config.scm": `(use-modules ((my utils) #:select (exp-one)))
(define use1 exp-one)
(define use2 priv-one)
(define use3 pub-one)
(define use4 exp-two)
`,
		"my/utils.scm": `(define-module (my utils)
  #:use-module (gnu)
  #:export (exp-one))

(define exp-one 'one)
(define-public pub-one 'pub)
(define priv-one 'priv)
(define use-self priv-one)
`,
		"my/other.scm": `(define-module (my other)
  #:export (exp-two))

(define exp-two 'two)
`,
	}
}

// TestModuleVisibilityMatrix is the export-visibility truth table for
// cross-file resolution out of a module-importing caller.
func TestModuleVisibilityMatrix(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, moduleVisibilityFixture())
	m := mustLoad(t, dir)
	cases := []struct {
		name     string
		symbol   string
		wantOK   bool
		wantFile string
	}{
		{"#:select 列出的导出符号可见", "exp-one", true, "my/utils.scm"},
		{"私有符号不可见", "priv-one", false, ""},
		{"define-public 未列入 #:select 不可见", "pub-one", false, ""},
		{"未导入模块的导出符号不可见", "exp-two", false, ""},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			site, ok := m.resolveSite("config.scm", tc.symbol)
			if ok != tc.wantOK {
				t.Fatalf("resolve(%q) ok = %v, want %v", tc.symbol, ok, tc.wantOK)
			}
			if ok && site.file != tc.wantFile {
				t.Errorf("resolve(%q) file = %q, want %q", tc.symbol, site.file, tc.wantFile)
			}
		})
	}
}

// TestModulePrivateVisibleWithinFile keeps private defines usable inside
// their own file.
func TestModulePrivateVisibleWithinFile(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, moduleVisibilityFixture())
	m := mustLoad(t, dir)
	site, ok := m.resolveSite("my/utils.scm", "priv-one")
	if !ok || site.file != "my/utils.scm" {
		t.Errorf("文件内部私有符号应可见, got %+v ok=%v", site, ok)
	}
	info, ok := m.lookupSymbol("my/utils.scm", "priv-one")
	if !ok || info.File != "my/utils.scm" {
		t.Errorf("lookupSymbol 文件内部私有符号应可见, got %+v ok=%v", info, ok)
	}
}

// TestModuleImportConstraints covers #:hide and #:prefix resolution.
func TestModuleImportConstraints(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(use-modules ((my utils) #:hide (exp-one))
             ((my other) #:prefix o:))
(define use1 exp-one)
(define use2 pub-one)
(define use3 o:exp-two)
(define use4 exp-two)
`,
		"my/utils.scm": `(define-module (my utils)
  #:export (exp-one))

(define exp-one 'one)
(define-public pub-one 'pub)
`,
		"my/other.scm": `(define-module (my other)
  #:export (exp-two))

(define exp-two 'two)
`,
	})
	m := mustLoad(t, dir)
	if _, ok := m.resolveSite("config.scm", "exp-one"); ok {
		t.Errorf("#:hide 排除的符号不可见")
	}
	site, ok := m.resolveSite("config.scm", "pub-one")
	if !ok || site.file != "my/utils.scm" {
		t.Errorf("未隐藏的 define-public 应可见, got %+v ok=%v", site, ok)
	}
	site, ok = m.resolveSite("config.scm", "o:exp-two")
	if !ok || site.file != "my/other.scm" {
		t.Errorf("前缀引用应解析到 my/other.scm, got %+v ok=%v", site, ok)
	}
	if _, ok := m.resolveSite("config.scm", "exp-two"); ok {
		t.Errorf("前缀导入下原名不可见")
	}
	// The references index keys the prefixed reference under the
	// define's own name.
	refs := m.symbolReferences("exp-two")
	found := false
	for _, ref := range refs {
		if ref.File == "config.scm" {
			found = true
		}
	}
	if !found {
		t.Errorf("o:exp-two 的引用应计入 exp-two, refs = %+v", refs)
	}
}

// TestModuleSymbolReferencesExcludeUnresolved counts only the references
// that truly resolve to the define.
func TestModuleSymbolReferencesExcludeUnresolved(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, moduleVisibilityFixture())
	m := mustLoad(t, dir)
	for _, ref := range m.symbolReferences("priv-one") {
		if ref.File == "config.scm" {
			t.Errorf("config.scm 的 priv-one 不解析到定义, 不应计入引用")
		}
	}
	foundSelf := false
	for _, ref := range m.symbolReferences("priv-one") {
		if ref.File == "my/utils.scm" {
			foundSelf = true
		}
	}
	if !foundSelf {
		t.Errorf("my/utils.scm 内部的 priv-one 自引用应计入")
	}
	foundUse := false
	for _, ref := range m.symbolReferences("exp-one") {
		if ref.File == "config.scm" {
			foundUse = true
		}
	}
	if !foundUse {
		t.Errorf("config.scm 的 exp-one 应计入引用")
	}
}

// TestMixedLoadAndModules keeps the legacy shared environment for files
// a (load …) edge reaches, even when they declare their own module.
func TestMixedLoadAndModules(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(use-modules ((my utils) #:select (exp-one)))
(load "modules/extra.scm")
(define use1 exp-one)
(define use2 %extra-services)
`,
		"my/utils.scm": `(define-module (my utils)
  #:export (exp-one))

(define exp-one 'one)
`,
		"modules/extra.scm": `(define-module (extra)
  #:export (extra-public))

(define %extra-services 'legacy)
(define extra-public 'x)
`,
	})
	m := mustLoad(t, dir)
	if m.Files["modules/extra.scm"] == nil {
		t.Fatal("modules/extra.scm 应经 load 加载")
	}
	site, ok := m.resolveSite("config.scm", "%extra-services")
	if !ok || site.file != "modules/extra.scm" {
		t.Errorf("load 边到达的文件保留共享环境可见性, got %+v ok=%v", site, ok)
	}
	// A module-edge file not exported still leaks nothing.
	if _, ok := m.resolveSite("modules/extra.scm", "exp-one"); ok {
		t.Errorf("模块文件不会反向泄漏: extra.scm 未导入 (my utils)")
	}
}

// TestRenameModuleExportedSymbol renames an exported binding: the
// define, the own-file #:export clause, the importer's #:select entry
// and the importer's references all rewrite, and the result reloads.
func TestRenameModuleExportedSymbol(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(use-modules ((my utils) #:select (exp-one priv-one)))
(define use1 exp-one)
(define use2 priv-one)
`,
		"my/utils.scm": `(define-module (my utils)
  #:use-module (gnu)
  #:export (exp-one))

(define exp-one 'one)
(define priv-one 'priv)
(define use-self exp-one)
`,
	})
	m := mustLoad(t, dir)
	changes, err := m.RenameDefine("my/utils.scm", "exp-one", "export-one")
	if err != nil {
		t.Fatal(err)
	}
	texts := applyModuleChanges(t, dir, changes)
	utils := texts["my/utils.scm"]
	if !strings.Contains(utils, "#:export (export-one)") {
		t.Errorf("#:export 子句应同步:\n%s", utils)
	}
	if !strings.Contains(utils, "(define export-one 'one)") {
		t.Errorf("define 应改名:\n%s", utils)
	}
	if !strings.Contains(utils, "(define use-self export-one)") {
		t.Errorf("文件内引用应改名:\n%s", utils)
	}
	if strings.Contains(utils, "exp-one") {
		t.Errorf("utils.scm 不应再出现 exp-one:\n%s", utils)
	}
	config := texts["config.scm"]
	if !strings.Contains(config, "#:select (export-one priv-one)") {
		t.Errorf("调用方 #:select 条目应同步:\n%s", config)
	}
	if !strings.Contains(config, "(define use1 export-one)") {
		t.Errorf("调用方引用应改名:\n%s", config)
	}
	// priv-one 不解析到 exp-one 的模块, 条目保持原样。
	if !strings.Contains(config, "priv-one") {
		t.Errorf("无关条目 priv-one 保持原样:\n%s", config)
	}
	// The renamed tree reloads and resolves under the new name.
	m2 := mustLoad(t, dir)
	site, ok := m2.resolveSite("config.scm", "export-one")
	if !ok || site.file != "my/utils.scm" {
		t.Errorf("重载后 export-one 应解析, got %+v ok=%v", site, ok)
	}
	if _, ok := m2.resolveSite("config.scm", "exp-one"); ok {
		t.Errorf("重载后 exp-one 不再解析")
	}
}

// TestRenameModulePrivateSymbol renames a private binding: nothing
// outside its own file changes.
func TestRenameModulePrivateSymbol(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(use-modules ((my utils) #:select (exp-one)))
(define use1 exp-one)
(define use2 priv-one)
`,
		"my/utils.scm": `(define-module (my utils)
  #:export (exp-one))

(define exp-one 'one)
(define priv-one 'priv)
(define use-self priv-one)
`,
	})
	m := mustLoad(t, dir)
	changes, err := m.RenameDefine("my/utils.scm", "priv-one", "private-one")
	if err != nil {
		t.Fatal(err)
	}
	texts := applyModuleChanges(t, dir, changes)
	utils := texts["my/utils.scm"]
	if !strings.Contains(utils, "(define private-one 'priv)") || !strings.Contains(utils, "(define use-self private-one)") {
		t.Errorf("文件内 define 与自引用应改名:\n%s", utils)
	}
	if len(texts) != 1 {
		config, err := os.ReadFile(filepath.Join(dir, "config.scm"))
		if err != nil {
			t.Fatal(err)
		}
		if strings.Contains(string(config), "private-one") {
			t.Errorf("私有符号改名不应触及其他文件:\n%s", config)
		}
		for file := range texts {
			if file != "my/utils.scm" {
				t.Errorf("不应改写 %s", file)
			}
		}
	}
	m2 := mustLoad(t, dir)
	if _, ok := m2.resolveSite("config.scm", "private-one"); ok {
		t.Errorf("私有符号跨文件不可见")
	}
	if _, ok := m2.resolveSite("my/utils.scm", "private-one"); !ok {
		t.Errorf("文件内 private-one 应可见")
	}
}

// TestRenameModulePrefixedReference rewrites only the unprefixed tail of
// a reference written through the import's #:prefix.
func TestRenameModulePrefixedReference(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(use-modules ((my utils) #:prefix u:))
(define use1 u:exp-one)
`,
		"my/utils.scm": `(define-module (my utils)
  #:export (exp-one))

(define exp-one 'one)
`,
	})
	m := mustLoad(t, dir)
	changes, err := m.RenameDefine("my/utils.scm", "exp-one", "export-one")
	if err != nil {
		t.Fatal(err)
	}
	texts := applyModuleChanges(t, dir, changes)
	config := texts["config.scm"]
	if !strings.Contains(config, "(define use1 u:export-one)") {
		t.Errorf("前缀引用只改尾部:\n%s", config)
	}
	if !strings.Contains(config, "#:prefix u:") {
		t.Errorf("#:prefix 本身不改:\n%s", config)
	}
}

// TestRenameDoesNotTouchModuleNames never rewrites the module name
// segments of use-modules or define-module forms, even when a segment
// spells the renamed symbol.
func TestRenameDoesNotTouchModuleNames(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(use-modules ((exp-one utils) #:select (exp-one)))
(define use1 exp-one)
`,
		"exp-one/utils.scm": `(define-module (exp-one utils)
  #:use-module (gnu)
  #:export (exp-one))

(define exp-one 'one)
`,
	})
	m := mustLoad(t, dir)
	changes, err := m.RenameDefine("exp-one/utils.scm", "exp-one", "export-one")
	if err != nil {
		t.Fatal(err)
	}
	texts := applyModuleChanges(t, dir, changes)
	utils := texts["exp-one/utils.scm"]
	if !strings.Contains(utils, "(define-module (exp-one utils)") {
		t.Errorf("define-module 的模块名不改:\n%s", utils)
	}
	config := texts["config.scm"]
	if !strings.Contains(config, "((exp-one utils) #:select (export-one))") {
		t.Errorf("模块名段不改而 #:select 条目改:\n%s", config)
	}
	m2 := mustLoad(t, dir)
	site, ok := m2.resolveSite("config.scm", "export-one")
	if !ok || site.file != "exp-one/utils.scm" {
		t.Errorf("重载后 export-one 应解析, got %+v ok=%v", site, ok)
	}
}

// TestModuleAutoloadEntriesRename rewrites the binding list of an
// #:autoload clause that names the target module.
func TestModuleAutoloadEntriesRename(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm": `(define-module (top main)
  #:autoload (my utils) (exp-one)
  #:export (main-val))

(define main-val exp-one)
`,
		"my/utils.scm": `(define-module (my utils)
  #:export (exp-one))

(define exp-one 'one)
`,
	})
	m := mustLoad(t, dir)
	changes, err := m.RenameDefine("my/utils.scm", "exp-one", "export-one")
	if err != nil {
		t.Fatal(err)
	}
	texts := applyModuleChanges(t, dir, changes)
	config := texts["config.scm"]
	if !strings.Contains(config, "#:autoload (my utils) (export-one)") {
		t.Errorf("#:autoload 绑定表应同步:\n%s", config)
	}
	if !strings.Contains(config, "(my utils)") {
		t.Errorf("模块名不改:\n%s", config)
	}
}

// TestRenameSkipsTmpAndUnloadedOwnDefine ensures RenameDefine never rewrites
// runtime bundle outputs under tmp/ or an unloaded file that defines its own
// top-level symbol of the same name.
func TestRenameSkipsTmpAndUnloadedOwnDefine(t *testing.T) {
	dir := t.TempDir()
	writeModuleTree(t, dir, map[string]string{
		"config.scm":            "(load \"lib.scm\")\n(define %os (list %svc))\n",
		"lib.scm":               "(define %svc (list 'a))\n",
		"tmp/config.scm":        "(define %svc (list 'a))\n(define %os (list %svc))\n",
		"other/independent.scm": "(define %svc (list 'b))\n(define %use %svc)\n",
	})
	m := mustLoad(t, dir)
	changes, err := m.RenameDefine("lib.scm", "%svc", "%svc-renamed")
	if err != nil {
		t.Fatal(err)
	}
	for _, ch := range changes {
		if ch.File == "tmp/config.scm" || ch.File == "other/independent.scm" {
			t.Errorf("不应改写 %s", ch.File)
		}
	}
}
