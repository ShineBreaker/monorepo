// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"path/filepath"
	"testing"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func TestServiceTypeName(t *testing.T) {
	tests := []struct {
		name string
		src  string
		want string
	}{
		{"service type", "(service openssh-service-type)", "openssh-service-type"},
		{"service with configuration", "(service openssh-service-type (openssh-configuration (port 22)))", "openssh-service-type"},
		{"simple-service target type", "(simple-service 'beesd-conf etc-service-type (list \"bees.conf\"))", "etc-service-type"},
		{"simple-service without target", "(simple-service 'demo-service-type)", ""},
		{"plain list", "(list 1 2)", ""},
		{"symbol", "openssh-service-type", ""},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			src, err := sexp.Parse([]byte(tc.src))
			if err != nil {
				t.Fatal(err)
			}
			forms := src.Root.Forms()
			if len(forms) != 1 {
				t.Fatalf("forms = %d", len(forms))
			}
			if got := ServiceTypeName(forms[0]); got != tc.want {
				t.Fatalf("ServiceTypeName(%s) = %q, want %q", tc.src, got, tc.want)
			}
		})
	}
}

// TestServiceTypeInference checks the type name the model keeps for the
// config pages: a (service …) entry gives its type for both its fields and
// its toggle, and a simple-service toggle gives the target type while its
// target stays the instance name.
func TestServiceTypeInference(t *testing.T) {
	const source = `(use-modules (gnu))
(define %system
  (operating-system
   (host-name "service-type")
   (services
    (list (service openssh-service-type
                   (openssh-configuration (port-number 22)))
          (simple-service 'beesd-conf etc-service-type
                          (list "bees.conf"))))))
%system
`
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), source)
	m := mustLoad(t, dir)

	var field *Field
	for i := range m.Fields {
		if m.Fields[i].Path[0] == "service" {
			field = &m.Fields[i]
			break
		}
	}
	if field == nil {
		t.Fatalf("没有解析出服务字段: %+v", m.Fields)
	}
	if field.ServiceType != "openssh-service-type" {
		t.Errorf("字段 ServiceType = %q, want openssh-service-type", field.ServiceType)
	}

	toggles := map[string]Toggle{}
	for _, toggle := range m.Toggles {
		toggles[toggle.Target] = toggle
	}
	openssh, ok := toggles["openssh-service-type"]
	if !ok {
		t.Fatalf("缺少 openssh 开关: %+v", m.Toggles)
	}
	if openssh.ServiceType != "openssh-service-type" {
		t.Errorf("(service …) 开关 ServiceType = %q", openssh.ServiceType)
	}
	beesd, ok := toggles["beesd-conf"]
	if !ok {
		t.Fatalf("缺少 beesd 开关: %+v", m.Toggles)
	}
	if beesd.ServiceType != "etc-service-type" {
		t.Errorf("simple-service 开关 ServiceType = %q, want etc-service-type", beesd.ServiceType)
	}
}
