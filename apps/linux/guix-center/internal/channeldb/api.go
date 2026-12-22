// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package channeldb indexes the Guix channels that already have a local
// checkout under ~/.cache/guix/checkouts. It reads each checkout's git
// metadata, parses the top-level package and service definitions with
// internal/sexp, and keeps one JSON index per channel commit under
// ~/.cache/guix-center/index. Search and service lookup work on the
// in-memory indexes, so the online catalog is no longer consulted for
// reading a channel that is already local.
package channeldb

import (
	"context"
	"sync"
	"time"
)

// Checkout is one git checkout of a channel. Dir is the checkout root,
// URL the remote.origin.url, Commit the full HEAD hash and Time the
// commit time.
type Checkout struct {
	Dir    string
	URL    string
	Commit string
	Time   time.Time
}

// Channel is one channel of the configuration: the name written in the
// channel file and the URL it points at.
type Channel struct {
	Name string
	URL  string
}

// Match is a channel paired with the checkout of its URL.
type Match struct {
	Channel  Channel
	Checkout Checkout
}

// Discover scans the default checkout directory,
// ~/.cache/guix/checkouts-v2, falling back to ~/.cache/guix/checkouts on
// systems whose Guix predates blob-filtered checkouts, and returns the
// git checkout of every child
// directory whose URL, HEAD and commit time can be read. Directories
// that are not git checkouts are skipped; the checkout root itself must
// be readable.
func Discover() ([]Checkout, error) { return discover() }

// DiscoverAt is Discover for another checkout root, which tests and
// callers with a non-default cache use.
func DiscoverAt(root string) ([]Checkout, error) { return discoverAt(root) }

// CheckoutForRevision finds a checkout at the locked revision without running
// Git. It returns an empty path when the revision or checkout is unavailable.
func CheckoutForRevision(commit string) string { return checkoutForRevision(commit) }

// LockedCheckout materializes the channel's tree at the locked commit as a
// temporary git worktree, so the index describes exactly what channel.lock
// pins for builds instead of whatever the checkout's HEAD moved to. The
// caller removes it with CleanupLockedCheckout. A commit missing from the
// clone is an error, never a silent fallback to HEAD.
func LockedCheckout(ctx context.Context, checkout Checkout, commit string) (Checkout, error) {
	return lockedCheckout(ctx, checkout, commit)
}

// CleanupLockedCheckout removes the temporary worktree of LockedCheckout.
func CleanupLockedCheckout(ctx context.Context, checkout, locked Checkout) {
	cleanupLockedCheckout(ctx, checkout, locked)
}

// MatchCheckouts pairs checkouts with channels by URL. URLs are
// compared after removing a trailing slash and a ".git" suffix; HTTP and
// HTTPS remain different URLs. A checkout and a channel are used at most
// once. The returned slices name what could not be paired, in the input
// order, so the caller can report both sides.
func MatchCheckouts(checkouts []Checkout, channels []Channel) (matched []Match, unmatchedCheckouts []Checkout, unmatchedChannels []Channel) {
	return matchCheckouts(checkouts, channels)
}

// Package is one package defined in a channel. Description keeps the
// Texinfo marks; the caller passes it to catalog.StripTexinfo before
// display. Location is the checkout-relative source path. Inputs and
// propagated-inputs are merged; native-inputs are not included.
type Package struct {
	Name        string   `json:"name"`
	Version     string   `json:"version,omitempty"`
	Synopsis    string   `json:"synopsis,omitempty"`
	Description string   `json:"description,omitempty"`
	Module      string   `json:"module"`
	Channel     string   `json:"channel"`
	HomePage    string   `json:"home_page,omitempty"`
	License     string   `json:"license,omitempty"`
	Location    string   `json:"location,omitempty"`
	BuildSystem string   `json:"build_system,omitempty"`
	Inputs      []string `json:"inputs,omitempty"`
}

// ServiceField is one field of a service configuration record. Default
// keeps the source text: "22", "#f" and "\"openssh\"" are not
// normalized. Opaque is true when the default is a bare symbol, which
// refers to another variable and cannot be shown as a value. Type is
// the type symbol of define-configuration fields and empty for
// define-record-type* fields, where the syntax carries no type. Doc
// keeps the raw Texinfo docstring of a define-configuration field;
// the caller passes it to catalog.StripTexinfo before display. It is
// empty for define-record-type* fields and for fields without a
// docstring.
type ServiceField struct {
	Name       string `json:"name"`
	Default    string `json:"default"`
	Type       string `json:"type"`
	HasDefault bool   `json:"has_default"`
	Opaque     bool   `json:"opaque,omitempty"`
	Doc        string `json:"doc,omitempty"`
}

// Service is one service configuration or extension service type of a channel.
// For record-backed services, Name is the configuration name without
// "-configuration" and ConfigType keeps the full record constructor name.
// For extension-only service types (such as etc-service-type or
// home-files-service-type) that have no *-configuration record, Extension is
// true and ConfigType is empty.
type Service struct {
	Name        string         `json:"name"`
	ConfigType  string         `json:"config_type,omitempty"`
	Module      string         `json:"module"`
	Channel     string         `json:"channel"`
	Description string         `json:"description,omitempty"`
	Extension   bool           `json:"extension,omitempty"`
	Fields      []ServiceField `json:"fields,omitempty"`
}

// FileStamp records how a source file contributed to an index. It lets
// a later commit reuse the packages and services of a file whose size
// and mtime did not change. PackagesStart and ServicesStart index the
// index's arrays.
type FileStamp struct {
	Path          string `json:"path"`
	Size          int64  `json:"size"`
	ModTime       int64  `json:"mod_time"`
	PackagesStart int    `json:"packages_start"`
	PackagesCount int    `json:"packages_count"`
	ServicesStart int    `json:"services_start"`
	ServicesCount int    `json:"services_count"`
	Skipped       int    `json:"skipped,omitempty"`
}

// Index is the index of one channel at one commit.
type Index struct {
	Version  int         `json:"version,omitempty"`
	Channel  string      `json:"channel"`
	URL      string      `json:"url"`
	Commit   string      `json:"commit"`
	BuiltAt  time.Time   `json:"built_at"`
	Packages []Package   `json:"packages"`
	Services []Service   `json:"services"`
	Skipped  int         `json:"skipped"` // damaged files, shape-mismatched records and packages with fields that could not be read as literals
	Files    []FileStamp `json:"files,omitempty"`

	lookup *indexLookup
}

type indexLookup struct {
	once      sync.Once
	pkgByName map[string]int
	svcSchema map[string]int // lowercased key -> index of first Service with ConfigType != ""
	svcExt    map[string]int // lowercased key -> index of first extension Service
	pkgCount  int
	svcCount  int
}

// Build indexes checkout, reading the cache file of its commit directly
// when it exists. An empty cacheDir means ~/.cache/guix-center/index.
// When the commit changed, files whose size and mtime are unchanged
// since the channel's previous index are reused instead of parsed.
// Damage in one file is counted in Skipped and does not stop the rest.
func Build(ctx context.Context, checkout Checkout, cacheDir string) (*Index, error) {
	return build(ctx, checkout, "", cacheDir)
}

// BuildFor is Build with the channel name that the configuration uses.
// The index and every entry use this name, including on a cache hit.
// An empty channel means the name inferred from the checkout URL.
func BuildFor(ctx context.Context, checkout Checkout, channel, cacheDir string) (*Index, error) {
	return build(ctx, checkout, channel, cacheDir)
}

// DefaultCacheDir is the index directory used when Build's cacheDir is
// empty.
func DefaultCacheDir() (string, error) { return defaultCacheDir() }

// KindPackages and KindServices select what Search returns. "package"
// and "service" are accepted too; "" and "all" search both.
const (
	KindPackages = "packages"
	KindServices = "services"
)

// Hit is one result of Search. Exactly one of Package and Service is
// non-nil.
type Hit struct {
	Package *Package `json:"package,omitempty"`
	Service *Service `json:"service,omitempty"`
}

// Search finds packages and/or services whose name contains query,
// case-insensitively, and ranks name equality before a name prefix,
// before a name substring, before a synopsis substring. Services have
// no synopsis and rank by name and configuration type. limit <= 0 means
// no limit; paging is the caller's job.
func Search(idx []*Index, query string, kind string, limit int) []Hit {
	return search(idx, query, kind, limit)
}

// SearchPackages is Search restricted to packages and returns them
// directly.
func SearchPackages(idx []*Index, query string, limit int) []Package {
	return searchPackages(idx, query, limit)
}

// SearchServices is Search restricted to services.
func SearchServices(idx []*Index, query string, limit int) []Service {
	return searchServices(idx, query, limit)
}

// LookupPackage finds a package by exact name, case-sensitively,
// returning the first match in index order.
func LookupPackage(idx []*Index, name string) (*Package, bool) {
	for _, index := range idx {
		if index == nil {
			continue
		}
		if lk := index.ensureLookup(); lk != nil && lk.pkgCount == len(index.Packages) && lk.pkgByName != nil {
			if pos, ok := lk.pkgByName[name]; ok {
				return &index.Packages[pos], true
			}
			continue
		}
		for i := range index.Packages {
			if index.Packages[i].Name == name {
				return &index.Packages[i], true
			}
		}
	}
	return nil, false
}

// LookupService finds a service by name, configuration type or service
// type, case-insensitively. It returns the first match in index order.
func LookupService(idx []*Index, name string) (*Service, bool) {
	return lookupService(idx, name)
}

// DomainRule maps a Guile module path to a config-page domain. Module
// accepts spaces, dots or slashes as separators, so both the index's
// "gnu services networking" and the catalog's "gnu.services.networking"
// match.
type DomainRule struct {
	Module string // module path prefix, e.g. "gnu.services.networking"
	Domain string // "network", "desktop" or "system"
}

// DomainRules is the built-in module to domain table. A rule matches when
// its module path is a segment prefix of the service's module; the rule
// with the most segments wins, so "gnu.home.services.sound" stays
// "desktop" even though "gnu.home.services" also matches. Descriptors and
// later versions extend the table; code must not assume its order.
var DomainRules = []DomainRule{
	{Module: "gnu.services.networking", Domain: "network"},
	{Module: "gnu.home.services.networking", Domain: "network"},
	{Module: "gnu.services.dns", Domain: "network"},
	{Module: "gnu.services.ssh", Domain: "network"},
	{Module: "gnu.services.vpn", Domain: "network"},

	{Module: "gnu.services.desktop", Domain: "desktop"},
	{Module: "gnu.home.services.desktop", Domain: "desktop"},
	{Module: "gnu.services.xorg", Domain: "desktop"},
	{Module: "gnu.services.sound", Domain: "desktop"},
	{Module: "gnu.home.services.sound", Domain: "desktop"},
	{Module: "gnu.services.fontutils", Domain: "desktop"},
	{Module: "gnu.home.services.fontutils", Domain: "desktop"},
	{Module: "gnu.services.sddm", Domain: "desktop"},
	{Module: "gnu.services.greetd", Domain: "desktop"},

	// 兜底：其余 Guix 服务留在系统页。长前缀规则仍然优先。
	{Module: "gnu.services", Domain: "system"},
	{Module: "gnu.home.services", Domain: "system"},
}

// DomainOf maps a Guile module path to a config-page domain: "network",
// "desktop" or "system". It returns "" for a module outside the table, as
// "gnu packages games" is. Spaces, dots and slashes are equivalent.
func DomainOf(module string) string { return domainOf(module) }

// DomainOfServiceType maps a service type name, as "openssh-service-type"
// or the configuration name "openssh", to a config-page domain. The
// channel index answers: the type's schema gives its module, and DomainOf
// maps the module. A type without a schema, or one whose module is outside
// the module table, returns "". There is no keyword fallback: guessing a
// custom service type's domain is not the index's job, and the interface
// leaves the entry unclassified unless a descriptor or the file name
// classifies it.
func DomainOfServiceType(idx []*Index, typeName string) string {
	return domainOfServiceType(idx, typeName)
}
