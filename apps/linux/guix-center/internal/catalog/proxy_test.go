// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package catalog

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

func TestSearchPackagesThroughProxySetting(t *testing.T) {
	data := readTestdata(t, "packages.json")
	var seen atomic.Value
	proxy := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		seen.Store(r.Host + " " + r.URL.Path)
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write(data)
	}))
	defer proxy.Close()
	proxyURL, err := url.Parse(proxy.URL)
	if err != nil {
		t.Fatal(err)
	}
	c := New("http://example.invalid/api", nil, time.Second)
	c.SetProxy(func() (*url.URL, error) { return proxyURL, nil })
	page, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2)
	if err != nil {
		t.Fatal(err)
	}
	if len(page.Items) != 2 {
		t.Fatalf("items = %d, want 2", len(page.Items))
	}
	if got, _ := seen.Load().(string); got != "example.invalid /api/packages" {
		t.Errorf("proxy saw %q, want example.invalid /api/packages", got)
	}
}

func TestProxyReaderErrorFailsRequest(t *testing.T) {
	var calls atomic.Int32
	c := New("http://example.invalid/api", nil, time.Second)
	c.SetRetries(func() int { return 3 }, func(int) time.Duration { return 0 })
	c.SetProxy(func() (*url.URL, error) {
		calls.Add(1)
		return nil, errors.New("代理地址无效")
	})
	_, err := c.SearchPackages(context.Background(), "ripgrep", 1, 2)
	if err == nil || !strings.Contains(err.Error(), "代理地址无效") {
		t.Fatalf("err = %v, want the proxy reader error surfaced", err)
	}
	if calls.Load() != 1 {
		t.Errorf("proxy reader called %d times, want 1: invalid proxy must not retry", calls.Load())
	}
}
