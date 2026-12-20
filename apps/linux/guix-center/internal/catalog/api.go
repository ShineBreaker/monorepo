// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package catalog is the read-only client of the online directory of
// packages, services and channels (toys.whereis.social). It caches
// answers on disk for a day, strips the Texinfo marks from descriptions
// and tells which channel each thing comes from, which is what the
// channel prompt and the two-level clustering are built on.
package catalog

import (
	"context"
	"errors"
	"net/http"
	"net/url"
	"time"
)

// DefaultBase is the directory's API root.
const DefaultBase = "https://toys.whereis.social/api"

// ErrUpstream says the directory did not answer or answered badly.
var ErrUpstream = errors.New("在线目录不可用")

// Package is a package of the directory.
type Package struct {
	Name        string
	Version     string
	Synopsis    string
	Description string // Texinfo marks removed
	Channel     string // "guix", "nonguix", "rosenthal", …
	Module      string // space separated, "gnu packages rust-apps"
	File        string // "gnu/packages/rust-apps.scm"
	URL         string // the source, with a line anchor
	Homepage    string
	Licenses    string // "Expat" entries, the Markdown links reduced to names
	Inputs      string
	BuildSystem string
}

// Service is a service type of the directory.
type Service struct {
	Name        string // "openssh", the type without "-service-type"
	Channel     string
	Module      string // space separated, "gnu services ssh"
	File        string
	URL         string
	Description string
}

// Channel is a channel of the directory.
type Channel struct {
	Name                string
	URL                 string
	Branch              string
	Commit              string
	PackagesCount       int
	ServicesCount       int
	SubscriptionSnippet string // a ready (channel …) form
}

// Page is one page of results; HasMore is heuristic, as the directory
// sends no total: a full page is assumed to have more.
type Page[T any] struct {
	Items   []T
	HasMore bool
}

// Client queries the directory. It is safe for concurrent use.
type Client struct {
	base    string
	http    *http.Client
	cache   Cache
	timeout time.Duration

	// retries 是网络重试预算的读取器，nil 时不重试。应用把它接到设置的
	// NetworkRetries，与部署共享同一条预算。backoff 供测试注入。
	retries func() int
	backoff func(attempt int) time.Duration

	// proxy 是网络代理读取器：每轮请求读取一次，nil 时回退
	// http.ProxyFromEnvironment；读取错误让请求失败而不是静默直连。
	proxy func() (*url.URL, error)
}

// Cache keeps answers for a day. The zero value is a disk cache under
// dir; a nil *Cache passed to New disables caching (for tests).
type Cache struct {
	Dir string
	TTL time.Duration
}

// New makes a client of the API rooted at base (DefaultBase when empty),
// with requests cancelled after timeout (8 s when 0) and answers cached.
func New(base string, cache *Cache, timeout time.Duration) *Client {
	return newClient(base, cache, timeout)
}

// SearchPackages queries the directory; query is trimmed and must not
// be empty. Results are cached by (query, page, limit).
func (c *Client) SearchPackages(ctx context.Context, query string, page, limit int) (Page[Package], error) {
	return searchPackages(c, ctx, query, page, limit)
}

// SearchServices is SearchPackages for services.
func (c *Client) SearchServices(ctx context.Context, query string, page, limit int) (Page[Service], error) {
	return searchServices(c, ctx, query, page, limit)
}

// SearchChannels is SearchPackages for channels.
func (c *Client) SearchChannels(ctx context.Context, query string, page, limit int) (Page[Channel], error) {
	return searchChannels(c, ctx, query, page, limit)
}

// SetRetries connects the network retry budget: retries is read fresh on
// every request, so a settings change applies without rebuilding the
// client. nil disables retrying. backoff overrides the wait between
// attempts, for tests; nil uses the built-in short backoff.
func (c *Client) SetRetries(retries func() int, backoff func(attempt int) time.Duration) {
	setRetries(c, retries, backoff)
}

// SetProxy connects the network proxy reader: proxy is read fresh on every
// request, so a settings change applies without rebuilding the client.
// Returning nil falls back to http.ProxyFromEnvironment; an error fails the
// request instead of silently connecting directly.
func (c *Client) SetProxy(proxy func() (*url.URL, error)) {
	c.proxy = proxy
}

// StripTexinfo removes the Texinfo marks of a description: @code{…},
// @command{…}, @file{…}, @var{…}, @acronym{…}, @uref{url, text} (keeping
// text, or the url), @url{…}, @email{…}, @abbr{…}, @footnote{…} (removed),
// @point @bullet @minus and the like replaced by their characters, and
// "@@" by "@".
func StripTexinfo(s string) string { return stripTexinfo(s) }

// ChannelOf returns the channel of a module path: "guix" for "gnu …",
// otherwise the first segment ("nongnu …" is "nongnu", "rosenthal …" is
// "rosenthal").
func ChannelOf(module string) string { return channelOf(module) }

// CategoryOf returns the last segment of a module path, "games" of
// "gnu packages games", which with ChannelOf is the two-level clustering
// the interface groups by.
func CategoryOf(module string) string { return categoryOf(module) }

// IsHomeModule reports whether a service module is a home service's, as
// "gnu home services …" is.
func IsHomeModule(module string) bool { return isHomeModule(module) }

// ServiceType is the symbol of a service: "openssh-service-type" of
// "openssh".
func ServiceType(name string) string { return serviceType(name) }

// ConfigurationType is the configuration record of a service when it has
// one: "openssh-configuration" of "openssh"; "" when the directory knows
// of none. The knowledge is a built-in table of the services of the
// guix channel and the common third-party ones; it is a hint for the
// "needs configuration" marking, not a proof.
func ConfigurationType(name string) string { return configurationType(name) }
