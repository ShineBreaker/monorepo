// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"os"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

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
	}
	for _, test := range tests {
		if got := collectionVisible(test.col); got != test.want {
			t.Errorf("%s: collectionVisible = %v, want %v", test.name, got, test.want)
		}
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

// TestRealRepoVisibleServices is the F1 regression on the real config:
// the six services that vanished when the system services assembly was
// hidden must be back on the services page, and the page must show the same
// 80 entries as before W35.
func TestRealRepoVisibleServices(t *testing.T) {
	m := realRepoModel(t)
	count := 0
	found := map[string]bool{}
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Kind != config.Services || !collectionVisible(*c) {
			continue
		}
		for _, sv := range c.Services {
			count++
			found[serviceEntryName(sv)] = true
		}
	}
	t.Logf("visible services=%d", count)
	if count != 80 {
		t.Errorf("visible services = %d, want 80", count)
	}
	for _, name := range []string{
		"backlight", "extend-kernel-module-loader", "modprobe-configs",
		"waydroid-gbinder", "waydroid-service-type", "zswap-zstd",
	} {
		if !found[name] {
			t.Errorf("service %q 不在任何可见服务集合里", name)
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
