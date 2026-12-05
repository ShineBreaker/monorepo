// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import "testing"

// TestAssemblyClassification pins the distinction between wiring and values:
// the environment services list and a services append are assemblies, while
// a firmware list of package variables is not.
func TestAssemblyClassification(t *testing.T) {
	m := mustLoad(t, "testdata/assembly")
	want := map[string]bool{
		"config.scm#%system/services":                        true,
		"config.scm#%system/packages":                        true,
		"modules/system/services.scm#%system-services":       true,
		"modules/system/services.scm#%system-extra-services": true,
		"modules/system/firmware.scm#%system-firmware":       false,
	}
	seen := map[string]bool{}
	for _, c := range m.Collections {
		if got, ok := want[c.ID]; ok {
			seen[c.ID] = true
			if c.IsAssembly != got {
				t.Errorf("%s IsAssembly = %v, want %v (kind %s, define %s)", c.ID, c.IsAssembly, got, c.Kind, c.Define)
			}
		}
	}
	for id := range want {
		if !seen[id] {
			t.Errorf("collection %s not loaded", id)
		}
	}
}
