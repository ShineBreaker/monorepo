// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"os"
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

// TestRealRepoVisibleServices is the W37 dedup regression on the real
// config: every service entry appears exactly once across the visible
// collections, the six mixed entries are the residual view, dnsmasq is in
// its own collection, and the rendered total is still 80.
func TestRealRepoVisibleServices(t *testing.T) {
	m := realRepoModel(t)
	rendered := map[*sexp.Node]int{}
	residualNames := map[string]bool{}
	count := 0
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Kind != config.Services || !collectionVisible(*c) {
			continue
		}
		if covered, ok := serviceCoverage(*c); ok {
			for j, sv := range c.Services {
				if covered[j] {
					continue
				}
				rendered[sv]++
				count++
				residualNames[serviceEntryName(sv)] = true
			}
			continue
		}
		for _, sv := range c.Services {
			rendered[sv]++
			count++
		}
	}
	t.Logf("rendered services=%d residual=%v", count, residualNames)
	if count != 80 {
		t.Errorf("rendered services = %d, want 80", count)
	}
	for node, n := range rendered {
		if n != 1 {
			t.Errorf("service node %q rendered %d times", serviceEntryName(node), n)
		}
	}
	wantResidual := map[string]bool{
		"backlight": true, "extend-kernel-module-loader": true, "modprobe-configs": true,
		"waydroid-gbinder": true, "waydroid-service-type": true, "zswap-zstd": true,
	}
	if len(residualNames) != len(wantResidual) {
		t.Errorf("residual = %v, want %v", residualNames, wantResidual)
	}
	for name := range wantResidual {
		if !residualNames[name] {
			t.Errorf("residual 缺 %q", name)
		}
	}
	if residualNames["dnsmasq-service-type"] || residualNames["static-networking"] {
		t.Errorf("dnsmasq/static-networking 被株连进残余: %v", residualNames)
	}
	dnsmasq, err := m.Collection("lib/system/networking.scm#%system-dnsmasq-service")
	if err != nil {
		t.Fatalf("dnsmasq collection: %v", err)
	}
	if !collectionVisible(*dnsmasq) {
		t.Error("dnsmasq 集合不可见")
	}
	seen := false
	for _, sv := range dnsmasq.Services {
		if serviceEntryName(sv) == "dnsmasq-service-type" {
			seen = true
			if rendered[sv] != 1 {
				t.Errorf("dnsmasq 节点渲染 %d 次", rendered[sv])
			}
		}
	}
	if !seen {
		t.Error("dnsmasq 服务不在自己的集合里")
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

func serviceEntryName(n *sexp.Node) string {
	forms := n.Forms()
	if len(forms) < 2 {
		return n.Head()
	}
	switch forms[0].Text {
	case "service":
		return forms[1].Text
	case "simple-service":
		if forms[1].Kind == sexp.Quote && len(forms[1].Children) == 1 {
			return forms[1].Children[0].Text
		}
		return forms[1].Text
	}
	return forms[0].Text
}

// TestRealRepoResidualVM runs the actual AppSource/collectionVM path on the
// real config: the residual card carries the localized title and doc, its
// groups hold exactly the six entries without a collection define, and the
// dnsmasq card carries its own entry.
func TestRealRepoResidualVM(t *testing.T) {
	root := os.Getenv("GC_REAL_REPO")
	if root == "" {
		t.Skip("GC_REAL_REPO 未设置")
	}
	if _, err := os.Stat(root); err != nil {
		t.Skip("仓库不存在")
	}
	a := app.New()
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	defer a.WaitIdle()
	src := NewAppSource(a)
	var residual *Collection
	var dnsmasq *Collection
	for _, col := range src.Collections() {
		c := col
		switch c.ID {
		case "config.scm#%system/services":
			residual = &c
		case "lib/system/networking.scm#%system-dnsmasq-service":
			dnsmasq = &c
		}
	}
	if residual == nil {
		t.Fatal("残余卡不在服务页集合里")
	}
	if residual.Title != locales.AssemblyResidualTitle() || residual.Doc != locales.AssemblyResidualDoc() {
		t.Errorf("残余卡标题/说明 = %q / %q", residual.Title, residual.Doc)
	}
	names := map[string]bool{}
	count := 0
	for _, group := range residual.Groups {
		for _, item := range group.Items {
			names[item.Text] = true
			count++
		}
	}
	want := map[string]bool{
		"backlight": true, "extend-kernel-module-loader": true, "modprobe-configs": true,
		"waydroid-gbinder": true, "waydroid": true, "zswap-zstd": true,
	}
	if count != len(want) || len(names) != len(want) {
		t.Errorf("残余卡条目 = %v (%d 条)，want %v", names, count, want)
	}
	for name := range want {
		if !names[name] {
			t.Errorf("残余卡缺 %q", name)
		}
	}
	if names["dnsmasq"] {
		t.Error("dnsmasq 被株连进残余卡")
	}
	if residual.Count != len(want) {
		t.Errorf("Count = %d, want %d", residual.Count, len(want))
	}
	if dnsmasq == nil {
		t.Fatal("dnsmasq 卡不可见")
	}
	found := false
	for _, group := range dnsmasq.Groups {
		for _, item := range group.Items {
			if item.Text == "dnsmasq" {
				found = true
			}
		}
	}
	if !found {
		t.Errorf("dnsmasq 卡没有 dnsmasq: %+v", dnsmasq.Groups)
	}
}
