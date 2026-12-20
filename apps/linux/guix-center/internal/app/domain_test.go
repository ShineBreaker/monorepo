// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"testing"

	"github.com/shinebreaker/guix-center/internal/channeldb"
)

func TestDomainOfServiceType(t *testing.T) {
	a := &App{}
	a.indexes = []*channeldb.Index{{
		Channel: "domain",
		Services: []channeldb.Service{
			{Name: "openssh", ConfigType: "openssh-configuration", Module: "gnu services ssh"},
			{Name: "niri", ConfigType: "niri-configuration", Module: "gnu home services desktop"},
		},
	}}
	tests := []struct {
		name     string
		typeName string
		want     string
	}{
		{"indexed service", "openssh-service-type", "network"},
		{"indexed home service", "niri-service-type", "desktop"},
		{"no schema, no guess", "nftables-service-type", ""},
		{"unknown", "totally-unknown-service-type", ""},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			if got := a.DomainOfServiceType(tc.typeName); got != tc.want {
				t.Fatalf("DomainOfServiceType(%q) = %q, want %q", tc.typeName, got, tc.want)
			}
		})
	}

	// 索引还没建好时没有 schema 事实，不分类。
	a.indexes = nil
	if got := a.DomainOfServiceType("pipewire-service-type"); got != "" {
		t.Fatalf("无索引时 DomainOfServiceType = %q, want empty", got)
	}
	if got := a.DomainOfServiceType("totally-unknown-service-type"); got != "" {
		t.Fatalf("无索引时未知类型 = %q, want empty", got)
	}
}
