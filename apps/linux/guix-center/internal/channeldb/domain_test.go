// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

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
		// schema 的模块不在表里时仍用关键词兜底。
		{"schema module unknown, keyword decides", "custom-ntp-service-type", "network"},
		// 没有索引时退关键词表。
		{"keyword nftables", "my-nftables-thing-service-type", "network"},
		{"keyword wayland", "wayland-session-service-type", "desktop"},
		{"keyword pipewire", "pipewire-service-type", "desktop"},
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

	// 索引未加载（nil）时只剩关键词表。
	for _, tc := range []struct {
		typeName string
		want     string
	}{
		{"openssh-service-type", "network"},
		{"nftables-service-type", "network"},
		{"tailscale-service-type", "network"},
		{"fcitx-service-type", "desktop"},
		{"bluetooth-service-type", "desktop"},
		{"unknown-service-type", ""},
	} {
		if got := DomainOfServiceType(nil, tc.typeName); got != tc.want {
			t.Errorf("nil index: DomainOfServiceType(%q) = %q, want %q", tc.typeName, got, tc.want)
		}
	}
}

func TestDomainTablesAreExtendable(t *testing.T) {
	// 说明书与后续版本往导出的表里追加规则；这里验证追加确实生效。
	defer func(rules []DomainRule, keywords []DomainKeyword) {
		DomainRules, DomainKeywords = rules, keywords
	}(DomainRules, DomainKeywords)

	DomainRules = append(DomainRules, DomainRule{Module: "my channel.services.radio", Domain: "network"})
	if got := DomainOf("my.channel.services.radio"); got != "network" {
		t.Fatalf("追加模块规则后 DomainOf = %q, want network", got)
	}
	DomainKeywords = append(DomainKeywords, DomainKeyword{Word: "bluetooth", Domain: "desktop"})
	if got := DomainOfServiceType(nil, "bluetooth-service-type"); got != "desktop" {
		t.Fatalf("追加关键词后 DomainOfServiceType = %q, want desktop", got)
	}
}
