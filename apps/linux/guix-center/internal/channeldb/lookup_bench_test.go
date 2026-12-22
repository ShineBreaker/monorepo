// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package channeldb

import (
	"fmt"
	"testing"
)

func TestLookupServiceSchemaPrecedence(t *testing.T) {
	idx := &Index{
		Services: []Service{
			{Name: "openssh", Extension: true, Channel: "guix"},
			{Name: "openssh", ConfigType: "openssh-configuration", Channel: "guix"},
		},
		lookup: &indexLookup{},
	}
	svc, ok := LookupService([]*Index{idx}, "openssh-service-type")
	if !ok || svc == nil || svc.ConfigType != "openssh-configuration" {
		t.Fatalf("got (%+v, %v), want openssh-configuration", svc, ok)
	}
	// 零值 Index（未初始化 lookup）仍安全线性回退。
	plain := &Index{Services: idx.Services}
	svc2, ok2 := LookupService([]*Index{plain}, "openssh")
	if !ok2 || svc2 == nil || svc2.ConfigType != "openssh-configuration" {
		t.Fatalf("fallback got (%+v, %v), want openssh-configuration", svc2, ok2)
	}
}

func BenchmarkLookupService40k(b *testing.B) {
	svcs := make([]Service, 40000)
	for i := range svcs {
		svcs[i] = Service{
			Name:       fmt.Sprintf("svc-%d", i),
			ConfigType: fmt.Sprintf("svc-%d-configuration", i),
			Channel:    "guix",
		}
	}
	idx := &Index{Services: svcs, lookup: &indexLookup{}}
	list := []*Index{idx}
	_, _ = LookupService(list, "svc-39999-service-type")
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		if _, ok := LookupService(list, "svc-39999-service-type"); !ok {
			b.Fatal("lookup miss")
		}
	}
}
