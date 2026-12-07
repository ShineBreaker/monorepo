package icons

import (
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"testing"
)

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

func TestFetchFaviconUsesOriginAndRejectsOversizeResponses(t *testing.T) {
	for _, size := range []int{256 << 10, (256 << 10) + 1} {
		server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.URL.RequestURI() != "/favicon.ico" {
				t.Errorf("requested %q", r.URL.RequestURI())
			}
			io.WriteString(w, strings.Repeat("x", size))
		}))
		home := server.URL + "/project?lang=en#docs"
		cache := t.TempDir()
		hit := FetchFavicon(home, cache)
		server.Close()
		if size > 256<<10 {
			if hit.Path != "" {
				t.Errorf("saved oversized response in %s", hit.Path)
			}
			continue
		}
		if data, err := os.ReadFile(hit.Path); err != nil || len(data) != size {
			t.Errorf("saved %d bytes, err %v", len(data), err)
		}
		if hit.Origin != "网络图标 "+server.URL+"/favicon.ico" || FetchFavicon(server.URL, cache) != hit {
			t.Errorf("origin cache mismatch: %+v", hit)
		}
	}
}
