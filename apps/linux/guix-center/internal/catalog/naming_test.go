package catalog

import (
	"strings"
	"testing"
)

func TestChannelOf(t *testing.T) {
	cases := map[string]string{
		"gnu packages games":          "guix",
		"gnu home services shells":    "guix",
		"nongnu packages linux":       "nongnu",
		"rosenthal services desktop":  "rosenthal",
		"firefly home services emacs": "firefly",
		"":                            "",
	}
	for module, want := range cases {
		if got := ChannelOf(module); got != want {
			t.Errorf("ChannelOf(%q) = %q, want %q", module, got, want)
		}
	}
}

func TestCategoryOf(t *testing.T) {
	cases := map[string]string{
		"gnu packages games":          "games",
		"rosenthal services desktop":  "desktop",
		"firefly home services emacs": "emacs",
		"":                            "",
	}
	for module, want := range cases {
		if got := CategoryOf(module); got != want {
			t.Errorf("CategoryOf(%q) = %q, want %q", module, got, want)
		}
	}
}

func TestIsHomeModule(t *testing.T) {
	cases := map[string]bool{
		"gnu home services shells":     true,
		"firefly home services emacs":  true,
		"gnu services ssh":             false,
		"rosenthal services desktop":   false,
		"gnu packages emacs-xyz":       false,
		"rosenthal home services niri": true,
	}
	for module, want := range cases {
		if got := IsHomeModule(module); got != want {
			t.Errorf("IsHomeModule(%q) = %v, want %v", module, got, want)
		}
	}
}

func TestServiceType(t *testing.T) {
	cases := map[string]string{
		"openssh":              "openssh-service-type",
		"home-openssh":         "home-openssh-service-type",
		"openssh-service-type": "openssh-service-type",
		"":                     "",
	}
	for name, want := range cases {
		if got := ServiceType(name); got != want {
			t.Errorf("ServiceType(%q) = %q, want %q", name, got, want)
		}
	}
}

func TestConfigurationTypeTable(t *testing.T) {
	if len(configTypes) < 60 {
		t.Fatalf("table has %d entries, want at least 60", len(configTypes))
	}
	spot := map[string]string{
		"openssh":            "openssh-configuration",
		"network-manager":    "network-manager-configuration",
		"xdg-desktop-portal": "xdg-desktop-portal-configuration",
		"bluetooth":          "bluetooth-configuration",
		"docker":             "docker-configuration",
		"libvirt":            "libvirt-configuration",
		"nix-ld":             "nix-ld-configuration",
		"sysctl":             "sysctl-configuration",
	}
	for name, want := range spot {
		if got := ConfigurationType(name); got != want {
			t.Errorf("ConfigurationType(%q) = %q, want %q", name, got, want)
		}
	}
	if got := ConfigurationType("no-such-service"); got != "" {
		t.Errorf("unknown service = %q", got)
	}
	for name, conf := range configTypes {
		if name == "" || strings.ContainsAny(name, " \t") {
			t.Errorf("bad table key %q", name)
		}
		if !strings.HasSuffix(conf, "-configuration") {
			t.Errorf("table value for %q = %q", name, conf)
		}
	}
}
