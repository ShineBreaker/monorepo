// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"context"
	"io"
	"strings"
	"testing"
)

func envValue(env []string, key string) (string, bool) {
	for i := len(env) - 1; i >= 0; i-- {
		k, v, ok := strings.Cut(env[i], "=")
		if ok && k == key {
			return v, true
		}
	}
	return "", false
}

func TestAmbientJobEnvFilter(t *testing.T) {
	env := ambientJobEnv([]string{
		"https_proxy=http://127.0.0.1:7890",
		"GIT_CONFIG_COUNT=1",
		"GIT_CONFIG_KEY_0=credential.helper",
		"PATH=/usr/bin",
		"HOME=/home/x",
	})
	if got, ok := envValue(env, "https_proxy"); !ok || got != "http://127.0.0.1:7890" {
		t.Errorf("proxy should pass: %v", env)
	}
	if got, ok := envValue(env, "GIT_CONFIG_COUNT"); !ok || got != "1" {
		t.Errorf("GIT_CONFIG_* should pass: %v", env)
	}
	if _, ok := envValue(env, "PATH"); ok {
		t.Errorf("unrelated PATH must not pass: %v", env)
	}
	if _, ok := envValue(env, "HOME"); ok {
		t.Errorf("unrelated HOME must not pass: %v", env)
	}
}

func TestMergeJobEnvProxySetting(t *testing.T) {
	base := []string{
		"http_proxy=http://old:1",
		"HTTPS_PROXY=http://old:2",
		"no_proxy=localhost,127.0.0.1",
		"GIT_CONFIG_COUNT=1",
	}
	inherited := mergeJobEnv("  ", base, "EXTRA=1")
	if got, _ := envValue(inherited, "http_proxy"); got != "http://old:1" {
		t.Errorf("blank setting should inherit http_proxy, got %q", got)
	}
	if got, _ := envValue(inherited, "EXTRA"); got != "1" {
		t.Errorf("extra = %q, want 1", got)
	}

	overridden := mergeJobEnv("127.0.0.1:7890", base, "GC_CHANNEL_NAME=guix")
	for _, name := range proxyURLNames {
		if got, ok := envValue(overridden, name); !ok || got != "http://127.0.0.1:7890" {
			t.Errorf("%s = %q (present %v), want http://127.0.0.1:7890", name, got, ok)
		}
	}
	if got, ok := envValue(overridden, "no_proxy"); !ok || got != "localhost,127.0.0.1" {
		t.Errorf("no_proxy = %q (present %v), want it kept", got, ok)
	}
	if got, ok := envValue(overridden, "GIT_CONFIG_COUNT"); !ok || got != "1" {
		t.Errorf("GIT_CONFIG_COUNT = %q (present %v), want it kept", got, ok)
	}
	if got, ok := envValue(overridden, "GC_CHANNEL_NAME"); !ok || got != "guix" {
		t.Errorf("GC_CHANNEL_NAME = %q (present %v), want guix", got, ok)
	}
}

func TestParseProxyURL(t *testing.T) {
	for _, tc := range []struct {
		name    string
		raw     string
		want    string
		wantErr bool
	}{
		{"empty", "", "", false},
		{"bare host:port", "127.0.0.1:7890", "http://127.0.0.1:7890", false},
		{"http url", "http://127.0.0.1:7890", "http://127.0.0.1:7890", false},
		{"socks url", "socks5://127.0.0.1:1080", "socks5://127.0.0.1:1080", false},
		{"unsupported scheme", "ftp://127.0.0.1:21", "", true},
		{"missing host", "http://", "", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			got, err := parseProxyURL(tc.raw)
			if tc.wantErr {
				if err == nil {
					t.Fatalf("parseProxyURL(%q) = %v, want error", tc.raw, got)
				}
				return
			}
			if err != nil {
				t.Fatalf("parseProxyURL(%q): %v", tc.raw, err)
			}
			if tc.want == "" {
				if got != nil {
					t.Fatalf("parseProxyURL(%q) = %v, want nil", tc.raw, got)
				}
				return
			}
			if got == nil || got.String() != tc.want {
				t.Fatalf("parseProxyURL(%q) = %v, want %s", tc.raw, got, tc.want)
			}
		})
	}
}

func TestAppProxySettingReachesUnprivilegedEnv(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	t.Setenv("https_proxy", "http://env-proxy:1")
	a := New()
	if got, ok := envValue(a.unprivilegedEnv(), "https_proxy"); !ok || got != "http://env-proxy:1" {
		t.Fatalf("ambient https_proxy = %q (present %v), want http://env-proxy:1", got, ok)
	}
	if err := a.UpdateSettings(func(s Settings) Settings { s.Proxy = "127.0.0.1:7890"; return s }); err != nil {
		t.Fatalf("UpdateSettings: %v", err)
	}
	env := a.unprivilegedEnv("GC_X=1")
	for _, name := range proxyURLNames {
		if got, ok := envValue(env, name); !ok || got != "http://127.0.0.1:7890" {
			t.Errorf("job env %s = %q (present %v), want setting proxy", name, got, ok)
		}
	}
	if got, ok := envValue(env, "GC_X"); !ok || got != "1" {
		t.Errorf("extra GC_X = %q (present %v), want 1", got, ok)
	}

	adapter := a.deployRunner(io.Discard, "")
	for _, name := range proxyURLNames {
		if got, ok := envValue(adapter.UnprivilegedEnv, name); !ok || got != "http://127.0.0.1:7890" {
			t.Errorf("deploy unprivileged env %s = %q (present %v), want setting proxy", name, got, ok)
		}
	}
	if _, ok := envValue(adapter.Env, "http_proxy"); ok {
		t.Errorf("privileged env must not carry proxy: %v", adapter.Env)
	}

	b := New()
	if got := b.Settings().Proxy; got != "127.0.0.1:7890" {
		t.Fatalf("persisted Proxy = %q, want 127.0.0.1:7890", got)
	}

	if err := a.UpdateSettings(func(s Settings) Settings { s.Proxy = ""; return s }); err != nil {
		t.Fatalf("clear proxy: %v", err)
	}
	if got, ok := envValue(a.unprivilegedEnv(), "https_proxy"); !ok || got != "http://env-proxy:1" {
		t.Errorf("cleared proxy should fall back to ambient https_proxy, got %q (present %v)", got, ok)
	}
}

func TestAppCatalogUsesSettingsProxy(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())
	t.Setenv("XDG_CACHE_HOME", t.TempDir())
	a := New()
	if err := a.UpdateSettings(func(s Settings) Settings { s.Proxy = "ftp://127.0.0.1:21"; return s }); err != nil {
		t.Fatal(err)
	}
	_, err := a.catalog.SearchPackages(context.Background(), "ripgrep", 1, 2)
	if err == nil || !strings.Contains(err.Error(), "代理协议不受支持") {
		t.Fatalf("catalog error = %v, want the proxy setting parsed on the next request", err)
	}
}
