// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"os"
	"slices"
	"strings"

	"github.com/egoist/mygo/ui"
	"testing"

	"github.com/shinebreaker/guix-center/internal/app"
	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
	"github.com/shinebreaker/guix-center/locales"
)

func assemblyServices(covered ...bool) config.Collection {
	nodes := make([]*sexp.Node, len(covered))
	return config.Collection{Kind: config.Services, IsAssembly: true, Services: nodes, ServiceCovered: covered}
}

func TestCollectionVisible(t *testing.T) {
	tests := []struct {
		name string
		col  config.Collection
		want bool
	}{
		{"plain", config.Collection{}, true},
		{"hidden assembly", config.Collection{IsAssembly: true, AssemblyCovered: true}, false},
		{"uncovered assembly", config.Collection{IsAssembly: true, AssemblyCovered: false}, true},
		{"inline member of a visible aggregate", config.Collection{Inline: true, InlineAssembly: false}, false},
		{"inline member of a hidden assembly", config.Collection{Inline: true, InlineAssembly: true}, true},
		{"uncovered assembly also inline", config.Collection{IsAssembly: true, AssemblyCovered: false, Inline: true, InlineAssembly: false}, false},
		{"services assembly fully covered", assemblyServices(true), false},
		{"services assembly with residual", assemblyServices(true, false), true},
		{"nested services assembly", func() config.Collection {
			c := assemblyServices(true, false)
			c.Inline = true
			return c
		}(), false},
		{"services assembly without coverage data", config.Collection{Kind: config.Services, IsAssembly: true}, true},
		{"visible member of a services assembly", config.Collection{Kind: config.Services, Inline: true, InlineAssembly: true}, true},
	}
	for _, test := range tests {
		if got := collectionVisible(test.col); got != test.want {
			t.Errorf("%s: collectionVisible = %v, want %v", test.name, got, test.want)
		}
	}
}

func TestFilterUncoveredServiceGroups(t *testing.T) {
	groups := []ItemGroup{
		{Label: "mixed", Items: []Item{{Text: "a", Index: 0}, {Text: "b", Index: 1, Domain: "network"}}},
		{Items: []Item{{Text: "c", Index: 2}}},
		{Label: "empty", Items: []Item{{Text: "d", Index: 3}}},
	}
	got := filterUncoveredServiceGroups(groups, []bool{true, false, true, true})
	if len(got) != 1 || got[0].Label != "mixed" || len(got[0].Items) != 1 {
		t.Fatalf("filtered groups = %+v", got)
	}
	if item := got[0].Items[0]; item.Index != 1 || item.Text != "b" || item.Domain != "" {
		t.Errorf("kept item = %+v, want b/1 with no domain (residual entries do not fold into a domain page)", item)
	}
	if residual := filterUncoveredServiceGroups(groups, []bool{true, true, true, true}); len(residual) != 0 {
		t.Errorf("fully covered groups = %+v, want none", residual)
	}
}

func TestSectionCollectionsFileSiblings(t *testing.T) {
	m := &config.Model{
		Modules: []config.Module{
			{ID: "kernel", AttachTo: "section"},
			{ID: "services", AttachTo: "config"},
			{ID: "machines", AttachTo: "section"},
		},
		Collections: []config.Collection{
			{ID: "kernel.scm#%system-firmware", File: "lib/system/kernel.scm", Kind: config.Strings, Descriptor: "kernel"},
			{ID: "kernel.scm#%system-kernel-arguments", File: "lib/system/kernel.scm", Kind: config.Strings},
			{ID: "kernel.scm#%system-sysctl-services", File: "lib/system/kernel.scm", Kind: config.Services, Descriptor: "services"},
			{ID: "home/services.scm#%home-tool-services", File: "lib/home/services.scm", Kind: config.Services, Descriptor: "services"},
			{ID: "other.scm#%other", File: "lib/system/other.scm", Kind: config.Strings},
			{ID: "kernel.scm#%hidden", File: "lib/system/kernel.scm", Kind: config.Strings, IsAssembly: true, AssemblyCovered: true},
		},
	}
	ids := func(cols []config.Collection) map[string]bool {
		out := map[string]bool{}
		for _, c := range cols {
			out[c.ID] = true
		}
		return out
	}
	kernel := ids(sectionCollections(m, "kernel"))
	for _, id := range []string{"kernel.scm#%system-firmware", "kernel.scm#%system-kernel-arguments"} {
		if !kernel[id] {
			t.Errorf("kernel 页缺少 %s: %v", id, kernel)
		}
	}
	for _, id := range []string{"kernel.scm#%system-sysctl-services", "home/services.scm#%home-tool-services", "other.scm#%other", "kernel.scm#%hidden"} {
		if kernel[id] {
			t.Errorf("kernel 页不该有 %s: %v", id, kernel)
		}
	}
	services := ids(sectionCollections(m, "services"))
	if len(services) != 2 || !services["kernel.scm#%system-sysctl-services"] || !services["home/services.scm#%home-tool-services"] {
		t.Errorf("config 挂载的 services 页不该补文件兄弟: %v", services)
	}
	if got := sectionCollections(m, "machines"); len(got) != 0 {
		t.Errorf("machines 没有声明集合，却补出了 %+v", got)
	}
}

func TestCollectionSectionPrefersSectionDescriptor(t *testing.T) {
	m := &config.Model{
		Modules: []config.Module{
			{ID: "services", AttachTo: "config"},
			{ID: "kernel", AttachTo: "section"},
		},
		Collections: []config.Collection{
			{ID: "kernel.scm#%system-sysctl-services", File: "lib/system/kernel.scm", Descriptor: "services"},
			{ID: "kernel.scm#%system-firmware", File: "lib/system/kernel.scm", Descriptor: "kernel"},
			{ID: "kernel.scm#%system-kernel-arguments", File: "lib/system/kernel.scm"},
		},
	}
	args := m.Collections[2]
	if got := collectionSection(m, args); got != "kernel" {
		t.Errorf("collectionSection = %q, want kernel (section descriptor wins over order)", got)
	}
}

func realRepoModel(t *testing.T) *config.Model {
	t.Helper()
	root := os.Getenv("GC_REAL_REPO")
	if root == "" {
		t.Skip("GC_REAL_REPO 未设置")
	}
	if _, err := os.Stat(root); err != nil {
		t.Skip("仓库不存在")
	}
	repo, err := config.Open(root)
	if err != nil {
		t.Fatal(err)
	}
	m, err := config.Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	return m
}

// Every recognized node has one visible owner across direct and assembly
// views, independent of how many services the external repository declares.
func TestRealRepoVisibleServices(t *testing.T) {
	m := realRepoModel(t)
	all, rendered := make(map[*sexp.Node]bool), make(map[*sexp.Node]int)
	for _, c := range m.Collections {
		if c.Kind != config.Services {
			continue
		}
		covered, ok := serviceCoverage(c)
		for j, node := range c.Services {
			all[node] = true
			if collectionVisible(c) && (!ok || !covered[j]) {
				rendered[node]++
			}
		}
	}
	for node := range all {
		if rendered[node] != 1 {
			t.Errorf("%s rendered %d times", config.ServiceInstanceName(node), rendered[node])
		}
	}
}

// TestRealRepoKernelJump verifies the F4 fix end to end against the real
// model: the kernel-arguments field routes to the kernel board and the
// target collection is in that board's collection list.
func TestRealRepoKernelJump(t *testing.T) {
	m := realRepoModel(t)
	ref := ""
	for _, f := range m.Fields {
		if len(f.Path) > 0 && f.Path[len(f.Path)-1] == "kernel-arguments" {
			ref = f.CollectionRef
		}
	}
	if ref == "" {
		t.Fatal("kernel-arguments 没有 CollectionRef")
	}
	var target *config.Collection
	for i := range m.Collections {
		if m.Collections[i].ID == ref {
			target = &m.Collections[i]
		}
	}
	if target == nil {
		t.Fatalf("ref collection %s not in model", ref)
	}
	section := collectionSection(m, *target)
	if section != "kernel" {
		t.Fatalf("collectionSection = %q, want kernel", section)
	}
	inPage := false
	for _, c := range sectionCollections(m, section) {
		if c.ID == target.ID {
			inPage = true
		}
	}
	if !inPage {
		t.Errorf("target %s 不在 /section/%s 的集合清单里", target.ID, section)
	}
}

// The mixed fixture feeds a service and a computed expression through two
// levels of references. Only the service participates in indexed actions.
func TestAssemblyResidualView(t *testing.T) {
	root := t.TempDir()
	if err := os.CopyFS(root, os.DirFS("../config/testdata/assembly")); err != nil {
		t.Fatal(err)
	}
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	a := app.New()
	defer a.WaitIdle()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	src := NewAppSource(a)
	var found bool
	for _, col := range src.Collections() {
		if col.ID != "config.scm#%system/services" {
			continue
		}
		found = true
		if col.Title != locales.AssemblyResidualTitle() || col.Doc != locales.AssemblyResidualDoc() || col.Count != 1 || len(col.Groups) != 1 || len(col.Groups[0].Items) != 1 || col.Groups[0].Items[0].Text != "mixed" || col.Groups[0].Items[0].Index != 2 {
			t.Fatalf("residual card: %+v", col)
		}
		if len(col.Expressions) != 1 {
			t.Fatalf("expressions: %+v", col.Expressions)
		}
		expr := col.Expressions[0]
		if expr.file != "modules/system/mixed.scm" || !strings.HasPrefix(expr.text, "(program-file ") || expr.collectionID != "" || expr.line <= 0 {
			t.Fatalf("source: %+v", expr)
		}
		sh := New(src)
		tt := ui.NewTester(func(c *ui.Context) { sh.collectionCard(c, col, "services") }, 900, 600)
		if !slices.Contains(tt.Texts(), locales.ComputedServiceSource(expr.file, expr.line)) {
			t.Fatalf("source missing from card: %v", tt.Texts())
		}
	}
	if !found {
		t.Fatal("missing residual card")
	}
}
