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
	// Per-entry coverage: the environment assembly keeps only the mixed
	// define's service in the residual; the covered entries name their own
	// collections.
	services, err := m.Collection("config.scm#%system/services")
	if err != nil {
		t.Fatal(err)
	}
	if len(services.ServiceCovered) != len(services.Services) {
		t.Fatalf("ServiceCovered = %d, Services = %d", len(services.ServiceCovered), len(services.Services))
	}
	if len(services.Expressions) != 1 {
		t.Fatalf("residual expressions: %+v", services.Expressions)
	}
	expr := services.Expressions[0]
	if expr.File != "modules/system/mixed.scm" || expr.CollectionID != "" || expr.Node.Head() != "program-file" {
		t.Fatalf("residual source: %+v", expr)
	}
	if got, want := services.ServiceCovered, []bool{true, true, false, true, true}; !sameBools(got, want) {
		t.Errorf("env ServiceCovered = %v, want %v", got, want)
	}
	all, err := m.Collection("modules/system/services.scm#%system-all-services")
	if err != nil {
		t.Fatal(err)
	}
	if got, want := all.ServiceCovered, []bool{true, true, false}; !sameBools(got, want) {
		t.Errorf("all-services ServiceCovered = %v, want %v", got, want)
	}
	plain, err := m.Collection("modules/system/services.scm#%system-services")
	if err != nil {
		t.Fatal(err)
	}
	if got, want := plain.ServiceCovered, []bool{true, true}; !sameBools(got, want) {
		t.Errorf("services ServiceCovered = %v, want %v", got, want)
	}
}

func sameBools(got, want []bool) bool {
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

// TestRealRepoServiceCoverage pins the W37 per-entry coverage on the real
// config: 36 system entries come from their own collections, the six mixed
// entries stay in the residual, and the home environment is fully covered.
func TestRealRepoServiceCoverage(t *testing.T) {
	m := realRepoModel(t)
	services, err := m.Collection("config.scm#%system/services")
	if err != nil {
		t.Fatal(err)
	}
	if len(services.ServiceCovered) != len(services.Services) {
		t.Fatalf("ServiceCovered = %d, Services = %d", len(services.ServiceCovered), len(services.Services))
	}
	uncovered := map[string]bool{}
	for i, covered := range services.ServiceCovered {
		if !covered {
			uncovered[ServiceInstanceName(services.Services[i])] = true
		}
	}
	want := map[string]bool{
		"backlight":                   true,
		"extend-kernel-module-loader": true,
		"modprobe-configs":            true,
		"waydroid-gbinder":            true,
		"waydroid-service-type":       true,
		"zswap-zstd":                  true,
	}
	if len(uncovered) != len(want) {
		t.Errorf("uncovered = %v, want %v", uncovered, want)
	}
	for name := range want {
		if !uncovered[name] {
			t.Errorf("service %q 不在残余集里", name)
		}
	}
	covered := 0
	for _, ok := range services.ServiceCovered {
		if ok {
			covered++
		}
	}
	if covered != 36 {
		t.Errorf("covered = %d, want 36", covered)
	}
	// dnsmasq has its own define-level collection, so it must be covered
	// and absent from the residual.
	dnsmasq := false
	for i, sv := range services.Services {
		if ServiceInstanceName(sv) == "dnsmasq-service-type" {
			dnsmasq = services.ServiceCovered[i]
		}
	}
	if !dnsmasq {
		t.Error("dnsmasq 没有被标成 covered")
	}
	if _, err := m.Collection("lib/system/networking.scm#%system-dnsmasq-service"); err != nil {
		t.Errorf("dnsmasq 集合缺失: %v", err)
	}
	home, err := m.Collection("home.scm#%home/services")
	if err != nil {
		t.Fatal(err)
	}
	if len(home.ServiceCovered) != len(home.Services) {
		t.Fatalf("home ServiceCovered = %d, Services = %d", len(home.ServiceCovered), len(home.Services))
	}
	for i, ok := range home.ServiceCovered {
		if !ok {
			t.Errorf("home 条目 %q 没有 covered", ServiceInstanceName(home.Services[i]))
		}
	}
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
