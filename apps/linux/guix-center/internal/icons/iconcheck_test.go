package icons

import (
	"os"
	"testing"
)

func TestRealMachineIcons(t *testing.T) {
	if _, err := os.Stat(os.ExpandEnv("$HOME/.guix-home/profile/share/applications")); err != nil {
		t.Skip("没有 home profile 的 desktop 目录")
	}
	l := New()
	for _, pkg := range []string{"kdeconnect", "rayburst-bin"} {
		hit := l.Lookup(pkg)
		t.Logf("%s → %q (%s)", pkg, hit.Path, hit.Origin)
		if hit.Path == "" {
			t.Errorf("%s 没有解析出图标", pkg)
		}
	}
}
