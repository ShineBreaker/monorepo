package guixstate

import "testing"

func TestParseInstalled(t *testing.T) {
	packages := parseInstalled("/home/user/.guix-home/profile", readTestdata(t, "installed.txt"))
	if len(packages) != 12 {
		t.Fatalf("packages = %d, want 12", len(packages))
	}
	first := packages[0]
	if first.Name != "shepherd-for-home" || first.Version != "1.0.9" || first.Output != "out" {
		t.Errorf("first = %+v", first)
	}
	if first.Profile != "/home/user/.guix-home/profile" {
		t.Errorf("profile = %q", first.Profile)
	}
	var gtk3 bool
	for _, pkg := range packages {
		if pkg.Name == "fcitx5-gtk" && pkg.Output == "gtk3" {
			gtk3 = true
		}
		if pkg.Name == "" || pkg.Version == "" || pkg.Output == "" {
			t.Errorf("incomplete package %+v", pkg)
		}
	}
	if !gtk3 {
		t.Error("fcitx5-gtk:gtk3 not parsed")
	}
}

func TestParseInstalledTolerant(t *testing.T) {
	data := []byte("junk\nno tabs here\nshort\t1.0\tout\nactual\t2.0\tout\t/gnu/store/x\n")
	packages := parseInstalled("p", data)
	if len(packages) != 1 {
		t.Fatalf("packages = %+v", packages)
	}
	if packages[0].Name != "actual" || packages[0].Profile != "p" {
		t.Errorf("package = %+v", packages[0])
	}
}
