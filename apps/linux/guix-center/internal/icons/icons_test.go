package icons

import "testing"

func TestParseDesktop(t *testing.T) {
	icon, exec, name, noDisplay := parseDesktop([]byte(`[Desktop Entry]
Type=Application
Name=Kitty
Exec=kitty --single-instance
Icon=kitty
NoDisplay=false
[Desktop Action new]
Exec=kitty
`))
	if icon != "kitty" || exec != "kitty --single-instance" || name != "Kitty" || noDisplay {
		t.Errorf("icon=%q exec=%q name=%q noDisplay=%v", icon, exec, name, noDisplay)
	}
}

func TestRealLookup(t *testing.T) {
	l := New()
	for _, pkg := range []string{"kitty", "btop", "chromium"} {
		if got := l.Icon(pkg); got != "" {
			t.Logf("%s → %s", pkg, got)
		} else {
			t.Logf("%s → (无图标)", pkg)
		}
	}
}
