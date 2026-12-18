package config

import "testing"

func TestDeriveTitle(t *testing.T) {
	cases := []struct{ define, want string }{
		{"%system-network-services", "network"},
		{"%system-packages", "packages"},
		{"%system-home-service", "home"},
		{"%home-desktop-services", "desktop"},
		{"%machine-x", "x"},
	}
	for _, tc := range cases {
		if got := DeriveTitle(tc.define); got != tc.want {
			t.Errorf("DeriveTitle(%q) = %q，应 %q", tc.define, got, tc.want)
		}
	}
}
