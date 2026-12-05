// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import "testing"

// TestDomainPriority pins the classification order: descriptor annotation
// wins over the schema module, which wins over the collection file name;
// an unclassified custom type stays unclassified.
func TestDomainPriority(t *testing.T) {
	tests := []struct {
		name     string
		explicit string
		schema   string
		file     string
		want     string
	}{
		{"descriptor wins", "desktop", "network", "lib/system/networking.scm", "desktop"},
		{"schema wins over file", "", "network", "lib/system/services.scm", "network"},
		{"file networking", "", "", "lib/system/networking.scm", "network"},
		{"file desktop", "", "", "lib/home/desktop.scm", "desktop"},
		{"custom type in services file", "", "", "lib/system/services.scm", ""},
		{"unknown file", "", "", "lib/system/other.scm", ""},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if got := domainPriority(test.explicit, test.schema, test.file); got != test.want {
				t.Errorf("domainPriority(%q, %q, %q) = %q, want %q", test.explicit, test.schema, test.file, got, test.want)
			}
		})
	}
}

func TestServiceDomainTarget(t *testing.T) {
	tests := []struct {
		layer, domain string
		file, define  string
		ok            bool
	}{
		{"system", "network", "lib/system/networking.scm", "%system-network-services", true},
		{"system", "desktop", "lib/system/desktop.scm", "%system-desktop-services", true},
		{"home", "network", "lib/home/services.scm", "%home-network-services", true},
		{"home", "desktop", "lib/home/desktop.scm", "%home-desktop-services", true},
		{"system", "system", "", "", false},
		{"", "network", "", "", false},
	}
	for _, test := range tests {
		file, define, ok := serviceDomainTarget(test.layer, test.domain)
		if file != test.file || define != test.define || ok != test.ok {
			t.Errorf("serviceDomainTarget(%q,%q) = %q,%q,%v; want %q,%q,%v", test.layer, test.domain, file, define, ok, test.file, test.define, test.ok)
		}
	}
}
