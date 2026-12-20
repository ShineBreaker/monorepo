// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/egoist/mygo/ui"
	"github.com/shinebreaker/guix-center/internal/channeldb"
)

func TestPackageIconFollowsPublishedIndexes(t *testing.T) {
	const pkg = "gciconfixture"
	dir := t.TempDir()
	cache := newPackageIcons(ui.NewSignal(0))
	for _, size := range []int{12, 24} {
		server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {
			fmt.Fprintf(w, `<svg xmlns="http://www.w3.org/2000/svg" width="%d" height="24"><rect width="1" height="1"/></svg>`, size)
		}))
		indexes := []*channeldb.Index{{Packages: []channeldb.Package{{Name: pkg, HomePage: server.URL}}}}
		if e := cache.entry(pkg, indexes, dir); e != nil {
			t.Fatalf("第一帧暴露了旧图标: %q", e.origin)
		}
		// 等在途的加载落地（wg 是缓存自带的等待点，不写 wall-clock）。
		cache.wg.Wait()
		server.Close()

		gen := cache.genOf(indexes, dir)
		e := cache.entries[iconKey{gen: gen, name: pkg}]
		if e == nil {
			t.Fatalf("代 %d 里没有落地结果", gen)
		}
		if w, _ := ui.ImageSize(e.image); w != float32(size) || e.origin != "网络图标 "+server.URL+"/favicon.ico" {
			t.Fatalf("width %v, origin %q", w, e.origin)
		}
		// 命中缓存：同一键第二帧立即返回。
		if again := cache.entry(pkg, indexes, dir); again == nil || again.image == nil {
			t.Fatal("落地后的第二帧没命中缓存")
		}
	}
}
