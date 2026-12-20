// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package channeldb

import (
	"encoding/json"
	"os"
	"testing"
)

func TestDomainOf(t *testing.T) {
	tests := []struct {
		name   string
		module string
		want   string
	}{
		{"networking", "gnu.services.networking", "network"},
		{"networking space separated", "gnu services networking", "network"},
		{"networking slash separated", "gnu/services/networking", "network"},
		{"home networking", "gnu.home.services.networking", "network"},
		{"dns", "gnu.services.dns", "network"},
		{"ssh", "gnu.services.ssh", "network"},
		{"vpn", "gnu.services.vpn", "network"},
		{"desktop", "gnu.services.desktop", "desktop"},
		{"home desktop", "gnu.home.services.desktop", "desktop"},
		{"xorg", "gnu.services.xorg", "desktop"},
		{"sound", "gnu.services.sound", "desktop"},
		// 长前缀优先：gnu.home.services 的 system 兜底不能压过 sound。
		{"home sound beats the home catch-all", "gnu.home.services.sound", "desktop"},
		{"home sound, dotted", "gnu.home.services.sound.*", "desktop"},
		{"fontutils", "gnu.services.fontutils", "desktop"},
		{"home fontutils", "gnu.home.services.fontutils", "desktop"},
		{"sddm", "gnu.services.sddm", "desktop"},
		{"greetd", "gnu.services.greetd", "desktop"},
		{"other system service", "gnu.services.base", "system"},
		{"home catch-all", "gnu.home.services.shepherd", "system"},
		{"deeper module keeps the rule", "gnu.services.networking.tools", "network"},
		{"no rule", "gnu packages games", ""},
		{"empty", "", ""},
		{"unrelated channel", "my channel services", ""},
		// 段边界：networking-extra 不是 networking。
		{"segment boundary", "gnu.services.networking-extra", "system"},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			if got := DomainOf(tc.module); got != tc.want {
				t.Fatalf("DomainOf(%q) = %q, want %q", tc.module, got, tc.want)
			}
		})
	}
}

func TestDomainOfServiceType(t *testing.T) {
	data, err := os.ReadFile("testdata/domain-index.json")
	if err != nil {
		t.Fatal(err)
	}
	var index Index
	if err := json.Unmarshal(data, &index); err != nil {
		t.Fatal(err)
	}
	indexes := []*Index{&index}
	tests := []struct {
		name     string
		typeName string
		want     string
	}{
		{"service type from schema", "openssh-service-type", "network"},
		{"configuration name from schema", "openssh", "network"},
		{"networking module", "network-manager-service-type", "network"},
		{"home desktop module", "niri-service-type", "desktop"},
		{"home sound module", "pipewire-service-type", "desktop"},
		{"fontutils module", "fontutils-service-type", "desktop"},
		{"system fallback for another gnu service", "demo-service-type", "system"},
		// No schema and no module rule: the model does not guess.
		{"custom type without schema", "custom-ntp-service-type", ""},
		{"keyword-looking type without schema", "my-nftables-thing-service-type", ""},
		{"unknown type", "totally-unknown-service-type", ""},
		{"empty type", "", ""},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			if got := DomainOfServiceType(indexes, tc.typeName); got != tc.want {
				t.Fatalf("DomainOfServiceType(%q) = %q, want %q", tc.typeName, got, tc.want)
			}
		})
	}

	// No index means no schema fact, so nothing is classified.
	for _, typeName := range []string{"openssh-service-type", "nftables-service-type", "fcitx-service-type", "unknown-service-type"} {
		if got := DomainOfServiceType(nil, typeName); got != "" {
			t.Errorf("nil index: DomainOfServiceType(%q) = %q, want empty", typeName, got)
		}
	}
}

func TestDomainTablesAreExtendable(t *testing.T) {
	// 后续版本往导出的模块规则表里追加规则；这里验证追加确实生效。
	defer func(rules []DomainRule) { DomainRules = rules }(DomainRules)
	DomainRules = append(DomainRules, DomainRule{Module: "my channel.services.radio", Domain: "network"})
	if got := DomainOf("my.channel.services.radio"); got != "network" {
		t.Fatalf("追加模块规则后 DomainOf = %q, want network", got)
	}
}

func TestDomainOfExtensionServiceTypes(t *testing.T) {
	indexes := []*Index{{
		Services: []Service{
			{Name: "etc", Module: "gnu services", Extension: true},
			{Name: "home-files", Module: "gnu home services", Extension: true},
			{Name: "hosts", Module: "gnu services networking", Extension: true},
		},
	}}
	tests := []struct {
		typeName string
		want     string
	}{
		{"etc-service-type", "system"},
		{"home-files-service-type", "system"},
		{"hosts-service-type", "network"},
	}
	for _, tc := range tests {
		if got := DomainOfServiceType(indexes, tc.typeName); got != tc.want {
			t.Fatalf("DomainOfServiceType(%q) = %q, want %q", tc.typeName, got, tc.want)
		}
	}
}
