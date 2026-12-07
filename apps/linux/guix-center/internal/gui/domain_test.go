// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"testing"

	"github.com/egoist/mygo/ui"

	"github.com/shinebreaker/guix-center/locales"
)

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

// domainSource gives every service domain one entry and leaves one
// custom type unclassified, so the pages and the overview fold can be
// checked against the same view model.
type domainSource struct{ fakeSource }

func (domainSource) Collections() []Collection {
	return []Collection{{
		ID: "all-services", Title: "服务集合", Kind: "services", Layer: "system", Define: "%services", Count: 4,
		Groups: []ItemGroup{{Items: []Item{
			{Text: "opendoas", Domain: "system", Index: 0, On: true},
			{Text: "openssh", Domain: "network", Index: 1, On: true},
			{Text: "niri", Domain: "desktop", Index: 2, On: true},
			{Text: "custom", Domain: "", Index: 3, On: true},
		}}},
	}}
}

// TestServiceDomainPage pins the domain to page mapping: every domain with
// a page resolves to its route, and an empty or unknown domain does not.
func TestServiceDomainPage(t *testing.T) {
	tests := []struct {
		domain, path string
		ok           bool
	}{
		{"system", "/config/system", true},
		{"network", "/config/network", true},
		{"desktop", "/config/desktop", true},
		{"", "", false},
		{"storage", "", false},
	}
	for _, test := range tests {
		path, label, ok := serviceDomainPage(test.domain)
		if path != test.path || ok != test.ok {
			t.Errorf("serviceDomainPage(%q) = %q, %v; want %q, %v", test.domain, path, ok, test.path, test.ok)
		}
		if ok && label == "" {
			t.Errorf("serviceDomainPage(%q) has no label", test.domain)
		}
	}
}

// TestDomainServicesOnTheirPage pins that the system page renders
// system-domain entries, not only the network and desktop pages.
func TestDomainServicesOnTheirPage(t *testing.T) {
	sh := New(domainSource{})
	tests := []struct {
		page   string
		shown  string
		hidden []string
	}{
		{"system", "opendoas", []string{"openssh", "niri"}},
		{"network", "openssh", []string{"opendoas", "niri"}},
		{"desktop", "niri", []string{"opendoas", "openssh"}},
	}
	for _, test := range tests {
		t.Run(test.page, func(t *testing.T) {
			tt := ui.NewTester(func(c *ui.Context) { sh.pageFields(c, test.page) }, 1200, 900)
			if !tt.HasText(test.shown) {
				t.Errorf("%s page lacks %q: %v", test.page, test.shown, tt.Texts())
			}
			for _, hidden := range test.hidden {
				if tt.HasText(hidden) {
					t.Errorf("%s page shows %q", test.page, hidden)
				}
			}
		})
	}
}

// TestServiceOverviewFoldJumpsToOwningPage pins that every folded entry
// links to the page that renders it, including the system page, while an
// unclassified entry stays visible in the overview.
func TestServiceOverviewFoldJumpsToOwningPage(t *testing.T) {
	col := domainSource{}.Collections()[0]
	tests := []struct {
		domain, path string
	}{
		{"system", "/config/system"},
		{"network", "/config/network"},
		{"desktop", "/config/desktop"},
	}
	for _, test := range tests {
		t.Run(test.domain, func(t *testing.T) {
			sh := New(domainSource{})
			sh.config.domainFold = map[string]bool{col.ID + "#domainfold": true}
			tt := ui.NewTester(func(c *ui.Context) { sh.itemList(c, col, "services") }, 1200, 900)
			if !tt.HasText(locales.DomainFoldTitle("3")) {
				t.Fatalf("fold does not name all three classified entries: %v", tt.Texts())
			}
			if !tt.HasText("custom") {
				t.Error("unclassified entry is not visible in the overview")
			}
			if err := tt.Click(locales.DomainFoldOpen(domainLabel(test.domain))); err != nil {
				t.Fatalf("click %q: %v", domainLabel(test.domain), err)
			}
			if got := sh.router.Path(); got != test.path {
				t.Errorf("jump lands on %q, want %q", got, test.path)
			}
		})
	}
}
