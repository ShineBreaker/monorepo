// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"os"
	"testing"
)

// TestAssemblyClassification pins the distinction between wiring and values:
// the environment services list and a services append are assemblies, while
// a firmware list of package variables is not. It also pins the coverage
// rule: an assembly whose reference has no same-kind collection, as the
// mixed %system-mixed-services define has none, stays visible.
func TestAssemblyClassification(t *testing.T) {
	m := mustLoad(t, "testdata/assembly")
	type want struct{ assembly, covered bool }
	tests := map[string]want{
		"config.scm#%system/services":                        {true, false},
		"config.scm#%system/packages":                        {true, true},
		"modules/system/services.scm#%system-services":       {true, true},
		"modules/system/services.scm#%system-extra-services": {true, true},
		"modules/system/services.scm#%system-all-services":   {true, false},
		"modules/system/firmware.scm#%system-firmware":       {false, false},
	}
	seen := map[string]bool{}
	for _, c := range m.Collections {
		expected, ok := tests[c.ID]
		if !ok {
			continue
		}
		seen[c.ID] = true
		if c.IsAssembly != expected.assembly {
			t.Errorf("%s IsAssembly = %v, want %v (kind %s, define %s)", c.ID, c.IsAssembly, expected.assembly, c.Kind, c.Define)
		}
		if c.AssemblyCovered != expected.covered {
			t.Errorf("%s AssemblyCovered = %v, want %v", c.ID, c.AssemblyCovered, expected.covered)
		}
	}
	for id := range tests {
		if !seen[id] {
			t.Errorf("collection %s not loaded", id)
		}
	}
	// The mixed define is not a collection, which is what makes the
	// assembly above uncovered.
	if _, err := m.Collection("modules/system/mixed.scm#%system-mixed-services"); err == nil {
		t.Error("混合 define 被推断成了集合")
	}
	// The firmware list has a package record entry, not a collection
	// reference; the task's firmware-vs-system-services distinction.
	fw, err := m.Collection("modules/system/firmware.scm#%system-firmware")
	if err != nil {
		t.Fatal(err)
	}
	if fw.IsAssembly {
		t.Errorf("firmware 含 package 记录条目却被标成装配: %+v", fw)
	}
	if len(fw.Items) != 2 {
		t.Errorf("firmware items = %d, want 2", len(fw.Items))
	}
}

// TestSuggestLandingSkipsAssemblies keeps wiring collections out of the
// landing list: adding to one has no own list to land in.
func TestSuggestLandingSkipsAssemblies(t *testing.T) {
	m := mustLoad(t, "testdata/assembly")
	for _, kind := range []Kind{Packages, Services} {
		landing, err := m.SuggestLanding(kind, "gnu packages emacs")
		if err != nil {
			t.Fatal(err)
		}
		if len(landing.Options) == 0 {
			t.Errorf("%s 没有落点候选", kind)
		}
		for _, opt := range landing.Options {
			c, err := m.Collection(opt.CollectionID)
			if err != nil {
				t.Fatal(err)
			}
			if c.IsAssembly {
				t.Errorf("%s 落点包含装配集合 %s", kind, opt.CollectionID)
			}
		}
	}
}

func realRepoModel(t *testing.T) *Model {
	t.Helper()
	root := os.Getenv("GC_REAL_REPO")
	if root == "" {
		t.Skip("GC_REAL_REPO 未设置")
	}
	if _, err := os.Stat(root); err != nil {
		t.Skip("仓库不存在")
	}
	return mustLoad(t, root)
}

// TestRealRepoAssemblyCoverage is the W35f regression on the real config:
// the system services environment has four linked mixed defines that are
// not collections, so it stays visible; the home assemblies are fully
// covered and stay hidden.
func TestRealRepoAssemblyCoverage(t *testing.T) {
	m := realRepoModel(t)
	tests := map[string]struct{ assembly, covered bool }{
		"config.scm#%system/services":                    {true, false},
		"home.scm#%home/services":                        {true, true},
		"home.scm#%home/packages":                        {true, true},
		"lib/system/kernel.scm#%system-firmware":         {false, false},
		"lib/system/kernel.scm#%system-kernel-arguments": {false, false},
	}
	for id, expected := range tests {
		c, err := m.Collection(id)
		if err != nil {
			t.Errorf("Collection(%q): %v", id, err)
			continue
		}
		if c.IsAssembly != expected.assembly || c.AssemblyCovered != expected.covered {
			t.Errorf("%s assembly=%v covered=%v, want %v %v", id, c.IsAssembly, c.AssemblyCovered, expected.assembly, expected.covered)
		}
	}
	for _, id := range []string{
		"lib/system/hardware.scm#%system-udev-services",
		"lib/system/hardware.scm#%system-usb-autosuspend-udev",
		"lib/system/virtualization.scm#%system-waydroid-services",
		"lib/system/hardware.scm#%system-kernel-modules-services",
	} {
		if _, err := m.Collection(id); err == nil {
			t.Errorf("%s is now a collection; update the coverage test", id)
		}
	}
	packages, err := m.SuggestLanding(Packages, "gnu packages emacs")
	if err != nil {
		t.Fatal(err)
	}
	for _, opt := range packages.Options {
		c, _ := m.Collection(opt.CollectionID)
		if c != nil && c.IsAssembly {
			t.Errorf("包落点包含装配集合 %s", opt.CollectionID)
		}
		if opt.CollectionID == "home.scm#%home/packages" {
			t.Error("home.scm#%home/packages 仍是包落点")
		}
	}
	services, err := m.SuggestLanding(Services, "gnu services ssh")
	if err != nil {
		t.Fatal(err)
	}
	for _, opt := range services.Options {
		c, _ := m.Collection(opt.CollectionID)
		if c != nil && c.IsAssembly {
			t.Errorf("服务落点包含装配集合 %s", opt.CollectionID)
		}
	}
}
