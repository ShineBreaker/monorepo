// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"path/filepath"
	"testing"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

// TestConstructorServiceShapes pins the recognition of udev-rules-service
// and extra-special-file as service entries: both constructors return a
// <service> in Guix, so a define mixing them with (service …) forms is a
// services collection whose every entry is visible. Before the recognition
// the allKind gate dropped the whole define, hiding its entries everywhere.
func TestConstructorServiceShapes(t *testing.T) {
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(load "modules/mixed.scm")
(define %system
  (operating-system
   (host-name "x")
   (services (append %mixed-services))))
%system
`)
	writeTestFile(t, filepath.Join(dir, "modules/mixed.scm"), `(define %mixed-services
  (list (service demo-service-type)
        (udev-rules-service 'android android-udev-rules)
        (extra-special-file "/etc/demo.conf"
          (plain-file "demo.conf" "body"))))
`)
	writeTestFile(t, filepath.Join(dir, "home.scm"), "")
	m := mustLoad(t, dir)

	coll, err := m.Collection("modules/mixed.scm#%mixed-services")
	if err != nil {
		t.Fatalf("混合 define 未推断成集合: %v", err)
	}
	if coll.Kind != Services {
		t.Fatalf("kind = %v, want services", coll.Kind)
	}
	if len(coll.Services) != 3 {
		t.Fatalf("services = %d, want 3", len(coll.Services))
	}

	// 显示与 toggle 键：udev 取实例名，extra-special-file 取目标路径。
	var udev, esf *sexp.Node
	for _, n := range coll.Services {
		switch n.Head() {
		case "udev-rules-service":
			udev = n
		case "extra-special-file":
			esf = n
		}
	}
	if udev == nil || esf == nil {
		t.Fatal("条目缺失")
	}
	if got := ServiceInstanceName(udev); got != "android" {
		t.Errorf("udev serviceTarget = %q, want android", got)
	}
	if got := ServiceInstanceName(esf); got != "/etc/demo.conf" {
		t.Errorf("extra-special-file serviceTarget = %q, want /etc/demo.conf", got)
	}
	if got := ServiceTypeName(udev); got != "udev-rules-service" {
		t.Errorf("udev serviceTypeName = %q", got)
	}
	if got := ServiceTypeName(esf); got != "extra-special-file" {
		t.Errorf("extra-special-file serviceTypeName = %q", got)
	}

	// 装配视图：引用 define 是集合，条目 foreign，装配全覆盖可隐藏。
	env, err := m.Collection("config.scm#%system/services")
	if err != nil {
		t.Fatalf("环境装配缺失: %v", err)
	}
	if len(env.Services) != 3 {
		t.Errorf("装配内联条目 = %d, want 3", len(env.Services))
	}
	if !env.IsAssembly {
		t.Error("(append %mixed-services) 应是装配")
	}
}
