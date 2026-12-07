// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package gui

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/channeldb"
)

func TestPackageIconFollowsPublishedIndexes(t *testing.T) {
	const pkg = "gciconfixture"
	dir := t.TempDir()
	ready := make(chan struct{}, 2)
	cache := newPackageIcons(func() { ready <- struct{}{} })
	for _, size := range []int{12, 24} {
		server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
			fmt.Fprintf(w, `<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="24"><rect width="1" height="1"/></svg>`, size)
		}))
		indexes := []*channeldb.Index{{Packages: []channeldb.Package{{Name: pkg, HomePage: server.URL}}}}
		if image, origin := cache.get(pkg, indexes, dir); image != nil || origin != "" {
			t.Fatalf("first frame exposed a previous icon: %q", origin)
		}
		select {
		case <-ready:
		case <-time.After(10 * time.Second):
			server.Close()
			t.Fatal("icon worker did not publish")
		}
		server.Close()
		image, origin := cache.get(pkg, indexes, dir)
		if w, _ := ui.ImageSize(image); w != float32(size) || origin != "网络图标 "+server.URL+"/favicon.ico" {
			t.Fatalf("width %v, origin %q", w, origin)
		}
	}
}
