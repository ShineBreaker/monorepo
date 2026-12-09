// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"strconv"
	"strings"
	"testing"
)

func semKeys(entries []SemEntry) []string {
	keys := make([]string, 0, len(entries))
	for _, e := range entries {
		keys = append(keys, strconv.Itoa(int(e.Change))+"|"+string(e.Kind)+"|"+e.Key)
	}
	return keys
}

func semFind(entries []SemEntry, kind SemKind, key string) *SemEntry {
	for i := range entries {
		if entries[i].Kind == kind && entries[i].Key == key {
			return &entries[i]
		}
	}
	return nil
}

func TestSemDiffPackagesAddedRemoved(t *testing.T) {
	old := `(define %pkgs (specifications->packages '("git" "ripgrep" "fd")))`
	next := `(define %pkgs (specifications->packages '("git" "ripgrep" "btop")))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemPackage, "fd"); e == nil || e.Change != SemRemoved {
		t.Fatalf("fd = %+v, want removed", e)
	}
	if e := semFind(entries, SemPackage, "btop"); e == nil || e.Change != SemAdded {
		t.Fatalf("btop = %+v, want added", e)
	}
	if semFind(entries, SemPackage, "git") != nil || semFind(entries, SemPackage, "ripgrep") != nil {
		t.Fatalf("unchanged packages must not appear: %v", semKeys(entries))
	}
	// 集合本身携带包事实，没有 define 残差。
	if semFind(entries, SemConfig, "define %pkgs") != nil {
		t.Fatalf("the define carries facts, no residual wanted: %v", semKeys(entries))
	}
}

func TestSemDiffServiceChanged(t *testing.T) {
	old := `(define %services (list (service openssh-service-type (openssh-configuration (port 22)))))`
	next := `(define %services (list (service openssh-service-type (openssh-configuration (port 2222)))))`
	entries := SemDiff(old, next)
	e := semFind(entries, SemService, "openssh-service-type")
	if e == nil || e.Change != SemChanged {
		t.Fatalf("openssh = %+v, want changed", e)
	}
	if !strings.Contains(e.Old, "(port 22)") || !strings.Contains(e.New, "(port 2222)") {
		t.Fatalf("old/new = %q / %q, want both ports", e.Old, e.New)
	}
}

func TestSemDiffFormattingIsNoChange(t *testing.T) {
	old := "(define %services\n  (list (service pam-limits-service-type\n         (list 1 2))))\n"
	next := "(define %services (list\n  ;; 注释与重排不产生变更\n  (service pam-limits-service-type (list 1 2))))\n"
	if entries := SemDiff(old, next); len(entries) != 0 {
		t.Fatalf("formatting-only diff = %v, want nothing", semKeys(entries))
	}
}

func TestSemDiffMoveIsNoChange(t *testing.T) {
	svc := "(service ntp-service-type (ntp-configuration))"
	old := "(define %a (list " + svc + ")) (define %b (list))"
	next := "(define %a (list)) (define %b (list " + svc + "))"
	if entries := SemDiff(old, next); len(entries) != 0 {
		t.Fatalf("moved service = %v, want nothing", semKeys(entries))
	}
}

func TestSemDiffOperatingSystemFields(t *testing.T) {
	old := `(operating-system (host-name "a") (timezone "Asia/Shanghai") (services %base-services))`
	next := `(operating-system (host-name "b") (timezone "Asia/Shanghai") (services %base-services))`
	entries := SemDiff(old, next)
	e := semFind(entries, SemConfig, "host-name")
	if e == nil || e.Change != SemChanged {
		t.Fatalf("host-name = %+v, want changed", e)
	}
	if semFind(entries, SemConfig, "timezone") != nil {
		t.Fatalf("timezone unchanged: %v", semKeys(entries))
	}
}

func TestSemDiffBareServiceAtoms(t *testing.T) {
	old := `(define %services (append %base-services (list openssh-service-type)))`
	next := `(define %services (append %base-services))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemService, "openssh-service-type"); e == nil || e.Change != SemRemoved {
		t.Fatalf("bare atom = %+v, want removed", e)
	}
	if semFind(entries, SemService, "%base-services") != nil {
		t.Fatalf("unchanged set reference: %v", semKeys(entries))
	}
}

func TestSemDiffImports(t *testing.T) {
	old := `(use-modules (gnu) (gnu services ssh))`
	next := `(use-modules (gnu) (gnu services ssh) (gnu services cups))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemImport, "gnu services cups"); e == nil || e.Change != SemAdded {
		t.Fatalf("import = %+v, want added", e)
	}
}

func TestSemDiffScalarDefine(t *testing.T) {
	old := `(define %machine-id "redmibook-laptop")`
	next := `(define %machine-id "redmibook-pro")`
	entries := SemDiff(old, next)
	e := semFind(entries, SemConfig, "define %machine-id")
	if e == nil || e.Change != SemChanged {
		t.Fatalf("define = %+v, want changed", e)
	}
	if !strings.Contains(e.Old, "redmibook-laptop") || !strings.Contains(e.New, "redmibook-pro") {
		t.Fatalf("old/new = %q / %q", e.Old, e.New)
	}
}

func TestSemDiffSimpleService(t *testing.T) {
	old := `(define %home (list (simple-service 'files home-files-service-type (list))))`
	next := `(define %home (list))`
	entries := SemDiff(old, next)
	if e := semFind(entries, SemService, "home-files-service-type"); e == nil || e.Change != SemRemoved {
		t.Fatalf("simple-service = %+v, want removed", e)
	}
}

func TestSemDiffGarbage(t *testing.T) {
	if entries := SemDiff("(define", "(define"); len(entries) != 0 {
		t.Fatalf("unparsable texts = %v, want nothing", semKeys(entries))
	}
	// 一侧解析失败时另一侧的事实照常出现。
	entries := SemDiff("(define", `(use-modules (gnu))`)
	if e := semFind(entries, SemImport, "gnu"); e == nil || e.Change != SemAdded {
		t.Fatalf("one-sided parse = %+v, want the new side's facts", e)
	}
}

func TestSemDiffOperatingSystemAndHomeEnvironmentNoCollision(t *testing.T) {
	old := `(operating-system (host-name "box") (packages %system-packages))`
	next := `(define %home (home-environment (packages %home-packages)))
(operating-system (host-name "box") (packages %system-packages))`
	entries := SemDiff(old, next)
	// operating-system 的 packages 未改，绝不能和 home-environment 的 packages 错配成变更。
	if e := semFind(entries, SemConfig, "packages"); e != nil {
		t.Fatalf("operating-system packages must not collide with home-environment: %+v", e)
	}
	if e := semFind(entries, SemConfig, "home packages"); e == nil || e.Change != SemAdded {
		t.Fatalf("home packages = %+v, want added", e)
	}
}
