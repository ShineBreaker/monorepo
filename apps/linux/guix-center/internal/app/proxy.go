// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"fmt"
	"net/url"
	"slices"
	"strings"
)

// proxyEnvNames are the proxy-related variables a job inherits from the
// launching environment. proxyURLNames are the six a non-empty proxy
// setting overrides; no_proxy and NO_PROXY stay as the user set them.
var (
	proxyEnvNames = []string{
		"http_proxy", "https_proxy", "all_proxy", "no_proxy",
		"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY",
	}
	proxyURLNames = []string{
		"http_proxy", "https_proxy", "all_proxy",
		"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY",
	}
)

// ambientJobEnv picks the variables inherited from the launching
// environment for unprivileged jobs: proxies and Git configuration
// overrides. Privileged commands never see them.
func ambientJobEnv(environ []string) []string {
	var out []string
	for _, kv := range environ {
		key, _, _ := strings.Cut(kv, "=")
		if strings.HasPrefix(key, "GIT_CONFIG_") || slices.Contains(proxyEnvNames, key) {
			out = append(out, kv)
		}
	}
	return out
}

// normalizeProxy turns the proxy address typed in the settings into a URL;
// a bare host:port gets the conventional http:// prefix.
func normalizeProxy(raw string) string {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return ""
	}
	if !strings.Contains(raw, "://") {
		raw = "http://" + raw
	}
	return raw
}

// parseProxyURL parses the configured proxy for the in-process HTTP client.
// The empty setting returns nil so the client falls back to the environment.
func parseProxyURL(raw string) (*url.URL, error) {
	raw = normalizeProxy(raw)
	if raw == "" {
		return nil, nil
	}
	u, err := url.Parse(raw)
	if err != nil {
		return nil, fmt.Errorf("代理地址无效: %q: %w", raw, err)
	}
	if u.Host == "" {
		return nil, fmt.Errorf("代理地址无效: %q", raw)
	}
	switch u.Scheme {
	case "http", "https", "socks5", "socks5h":
	default:
		return nil, fmt.Errorf("代理协议不受支持: %q", raw)
	}
	return u, nil
}

// mergeJobEnv overlays the proxy setting on the environment additions of an
// unprivileged job. A non-empty setting replaces the six proxy URL
// variables while keeping no_proxy and GIT_CONFIG_*; extra entries follow.
func mergeJobEnv(proxy string, base []string, extra ...string) []string {
	env := slices.Clone(base)
	if p := normalizeProxy(proxy); p != "" {
		out := make([]string, 0, len(env)+len(proxyURLNames)+len(extra))
		for _, kv := range env {
			key, _, _ := strings.Cut(kv, "=")
			if slices.Contains(proxyURLNames, key) {
				continue
			}
			out = append(out, kv)
		}
		env = out
		for _, name := range proxyURLNames {
			env = append(env, name+"="+p)
		}
	}
	return append(env, extra...)
}

// unprivilegedEnv computes the extra environment for one unprivileged job:
// App.JobEnv overlaid with the settings proxy. It reads on every job start
// so a settings change applies to the jobs started afterwards.
func (a *App) unprivilegedEnv(extra ...string) []string {
	a.mu.Lock()
	proxy := a.settings.Proxy
	base := slices.Clone(a.JobEnv)
	a.mu.Unlock()
	return mergeJobEnv(proxy, base, extra...)
}
